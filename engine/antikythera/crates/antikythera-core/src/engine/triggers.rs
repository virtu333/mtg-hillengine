//! Triggered abilities (CR 603): detection as events are emitted, placement
//! on the stack in APNAP order with the controller choosing among several,
//! and resolution.
//!
//! Detection reads abilities from current characteristics, so an ability
//! removed by Humility does not trigger. Leaves-the-battlefield triggers
//! look back in time (CR 603.10): they use last-known information for the
//! object that left and, during a batch of simultaneous zone changes
//! (`GameState::lookback`), the battlefield as it was before the batch.

use smallvec::SmallVec;

use crate::card::{AbilityDef, AbilityId, Condition, KeywordSet, TriggerObj, TriggerSpec, Who};
use crate::event::Event;
use crate::ids::{ObjId, PlayerId};
use crate::state::{
    CastInfo, Characteristics, Chosen, Flow, GameObject, GameState, ObjKind, PendingTrigger,
    StackAbility, Target, Zone,
};

use super::casting::EffectCtx;

/// A permanent whose triggered abilities may see an event, or a card in a
/// graveyard whose graveyard abilities may (CR 113.6k).
/// Whether a "becomes the target of a spell or ability an opponent
/// controls" ability is a ward ability (CR 702.21a): it counters that
/// spell or ability unless its controller pays a cost.
fn is_ward(effects: &[crate::card::Effect]) -> bool {
    use crate::card::{Effect, Recipient};
    matches!(
        effects,
        [Effect::CounterUnlessPays {
            to: Recipient::TriggeringObject,
            ..
        } | Effect::UnlessPaysCost { .. }
            | Effect::UnlessSacrifices { .. }]
    )
}

struct Watcher {
    source: ObjId,
    controller: PlayerId,
    tapped: bool,
    chars: Characteristics,
    /// A card in a graveyard: only its abilities that work there trigger,
    /// and only those (CR 113.6).
    in_graveyard: bool,
    /// A card in exile: only its abilities that work there trigger
    /// (`TriggeredAbility::from_exile`), and only those.
    in_exile: bool,
}

impl GameState {
    // ----- detection ---------------------------------------------------------------

    /// CR 603.2: every triggered ability whose event this is triggers.
    #[inline(never)]
    #[allow(clippy::too_many_lines)] // the batching rules
    pub(crate) fn detect_triggers(&mut self, event: &Event) {
        if !self.any_trigger_sources(event) {
            return;
        }
        let watchers = self.watchers(event);
        let event_amount = match event {
            Event::Damage { amount, .. } => *amount,
            Event::CountersAdded { n, .. }
            | Event::CountersRemoved { n, .. }
            | Event::Acted { n, .. } => *n,
            // "you gain that much life" after a player loses or gains life.
            Event::LifeChange { delta, .. } => delta.unsigned_abs(),
            // "discover again for the same value".
            Event::Discovered { value, .. } => *value,
            // "for each card looked at while scrying this way" (CR
            // 701.22a).
            Event::Scried { looked, .. } => *looked,
            // "If any of those results was 10 or higher" (Farideh).
            Event::RolledDie { result, .. } => u32::from(*result),
            // "If eight or more mana was spent to cast that spell, ... that
            // much damage": the mana spent to cast it (CR 601.2h), recorded
            // only while something watches it.
            Event::Cast { spell, .. } if self.spent_watchers > 0 => {
                self.spent_on(*spell).count(crate::card::SpentKind::Total)
            }
            _ => 0,
        };
        let mut fired: SmallVec<[PendingTrigger; 2]> = SmallVec::new();
        // Indexes into `fired` of abilities naming their granter, and it.
        let mut granted: SmallVec<[(usize, ObjId); 2]> = SmallVec::new();
        // Indexes into `fired` of batched abilities keeping their batch's
        // objects, and each object (`batch_kept`).
        let mut kept: SmallVec<[(usize, ObjId); 2]> = SmallVec::new();
        for w in &watchers {
            let mut abilities: SmallVec<[AbilityId; 8]> =
                w.chars.abilities.iter().copied().collect();
            // Only the keywords that stand for triggered abilities have
            // one (`CardPool::keyword_trigger`).
            if w.chars.keywords.intersects(KeywordSet::TRIGGERED) {
                for k in w.chars.keywords.iter() {
                    if let Some(id) = self.pool.keyword_trigger(k) {
                        abilities.push(id);
                    }
                }
            }
            for ability in abilities {
                let t = match self.pool.ability(ability) {
                    AbilityDef::Triggered(t)
                        if t.from_exile == w.in_exile
                            && (t.from_graveyard == w.in_graveyard
                                || (!w.in_graveyard
                                    && !w.in_exile
                                    && t.works_on_battlefield())) =>
                    {
                        t
                    }
                    _ => continue,
                };
                let Some((trigger_obj, trigger_player)) = self.fires(&t.trigger, event, w) else {
                    continue;
                };
                // "that Aura" (Eriette, the Beguiler): the Aura that became
                // attached, beside the permanent.
                let trigger_other = match (&t.trigger, event) {
                    (TriggerSpec::AuraAttachedTo { .. }, Event::Attached { obj, .. }) => Some(*obj),
                    _ => None,
                };
                if let Some(cond) = t.condition
                    && !(matches!(cond, Condition::WhileSecond(_))
                        && matches!(&t.trigger, TriggerSpec::Either(pair)
                            if self.fires(&pair.0, event, w).is_some()))
                    && !self.condition_holds_for(cond, w, trigger_obj, trigger_player)
                {
                    // "if none of them were cast ...": one object of the
                    // batch failing fails the batch.
                    if matches!(t.trigger, TriggerSpec::EntersBatch(_)) && self.every_of_batch(cond)
                    {
                        self.fail_batch(&mut fired, ability, w.source);
                    }
                    continue;
                }
                // "Ward abilities of those creatures don't trigger."
                // (Nowhere to Run, CR 702.21a).
                if self.player_static_sources > 0
                    && matches!(t.trigger, TriggerSpec::TargetedByOpponent)
                    && is_ward(&t.effects)
                    && w.chars.is_creature()
                    && self.creatures_exposed(w.controller)
                {
                    continue;
                }
                if !self.failed_batches.is_empty() {
                    let from = self.batch_from;
                    if self.failed_batches.contains(&(ability, w.source, from)) {
                        continue;
                    }
                }
                // "search your library for up to that many basic land
                // cards" (The Earth King): the matching attackers.
                let attackers = if let TriggerSpec::AttacksWithFilter { .. } = t.trigger {
                    let n = self.own_attackers(w.controller, &t.trigger, trigger_player);
                    Some(u32::try_from(n.len()).unwrap_or(0))
                } else {
                    None
                };
                let (mut copies, limit) = (chapter_copies(&t.trigger, event), t.limit);
                // A source of "triggers an additional time" leaving in the
                // same event still counts (CR 603.10a, `extra_triggers`).
                if (self.player_static_sources > 0 || self.lookback.is_some())
                    && !w.in_graveyard
                    && !w.in_exile
                {
                    match self.extra_triggers(w, event, &t.trigger) {
                        Some(n) => copies += n,
                        // Torpor Orb: it doesn't trigger at all.
                        None => continue,
                    }
                }
                // "For as long as Lwaxana Troi remains tapped, if a
                // triggered ability of that creature triggers, that ability
                // triggers an additional time." (CR 603.2d).
                if !self.trigger_again_links.is_empty() && !w.in_graveyard && !w.in_exile {
                    copies += self
                        .trigger_again_links
                        .iter()
                        .filter(|(src, of)| {
                            *of == w.source
                                && self
                                    .objects
                                    .get(*src)
                                    .is_some_and(|o| o.zone == Zone::Battlefield && o.tapped)
                        })
                        .count();
                }
                // CR 603.2c: "one or more ... enter", once per batch.
                let batch = matches!(
                    t.trigger,
                    TriggerSpec::EntersBatch(_)
                        | TriggerSpec::LeavesBatch { .. }
                        | TriggerSpec::LeavesGraveyard(_)
                        | TriggerSpec::DiscardsBatch { .. }
                        | TriggerSpec::SacrificesBatch(_)
                        | TriggerSpec::Batch(_)
                        | TriggerSpec::OpponentsDealtCombatDamage { .. }
                        | TriggerSpec::OpponentsCreaturesExcessNoncombat
                );
                // "Whenever you discard one or more cards, exile them from
                // your graveyard." (Toluz, Clever Conductor; CR 603.2c):
                // the discarded cards, kept as they are in the hand (the
                // event comes before the move); `Recipient::BatchKept`
                // finds each in the graveyard.
                let trigger_obj = match (&t.trigger, event) {
                    (TriggerSpec::DiscardsBatch { .. }, Event::Discard { card, .. })
                        if trigger_obj.is_none() && self.pool.ability_keeps_batch(ability) =>
                    {
                        Some(*card)
                    }
                    _ => trigger_obj,
                };
                // "the total power of those creatures": each joins with its
                // power as it last existed (CR 603.10a).
                let unit = match (&t.trigger, event) {
                    (
                        TriggerSpec::LeavesBatch { power: true, .. },
                        Event::ZoneChange { old, .. },
                    ) => self.lki.get(old).map_or(0, |l| {
                        u32::try_from(l.characteristics.power.max(0)).unwrap_or(0)
                    }),
                    _ => 1,
                };
                // "one or more creatures you control deal combat damage to
                // a player": once per player dealt damage together.
                let player_batch = matches!(
                    t.trigger,
                    TriggerSpec::CreaturesDealCombatDamage(_)
                        | TriggerSpec::CreaturesDealDamage(_)
                        | TriggerSpec::NoncombatDamageToOpponent { batch: true, .. }
                );
                // "Whenever one or more creatures you control attack, create
                // that many ...": the attackers.
                let amount = self
                    .attack_batch_amount(&t.trigger, trigger_player, w)
                    .unwrap_or(event_amount);
                if player_batch
                    && self.join_player_batch(
                        &mut fired,
                        ability,
                        w.source,
                        trigger_player,
                        event_amount,
                    )
                {
                    continue;
                }
                // "put them onto the battlefield tapped": the ability keeps
                // the batch's objects (CR 603.2c).
                let keep = batch && self.pool.ability_keeps_batch(ability);
                if batch && self.join_batch(&mut fired, ability, w.source, unit) {
                    if keep && let Some(o) = trigger_obj {
                        self.keep_batch_obj(&fired, &mut kept, ability, w.source, o);
                    }
                    continue;
                }
                if !self.count_trigger(limit, w.source, ability) {
                    continue;
                }
                let first = fired.len();
                let pending = PendingTrigger {
                    trigger_other,
                    controller: w.controller,
                    ability: StackAbility {
                        ability,
                        source: w.source,
                        def: w.chars.def,
                        trigger_obj,
                        trigger_player,
                        trigger_amount: if batch {
                            unit
                        } else {
                            attackers.unwrap_or(amount)
                        },
                    },
                    timestamp: 0,
                };
                // "Equipped creature has 'Whenever this creature attacks,
                // you may sacrifice Sunfire Torch. ...'": each grant is its
                // own ability (CR 113.2c), carrying its granter.
                if self.pool.ability_names_granter(ability) {
                    for g in self.granters_of(w.source, ability, None) {
                        for _ in 0..copies {
                            granted.push((fired.len(), g));
                            fired.push(pending);
                        }
                    }
                } else {
                    fired.extend(std::iter::repeat_n(pending, copies));
                }
                if keep && let Some(o) = trigger_obj {
                    kept.extend((first..fired.len()).map(|i| (i, o)));
                }
            }
        }
        if matches!(event, Event::Cycled { .. }) {
            self.cycle_triggers(event, &mut fired);
        }
        // "When this card is put into your hand from your graveyard": the
        // card, now in the hand, sees its own move (CR 603.10a).
        if let Event::ZoneChange {
            new,
            def,
            from: Zone::Graveyard,
            to: Zone::Hand,
            ..
        } = *event
            && self.pool.get(def).has_triggers()
        {
            self.to_hand_triggers(new, def, &mut fired);
        }
        // "When Purity is put into a graveyard from anywhere": the card,
        // now in the graveyard, sees its own arrival (CR 603.6a).
        if let Event::ZoneChange {
            new,
            def,
            from,
            to: Zone::Graveyard,
            ..
        } = *event
            && self.pool.get(def).has_triggers()
        {
            self.to_graveyard_triggers(new, def, from, &mut fired);
        }

        if matches!(event, Event::Cast { .. }) {
            self.cast_this_triggers(event, &mut fired);
        }
        // CR 702.62a: each suspended card of the active player's at their
        // upkeep.
        if let Event::StepBegin {
            step: crate::turn::Step::Upkeep,
        } = event
            && self.suspended_count > 0
        {
            self.suspend_triggers(&mut fired);
        }
        // CR 603.7: delayed triggered abilities, each once.
        if let Event::StepBegin { step } = event
            && !self.delayed_triggers.is_empty()
        {
            self.delayed_step_triggers(*step, &mut fired);
        }
        if let Event::ZoneChange {
            old,
            from: Zone::Battlefield,
            to,
            ..
        } = event
            && !self.delayed_triggers.is_empty()
        {
            self.delayed_leave_triggers(*old, *to, &mut fired);
        }
        // "When Merieke Ri Berit leaves the battlefield or becomes
        // untapped": the source untapping.
        if let Event::Untapped { obj } = event
            && !self.delayed_triggers.is_empty()
        {
            self.delayed_untap_triggers(*obj, &mut fired);
        }
        if !self.delayed_triggers.is_empty() {
            self.delayed_turn_triggers(event, event_amount, &mut fired);
        }
        for (i, mut t) in fired.into_iter().enumerate() {
            t.timestamp = self.tick();
            if let Some((_, g)) = granted.iter().find(|(j, _)| *j == i) {
                self.pending_granters.push((t.timestamp, *g));
            }
            if !kept.is_empty() {
                let objs: Vec<ObjId> = kept
                    .iter()
                    .filter(|(j, _)| *j == i)
                    .map(|(_, o)| *o)
                    .collect();
                if !objs.is_empty() {
                    self.batch_kept.push((t.timestamp, objs));
                }
            }
            if self.logging {
                self.log.push(Event::Triggered {
                    source: t.ability.source,
                    ability: t.ability.ability,
                    controller: t.controller,
                });
            }
            self.pending_triggers.push(t);
        }
    }

    /// "This ability triggers only once each turn.": whether it may
    /// trigger again this turn, counting it if so.
    #[inline]
    fn count_trigger(
        &mut self,
        limit: crate::card::TurnLimit,
        source: ObjId,
        ability: AbilityId,
    ) -> bool {
        let key = (source, ability);
        if limit == crate::card::TurnLimit::Ever {
            // Kept with "activate only once" abilities: never cleared.
            if self.activated_ever.contains(&key) {
                return false;
            }
            self.activated_ever.push(key);
            return true;
        }
        let crate::card::TurnLimit::Triggers(n) = limit else {
            return true;
        };
        let times = self.limited_this_turn.iter().filter(|k| **k == key).count();
        if times >= usize::from(n) {
            return false;
        }
        self.limited_this_turn.push(key);
        true
    }

    /// Delayed triggered abilities waiting for the beginning of `step`
    /// (CR 603.7), each removed as it triggers.
    fn delayed_step_triggers(
        &mut self,
        step: crate::turn::Step,
        fired: &mut SmallVec<[PendingTrigger; 2]>,
    ) {
        let active = self.active_player;
        let mut i = 0;
        while i < self.delayed_triggers.len() {
            let dt = self.delayed_triggers[i];
            let at = match self.pool.ability(dt.ability.ability) {
                AbilityDef::Triggered(t) => match &t.trigger {
                    // "the end step on your next turn".
                    TriggerSpec::OnNextTurn(inner) => match &**inner {
                        TriggerSpec::BeginningOfStep { step: s, .. } => {
                            *s == step && active == dt.controller && self.turn_number > dt.turn
                        }
                        _ => false,
                    },
                    // "at the beginning of their next upkeep" (Phytotitan):
                    // the owner of the object it is about.
                    // "At the beginning of that turn's end step" (Chance
                    // for Glory): the extra turn it was bound to.
                    TriggerSpec::ThatExtraTurnStep(s) => *s == step && self.turn_number == dt.turn,
                    TriggerSpec::TheirNextStep(s) => {
                        *s == step
                            && Some(active)
                                == dt.ability.trigger_player.or_else(|| {
                                    let o = dt.ability.trigger_obj?;
                                    self.objects
                                        .get(o)
                                        .map(|o| o.owner)
                                        .or_else(|| self.lki.get(&o).map(|l| l.object.owner))
                                })
                    }
                    TriggerSpec::BeginningOfStep { step: s, whose } => {
                        *s == step
                            && match whose {
                                Who::Any => true,
                                Who::You => active == dt.controller,
                                Who::Opponents => active != dt.controller,
                            }
                    }
                    // "At the beginning of your next main phase" (Mana
                    // Sculpt): either main phase, whichever comes first.
                    TriggerSpec::Either(pair) => [&pair.0, &pair.1].into_iter().any(|t| {
                        matches!(t, TriggerSpec::BeginningOfStep { step: s, whose: Who::You }
                            if *s == step && active == dt.controller)
                    }),
                    // "At the beginning of the next combat phase this turn"
                    // (Feral Encounter): once, and gone with the turn.
                    TriggerSpec::Next(inner) => match &**inner {
                        TriggerSpec::BeginningOfStep { step: s, .. } => *s == step,
                        // "At the beginning of your next main phase this
                        // turn" (Conduit of Storms): once, gone with the
                        // turn.
                        TriggerSpec::Either(pair) => [&pair.0, &pair.1].into_iter().any(|t| {
                            matches!(t, TriggerSpec::BeginningOfStep { step: s, whose: Who::You }
                                if *s == step && active == dt.controller)
                        }),
                        _ => false,
                    },
                    _ => false,
                },
                _ => false,
            };
            let next = matches!(
                self.pool.ability(dt.ability.ability),
                AbilityDef::Triggered(t) if matches!(t.trigger, TriggerSpec::Next(_))
            );
            if at {
                // "... for the rest of the game" (paradigm) stays, and so
                // does "At the beginning of each combat this turn" (Full
                // Throttle), until the cleanup step ends it (CR 603.7c).
                if dt.forever || dt.this_turn && !next {
                    i += 1;
                } else {
                    self.delayed_triggers.remove(i);
                }
                fired.push(PendingTrigger {
                    trigger_other: None,
                    controller: dt.controller,
                    ability: dt.ability,
                    timestamp: 0,
                });
            } else {
                i += 1;
            }
        }
    }

    /// Delayed triggered abilities that trigger on every matching event
    /// until the turn ends ("Whenever a creature blocks this turn, ...";
    /// CR 603.7c), seen as their controller's: not removed as they
    /// trigger, but at the cleanup step with the other "this turn" ones.
    /// "When you next cast ... this turn" (`TriggerSpec::Next`) triggers
    /// only once and is removed as it does.
    #[cold]
    #[inline(never)]
    fn delayed_turn_triggers(
        &mut self,
        event: &Event,
        event_amount: u32,
        fired: &mut SmallVec<[PendingTrigger; 2]>,
    ) {
        let mut i = 0;
        while i < self.delayed_triggers.len() {
            let dt = self.delayed_triggers[i];
            i += 1;
            let AbilityDef::Triggered(t) = self.pool.ability(dt.ability.ability) else {
                continue;
            };
            // "When you lose control of that Equipment, unattach it." (Ogre
            // Geargrabber): with no duration it waits until it triggers,
            // once (CR 603.7c).
            if !dt.this_turn && !matches!(t.trigger, TriggerSpec::YouLoseControl(_)) {
                continue;
            }
            let (spec, once) = match &t.trigger {
                TriggerSpec::Next(inner) => (&**inner, true),
                // CR 603.7c: "When you lose control of that Equipment this
                // turn" triggers once.
                other @ TriggerSpec::YouLoseControl(_) => (other, true),
                other => (other, false),
            };
            if matches!(
                spec,
                TriggerSpec::BeginningOfStep { .. }
                    | TriggerSpec::OnNextTurn(_)
                    | TriggerSpec::TheirNextStep(_)
                    | TriggerSpec::ThatExtraTurnStep(_)
                    | TriggerSpec::Dies(TriggerObj::This)
                    | TriggerSpec::DiesUnderYourControl
                    | TriggerSpec::DiesToYourGraveyard
                    | TriggerSpec::Leaves(TriggerObj::This)
                    | TriggerSpec::DiesOrExiled(TriggerObj::This)
                    | TriggerSpec::Either(_)
            ) {
                continue;
            }
            // "Whenever that creature deals combat damage this turn",
            // "Whenever a creature dealt damage by that creature dies this
            // turn": the trigger's own object ("this") is what the delayed
            // trigger is about (the source itself for `delayed this:`).
            let source = dt.ability.trigger_obj.unwrap_or(dt.ability.source);
            // CR 603.7: once created, a delayed trigger doesn't depend on
            // its source: a copy of a spell that made it (a prepared
            // permanent's spell, CR 722.3c) has ceased to exist and left
            // no last known information, so its printed values stand in.
            let chars = match self.objects.get(source) {
                Some(o) => self.base_characteristics(o),
                None => match self.lki.get(&source) {
                    Some(l) => l.characteristics,
                    None => self.printed(dt.ability.def),
                },
            };
            let w = Watcher {
                source,
                controller: dt.controller,
                tapped: false,
                chars,
                in_graveyard: false,
                in_exile: false,
            };
            // "Whenever a creature with the chosen name deals combat damage
            // to a player this turn": what the creating ability chose.
            if dt.chosen != crate::state::Chosen::None {
                self.watch_chosen = Some((source, dt.chosen));
            }
            let fired_on = self.fires(spec, event, &w);
            self.watch_chosen = None;
            let Some((trigger_obj, trigger_player)) = fired_on else {
                continue;
            };
            // "... deals combat damage to that player this turn": the
            // player it is about.
            if let TriggerSpec::DealsDamage {
                to: crate::card::DamageTo::ThatPlayer,
                ..
            } = spec
                && trigger_player != dt.ability.trigger_player
            {
                continue;
            }
            // "Whenever that creature deals combat damage this turn, you
            // may exile it": an event with no object of its own (damage to
            // a player) leaves "it" the object the trigger is about.
            let trigger_obj = trigger_obj.or(dt.ability.trigger_obj);
            // "Whenever one or more nontoken creatures attack this turn,
            // create that many ..." (Basri Ket): the attackers.
            let amount = self
                .attack_batch_amount(spec, trigger_player, &w)
                .unwrap_or(event_amount);
            fired.push(PendingTrigger {
                trigger_other: None,
                controller: dt.controller,
                ability: StackAbility {
                    trigger_obj,
                    trigger_player,
                    trigger_amount: amount,
                    ..dt.ability
                },
                timestamp: 0,
            });
            if once {
                i -= 1;
                self.delayed_triggers.remove(i);
            }
        }
    }

    /// Delayed triggered abilities about another object waiting for their
    /// source to become untapped ("When Merieke Ri Berit leaves the
    /// battlefield or becomes untapped, destroy that creature."; CR
    /// 603.7c: once), each removed as it triggers.
    #[cold]
    #[inline(never)]
    fn delayed_untap_triggers(&mut self, obj: ObjId, fired: &mut SmallVec<[PendingTrigger; 2]>) {
        let mut i = 0;
        while i < self.delayed_triggers.len() {
            let dt = self.delayed_triggers[i];
            let at = dt.watch_source
                && dt.ability.source == obj
                && matches!(
                    self.pool.ability(dt.ability.ability),
                    AbilityDef::Triggered(t) if matches!(&t.trigger, TriggerSpec::Either(pair)
                        if matches!(pair.1, TriggerSpec::BecomesUntapped(_)))
                );
            if at {
                self.delayed_triggers.remove(i);
                fired.push(PendingTrigger {
                    trigger_other: None,
                    controller: dt.controller,
                    ability: dt.ability,
                    timestamp: 0,
                });
            } else {
                i += 1;
            }
        }
    }

    /// Delayed triggered abilities waiting for `old` to die or leave the
    /// battlefield ("When that creature dies this turn, ..."; CR 603.7),
    /// each removed as it triggers (CR 603.7c).
    #[cold]
    #[inline(never)]
    fn delayed_leave_triggers(
        &mut self,
        old: ObjId,
        to: Zone,
        fired: &mut SmallVec<[PendingTrigger; 2]>,
    ) {
        let mut i = 0;
        while i < self.delayed_triggers.len() {
            let dt = self.delayed_triggers[i];
            let mut gone = false;
            // "Exile those tokens when Mysterio leaves the battlefield": a
            // delayed trigger about another object with no duration whose
            // event is its source leaving watches the source (CR 603.7);
            // the object it is about leaving first ends it.
            // "When this artifact leaves the battlefield this turn" (War
            // Barge) is the same, and also ends with the turn.
            let source_leaves =
                dt.watch_source && dt.ability.trigger_obj != Some(dt.ability.source);
            if source_leaves {
                if dt.ability.source == old {
                    self.delayed_triggers.remove(i);
                    fired.push(PendingTrigger {
                        trigger_other: None,
                        controller: dt.controller,
                        ability: dt.ability,
                        timestamp: 0,
                    });
                } else if dt.ability.trigger_obj == Some(old) {
                    self.delayed_triggers.remove(i);
                } else {
                    i += 1;
                }
                continue;
            }
            let at = dt.ability.trigger_obj == Some(old)
                && match self.pool.ability(dt.ability.ability) {
                    // CR 702.55c: the haunting card's ability triggers from
                    // exile, only while the card is still there; the
                    // haunted creature leaving any other way ends it.
                    AbilityDef::Triggered(_)
                        if self.pool.get(dt.ability.def).haunted == Some(dt.ability.ability) =>
                    {
                        gone = true;
                        to == Zone::Graveyard
                            && self
                                .objects
                                .get(dt.ability.source)
                                .is_some_and(|o| o.zone == Zone::Exile)
                    }
                    AbilityDef::Triggered(t) => match &t.trigger {
                        TriggerSpec::Dies(TriggerObj::This) => to == Zone::Graveyard,
                        // "When it dies under your control this turn": its
                        // controller as it last existed (CR 603.10a); dying
                        // under another player's control ends it.
                        // "When target creature is put into your graveyard
                        // this turn": its owner's graveyard is yours.
                        TriggerSpec::DiesToYourGraveyard => {
                            gone = true;
                            to == Zone::Graveyard
                                && self
                                    .lki
                                    .get(&old)
                                    .is_some_and(|l| l.object.owner == dt.controller)
                        }
                        TriggerSpec::DiesUnderYourControl => {
                            gone = true;
                            to == Zone::Graveyard
                                && self
                                    .lki
                                    .get(&old)
                                    .is_some_and(|l| l.object.controller == dt.controller)
                        }
                        TriggerSpec::Leaves(TriggerObj::This) => true,
                        // CR 701.66a: to a graveyard or exile; leaving for
                        // anywhere else, it is a new object that can never
                        // trigger this (CR 400.7), so it goes too.
                        TriggerSpec::DiesOrExiled(TriggerObj::This) => {
                            gone = true;
                            matches!(to, Zone::Graveyard | Zone::Exile)
                        }
                        _ => false,
                    },
                    _ => false,
                };
            if gone && !at {
                self.delayed_triggers.remove(i);
            } else if at {
                self.delayed_triggers.remove(i);
                fired.push(PendingTrigger {
                    trigger_other: None,
                    controller: dt.controller,
                    ability: dt.ability,
                    timestamp: 0,
                });
            } else {
                i += 1;
            }
        }
    }

    /// CR 603.2d: how many additional times a triggered ability of `w`
    /// triggers on `event` ("If a triggered ability of another Elemental
    /// you control triggers, it triggers an additional time"): one for
    /// each such ability whose filter the watcher matches. `None`: an
    /// enters trigger an ability stops ("Creatures entering don't cause
    /// abilities to trigger.", CR 603.6a).
    #[cold]
    #[inline(never)]
    #[allow(clippy::too_many_lines)] // the look-back and the cause
    fn extra_triggers(&self, w: &Watcher, event: &Event, spec: &TriggerSpec) -> Option<usize> {
        // Each: the permanent, its controller, its characteristics, and
        // what it is attached to.
        type Source = (ObjId, PlayerId, Characteristics, Option<ObjId>);
        use crate::card::TriggerCause;
        // The object whose event this is, as the cause filter judges it.
        let cause = match event {
            Event::ZoneChange {
                new,
                to: Zone::Battlefield,
                ..
            } => self.objects.get(*new).and_then(|o| {
                Some((
                    TriggerCause::Enters,
                    *new,
                    o.controller,
                    self.characteristics(*new)?,
                ))
            }),
            // CR 603.10a: the creature as it last existed.
            Event::ZoneChange {
                old,
                from: Zone::Battlefield,
                to: Zone::Graveyard,
                ..
            } => self.lki.get(old).map(|l| {
                (
                    TriggerCause::Dies,
                    *old,
                    l.object.controller,
                    l.characteristics,
                )
            }),
            Event::Attack { attacker, .. } => self.objects.get(*attacker).and_then(|o| {
                Some((
                    TriggerCause::Attacks,
                    *attacker,
                    o.controller,
                    self.characteristics(*attacker)?,
                ))
            }),
            _ => None,
        };
        // CR 603.10a: for a leaves-the-battlefield event, the permanents
        // as they were before it ("Teysa Karlov dying together with the
        // creature whose death triggers": hers still applies).
        let leaves = matches!(
            event,
            Event::ZoneChange {
                from: Zone::Battlefield,
                ..
            }
        );
        let sources: SmallVec<[Source; 4]> = match &self.lookback {
            Some(lb) if leaves => lb
                .iter()
                .filter(|l| {
                    self.pool
                        .get(l.characteristics.def)
                        .flags()
                        .has_player_static()
                })
                .map(|l| {
                    let attached = self
                        .objects
                        .get(l.id)
                        .filter(|o| o.zone == Zone::Battlefield)
                        .map(|o| o.attached_to)
                        .or_else(|| self.lki.get(&l.id).map(|k| k.object.attached_to))
                        .flatten();
                    (l.id, l.controller, l.characteristics, attached)
                })
                .collect(),
            _ => self
                .battlefield
                .iter()
                .filter(|id| {
                    self.pool
                        .get(self.objects[**id].def)
                        .flags()
                        .has_player_static()
                })
                .filter_map(|&id| {
                    let o = &self.objects[id];
                    Some((id, o.controller, self.characteristics(id)?, o.attached_to))
                })
                .collect(),
        };
        let mut n = 0;
        for (id, controller, c, attached_to) in sources {
            for &a in &c.abilities {
                if let AbilityDef::TriggerAgain {
                    filter,
                    entering: e,
                    cause: k,
                    suppress,
                    condition,
                    emblems,
                    ..
                } = self.pool.ability(a)
                    && condition
                        .is_none_or(|i| self.condition_now(self.pool.condition(i), controller, id))
                    // "If you gaining life causes ..." (Dr. Beverly
                    // Crusher): the controller's life gain only.
                    && (*k != TriggerCause::YouGainLife
                        || matches!(event, Event::LifeChange { player, delta, .. }
                            if *player == controller && *delta > 0))
                    && e.as_ref().is_none_or(|e| {
                        cause.as_ref().is_some_and(|(kind, obj, ctl, c)| {
                            k.covers(*kind) && e.matches(*obj, *ctl, c, Some(id), Some(controller))
                        })
                    })
                    && ((
                        // "another creature you control of the chosen type"
                        // (Roaming Throne): what this permanent chose.
                        self.with_source_chosen(filter, id).matches(
                            w.source,
                            w.controller,
                            &w.chars,
                            Some(id),
                            Some(controller),
                        )
                        // "equipped creature" (Wizard's Staff).
                        && (!filter.enchanted || attached_to == Some(w.source)))
                        // "or an emblem you own" (The Masamune).
                        || (*emblems
                            && self.objects.get(w.source).is_some_and(|o| {
                                o.kind == crate::state::ObjKind::Emblem && o.owner == controller
                            })))
                {
                    if *suppress {
                        // An enters trigger on an entering permanent; on
                        // a dying creature, whatever its dying would
                        // trigger ("leaves the battlefield", "put into a
                        // graveyard from the battlefield" too: Hushbringer's
                        // rulings).
                        if spec.is_enters()
                            || cause
                                .as_ref()
                                .is_some_and(|(kind, ..)| *kind == TriggerCause::Dies)
                        {
                            return None;
                        }
                    } else {
                        n += 1;
                    }
                }
            }
        }
        Some(n)
    }

    /// Whether `cond` must hold for every object of a batched trigger
    /// ("if none of them were cast or no mana was spent to cast them").
    fn every_of_batch(&self, cond: Condition) -> bool {
        matches!(cond, Condition::Static(i)
            if *self.pool.condition(i) == crate::card::StaticCondition::NoManaSpent)
    }

    /// An object of the current batch failed the condition of `ability`
    /// of `source` that every object must meet: its waiting trigger is
    /// dropped and the rest of the batch doesn't trigger it.
    #[cold]
    fn fail_batch(
        &mut self,
        fired: &mut SmallVec<[PendingTrigger; 2]>,
        ability: AbilityId,
        source: ObjId,
    ) {
        let from = self.batch_from;
        fired.retain(|p| !(p.ability.ability == ability && p.ability.source == source));
        self.pending_triggers.retain(|p| {
            !(p.timestamp >= from && p.ability.ability == ability && p.ability.source == source)
        });
        self.failed_batches.retain(|e| e.2 == from);
        if !self.failed_batches.contains(&(ability, source, from)) {
            self.failed_batches.push((ability, source, from));
        }
    }

    /// Counts one more object into a waiting "one or more" trigger of
    /// this ability and source, if there is one (CR 603.2c: it triggers
    /// once for the objects entering together); every instance of it, when
    /// it triggered more than once (CR 603.2d).
    #[cold]
    fn join_batch(
        &mut self,
        fired: &mut SmallVec<[PendingTrigger; 2]>,
        ability: AbilityId,
        source: ObjId,
        unit: u32,
    ) -> bool {
        let mut joined = false;
        let from = self.batch_from;
        for p in fired
            .iter_mut()
            .chain(
                self.pending_triggers
                    .iter_mut()
                    .filter(|p| p.timestamp >= from),
            )
            .filter(|p| p.ability.ability == ability && p.ability.source == source)
        {
            p.ability.trigger_amount += unit;
            joined = true;
        }
        joined
    }

    /// One more object of a batch joining waiting triggers of this ability
    /// and source that keep their batch's objects (`join_batch`): those
    /// already waiting get it in `batch_kept`, those of this event in
    /// `kept`.
    #[cold]
    fn keep_batch_obj(
        &mut self,
        fired: &SmallVec<[PendingTrigger; 2]>,
        kept: &mut SmallVec<[(usize, ObjId); 2]>,
        ability: AbilityId,
        source: ObjId,
        obj: ObjId,
    ) {
        for (i, p) in fired.iter().enumerate() {
            if p.ability.ability == ability && p.ability.source == source {
                kept.push((i, obj));
            }
        }
        let from = self.batch_from;
        for p in &self.pending_triggers {
            if p.timestamp >= from && p.ability.ability == ability && p.ability.source == source {
                match self
                    .batch_kept
                    .iter_mut()
                    .find(|(ts, _)| *ts == p.timestamp)
                {
                    Some((_, objs)) => objs.push(obj),
                    None => self.batch_kept.push((p.timestamp, vec![obj])),
                }
            }
        }
    }

    /// "Whenever one or more creatures you control attack, ... that many
    /// ..." (CR 508.1m): the matching attackers of the declaration (those
    /// attacking `player`, for "attack a player"); `None` for any other
    /// trigger.
    fn attack_batch_amount(
        &self,
        spec: &TriggerSpec,
        player: Option<PlayerId>,
        w: &Watcher,
    ) -> Option<u32> {
        let TriggerSpec::AttacksWithFilter {
            filter,
            player: per_player,
            ..
        } = spec
        else {
            return None;
        };
        let c = self.combat.as_ref()?;
        let n = c
            .attackers
            .iter()
            .filter(|a| {
                (!*per_player || player.is_some_and(|p| a.attacking == Target::Player(p)))
                    && self.objects.get(a.id).is_some_and(|o| {
                        self.characteristics(a.id).is_some_and(|ch| {
                            filter.matches(
                                a.id,
                                o.controller,
                                &ch,
                                Some(w.source),
                                Some(w.controller),
                            ) && self.status_ok(filter, a.id)
                        })
                    })
            })
            .count();
        u32::try_from(n).ok()
    }

    /// Like `join_batch`, for one player: the damage of a waiting "one or
    /// more creatures you control deal combat damage to a player" trigger
    /// about the same player grows instead.
    #[cold]
    fn join_player_batch(
        &mut self,
        fired: &mut SmallVec<[PendingTrigger; 2]>,
        ability: AbilityId,
        source: ObjId,
        player: Option<PlayerId>,
        amount: u32,
    ) -> bool {
        let from = self.batch_from;
        match fired
            .iter_mut()
            .chain(
                self.pending_triggers
                    .iter_mut()
                    .filter(|p| p.timestamp >= from),
            )
            .find(|p| {
                p.ability.ability == ability
                    && p.ability.source == source
                    && p.ability.trigger_player == player
            }) {
            Some(p) => {
                p.ability.trigger_amount += amount;
                true
            }
            None => false,
        }
    }

    /// CR 702.29d: "When you cycle this card" triggers from the card
    /// itself, now in the graveyard.
    #[cold]
    #[inline(never)]
    fn cycle_triggers(&self, event: &Event, fired: &mut SmallVec<[PendingTrigger; 2]>) {
        let Event::Cycled {
            player,
            card,
            def,
            x,
        } = *event
        else {
            return;
        };
        if !self.pool.get(def).may_watch(event) {
            return;
        }
        for &ability in &self.pool.get(def).ability_ids {
            if let AbilityDef::Triggered(t) = self.pool.ability(ability)
                && t.trigger.cycles_this()
            {
                fired.push(PendingTrigger {
                    trigger_other: None,
                    controller: player,
                    ability: StackAbility {
                        ability,
                        source: card,
                        def,
                        trigger_obj: Some(card),
                        trigger_player: Some(player),
                        // The X paid for cycling, for the trigger's X
                        // (`put_trigger_on_stack`).
                        trigger_amount: x,
                    },
                    timestamp: 0,
                });
            }
        }
    }

    /// "When this card is put into a graveyard from anywhere" (CR 603.6a):
    /// triggers from the card in the graveyard, controlled by its owner.
    #[cold]
    #[inline(never)]
    fn to_graveyard_triggers(
        &self,
        card: ObjId,
        def: crate::card::CardRef,
        from: Zone,
        fired: &mut SmallVec<[PendingTrigger; 2]>,
    ) {
        let Some(owner) = self.objects.get(card).map(|o| o.owner) else {
            return;
        };
        for &ability in &self.pool.get(def).ability_ids {
            if let AbilityDef::Triggered(t) = self.pool.ability(ability)
                && (matches!(t.trigger, TriggerSpec::ThisToGraveyard)
                    // "... into your graveyard from your library".
                    || matches!(t.trigger, TriggerSpec::ThisToGraveyardFrom { from: z, .. } if z == from))
            {
                fired.push(PendingTrigger {
                    trigger_other: None,
                    controller: owner,
                    ability: StackAbility {
                        ability,
                        source: card,
                        def,
                        trigger_obj: Some(card),
                        trigger_player: Some(owner),
                        trigger_amount: 0,
                    },
                    timestamp: 0,
                });
            }
        }
    }

    /// "When this card is put into your hand from your graveyard"
    /// (`TriggerSpec::ThisToHandFromGraveyard`): triggers from the card in
    /// the hand, controlled by its owner.
    #[cold]
    #[inline(never)]
    fn to_hand_triggers(
        &self,
        card: ObjId,
        def: crate::card::CardRef,
        fired: &mut SmallVec<[PendingTrigger; 2]>,
    ) {
        let Some(owner) = self.objects.get(card).map(|o| o.owner) else {
            return;
        };
        for &ability in &self.pool.get(def).ability_ids {
            if let AbilityDef::Triggered(t) = self.pool.ability(ability)
                && t.trigger == TriggerSpec::ThisToHandFromGraveyard
            {
                fired.push(PendingTrigger {
                    trigger_other: None,
                    controller: owner,
                    ability: StackAbility {
                        ability,
                        source: card,
                        def,
                        trigger_obj: Some(card),
                        trigger_player: Some(owner),
                        trigger_amount: 0,
                    },
                    timestamp: 0,
                });
            }
        }
    }

    /// "When you cast this spell" (CR 603.2): triggers from the spell
    /// itself, on the stack, controlled by its caster.
    #[cold]
    #[inline(never)]
    fn cast_this_triggers(&self, event: &Event, fired: &mut SmallVec<[PendingTrigger; 2]>) {
        let Event::Cast {
            player, spell, def, ..
        } = *event
        else {
            return;
        };
        let d = self.pool.get(def);
        if !d.may_watch(event) {
            return;
        }
        for &ability in &d.ability_ids {
            if let AbilityDef::Triggered(t) = self.pool.ability(ability)
                && t.trigger.casts_this()
            {
                // "When you cast this spell while you control a creature":
                // judged as it triggers (CR 603.2).
                if let Some(crate::card::Condition::While(i)) = t.condition
                    && !self.condition_for(self.pool.condition(i), player, spell, Some(spell))
                {
                    continue;
                }
                fired.push(PendingTrigger {
                    trigger_other: None,
                    controller: player,
                    ability: StackAbility {
                        ability,
                        source: spell,
                        def,
                        trigger_obj: Some(spell),
                        trigger_player: Some(player),
                        trigger_amount: 0,
                    },
                    timestamp: 0,
                });
            }
        }
    }

    #[cold]
    #[inline(never)]
    fn suspend_triggers(&self, fired: &mut SmallVec<[PendingTrigger; 2]>) {
        let active = self.active_player;
        let ability = self.pool.builtin(crate::card::Builtin::SuspendUpkeep);
        for id in &self.player(active).exile {
            let o = &self.objects[*id];
            if o.alt == crate::state::AltCast::Suspended {
                fired.push(PendingTrigger {
                    trigger_other: None,
                    controller: active,
                    ability: StackAbility {
                        ability,
                        source: *id,
                        def: o.def,
                        trigger_obj: None,
                        trigger_player: None,
                        trigger_amount: 0,
                    },
                    timestamp: 0,
                });
            }
        }
    }

    /// Cheap pre-check: could anything have a triggered ability that sees
    /// this event?
    fn any_trigger_sources(&self, event: &Event) -> bool {
        debug_assert_eq!(
            self.trigger_sources as usize,
            self.battlefield
                .iter()
                .filter(|id| self.flags_of(&self.objects[**id]).has_triggers())
                .count(),
            "trigger source count out of sync with the battlefield"
        );
        if self.trigger_sources > 0
            || !self.delayed_triggers.is_empty()
            || self.suspended_count > 0
            || self.graveyard_trigger_cards > 0
            || self.exile_works_cards > 0
            || self.trigger_grants_exist()
            || self.emblem_triggers()
        {
            return true;
        }
        if let Some(lb) = &self.lookback
            && lb.iter().any(|l| {
                self.pool.get(l.characteristics.def).has_triggers()
                    || l.except
                        .is_some_and(|x| self.pool.get(x).except_flags.has_triggers())
            })
        {
            return true;
        }
        // The object that left may itself have a leaves-the-battlefield
        // trigger (or have granted itself one: "As long as you control an
        // artifact, this creature has 'When this creature dies, draw a
        // card.'", its grant gone with it); a cycled card, a "when you
        // cycle this card" trigger.
        matches!(event, Event::ZoneChange { def, .. } | Event::Cycled { def, .. }
            if self.pool.get(*def).has_triggers()
                || self.pool.get(*def).flags().grants_triggers())
            || matches!(event, Event::Cast { def, .. } if self.pool.get(*def).may_watch(event))
    }

    /// Permanents whose abilities see `event`, with the characteristics they
    /// had at the right moment.
    fn watchers(&self, event: &Event) -> Vec<Watcher> {
        let leaves = matches!(
            event,
            Event::ZoneChange {
                from: Zone::Battlefield,
                ..
            }
        );
        // Worked out once, not per object.
        let bit = event.watch_bit();
        let grants = self.trigger_grants_exist();
        // Room for a few watchers before the list regrows (a collected
        // filter starts at four and regrew on busy boards).
        let mut out: Vec<Watcher> = Vec::with_capacity(8);
        if leaves && let Some(lb) = &self.lookback {
            out.extend(
                lb.iter()
                    .filter(|l| {
                        grants
                            || self.may_watch_bit(l.characteristics.def, l.except, bit)
                            || self
                                .pool
                                .get(l.characteristics.def)
                                .flags()
                                .grants_triggers()
                    })
                    .map(|l| Watcher {
                        source: l.id,
                        controller: l.controller,
                        tapped: l.tapped,
                        chars: l.characteristics,
                        in_graveyard: false,
                        in_exile: false,
                    }),
            );
            if self.graveyard_trigger_cards > 0 {
                self.graveyard_watchers(event, &mut out);
            }
            if self.exile_works_cards > 0 {
                self.exile_watchers(event, &mut out);
            }
            self.emblem_watchers(event, &mut out);
            return out;
        }
        out.extend(self.battlefield.iter().filter_map(|id| {
            let o = &self.objects[*id];
            // Only objects whose printed abilities could see this kind
            // of event pay for a characteristics lookup (any object, once
            // abilities may have been granted).
            if !grants && !self.may_watch_bit(o.def, o.except, bit) {
                return None;
            }
            Some(Watcher {
                source: *id,
                controller: o.controller,
                tapped: o.tapped,
                chars: self.characteristics(*id)?,
                in_graveyard: false,
                in_exile: false,
            })
        }));
        if self.graveyard_trigger_cards > 0 {
            self.graveyard_watchers(event, &mut out);
        }
        if self.exile_works_cards > 0 {
            self.exile_watchers(event, &mut out);
        }
        self.emblem_watchers(event, &mut out);
        if leaves
            && let Event::ZoneChange { old, .. } = event
            && let Some(l) = self.lki.get(old)
            && (grants
                || self.may_watch_bit(l.object.def, l.object.except, bit)
                || self.pool.get(l.object.def).flags().grants_triggers())
        {
            out.push(Watcher {
                source: *old,
                controller: l.object.controller,
                tapped: l.object.tapped,
                chars: l.characteristics,
                in_graveyard: false,
                in_exile: false,
            });
        }
        out
    }

    /// Whether an emblem has a triggered ability (CR 114.4: "Whenever an
    /// artifact you control enters, this emblem deals 3 damage to any
    /// target."). Emblems are few, and most have none.
    fn emblem_triggers(&self) -> bool {
        self.emblems.iter().any(|id| {
            self.objects
                .get(*id)
                .is_some_and(|o| self.pool.get(o.def).has_triggers())
        })
    }

    /// Emblems whose triggered abilities could see `event` (CR 114.4),
    /// controlled by their owners' controllers as created.
    fn emblem_watchers(&self, event: &Event, out: &mut Vec<Watcher>) {
        for id in &self.emblems {
            let Some(o) = self.objects.get(*id) else {
                continue;
            };
            if !self.may_watch(o.def, o.except, event) {
                continue;
            }
            let Some(chars) = self.characteristics(*id) else {
                continue;
            };
            out.push(Watcher {
                source: *id,
                controller: o.controller,
                tapped: false,
                chars,
                in_graveyard: false,
                in_exile: false,
            });
        }
    }

    /// Cards in graveyards with abilities that work there and could see
    /// `event` (CR 113.6k), controlled by their owners. Only called with
    /// `graveyard_trigger_cards` nonzero. A card that the event itself
    /// put into the graveyard is a new object (CR 400.7) and doesn't see
    /// it.
    #[cold]
    #[inline(never)]
    fn graveyard_watchers(&self, event: &Event, out: &mut Vec<Watcher>) {
        let arrived = match event {
            Event::ZoneChange { new, .. } => Some(*new),
            _ => None,
        };
        for p in self.players_in_game() {
            for id in &self.player(p).graveyard {
                let o = &self.objects[*id];
                let def = self.pool.get(o.def);
                if !def.flags().has_graveyard_trigger()
                    || !def.may_watch(event)
                    || Some(*id) == arrived
                {
                    continue;
                }
                out.push(Watcher {
                    source: *id,
                    controller: o.owner,
                    tapped: false,
                    chars: self.base_characteristics(o),
                    in_graveyard: true,
                    in_exile: false,
                });
            }
        }
    }

    /// Cards in exile with abilities that work there and could see `event`
    /// (CR 113.6; a suspended card's), controlled by their owners. Only
    /// called with `exile_works_cards` nonzero. A card that the event
    /// itself put into exile is a new object (CR 400.7) and doesn't see it.
    #[cold]
    #[inline(never)]
    fn exile_watchers(&self, event: &Event, out: &mut Vec<Watcher>) {
        let arrived = match event {
            Event::ZoneChange { new, .. } => Some(*new),
            _ => None,
        };
        for p in self.players_in_game() {
            for id in &self.player(p).exile {
                let o = &self.objects[*id];
                if o.kind != crate::state::ObjKind::Card || o.exiled_face_down() {
                    continue;
                }
                let def = self.pool.get(o.def);
                if !def.exile_works || !def.may_watch(event) || Some(*id) == arrived {
                    continue;
                }
                out.push(Watcher {
                    source: *id,
                    controller: o.owner,
                    tapped: false,
                    chars: self.base_characteristics(o),
                    in_graveyard: false,
                    in_exile: true,
                });
            }
        }
    }

    /// Whether `spec` on `w` triggers on `event`; if so, the triggering
    /// object and player.
    #[allow(clippy::too_many_lines)] // one arm per trigger kind
    fn fires(
        &self,
        spec: &TriggerSpec,
        event: &Event,
        w: &Watcher,
    ) -> Option<(Option<ObjId>, Option<PlayerId>)> {
        let whose_ok = |whose: Who, p: PlayerId| match whose {
            Who::Any => true,
            Who::You => p == w.controller,
            Who::Opponents => p != w.controller,
        };
        // "enchanted creature": only what the source (an Aura) is attached
        // to, as it last was.
        let enchants = |obj: ObjId| {
            self.objects
                .get(w.source)
                .map(|a| a.attached_to)
                .or_else(|| self.lki.get(&w.source).map(|l| l.object.attached_to))
                .flatten()
                == Some(obj)
        };
        // Does `obj` (currently on the battlefield) match?
        let filter_on_battlefield = |f: &crate::card::ObjFilter, obj: ObjId| -> Option<PlayerId> {
            // "a creature of the chosen type": what the source chose.
            let f = &*self.with_source_chosen(f, w.source);
            // "Whenever another creature you control named Gladewalker
            // Ritualist enters": "named ~" is the source's name.
            let named;
            let f = if let Some(crate::card::Same {
                of: crate::card::SameOf::Source,
                what: crate::card::SameWhat::Name | crate::card::SameWhat::NotName,
            }) = f.same
            {
                let def = self
                    .objects
                    .get(w.source)
                    .map(|o| o.def)
                    .or_else(|| self.lki.get(&w.source).map(|l| l.object.def));
                named = f.with_same(
                    def,
                    crate::mana::ColorSet::default(),
                    None,
                    crate::card::TypeSet::EMPTY,
                );
                &named
            } else {
                f
            };
            let o = self.objects.get(obj)?;
            let c = self.characteristics(obj)?;
            // "Whenever a creature enchanted player controls enters".
            let filled;
            let f = if f.enchanted_player {
                filled = f.with_enchanted_player(self.attached_player_of(w.source));
                &filled
            } else {
                f
            };
            // "Whenever a land an opponent controls with the same name as
            // the exiled card enters" (CR 607.2a).
            let exiled;
            let f = if f
                .same
                .is_some_and(|s| matches!(s.of, crate::card::SameOf::Exiled(_)))
            {
                exiled = self.with_same_of(f, Some(w.source));
                &exiled
            } else {
                f
            };
            (f.matches(obj, o.controller, &c, Some(w.source), Some(w.controller))
                && self.status_ok(f, obj)
                // "Whenever a Vehicle crewed by this creature this turn
                // attacks" (Balthier and Fran).
                && (f.combat_with != Some(crate::card::CombatWith::CrewedBy)
                    || self.combat_with_ok(f.combat_with, Some(w.source), obj))
                && (!f.enchanted
                    || enchants(obj)
                    // "this creature or equipped creature" (reconfigure).
                    || (obj == w.source
                        && f.or
                            .as_deref()
                            .is_some_and(|g| g.relation == crate::card::Relation::This))))
            .then_some(o.controller)
        };
        let on_battlefield = |what: &TriggerObj, obj: ObjId| -> Option<PlayerId> {
            match what {
                TriggerObj::This => (obj == w.source)
                    .then(|| self.objects.get(obj).map(|o| o.controller))
                    .flatten(),
                TriggerObj::Filter(f) => filter_on_battlefield(f, obj),
            }
        };
        match (spec, event) {
            (
                TriggerSpec::Enters(what),
                Event::ZoneChange {
                    new,
                    to: Zone::Battlefield,
                    ..
                },
            ) => {
                let p = on_battlefield(what, *new)?;
                Some((Some(*new), Some(p)))
            }
            (
                TriggerSpec::Dies(what),
                Event::ZoneChange {
                    old,
                    from: Zone::Battlefield,
                    to: Zone::Graveyard,
                    ..
                },
            )
            // "When enchanted permanent dies or is put into exile".
            | (
                TriggerSpec::DiesOrExiled(what),
                Event::ZoneChange {
                    old,
                    from: Zone::Battlefield,
                    to: Zone::Graveyard | Zone::Exile,
                    ..
                },
            ) => {
                // Look back: the object as it last existed on the battlefield.
                let l = self.lki.get(old)?;
                let ok = match what {
                    TriggerObj::This => *old == w.source,
                    TriggerObj::Filter(f) => {
                        f.matches(
                            *old,
                            l.object.controller,
                            &l.characteristics,
                            Some(w.source),
                            Some(w.controller),
                        ) && (!f.enchanted || enchants(*old))
                            && (!f.status.damaged_by_source
                                || self.damaged_by_this_turn.contains(&(w.source, *old)))
                            && (!f.needs_state() || self.lki_status_ok(f, *old, l))
                            // "Whenever another creature you own dies"
                            // (Athreos, God of Passage): owned by the
                            // trigger's controller (CR 108.3).
                            && (!f.status.you_own || l.object.owner == w.controller)
                    }
                };
                ok.then_some((Some(*old), Some(l.object.controller)))
            }
            // "When this creature is exiled from the battlefield while
            // you're activating a craft ability" (Market Gnome).
            (
                TriggerSpec::ExiledWhileCrafting,
                Event::ZoneChange {
                    old,
                    from: Zone::Battlefield,
                    to: Zone::Exile,
                    ..
                },
            ) => {
                let l = self.lki.get(old)?;
                (*old == w.source && self.craft_exiled.contains(old))
                    .then_some((Some(*old), Some(l.object.controller)))
            }
            (TriggerSpec::BeginningOfStep { step, whose }, Event::StepBegin { step: s }) => {
                (s == step && whose_ok(*whose, self.active_player))
                    .then_some((None, Some(self.active_player)))
            }
            // "At the beginning of the chosen player's upkeep" (The Rack).
            (TriggerSpec::ChosenPlayersStep(step), Event::StepBegin { step: s }) => {
                let p = self.objects.get(w.source)?.chosen.player()?;
                (s == step && p == self.active_player).then_some((None, Some(p)))
            }
            // "the upkeep of enchanted creature's controller": the active
            // player controls what the source is attached to.
            (TriggerSpec::AttachedControllersStep(step), Event::StepBegin { step: s }) => {
                if s != step {
                    return None;
                }
                let aura = self.objects.get(w.source)?;
                // "At the beginning of enchanted player's upkeep" (CR
                // 303.4): an Aura attached to a player.
                if let Some(p) = aura.attached_player() {
                    return (p == self.active_player).then_some((None, Some(p)));
                }
                let host = aura.attached_to?;
                (self.objects.get(host)?.controller == self.active_player)
                    .then_some((Some(host), Some(self.active_player)))
            }
            (
                TriggerSpec::LeavesBatch { filter, dies, .. },
                Event::ZoneChange {
                    old,
                    from: Zone::Battlefield,
                    to,
                    ..
                },
            ) => {
                if *dies && *to != Zone::Graveyard {
                    return None;
                }
                let l = self.lki.get(old)?;
                (filter.matches(
                    *old,
                    l.object.controller,
                    &l.characteristics,
                    Some(w.source),
                    Some(w.controller),
                ) && (!filter.needs_state() || self.lki_status_ok(filter, *old, l)))
                    .then_some((None, Some(l.object.controller)))
            }
            // "When the chosen creature leaves the battlefield".
            (
                TriggerSpec::ChosenLeaves,
                Event::ZoneChange {
                    old,
                    from: Zone::Battlefield,
                    ..
                },
            ) => self
                .chosen_links
                .contains(&(w.source, *old))
                .then_some((Some(*old), None)),
            (
                TriggerSpec::Leaves(what),
                Event::ZoneChange {
                    old,
                    from: Zone::Battlefield,
                    ..
                },
            )
            // CR 700.4: "dies" is put into a graveyard from the
            // battlefield.
            | (
                TriggerSpec::LeavesWithoutDying(what),
                Event::ZoneChange {
                    old,
                    from: Zone::Battlefield,
                    to: Zone::Exile | Zone::Hand | Zone::Library | Zone::Stack | Zone::Command,
                    ..
                },
            )
            | (
                TriggerSpec::ReturnedToHand(what),
                Event::ZoneChange {
                    old,
                    from: Zone::Battlefield,
                    to: Zone::Hand,
                    ..
                },
            ) => {
                let l = self.lki.get(old)?;
                let ok = match what {
                    TriggerObj::This => *old == w.source,
                    // "Whenever a modified creature you control leaves the
                    // battlefield": its state as it last existed (CR
                    // 603.10a).
                    TriggerObj::Filter(f) => {
                        f.matches(
                            *old,
                            l.object.controller,
                            &l.characteristics,
                            Some(w.source),
                            Some(w.controller),
                        ) && (!f.enchanted || enchants(*old))
                            && (!f.needs_state() || self.lki_status_ok(f, *old, l))
                    }
                };
                // "Whenever a permanent is returned to your hand" (Azorius
                // Aethermage, `permanent you own`): owned by the trigger's
                // controller (CR 108.3), whoever controlled it.
                // Likewise for any leaving (CR 108.3).
                let ok = ok
                    && match what {
                        TriggerObj::Filter(f) if f.status.you_own => {
                            l.object.owner == w.controller
                        }
                        _ => true,
                    };
                ok.then_some((Some(*old), Some(l.object.controller)))
            }
            (
                TriggerSpec::Attacks(what) | TriggerSpec::AttacksOrBlocks(what),
                Event::Attack { attacker, .. },
            )
            | (
                TriggerSpec::BecomesBlocked(what) | TriggerSpec::BlocksOrBlocked(what),
                Event::Blocked { attacker },
            )
            | (TriggerSpec::AttacksUnblocked(what), Event::Unblocked { attacker }) => {
                let p = on_battlefield(what, *attacker)?;
                Some((Some(*attacker), Some(p)))
            }
            // CR 508.1: an attacker at the controller or (with
            // `planeswalkers`) a planeswalker they control.
            (
                TriggerSpec::AttacksYou {
                    what,
                    planeswalkers,
                },
                Event::Attack { attacker, target },
            ) => {
                let at_you = match *target {
                    Target::Player(p) => p == w.controller,
                    Target::Object(o) => {
                        *planeswalkers
                            && self.objects.get(o).is_some_and(|o| o.controller == w.controller)
                            && self.characteristics(o).is_some_and(|c| c.is_planeswalker())
                    }
                };
                if !at_you {
                    return None;
                }
                let p = on_battlefield(what, *attacker)?;
                Some((Some(*attacker), Some(p)))
            }
            // The attacker is recorded as it is declared, before the event.
            (TriggerSpec::AttacksFirstTime(what), Event::Attack { attacker, .. }) => {
                let p = on_battlefield(what, *attacker)?;
                (self
                    .attackers_this_turn
                    .iter()
                    .filter(|id| **id == *attacker)
                    .count()
                    <= 1)
                    .then_some((Some(*attacker), Some(p)))
            }
            (TriggerSpec::AttacksWith { this, min }, Event::Attack { attacker, .. }) => {
                // Once per declaration: on the source's own attack, or on
                // the first attacker declared.
                let c = self.combat.as_ref()?;
                let ok = if *this {
                    *attacker == w.source
                } else {
                    c.attackers.first().is_some_and(|a| a.id == *attacker)
                        && self.objects.get(*attacker)?.controller == w.controller
                };
                (ok && c.attackers.len() >= usize::from(*min))
                    .then_some((this.then_some(*attacker), Some(w.controller)))
            }
            // On the source's own attack: the other attackers were
            // declared with it (CR 508.1).
            (TriggerSpec::AttacksWithOthers { filter, min, .. }, Event::Attack { attacker, .. }) => {
                if *attacker != w.source {
                    return None;
                }
                let c = self.combat.as_ref()?;
                let n = c
                    .attackers
                    .iter()
                    .filter(|a| a.id != w.source)
                    .filter(|a| {
                        self.objects.get(a.id).is_some_and(|o| {
                            self.characteristics(a.id).is_some_and(|ch| {
                                filter.matches(
                                    a.id,
                                    o.controller,
                                    &ch,
                                    Some(w.source),
                                    Some(w.controller),
                                )
                            }) && self.status_ok(filter, a.id)
                        })
                    })
                    .count();
                (n >= usize::from(*min)).then_some((Some(*attacker), Some(w.controller)))
            }
            // Once per declaration, on the first attacker declared.
            (TriggerSpec::AttacksWithPower(n), Event::Attack { attacker, .. }) => {
                let c = self.combat.as_ref()?;
                if c.attackers.first().is_none_or(|a| a.id != *attacker)
                    || self.objects.get(*attacker)?.controller != w.controller
                {
                    return None;
                }
                let total: i32 = c
                    .attackers
                    .iter()
                    .filter_map(|a| self.characteristics(a.id))
                    .map(|ch| i32::from(ch.power.max(0)))
                    .sum();
                (total >= i32::from(*n)).then_some((None, Some(w.controller)))
            }
            (TriggerSpec::PlayerAttacksWith { whose, min }, Event::Attack { attacker, .. }) => {
                // Once per declaration, on the first attacker declared.
                let c = self.combat.as_ref()?;
                if c.attackers.first().is_none_or(|a| a.id != *attacker)
                    || c.attackers.len() < usize::from(*min)
                {
                    return None;
                }
                let p = self.objects.get(*attacker)?.controller;
                whose_ok(*whose, p).then_some((None, Some(p)))
            }
            (
                TriggerSpec::AttacksPlayerAlone(what),
                Event::Attack {
                    attacker,
                    target: Target::Player(defender),
                },
            ) => {
                let alone = self.combat.as_ref().is_some_and(|c| c.attackers.len() == 1);
                if !alone {
                    return None;
                }
                on_battlefield(what, *attacker)?;
                Some((Some(*attacker), Some(*defender)))
            }
            (TriggerSpec::AttacksAlone(what), Event::Attack { attacker, .. }) => {
                // CR 506.5: the only creature declared as an attacker.
                let alone = self.combat.as_ref().is_some_and(|c| c.attackers.len() == 1);
                if !alone {
                    return None;
                }
                let p = on_battlefield(what, *attacker)?;
                Some((Some(*attacker), Some(p)))
            }
            (
                TriggerSpec::Blocks(what)
                | TriggerSpec::BlocksOrBlocked(what)
                | TriggerSpec::AttacksOrBlocks(what),
                Event::Block { blocker, attacker },
            ) => {
                // CR 509.3a: "whenever ~ blocks" triggers once even if it
                // blocks several creatures: on its first block.
                if self
                    .combat
                    .as_ref()
                    .and_then(|c| c.blocked_by(*blocker))
                    .is_some_and(|first| first != *attacker)
                {
                    return None;
                }
                let p = on_battlefield(what, *blocker)?;
                Some((Some(*blocker), Some(p)))
            }
            // "Whenever this creature blocks two or more creatures": once,
            // on its first block; the declaration's blocks are all
            // recorded before the events (CR 509.1).
            // CR 509.1: the declaration's first block event stands for it.
            (TriggerSpec::CreaturesBlock, Event::Block { .. }) => {
                self.first_block_event.then_some((None, Some(w.controller)))
            }
            (TriggerSpec::BlocksMany(what, n), Event::Block { blocker, attacker }) => {
                let c = self.combat.as_ref()?;
                if c.blocked_by(*blocker).is_some_and(|first| first != *attacker)
                    || c.attackers
                        .iter()
                        .filter(|a| a.blockers.contains(blocker))
                        .count()
                        < usize::from(*n)
                {
                    return None;
                }
                let p = on_battlefield(what, *blocker)?;
                Some((Some(*blocker), Some(p)))
            }
            (
                TriggerSpec::DealsCombatDamageToPlayer(what)
                | TriggerSpec::DealsCombatDamageToPlayerOrBattle(what)
                | TriggerSpec::DealsCombatDamageToPlayerOrPlaneswalker(what),
                Event::Damage {
                    source,
                    target: Target::Player(p),
                    combat: true,
                    ..
                },
            ) => {
                on_battlefield(what, *source)?;
                Some((Some(*source), Some(*p)))
            }
            (
                TriggerSpec::DealsCombatDamageToPlayerOrBattle(what),
                Event::Damage {
                    source,
                    target: Target::Object(b),
                    combat: true,
                    ..
                },
            ) => {
                if !self.characteristics(*b).is_some_and(|c| c.is_battle()) {
                    return None;
                }
                on_battlefield(what, *source)?;
                Some((Some(*source), self.protector(*b)))
            }
            (
                TriggerSpec::DealsCombatDamageToPlayerOrPlaneswalker(what),
                Event::Damage {
                    source,
                    target: Target::Object(w),
                    combat: true,
                    ..
                },
            ) => {
                if !self.characteristics(*w).is_some_and(|c| c.is_planeswalker()) {
                    return None;
                }
                on_battlefield(what, *source)?;
                Some((Some(*source), self.objects.get(*w).map(|o| o.controller)))
            }
            (
                TriggerSpec::CreaturesDealCombatDamage(f),
                Event::Damage {
                    source,
                    target: Target::Player(p),
                    combat: true,
                    ..
                },
            )
            | (
                TriggerSpec::CreaturesDealDamage(f),
                Event::Damage {
                    source,
                    target: Target::Player(p),
                    ..
                },
            ) => {
                filter_on_battlefield(f, *source)?;
                Some((None, Some(*p)))
            }
            (
                TriggerSpec::OpponentsDealtCombatDamage { your_turn },
                Event::Damage {
                    target: Target::Player(p),
                    combat: true,
                    ..
                },
            ) => {
                if *p == w.controller || (*your_turn && self.active_player != w.controller) {
                    return None;
                }
                Some((None, Some(*p)))
            }
            (
                TriggerSpec::SingleTargetSpellDamage,
                Event::Damage {
                    source,
                    target: Target::Object(obj),
                    ..
                },
            ) => {
                // The spell as it resolves, on the stack.
                let s = self.objects.get(*source)?;
                if s.zone != crate::state::Zone::Stack
                    || s.kind == crate::state::ObjKind::Ability
                    || s.controller != w.controller
                    || s.targets.is_empty()
                    || s.targets.iter().any(|t| *t != Target::Object(*obj))
                {
                    return None;
                }
                let sc = self.characteristics_or_lki(*source)?;
                if !(sc.types.contains(crate::card::CardType::Instant)
                    || sc.types.contains(crate::card::CardType::Sorcery))
                {
                    return None;
                }
                let c = self.characteristics(*obj)?;
                c.is_creature().then_some((Some(*obj), None))
            }
            (
                TriggerSpec::OpponentsCreaturesExcessNoncombat,
                Event::Damage {
                    source,
                    target: Target::Object(obj),
                    amount,
                    combat: false,
                },
            ) => {
                // The damage is marked as the event is emitted: the excess
                // is what went beyond lethal damage given the damage marked
                // before it (CR 120.4a, 702.2c).
                let o = self.objects.get(*obj)?;
                if o.controller == w.controller || o.zone != crate::state::Zone::Battlefield {
                    return None;
                }
                let c = self.characteristics(*obj)?;
                if !c.is_creature() {
                    return None;
                }
                let (deathtouch, wither) = self.characteristics_or_lki(*source).map_or(
                    (false, false),
                    |s| {
                        (
                            s.has(crate::card::Keyword::Deathtouch),
                            s.has(crate::card::Keyword::Wither)
                                || s.has(crate::card::Keyword::Infect),
                        )
                    },
                );
                let prior = if wither {
                    o.damage
                } else {
                    o.damage.saturating_sub(*amount)
                };
                let t = u32::try_from(c.toughness().max(0)).unwrap_or(0);
                let lethal = t.saturating_sub(prior);
                let lethal = if deathtouch { lethal.min(1) } else { lethal };
                (*amount > lethal).then_some((Some(*obj), Some(o.controller)))
            }
            (
                TriggerSpec::NoncombatDamageEqualToughness,
                Event::Damage {
                    source,
                    target: Target::Object(obj),
                    amount,
                    combat: false,
                },
            ) => {
                // The source as it is, or as it last existed (a spell that
                // has left the stack).
                let controller = self
                    .objects
                    .get(*source)
                    .map(|o| o.controller)
                    .or_else(|| self.lki.get(source).map(|l| l.object.controller));
                if controller != Some(w.controller) {
                    return None;
                }
                let c = self.characteristics(*obj)?;
                (c.is_creature() && i64::from(c.toughness()) == i64::from(*amount))
                    .then_some((Some(*obj), None))
            }
            (
                TriggerSpec::NoncombatDamageToOpponent { yours, .. },
                Event::Damage {
                    source,
                    target: Target::Player(p),
                    combat: false,
                    ..
                },
            ) => {
                if *p == w.controller {
                    return None;
                }
                // The source as it is, or as it last existed (a spell that
                // has left the stack, a sacrificed permanent).
                let controller = self
                    .objects
                    .get(*source)
                    .map(|o| o.controller)
                    .or_else(|| self.lki.get(source).map(|l| l.object.controller));
                (!*yours || controller == Some(w.controller)).then_some((None, Some(*p)))
            }
            (
                TriggerSpec::OpponentDealtDamage,
                Event::Damage {
                    target: Target::Player(p),
                    ..
                },
            ) => (*p != w.controller).then_some((None, Some(*p))),
            // CR 709.5h: this door, as it enters or later.
            (TriggerSpec::UnlocksDoor { door }, Event::Unlocked { obj, door: d, .. }) => {
                (*obj == w.source && d == door).then_some((Some(*obj), Some(w.controller)))
            }
            // CR 709.5i.
            (
                TriggerSpec::FullyUnlocks { whose },
                Event::Unlocked {
                    obj, fully: true, ..
                },
            ) => {
                let p = self.objects.get(*obj)?.controller;
                whose_ok(*whose, p).then_some((Some(*obj), Some(p)))
            }
            (
                TriggerSpec::AttacksBattle(what),
                Event::Attack {
                    attacker,
                    target: Target::Object(b),
                },
            ) => {
                if !self.characteristics(*b).is_some_and(|c| c.is_battle()) {
                    return None;
                }
                let p = on_battlefield(what, *attacker)?;
                Some((Some(*attacker), Some(p)))
            }
            // CR 508.1: an opponent of the attacker's controller, the
            // triggering player ("that opponent").
            (
                TriggerSpec::AttacksOpponent(what),
                Event::Attack {
                    attacker,
                    target: Target::Player(d),
                },
            ) => {
                let p = on_battlefield(what, *attacker)?;
                (p != *d).then_some((Some(*attacker), Some(*d)))
            }
            // CR 502.3: the controller's own permanents, untapped in their
            // untap step.
            (TriggerSpec::UntapsDuringUntapStep, Event::Untapped { obj }) => {
                (self.step == crate::turn::Step::Untap
                    && self.active_player == w.controller
                    && self.objects.get(*obj)?.controller == w.controller)
                    .then_some((None, Some(w.controller)))
            }
            // CR 108.3: the spell's owner isn't its caster.
            (TriggerSpec::CastsNotOwned { whose }, Event::Cast { player, spell, .. }) => {
                let owner = self.objects.get(*spell)?.owner;
                (whose_ok(*whose, *player) && owner != *player)
                    .then_some((Some(*spell), Some(*player)))
            }
            // CR 305.1: a land played, from where `from` names.
            (
                TriggerSpec::PlaysLand { whose, from },
                Event::LandPlayed {
                    player,
                    land,
                    from: z,
                },
            ) => (whose_ok(*whose, *player) && from.allows(Some(*z)))
                .then_some((Some(*land), Some(*player))),
            (
                TriggerSpec::PlayerDealtDamage { enchanted, combat },
                Event::Damage {
                    target: Target::Player(p),
                    combat: c,
                    ..
                },
            ) => {
                let who = if *enchanted {
                    self.attached_player_of(w.source)?
                } else {
                    w.controller
                };
                (*p == who && (*c || !*combat)).then_some((None, Some(*p)))
            }
            (TriggerSpec::GainsLife { whose }, Event::LifeChange { player, delta, .. }) => {
                (*delta > 0 && whose_ok(*whose, *player)).then_some((None, Some(*player)))
            }
            (TriggerSpec::LosesLife { whose }, Event::LifeChange { player, delta, .. }) => {
                (*delta < 0 && whose_ok(*whose, *player)).then_some((None, Some(*player)))
            }
            // Triggers are detected as each event is emitted, so the first
            // gain is the one whose amount is all gained this turn.
            (TriggerSpec::GainsLifeFirst { whose }, Event::LifeChange { player, delta, .. }) => {
                (*delta > 0
                    && whose_ok(*whose, *player)
                    && self.tallied(crate::card::TurnEvent::LifeGained, *player) == delta.unsigned_abs())
                .then_some((None, Some(*player)))
            }
            (TriggerSpec::ThisAttachment { attached: true }, Event::Attached { obj, to })
            | (TriggerSpec::ThisAttachment { attached: false }, Event::Unattached { obj, from: to }) => {
                (*obj == w.source).then_some((Some(*to), Some(w.controller)))
            }
            // CR 701.3: leaving the battlefield while attached, as it last
            // existed.
            (
                TriggerSpec::ThisAttachment { attached: false },
                Event::ZoneChange {
                    old,
                    from: Zone::Battlefield,
                    ..
                },
            ) => {
                if *old != w.source {
                    return None;
                }
                let host = self.lki.get(old)?.object.attached_to?;
                Some((Some(host), Some(w.controller)))
            }
            // As for the first gain: the loss whose amount is all lost
            // this turn.
            (TriggerSpec::LosesLifeFirst { whose }, Event::LifeChange { player, delta, .. }) => {
                (*delta < 0
                    && whose_ok(*whose, *player)
                    && self.tallied(crate::card::TurnEvent::LifeLost, *player) == delta.unsigned_abs())
                .then_some((None, Some(*player)))
            }
            // "Whenever an Aura you control becomes attached to a nonland
            // permanent an opponent controls with mana value less than or
            // equal to that Aura's mana value" (CR 701.3a): that
            // permanent is the triggering object.
            (
                TriggerSpec::AuraAttachedTo {
                    aura,
                    to: f,
                    mv_at_most_aura,
                },
                Event::Attached { obj, to },
            ) => {
                filter_on_battlefield(aura, *obj)?;
                let p = filter_on_battlefield(f, *to)?;
                if *mv_at_most_aura {
                    let mv = |id: ObjId| self.objects.get(id).map(|o| self.mana_value(o));
                    if mv(*to)? > mv(*obj)? {
                        return None;
                    }
                }
                Some((Some(*to), Some(p)))
            }
            (TriggerSpec::BecomesAttachedTo(f), Event::Attached { obj, to }) => {
                if *to != w.source {
                    return None;
                }
                let p = filter_on_battlefield(f, *obj)?;
                Some((Some(*obj), Some(p)))
            }
            // CR 731.1a: day becoming night or night becoming day, not
            // the first day.
            (TriggerSpec::DayNight, Event::DayNight { changed: true, .. }) => Some((None, None)),
            // CR 701.21a: only a permanent's controller can sacrifice it.
            // The event comes just before it leaves, so the permanent (and
            // a source sacrificing itself) is still on the battlefield.
            (TriggerSpec::Sacrificed { what, whose }, Event::Sacrificed { obj, .. }) => {
                let p = on_battlefield(what, *obj)?;
                whose_ok(*whose, p).then_some((Some(*obj), Some(p)))
            }
            (
                TriggerSpec::RollsNatural { whose, result },
                Event::RolledDie {
                    player, result: r, ..
                },
            ) => (r == result && whose_ok(*whose, *player)).then_some((None, Some(*player))),
            (TriggerSpec::WinsFlip { whose }, Event::FlippedCoin { player, won: true })
            | (TriggerSpec::RollsDice { whose }, Event::RolledDie { player, .. })
            | (TriggerSpec::CollectsEvidence { whose }, Event::CollectedEvidence { player })
            | (TriggerSpec::Forages { whose }, Event::Foraged { player })
            | (TriggerSpec::FacesDilemma { whose }, Event::FacedDilemma { player })
            | (TriggerSpec::Searches { whose }, Event::Searched { player })
            | (TriggerSpec::Discovers { whose }, Event::Discovered { player, .. })
            | (TriggerSpec::GivesGift { whose }, Event::GaveGift { player }) => {
                whose_ok(*whose, *player).then_some((None, Some(*player)))
            }
            // CR 719.3a: a Case becomes solved (its second stage).
            (TriggerSpec::SolvesCase { whose }, Event::StageChanged { obj, stage: 1 }) => {
                let o = self.objects.get(*obj)?;
                let case = self
                    .characteristics(*obj)
                    .is_some_and(|c| c.has_subtype(crate::card::Subtype::CASE));
                (case && whose_ok(*whose, o.controller)).then_some((Some(*obj), Some(o.controller)))
            }
            (TriggerSpec::ManifestsDread { whose }, Event::ManifestedDread { player, milled }) => {
                whose_ok(*whose, *player).then_some((*milled, Some(*player)))
            }
            // CR 122.6: "Whenever you put one or more +1/+1 counters on a
            // creature you control": counters its controller's effect put.
            (
                TriggerSpec::YouPutCounters { what, kind },
                Event::CountersAdded {
                    obj, kind: k, by, ..
                },
            ) => {
                if *by != w.controller || kind.is_some_and(|kind| kind != *k) {
                    return None;
                }
                let p = on_battlefield(what, *obj)?;
                Some((Some(*obj), Some(p)))
            }
            // CR 700.13: "Whenever you commit a crime [during your turn]".
            // "Whenever an opponent gains control of a permanent from you".
            // "When you lose control of that Equipment this turn": the
            // object the delayed trigger is about.
            (
                TriggerSpec::YouLoseControl(TriggerObj::This),
                Event::ControlChanged { obj, from, to },
            ) => (*obj == w.source && *from == w.controller && *to != w.controller)
                .then_some((Some(*obj), Some(*to))),
            (TriggerSpec::OpponentGainsControl, Event::ControlChanged { obj, from, to }) => {
                (*from == w.controller && *to != w.controller)
                    .then_some((Some(*obj), Some(*to)))
            }
            (TriggerSpec::CommitsCrime { your_turn }, Event::CommittedCrime { player }) => {
                (*player == w.controller && (!*your_turn || self.active_player == *player))
                    .then_some((None, Some(*player)))
            }
            // CR 122.1: "Whenever one or more +1/+1 counters are put on
            // this creature": once per event, however many counters.
            // `CounterKind::Any`: "Whenever a counter is put on a creature
            // you control", of any kind. "Whenever a +1/+1 counter is
            // removed from this creature": once for each counter
            // (`chapter_copies`).
            (TriggerSpec::CountersPut { what, kind }, Event::CountersAdded { obj, kind: k, .. })
            | (
                TriggerSpec::CountersRemoved { what, kind, .. },
                Event::CountersRemoved { obj, kind: k, .. },
            ) => {
                if *kind != crate::card::CounterKind::Any && k != kind {
                    return None;
                }
                let p = on_battlefield(what, *obj)?;
                Some((Some(*obj), Some(p)))
            }
            // "When the last time counter is removed from this card while
            // it's exiled" (Riftmarked Knight): none left after.
            (
                TriggerSpec::LastCounterRemoved { kind },
                Event::CountersRemoved { obj, kind: k, .. },
            ) => (*obj == w.source
                && k == kind
                && self.objects.get(*obj).is_some_and(|o| o.counters(*kind) == 0))
            .then_some((Some(*obj), Some(w.controller))),
            // "When the fourth plan counter is put on this enchantment".
            (
                TriggerSpec::NthCounterPut { kind, n: nth },
                Event::CountersAdded {
                    obj,
                    kind: k,
                    n,
                    before,
                    ..
                },
            ) => (*obj == w.source && k == kind && *before < *nth && before + n >= *nth)
                .then_some((Some(*obj), Some(w.controller))),
            // CR 714.2c: lore counters put on this Saga take their number
            // from below a chapter number to at least it.
            (
                TriggerSpec::Chapter(mask),
                Event::CountersAdded {
                    obj,
                    kind: crate::card::CounterKind::Lore,
                    n,
                    before,
                    ..
                },
            ) => (*obj == w.source && chapters_crossed(*mask, *before, *n) != 0)
                .then_some((Some(*obj), Some(w.controller))),
            // "Whenever a face-down permanent you control is turned face up"
            // (CR 708.8): it was face down until now; the rest of the filter
            // is judged as it is face up.
            (
                TriggerSpec::TurnedFaceUp(TriggerObj::Filter(f)),
                Event::TurnedFaceUp { obj },
            ) if f.status.face_down => {
                let mut g = f.clone();
                g.status.face_down = false;
                let p = filter_on_battlefield(&g, *obj)?;
                Some((Some(*obj), Some(p)))
            }
            // CR 716.2c: "When this Class becomes level 2".
            (TriggerSpec::BecomesStage(k), Event::StageChanged { obj, stage }) => {
                (*obj == w.source && stage == k).then_some((Some(*obj), Some(w.controller)))
            }
            (TriggerSpec::BecomesTarget(what), Event::Targeted { target: obj, .. })
            | (TriggerSpec::BecomesTapped(what), Event::Tapped { obj })
            | (TriggerSpec::TappedForTeamwork(what), Event::TappedForTeamwork { obj })
            | (TriggerSpec::BecomesUntapped(what), Event::Untapped { obj })
            // CR 708.8: judged as the permanent is face up.
            | (TriggerSpec::TurnedFaceUp(what), Event::TurnedFaceUp { obj })
            | (
                TriggerSpec::DealtDamage(what),
                Event::Damage {
                    target: Target::Object(obj),
                    ..
                },
            )
            | (
                TriggerSpec::DealtCombatDamage(what),
                Event::Damage {
                    target: Target::Object(obj),
                    combat: true,
                    ..
                },
            ) => {
                let p = on_battlefield(what, *obj)?;
                Some((Some(*obj), Some(p)))
            }
            (
                TriggerSpec::DealtDamageAtLeast(what, n),
                Event::Damage {
                    target: Target::Object(obj),
                    amount,
                    ..
                },
            ) if amount >= n => {
                let p = on_battlefield(what, *obj)?;
                Some((Some(*obj), Some(p)))
            }
            (
                TriggerSpec::OpponentDealtAtLeast { this, n },
                Event::Damage {
                    source,
                    target: Target::Player(p),
                    amount,
                    ..
                },
            ) if amount >= n => {
                (*p != w.controller && (!*this || *source == w.source))
                    .then_some((Some(*source), Some(*p)))
            }
            // The source as it last existed, if it has left (CR 603.10a).
            (
                TriggerSpec::DealsDamageAtLeast(what, n),
                Event::Damage {
                    source,
                    target,
                    amount,
                    ..
                },
            ) if amount >= n => {
                let ok = match what {
                    TriggerObj::This => *source == w.source,
                    TriggerObj::Filter(_) => on_battlefield(what, *source).is_some(),
                };
                if !ok {
                    return None;
                }
                match target {
                    Target::Player(p) => Some((None, Some(*p))),
                    Target::Object(o) => {
                        let c = self.objects.get(*o).map(|o| o.controller);
                        Some((Some(*o), c))
                    }
                }
            }
            (
                TriggerSpec::SourceDealsDamage { from, to, combat },
                Event::Damage {
                    source,
                    target,
                    combat: c,
                    ..
                },
            ) => {
                if *combat && !*c {
                    return None;
                }
                let damaged = match (to, target) {
                    (crate::card::DamageVictim::You, Target::Player(p)) => *p == w.controller,
                    (
                        crate::card::DamageVictim::Opponent | crate::card::DamageVictim::AnotherPlayer,
                        Target::Player(p),
                    ) => *p != w.controller,
                    (crate::card::DamageVictim::This, Target::Object(o)) => *o == w.source,
                    (crate::card::DamageVictim::YouOrYours, Target::Player(p)) => {
                        *p == w.controller
                    }
                    (crate::card::DamageVictim::YouOrYours, Target::Object(o)) => {
                        self.objects.get(*o).is_some_and(|o| o.controller == w.controller)
                    }
                    (crate::card::DamageVictim::EnchantedPlayer, Target::Player(p)) => {
                        self.attached_player_of(w.source) == Some(*p)
                    }
                    (crate::card::DamageVictim::Any, _) => true,
                    _ => false,
                };
                if !damaged {
                    return None;
                }
                // The source as it is (a permanent, a spell on the stack)
                // or as it last existed.
                let controller = if let (Some(o), Some(ch)) =
                    (self.objects.get(*source), self.characteristics(*source))
                {
                    from.matches(*source, o.controller, &ch, Some(w.source), Some(w.controller))
                        .then_some(o.controller)?
                } else {
                    let l = self.lki.get(source)?;
                    from.matches(
                        *source,
                        l.object.controller,
                        &l.characteristics,
                        Some(w.source),
                        Some(w.controller),
                    )
                    .then_some(l.object.controller)?
                };
                let player = match (to, target) {
                    (
                        crate::card::DamageVictim::Opponent
                        | crate::card::DamageVictim::AnotherPlayer
                        | crate::card::DamageVictim::EnchantedPlayer,
                        Target::Player(p),
                    ) => *p,
                    _ => controller,
                };
                Some((Some(*source), Some(player)))
            }
            (
                TriggerSpec::DealsDamage { what, to, combat },
                Event::Damage {
                    source,
                    target,
                    combat: c,
                    ..
                },
            ) => {
                if *combat && !*c {
                    return None;
                }
                // The source may have left the battlefield (it dealt the
                // damage as it last existed).
                let ok = match what {
                    TriggerObj::This => *source == w.source,
                    TriggerObj::Filter(_) => on_battlefield(what, *source).is_some(),
                };
                if !ok {
                    return None;
                }
                // "Whenever enchanted creature deals damage, its controller
                // loses that much life." (Visions of Brutality), "...
                // deals that much damage to that creature" (Guilty
                // Conscience): with no recipient named, the triggering
                // object is the creature that dealt the damage, as it last
                // existed (CR 603.10a), not what it was dealt to.
                if *to == crate::card::DamageTo::Any {
                    let controller = self
                        .objects
                        .get(*source)
                        .map(|o| o.controller)
                        .or_else(|| self.lki.get(source).map(|l| l.object.controller));
                    return Some((Some(*source), controller));
                }
                match (to, target) {
                    // "Whenever a creature you control deals combat
                    // damage to a player, if that creature ...": the
                    // creature that dealt it is the triggering object, as
                    // for `DealsCombatDamageToPlayer` (w28-rules-14b).
                    (crate::card::DamageTo::Player, Target::Player(p)) => {
                        Some((Some(*source), Some(*p)))
                    }
                    // "to that player": the delayed trigger's player,
                    // checked by `delayed_turn_triggers`.
                    (
                        crate::card::DamageTo::Any | crate::card::DamageTo::ThatPlayer,
                        Target::Player(p),
                    ) => Some((None, Some(*p))),
                    (crate::card::DamageTo::Opponent, Target::Player(p)) => {
                        (*p != w.controller).then_some((None, Some(*p)))
                    }
                    (
                        crate::card::DamageTo::Creature | crate::card::DamageTo::Any,
                        Target::Object(o),
                    ) => {
                        let obj = self.objects.get(*o)?;
                        let creature = self.characteristics(*o).is_some_and(|c| c.is_creature());
                        (creature || *to == crate::card::DamageTo::Any)
                            .then_some((Some(*o), Some(obj.controller)))
                    }
                    (crate::card::DamageTo::Planeswalker, Target::Object(o)) => {
                        let obj = self.objects.get(*o)?;
                        self.characteristics(*o)
                            .is_some_and(|c| c.is_planeswalker())
                            .then_some((Some(*o), Some(obj.controller)))
                    }
                    _ => None,
                }
            }
            (
                TriggerSpec::DealsDamageTo { what, filter },
                Event::Damage {
                    source,
                    target: Target::Object(o),
                    ..
                },
            ) => {
                let ok = match what {
                    TriggerObj::This => *source == w.source,
                    TriggerObj::Filter(_) => on_battlefield(what, *source).is_some(),
                };
                if !ok {
                    return None;
                }
                let obj = self.objects.get(*o)?;
                let c = self.characteristics(*o)?;
                (filter.matches(*o, obj.controller, &c, Some(w.source), Some(w.controller))
                    && self.status_ok(filter, *o))
                .then_some((Some(*o), Some(obj.controller)))
            }
            (
                TriggerSpec::CastsFiltered {
                    whose,
                    filter,
                    from,
                },
                Event::Cast {
                    player, spell, def, ..
                },
            ) => {
                if !whose_ok(*whose, *player) {
                    return None;
                }
                if *from != crate::card::SpellFrom::Anywhere
                    && !from.allows(self.objects.get(*spell).and_then(|o| o.cast.cast_from()))
                {
                    return None;
                }
                // "Whenever you cast a permanent spell using mana produced
                // by Tecutlan": the source was tapped for mana to pay for it.
                if *from == crate::card::SpellFrom::ManaFromThis
                    && !self.cast_sources.contains(&(*spell, w.source))
                {
                    return None;
                }
                let c = self
                    .characteristics(*spell)
                    .or_else(|| self.pool.get(*def).printed)?;
                // "Whenever you cast a spell of the chosen color" (Diamond
                // Mare): what the source chose as it entered.
                let mut filter = self.with_source_chosen(filter, w.source);
                // "a creature spell with mana value equal to Jackal's
                // power": the source's count as the spell is cast.
                if let Some(b) = filter.status.bound
                    && b.n != crate::card::Num::X
                {
                    let v = self.eval_num_of(b.n, w.source, w.controller);
                    GameState::fill_bound(filter.to_mut(), v);
                }
                let filter = &*filter;
                // Heroic (CR 207.2c): "a spell that targets this creature",
                // judged with the targets chosen as it was cast (CR 601.2c).
                let targets_ok = |f: &crate::card::ObjFilter| {
                    f.targeting.as_ref().is_none_or(|t| {
                        self.objects
                            .get(*spell)
                            .is_some_and(|o| self.spell_targets(o, t, w.controller, Some(w.source)))
                    })
                };
                // "an Equipment spell or a spell that targets a creature
                // you control": each side with its own targets.
                if let Some(alt) = &filter.or
                    && (filter.targeting.is_some() || alt.targeting.is_some())
                {
                    let mut base = filter.clone();
                    base.or = None;
                    let side = |f: &crate::card::ObjFilter| {
                        targets_ok(f)
                            && f.matches(*spell, *player, &c, Some(w.source), Some(w.controller))
                            && self.status_ok(f, *spell)
                    };
                    return (side(&base) || side(alt)).then_some((Some(*spell), Some(*player)));
                }
                if !(targets_ok(filter)
                    && filter.matches(*spell, *player, &c, Some(w.source), Some(w.controller))
                    && self.status_ok(filter, *spell))
                {
                    return None;
                }
                // "your first Human creature spell each turn": the spells
                // cast this turn include this one.
                if let crate::card::SpellFrom::FirstEachTurn
                | crate::card::SpellFrom::NthOfTurn(_)
                | crate::card::SpellFrom::NthThisTurnIf(_) = *from
                {
                    // Each as it was cast (Leyline of Transformation: the
                    // type it had then, `casts_this_turn`); "of a turn"
                    // counts every player's spells.
                    let (all, k) = match *from {
                        crate::card::SpellFrom::NthOfTurn(k) => (true, usize::from(k)),
                        crate::card::SpellFrom::NthThisTurnIf(k) => (false, usize::from(k)),
                        _ => (false, 1),
                    };
                    let n = self
                        .casts_this_turn()
                        .filter(|s| {
                            (all || s.caster == *player)
                                && filter.matches(
                                    *spell,
                                    s.caster,
                                    &s.chars,
                                    Some(w.source),
                                    Some(w.controller),
                                )
                        })
                        .count();
                    if n != k {
                        return None;
                    }
                }
                Some((Some(*spell), Some(*player)))
            }
            (TriggerSpec::DrawsNth { whose, n, or_next }, Event::Draw { player, .. }) => {
                let drew = self.tallied(crate::card::TurnEvent::Drew, *player);
                (whose_ok(*whose, *player)
                    && (drew == u32::from(*n) || (*or_next && drew == u32::from(*n) + 1)))
                    .then_some((None, Some(*player)))
            }
            // Valiant: by a spell or ability its controller controls, the
            // first time this turn (`targeted_by_controller`, recorded just
            // after this event).
            (TriggerSpec::TargetedByYouFirstTime, Event::Targeted { target, by }) => {
                let by_ctl = self.objects.get(*by)?.controller;
                (*target == w.source
                    && by_ctl == w.controller
                    && !self.targeted_by_controller.contains(target))
                .then_some((Some(*by), Some(by_ctl)))
            }
            (TriggerSpec::TargetedFirstTime, Event::Targeted { target, by }) => {
                let by_ctl = self.objects.get(*by)?.controller;
                (*target == w.source).then_some((Some(*by), Some(by_ctl)))
            }
            (
                TriggerSpec::TargetedBy {
                    what,
                    spells,
                    whose,
                    or_spell,
                    spell: kind,
                },
                Event::Targeted { target, by },
            ) => {
                let b = self.objects.get(*by)?;
                if *spells && b.kind == crate::state::ObjKind::Ability {
                    return None;
                }
                // "an instant or sorcery spell": the spell's types.
                if let Some(f) = kind
                    && !self.characteristics(*by).is_some_and(|c| f.matches_characteristics(&c))
                {
                    return None;
                }
                let by_ctl = b.controller;
                let ok = match whose {
                    Who::You => by_ctl == w.controller,
                    Who::Opponents => by_ctl != w.controller,
                    Who::Any => true,
                };
                if !ok {
                    return None;
                }
                // "... or a creature spell you control": the spell on the
                // stack matched as a permanent would be.
                let spell = *or_spell
                    && self.objects.get(*target).is_some_and(|t| {
                        t.zone == Zone::Stack
                            && t.kind != crate::state::ObjKind::Ability
                            && matches!(what, TriggerObj::Filter(f)
                                if self.characteristics(*target).is_some_and(|c| {
                                    f.matches(*target, t.controller, &c, Some(w.source), Some(w.controller))
                                }))
                    });
                if !spell {
                    on_battlefield(what, *target)?;
                }
                // "Whenever this creature becomes the target of a spell an
                // opponent controls, counter that spell ..." (Reality
                // Smasher): the source names itself, so the triggering
                // object is the spell or ability targeting it.
                if *target == w.source && matches!(what, TriggerObj::This) {
                    return Some((Some(*by), Some(by_ctl)));
                }
                Some((Some(*target), Some(by_ctl)))
            }
            // "... becomes the target of an ability you control" (CR
            // 115.1b-c: an activated or triggered ability).
            (TriggerSpec::TargetedByYourAbility, Event::Targeted { target, by }) => {
                let b = self.objects.get(*by)?;
                (b.kind == crate::state::ObjKind::Ability
                    && b.controller == w.controller
                    && self
                        .objects
                        .get(*target)
                        .is_some_and(|t| t.zone == Zone::Battlefield))
                .then_some((Some(*target), Some(w.controller)))
            }
            // CR 603.2c: once per spell or ability: on the controller as a
            // target (players are emitted first), else on the first
            // permanent they control among its targets.
            (TriggerSpec::YouOrYoursTargeted { whose, .. }, Event::PlayerTargeted { player, by }) => {
                let by_ctl = self.objects.get(*by)?.controller;
                (*player == w.controller && whose_ok(*whose, by_ctl))
                    .then_some((Some(*by), Some(by_ctl)))
            }
            (
                TriggerSpec::YouOrYoursTargeted { whose, another, .. },
                Event::Targeted { target, by },
            ) => {
                let b = self.objects.get(*by)?;
                let by_ctl = b.controller;
                let mine = |id: ObjId| {
                    self.objects
                        .get(id)
                        .is_some_and(|o| o.zone == Zone::Battlefield && o.controller == w.controller)
                        && !(*another && id == w.source)
                };
                if !whose_ok(*whose, by_ctl) || !mine(*target) {
                    return None;
                }
                let first = b.targets.iter().find(|t| match t {
                    Target::Player(p) => *p == w.controller,
                    Target::Object(id) => mine(*id),
                })?;
                (*first == Target::Object(*target)).then_some((Some(*by), Some(by_ctl)))
            }
            (TriggerSpec::TargetedByYourAbility, Event::PlayerTargeted { player, by }) => {
                let b = self.objects.get(*by)?;
                (b.kind == crate::state::ObjKind::Ability && b.controller == w.controller)
                    .then_some((None, Some(*player)))
            }
            (TriggerSpec::TargetedByOpponent, Event::Targeted { target, by }) => {
                let by_ctl = self.objects.get(*by)?.controller;
                (*target == w.source && by_ctl != w.controller).then_some((Some(*by), Some(by_ctl)))
            }
            (
                TriggerSpec::BlockPair {
                    what,
                    other,
                    blocks,
                    blocked,
                    any,
                },
                Event::Block { blocker, attacker },
            ) => {
                // CR 509.3b, 509.3d: once per blocking pair (a blocker that
                // blocks several attackers makes one event per attacker);
                // the other creature is judged as it is now (CR 509.3f).
                let (me, that) = if *blocks && on_battlefield(what, *blocker).is_some() {
                    (*blocker, *attacker)
                } else if *blocked && on_battlefield(what, *attacker).is_some() {
                    (*attacker, *blocker)
                } else {
                    return None;
                };
                let matches = |id: ObjId| {
                    self.objects.get(id).is_some_and(|o| {
                        self.characteristics(id).is_some_and(|c| {
                            other.matches(id, o.controller, &c, Some(w.source), Some(w.controller))
                        }) && self.status_ok(other, id)
                    })
                };
                if !matches(that) {
                    return None;
                }
                // "by one or more Orcs" (CR 509.3c, 509.3e): once, on the
                // first matching pair of the declaration.
                if *any {
                    let c = self.combat.as_ref()?;
                    let first = if me == *attacker {
                        c.attackers
                            .iter()
                            .find(|a| a.id == me)
                            .and_then(|a| a.blockers.iter().copied().find(|b| matches(*b)))
                    } else {
                        c.attackers
                            .iter()
                            .filter(|a| a.blockers.contains(&me))
                            .map(|a| a.id)
                            .find(|a| matches(*a))
                    };
                    if first != Some(that) {
                        return None;
                    }
                    // No one other creature is "that creature": "it" is
                    // the blocking or blocked creature itself (Hedron
                    // Blade's equipped creature).
                    let o = self.objects.get(me)?;
                    return Some((Some(me), Some(o.controller)));
                }
                let o = self.objects.get(that)?;
                Some((Some(that), Some(o.controller)))
            }
            (TriggerSpec::BlockedBy(f), Event::Block { blocker, attacker }) => {
                if *attacker != w.source {
                    return None;
                }
                let o = self.objects.get(*blocker)?;
                let c = self.characteristics(*blocker)?;
                (f.matches(
                    *blocker,
                    o.controller,
                    &c,
                    Some(w.source),
                    Some(w.controller),
                ) && self.status_ok(f, *blocker))
                .then_some((Some(*blocker), Some(o.controller)))
            }
            // Magecraft (CR 707.10): "Whenever you cast or copy ..." sees
            // copies too.
            (
                TriggerSpec::CastsSpell {
                    whose,
                    noncreature,
                    instant_or_sorcery,
                    ..
                },
                Event::Cast {
                    player, spell, def, ..
                },
            )
            | (
                TriggerSpec::CastsSpell {
                    whose,
                    noncreature,
                    instant_or_sorcery,
                    or_copy: true,
                },
                Event::SpellCopied { player, spell, def },
            ) => {
                let d = self.pool.get(*def);
                let ok = whose_ok(*whose, *player)
                    && (!*noncreature || !d.is_creature())
                    && (!*instant_or_sorcery || d.is_instant() || d.is_sorcery());
                ok.then_some((Some(*spell), Some(*player)))
            }
            (
                TriggerSpec::CastsNth {
                    whose,
                    nth:
                        nth @ (crate::card::SpellOrdinal::FirstNoncreature
                        | crate::card::SpellOrdinal::FirstInstantOrSorcery),
                },
                Event::Cast {
                    player, spell, def, ..
                },
            ) => {
                // The spells cast this turn include this one; each as it
                // was cast (`casts_this_turn`).
                let kind = |c: &crate::state::Characteristics| {
                    if *nth == crate::card::SpellOrdinal::FirstNoncreature {
                        !c.is_creature()
                    } else {
                        c.types.contains(crate::card::CardType::Instant)
                            || c.types.contains(crate::card::CardType::Sorcery)
                    }
                };
                let mut this = None;
                let mut n = 0;
                for (i, s) in self.casts_this_turn().enumerate() {
                    if self.cast_this_turn[i].spell == *spell {
                        this = Some(kind(&s.chars));
                    }
                    n += usize::from(s.caster == *player && kind(&s.chars));
                }
                let this = this.unwrap_or_else(|| kind(&self.printed(*def)));
                (whose_ok(*whose, *player) && this && n == 1)
                    .then_some((Some(*spell), Some(*player)))
            }
            (
                TriggerSpec::CastsNth {
                    whose,
                    nth:
                        nth @ (crate::card::SpellOrdinal::FromExile
                        | crate::card::SpellOrdinal::FromGraveyard),
                },
                Event::Cast { player, spell, .. },
            ) => {
                let zone = if *nth == crate::card::SpellOrdinal::FromExile {
                    Zone::Exile
                } else {
                    Zone::Graveyard
                };
                let from = self
                    .objects
                    .get(*spell)
                    .is_some_and(|o| o.cast.cast_from() == Some(zone));
                (whose_ok(*whose, *player) && from).then_some((Some(*spell), Some(*player)))
            }
            (
                TriggerSpec::CastsNth {
                    whose,
                    nth:
                        nth @ (crate::card::SpellOrdinal::FromYourGraveyard
                        | crate::card::SpellOrdinal::NotFromHand),
                },
                Event::Cast { player, spell, .. },
            ) => {
                let o = self.objects.get(*spell)?;
                let from = o.cast.cast_from();
                let ok = if *nth == crate::card::SpellOrdinal::NotFromHand {
                    from != Some(Zone::Hand)
                } else {
                    from == Some(Zone::Graveyard) && o.owner == *player
                };
                (whose_ok(*whose, *player) && ok).then_some((Some(*spell), Some(*player)))
            }
            // "if it's the first instant spell, the first sorcery spell,
            // or the first Otter spell other than Alania you've cast this
            // turn": the spells cast this turn include this one.
            (
                TriggerSpec::CastsNth {
                    whose,
                    nth: crate::card::SpellOrdinal::FirstInstantSorceryOrOtter,
                },
                Event::Cast {
                    player, spell, def, ..
                },
            ) => {
                let name = self.objects.get(w.source).map(|o| self.pool.get(o.def).name.as_str());
                // Each spell as it was cast (`casts_this_turn`: an Otter
                // by Leyline of Transformation too).
                let this = self
                    .cast_this_turn
                    .iter()
                    .rposition(|r| r.spell == *spell)
                    .map_or_else(|| self.printed(*def), |i| self.cast_seen(i).chars);
                let first = |kind: &dyn Fn(&crate::state::Characteristics) -> bool| {
                    kind(&this)
                        && self
                            .casts_this_turn()
                            .filter(|s| s.caster == *player && kind(&s.chars))
                            .count()
                            == 1
                };
                let ok = first(&|c| c.types.contains(crate::card::CardType::Instant))
                    || first(&|c| c.types.contains(crate::card::CardType::Sorcery))
                    || first(&|c| {
                        c.subtypes
                            .iter()
                            .any(|s| self.pool.subtype_name(*s) == "Otter")
                            && Some(self.pool.get(c.def).name.as_str()) != name
                    });
                (whose_ok(*whose, *player) && ok).then_some((Some(*spell), Some(*player)))
            }
            (TriggerSpec::CastsNth { whose, nth }, Event::Cast { player, spell, .. }) => {
                let n = u8::try_from(self.tallied(crate::card::TurnEvent::Cast, *player))
                    .unwrap_or(u8::MAX);
                (whose_ok(*whose, *player) && nth.holds(n, self.active_player == *player))
                    .then_some((Some(*spell), Some(*player)))
            }
            // CR 702.29a: cycling is discarding; a card cycled from the
            // hand is never one of the watching permanents.
            (
                TriggerSpec::Cycles {
                    this: false,
                    or_discard: false,
                    ..
                },
                Event::Cycled { player, card, .. },
            )
            | (
                TriggerSpec::Cycles {
                    this: false,
                    or_discard: true,
                    ..
                },
                Event::Discard { player, card },
            ) => (*player == w.controller).then_some((Some(*card), Some(*player))),
            (
                TriggerSpec::EntersBatch(f),
                Event::ZoneChange {
                    new,
                    to: Zone::Battlefield,
                    ..
                },
            ) => {
                let p = filter_on_battlefield(f, *new)?;
                // The first of the batch to trigger it is the triggering
                // object: "if they entered or were cast from a graveyard,
                // create a token that's a copy of one of them" (Twilight
                // Diviner) judges and copies it.
                Some((Some(*new), Some(p)))
            }
            // CR 701.21a: the sacrificed permanent is still on the
            // battlefield as the event is emitted.
            (TriggerSpec::Sacrifices(f), Event::Sacrificed { obj, .. }) => {
                let o = self.objects.get(*obj)?;
                if o.controller != w.controller {
                    return None;
                }
                let c = self.characteristics(*obj)?;
                (f.matches(*obj, o.controller, &c, Some(w.source), Some(w.controller))
                    && self.status_ok(f, *obj))
                .then_some((Some(*obj), Some(o.controller)))
            }
            (
                TriggerSpec::Draws {
                    whose,
                    except_first,
                    enchanted,
                    only_first,
                },
                Event::Draw { player, card },
            ) => {
                // The tally already counts this card (`draw_now`).
                let first_in_draw_step = (*except_first || *only_first)
                    && self.step == crate::turn::Step::Draw
                    && *player == self.active_player
                    && self.tallied(crate::card::TurnEvent::Drew, *player)
                        == self.drawn_before_draw_step + 1;
                (whose_ok(*whose, *player)
                    && (!*except_first || !first_in_draw_step)
                    && (!*only_first || first_in_draw_step)
                    && (!*enchanted || self.attached_player_of(w.source) == Some(*player)))
                .then_some((Some(*card), Some(*player)))
            }
            // CR 701.9: judged as the card is discarded, still in the hand.
            (TriggerSpec::Discards { whose, filter }, Event::Discard { player, card }) => {
                let o = self.objects.get(*card)?;
                let c = self.base_characteristics(o);
                // "a card with disturb" (`status_ok`: qualities of the card).
                (whose_ok(*whose, *player)
                    && filter.matches(*card, *player, &c, Some(w.source), Some(w.controller))
                    && self.status_ok(filter, *card))
                .then_some((Some(*card), Some(*player)))
            }
            // CR 603.2c: once for the cards leaving the controller's
            // graveyard together, each judged as the card it was.
            (
                TriggerSpec::LeavesGraveyard(filter),
                Event::ZoneChange {
                    new,
                    def,
                    from: Zone::Graveyard,
                    ..
                },
            ) => {
                let owner = self.objects.get(*new)?.owner;
                let mut c = self.pool.get(*def).printed?;
                // The types it had there (Leyline of Transformation).
                self.add_zone_types_for(owner, &mut c);
                (owner == w.controller
                    && filter.matches(*new, owner, &c, Some(w.source), Some(w.controller)))
                .then_some((None, Some(owner)))
            }
            // "is put into your graveyard from the battlefield": the
            // permanent as it last existed, owned by the source's
            // controller.
            (
                TriggerSpec::PutIntoGraveyardFromBattlefield(filter),
                Event::ZoneChange {
                    old,
                    new,
                    from: Zone::Battlefield,
                    to: Zone::Graveyard,
                    ..
                },
            ) => {
                // "into an opponent's graveyard" (`not_own`, Magus of the
                // Bridge): owned by another player.
                let owner = self.objects.get(*new)?.owner;
                if (owner == w.controller) == filter.status.not_own {
                    return None;
                }
                let l = self.lki.get(old)?;
                // "attacking Kithkin" (Kithkin Mourncaller): its status as
                // it last existed on the battlefield.
                (filter.matches(
                    *old,
                    l.object.controller,
                    &l.characteristics,
                    Some(w.source),
                    Some(w.controller),
                ) && (!filter.needs_state() || self.lki_status_ok(filter, *old, l)))
                    // "that player": the graveyard's owner (Patron of the
                    // Nezumi).
                    .then_some((Some(*old), Some(owner)))
            }
            // "is put into your graveyard from anywhere": the card in the
            // graveyard, a new object (CR 400.7).
            (
                TriggerSpec::PutIntoGraveyardFrom {
                    filter,
                    whose,
                    from,
                },
                Event::ZoneChange {
                    new,
                    from: z,
                    to: Zone::Graveyard,
                    ..
                },
            ) => {
                if from.is_some_and(|f| f != *z) {
                    return None;
                }
                let o = self.objects.get(*new)?;
                if !whose_ok(*whose, o.owner) || o.zone != Zone::Graveyard {
                    return None;
                }
                let c = self.base_characteristics(o);
                filter
                    .matches(*new, o.owner, &c, Some(w.source), Some(w.controller))
                    .then_some((Some(*new), Some(o.owner)))
            }
            // "are put into exile from graveyards and/or the battlefield":
            // the card in exile, a new object (CR 400.7).
            (
                TriggerSpec::PutIntoExile {
                    battlefield,
                    graveyard,
                    cards,
                },
                Event::ZoneChange {
                    old,
                    new,
                    def,
                    from,
                    to: Zone::Exile,
                },
            ) => {
                let o = self.objects.get(*new)?;
                if *cards && o.kind == crate::state::ObjKind::Token {
                    return None;
                }
                let owner = o.owner;
                let ok = match from {
                    Zone::Battlefield => battlefield.as_ref().is_some_and(|f| {
                        self.lki.get(old).is_some_and(|l| {
                            f.matches(
                                *old,
                                l.object.controller,
                                &l.characteristics,
                                Some(w.source),
                                Some(w.controller),
                            )
                        })
                    }),
                    Zone::Graveyard => graveyard.as_ref().is_some_and(|f| {
                        self.pool.get(*def).printed.is_some_and(|mut c| {
                            // The types it had there (Leyline of
                            // Transformation).
                            self.add_zone_types_for(owner, &mut c);
                            f.matches(*new, owner, &c, Some(w.source), Some(w.controller))
                        })
                    }),
                    _ => false,
                };
                ok.then_some((Some(*new), Some(owner)))
            }
            (
                TriggerSpec::PutIntoGraveyard(filter),
                Event::ZoneChange {
                    new,
                    to: Zone::Graveyard,
                    ..
                },
            ) => {
                let o = self.objects.get(*new)?;
                if o.owner != w.controller || o.zone != Zone::Graveyard {
                    return None;
                }
                let c = self.base_characteristics(o);
                filter
                    .matches(*new, o.owner, &c, Some(w.source), Some(w.controller))
                    .then_some((Some(*new), Some(o.owner)))
            }
            (
                TriggerSpec::EntersFromGraveyard(filter),
                Event::ZoneChange {
                    new,
                    from: Zone::Graveyard,
                    to: Zone::Battlefield,
                    ..
                },
            ) => {
                if self.objects.get(*new)?.owner != w.controller {
                    return None;
                }
                let p = filter_on_battlefield(filter, *new)?;
                Some((Some(*new), Some(p)))
            }
            (
                TriggerSpec::EntersFrom { what, zone, yours },
                Event::ZoneChange {
                    new,
                    from,
                    to: Zone::Battlefield,
                    ..
                },
            ) if from == zone => {
                if *yours && self.objects.get(*new)?.owner != w.controller {
                    return None;
                }
                let p = on_battlefield(what, *new)?;
                Some((Some(*new), Some(p)))
            }
            // CR 700.14: the spell whose payment crossed `n`.
            (TriggerSpec::Expends(n), Event::Cast { player, spell, .. }) => {
                let i = player.index().min(3);
                let n = u16::from(*n);
                (*player == w.controller
                    && self.mana_spent_before_cast[i] < n
                    && self.mana_spent_this_turn[i] >= n)
                    .then_some((Some(*spell), Some(*player)))
            }
            (TriggerSpec::Either(pair), _) => self
                .fires(&pair.0, event, w)
                .or_else(|| self.fires(&pair.1, event, w)),
            // CR 603.2c: batched by `detect_triggers`.
            (TriggerSpec::Batch(inner) | TriggerSpec::Each(inner), _) => self.fires(inner, event, w),
            // CR 701.27: judged as it is, on the face it transformed into.
            (TriggerSpec::PermanentTransforms { what, into }, Event::Transformed { obj }) => {
                let p = on_battlefield(what, *obj)?;
                if let Some(f) = into {
                    let c = self.characteristics(*obj)?;
                    if !f.matches(*obj, p, &c, Some(w.source), Some(w.controller)) {
                        return None;
                    }
                }
                Some((Some(*obj), Some(p)))
            }
            // CR 701.5: countered by the resolving spell or ability.
            (TriggerSpec::CountersSpell { whose }, Event::Countered { spell, .. }) => {
                if self.this_way.is_none()
                    || self
                        .objects
                        .get(*spell)
                        .is_none_or(|o| o.kind == crate::state::ObjKind::Ability)
                {
                    return None;
                }
                let by = *self.stack.last()?;
                if by == *spell {
                    return None;
                }
                let p = self.objects.get(by)?.controller;
                whose_ok(*whose, p).then_some((Some(*spell), Some(p)))
            }
            // CR 115.10: the controller becomes a target.
            (TriggerSpec::YouTargeted { whose, spells }, Event::PlayerTargeted { player, by }) => {
                let b = self.objects.get(*by)?;
                (*player == w.controller
                    && whose_ok(*whose, b.controller)
                    && (!*spells || b.kind != crate::state::ObjKind::Ability))
                    .then_some((Some(*by), Some(b.controller)))
            }
            _ => self.fires_more(spec, event, w),
        }
    }

    /// `fires` for the batched and keyword-action triggers: "Whenever you
    /// discard one or more cards", "Whenever you scry or surveil", ...
    #[cold]
    #[inline(never)]
    #[allow(clippy::too_many_lines)] // one arm per trigger kind
    fn fires_more(
        &self,
        spec: &TriggerSpec,
        event: &Event,
        w: &Watcher,
    ) -> Option<(Option<ObjId>, Option<PlayerId>)> {
        let whose_ok = |whose: Who, p: PlayerId| match whose {
            Who::Any => true,
            Who::You => p == w.controller,
            Who::Opponents => p != w.controller,
        };
        let matches_now = |f: &crate::card::ObjFilter, obj: ObjId| -> Option<PlayerId> {
            let o = self.objects.get(obj)?;
            let c = self.characteristics(obj)?;
            (f.matches(obj, o.controller, &c, Some(w.source), Some(w.controller))
                && self.status_ok(f, obj))
            .then_some(o.controller)
        };
        match (spec, event) {
            // CR 603.2c: the cards discarded together are one batch.
            (TriggerSpec::DiscardsBatch { whose }, Event::Discard { player, .. }) => {
                whose_ok(*whose, *player).then_some((None, Some(*player)))
            }
            // CR 701.21a: only a permanent's controller sacrifices it; it
            // is still on the battlefield as the event is emitted.
            (TriggerSpec::SacrificesBatch(f), Event::Sacrificed { obj, .. }) => {
                let p = matches_now(f, *obj)?;
                (p == w.controller).then_some((None, Some(p)))
            }
            // CR 508.1m: the attack events follow the whole declaration,
            // so the first matching attacker (attacking that player)
            // stands for it.
            (
                TriggerSpec::AttacksWithFilter {
                    filter,
                    player,
                    min,
                    planeswalkers,
                },
                Event::Attack { attacker, target },
            ) => {
                // Whose attackers count is the filter's: "you attack with
                // one or more Faeries" compiles to Faeries you control;
                // "Whenever one or more creatures attack" (Lightmine
                // Field) is any player's (CR 508.1m).
                let c = self.combat.as_ref()?;
                let qualifies = |a: &&crate::state::Attacker| {
                    (!*player || a.attacking == *target) && matches_now(filter, a.id).is_some()
                };
                let first = c.attackers.iter().find(qualifies)?;
                if first.id != *attacker {
                    return None;
                }
                // "two or more Spiders".
                if *min > 1 && c.attackers.iter().filter(qualifies).count() < usize::from(*min) {
                    return None;
                }
                match (player, target) {
                    (false, _) => Some((None, Some(w.controller))),
                    (true, Target::Player(p)) => Some((None, Some(*p))),
                    (true, Target::Object(o)) if *planeswalkers => {
                        let pw = self.objects.get(*o)?;
                        self.characteristics(*o)?
                            .types
                            .contains(crate::card::CardType::Planeswalker)
                            .then_some((None, Some(pw.controller)))
                    }
                    (true, Target::Object(_)) => None,
                }
            }
            // CR 508.1m: the first attacker at a matching player stands
            // for the declaration (or, with `each`, for that player).
            (TriggerSpec::PlayersAttacked { whose, each }, Event::Attack { attacker, target }) => {
                let Target::Player(p) = *target else {
                    return None;
                };
                if !whose_ok(*whose, p) {
                    return None;
                }
                let c = self.combat.as_ref()?;
                let first = c.attackers.iter().find(|a| match a.attacking {
                    Target::Player(q) => {
                        if *each {
                            q == p
                        } else {
                            whose_ok(*whose, q)
                        }
                    }
                    Target::Object(_) => false,
                })?;
                (first.id == *attacker).then_some((None, Some(p)))
            }
            // CR 119.9: once per event that gains or loses life, however
            // much.
            (
                TriggerSpec::GainsOrLosesLife { your_turn },
                Event::LifeChange { player, delta, .. },
            ) => (*delta != 0
                && *player == w.controller
                && (!*your_turn || self.active_player == w.controller))
                .then_some((None, Some(*player))),
            // "for the first time each turn": the surveil just logged is
            // the turn's first (CR 701.25c).
            (
                TriggerSpec::SurveilsFirst { whose },
                Event::Scried {
                    player,
                    surveil: true,
                    ..
                },
            ) => (whose_ok(*whose, *player)
                && self.tallied(crate::card::TurnEvent::Surveilled, *player) == 1)
                .then_some((None, Some(*player))),
            // CR 701.25c: surveil 0 is no surveil (and emits no event).
            // CR 309.7: "Whenever you complete a dungeon".
            (
                TriggerSpec::Acts {
                    action: crate::card::KeywordAction::Surveil,
                    whose,
                },
                Event::Scried {
                    player,
                    surveil: true,
                    ..
                },
            )
            | (
                TriggerSpec::Acts {
                    action: crate::card::KeywordAction::CompletesDungeon,
                    whose,
                },
                Event::CompletedDungeon { player, .. },
            ) => whose_ok(*whose, *player).then_some((None, Some(*player))),
            (
                TriggerSpec::Acts { action, whose },
                Event::Acted {
                    player,
                    obj,
                    action: a,
                    ..
                },
            ) if action.covers(*a) => {
                if action.of_object() {
                    (*obj == Some(w.source)).then_some((*obj, Some(*player)))
                } else {
                    // The exerted or renowned creature is the triggering
                    // object ("that creature").
                    whose_ok(*whose, *player).then_some((*obj, Some(*player)))
                }
            }
            // CR 701.54: "Whenever the Ring tempts you", "Whenever you
            // choose a creature as your Ring-bearer": the chosen creature is
            // the triggering object.
            (
                TriggerSpec::Acts {
                    action: crate::card::KeywordAction::RingTempts,
                    whose,
                },
                Event::RingTempted { player, bearer },
            ) => whose_ok(*whose, *player).then_some((*bearer, Some(*player))),
            (
                TriggerSpec::Acts {
                    action: crate::card::KeywordAction::RingBearer,
                    whose,
                },
                Event::RingTempted {
                    player,
                    bearer: Some(b),
                },
            ) => whose_ok(*whose, *player).then_some((Some(*b), Some(*player))),
            // CR 111.2: "Whenever you create a token".
            (
                TriggerSpec::Acts {
                    action: crate::card::KeywordAction::CreateToken,
                    whose,
                },
                Event::TokenCreated {
                    obj, controller, ..
                },
            ) => whose_ok(*whose, *controller).then_some((Some(*obj), Some(*controller))),
            (TriggerSpec::ScriesOrSurveils, Event::Scried { player, .. }) => {
                (*player == w.controller).then_some((None, Some(*player)))
            }
            (
                TriggerSpec::Scries,
                Event::Scried {
                    player,
                    surveil: false,
                    ..
                },
            ) => (*player == w.controller).then_some((None, Some(*player))),
            // CR 702.122: "Whenever this creature crews a Vehicle".
            (
                TriggerSpec::Crews(what),
                Event::Crewed {
                    crew,
                    vehicle,
                    saddle: false,
                },
            )
            | (TriggerSpec::CrewsOrSaddles(what), Event::Crewed { crew, vehicle, .. }) => {
                let p = match what {
                    TriggerObj::This => (*crew == w.source).then_some(w.controller)?,
                    TriggerObj::Filter(f) => matches_now(f, *crew)?,
                };
                Some((Some(*vehicle), Some(p)))
            }
            (TriggerSpec::BecomesSaddled(what), Event::BecameSaddled { obj }) => {
                let p = match what {
                    TriggerObj::This => (*obj == w.source).then_some(w.controller)?,
                    TriggerObj::Filter(f) => matches_now(f, *obj)?,
                };
                Some((Some(*obj), Some(p)))
            }
            // CR 701.44c: the creature explores even if it has left the
            // battlefield; then it is judged as it last existed.
            (TriggerSpec::Explores(_, Some(l)), Event::Explored { land, .. }) if l != land => None,
            (TriggerSpec::Explores(what, _), Event::Explored { obj, .. }) => match what {
                crate::card::TriggerObj::This => {
                    (*obj == w.source).then_some((Some(*obj), Some(w.controller)))
                }
                crate::card::TriggerObj::Filter(f) => {
                    if let Some(p) = matches_now(f, *obj) {
                        return Some((Some(*obj), Some(p)));
                    }
                    if self
                        .objects
                        .get(*obj)
                        .is_some_and(|o| o.zone == Zone::Battlefield)
                    {
                        return None;
                    }
                    let l = self.lki.get(obj)?;
                    f.matches(
                        *obj,
                        l.object.controller,
                        &l.characteristics,
                        Some(w.source),
                        Some(w.controller),
                    )
                    .then_some((Some(*obj), Some(l.object.controller)))
                }
            },
            // CR 106.11a: "Whenever you tap this creature for mana",
            // "Whenever a player taps a land for mana".
            (TriggerSpec::TapsForMana { what, whose }, Event::TappedForMana { obj }) => {
                let p = match what {
                    TriggerObj::This => (*obj == w.source).then_some(w.controller)?,
                    TriggerObj::Filter(f) => matches_now(f, *obj)?,
                };
                let ok = match whose {
                    Who::You => p == w.controller,
                    Who::Opponents => p != w.controller,
                    Who::Any => true,
                };
                ok.then_some((Some(*obj), Some(p)))
            }
            (TriggerSpec::YouTap(f), Event::TappedBy { obj, player }) => {
                if *player != w.controller {
                    return None;
                }
                // "an untapped creature": it was untapped until this
                // event, and is tapped now.
                let p = if f.tapped.is_some() {
                    let f = crate::card::ObjFilter {
                        tapped: None,
                        ..f.clone()
                    };
                    matches_now(&f, *obj)?
                } else {
                    matches_now(f, *obj)?
                };
                Some((Some(*obj), Some(p)))
            }
            (
                TriggerSpec::ActivatesOfSubtype {
                    whose,
                    sub,
                    loyalty,
                    planeswalker,
                },
                Event::Activated { obj, source, .. },
            ) => {
                let o = self.objects.get(*obj)?;
                let activator = o.controller;
                if !whose_ok(*whose, activator) {
                    return None;
                }
                let crate::card::AbilityDef::Activated(ab) = self.pool.ability(o.ability?.ability)
                else {
                    return None;
                };
                if *loyalty && !ab.is_loyalty() {
                    return None;
                }
                let c = self
                    .characteristics(*source)
                    .or_else(|| self.lki.get(source).map(|l| l.characteristics))?;
                let ok = c.has_subtype(*sub)
                    && (!*planeswalker || c.types.contains(crate::card::CardType::Planeswalker));
                ok.then_some((Some(*obj), Some(activator)))
            }
            (TriggerSpec::Activates { whose, kind }, Event::Activated { obj, source, .. }) => {
                let o = self.objects.get(*obj)?;
                let activator = o.controller;
                if !whose_ok(*whose, activator) {
                    return None;
                }
                let crate::card::AbilityDef::Activated(ab) = self.pool.ability(o.ability?.ability)
                else {
                    return None;
                };
                let ok = match kind {
                    crate::card::ActivationKind::Exhaust => {
                        ab.keyword == Some(crate::card::ActivatedKeyword::Exhaust)
                    }
                    crate::card::ActivationKind::Loyalty => ab.is_loyalty(),
                    // CR 606.4: the loyalty counters removed to pay the cost.
                    crate::card::ActivationKind::LoyaltyRemoving(n) => {
                        let removed = if ab.cost.loyalty_x {
                            self.x_of(*obj)
                        } else {
                            u32::try_from(-ab.cost.loyalty).unwrap_or(0)
                        };
                        removed >= u32::from(*n)
                    }
                    crate::card::ActivationKind::Ninjutsu => {
                        ab.keyword == Some(crate::card::ActivatedKeyword::Ninjutsu)
                    }
                    // The source as it is, or as it last existed (a
                    // creature sacrificed to pay the cost).
                    crate::card::ActivationKind::OfChosenName => {
                        let d = self.objects.get(w.source)?.chosen.card_ref()?;
                        self.name_of_or_lki(*source) == self.pool.get(d).name
                    }
                    crate::card::ActivationKind::OfCreature => self
                        .characteristics(*source)
                        .or_else(|| self.lki.get(source).map(|l| l.characteristics))
                        .is_some_and(|c| c.is_creature()),
                    // "Whenever you activate an ability that targets a
                    // creature or player, copy that ability.": the ability.
                    crate::card::ActivationKind::TargetsCreatureOrPlayer => {
                        let targets = o.targets.iter().any(|t| match t {
                            Target::Player(_) => true,
                            Target::Object(id) => {
                                self.objects
                                    .get(*id)
                                    .is_some_and(|x| x.zone == Zone::Battlefield)
                                    && self.characteristics(*id).is_some_and(|c| c.is_creature())
                            }
                        });
                        return targets.then_some((Some(*obj), Some(activator)));
                    }
                    // "When you next activate an exhaust ability that isn't
                    // a mana ability this turn, copy it.": the ability.
                    crate::card::ActivationKind::ExhaustNonMana => {
                        let ok = ab.keyword == Some(crate::card::ActivatedKeyword::Exhaust)
                            && !ab.is_mana_ability();
                        return ok.then_some((Some(*obj), Some(activator)));
                    }
                    // "Whenever you activate an ability that isn't a mana
                    // ability, copy it." (CR 605.1a): the ability.
                    crate::card::ActivationKind::NonMana => {
                        return (!ab.is_mana_ability()).then_some((Some(*obj), Some(activator)));
                    }
                    // "an ability of an artifact, creature, or land that
                    // isn't a mana ability": a permanent's, as it is or as
                    // it last existed on the battlefield.
                    crate::card::ActivationKind::NonManaOf(mask) => {
                        if ab.is_mana_ability() {
                            return None;
                        }
                        let c = match self.objects.get(*source) {
                            Some(s) if s.zone == Zone::Battlefield => self.characteristics(*source),
                            Some(_) => None,
                            None => self.lki.get(source).map(|l| l.characteristics),
                        }?;
                        let ok = (mask & crate::card::NONMANA_ARTIFACT != 0
                            && c.types.contains(crate::card::CardType::Artifact))
                            || (mask & crate::card::NONMANA_CREATURE != 0 && c.is_creature())
                            || (mask & crate::card::NONMANA_LAND != 0
                                && c.types.contains(crate::card::CardType::Land));
                        return ok.then_some((Some(*obj), Some(activator)));
                    }
                    crate::card::ActivationKind::Boast => {
                        ab.keyword == Some(crate::card::ActivatedKeyword::Boast)
                    }
                    crate::card::ActivationKind::OfEquippedNonMana => {
                        let host = self.objects.get(w.source)?.attached_to?;
                        return (*source == host && !ab.is_mana_ability())
                            .then_some((Some(*obj), Some(activator)));
                    }
                };
                ok.then_some((Some(*source), Some(activator)))
            }
            // CR 701.27: the ability is read from the face it transformed
            // into, so it sees only that.
            (TriggerSpec::Transforms, Event::Transformed { obj }) => {
                (*obj == w.source).then_some((Some(*obj), Some(w.controller)))
            }
            // "Whenever a creature you control attacking causes a triggered
            // ability of that creature to trigger": an attack trigger of a
            // creature of the controller's (its own "this creature
            // attacks"), as it goes on the stack; the ability is the
            // triggering object.
            (TriggerSpec::AttackTriggersAbility, Event::TriggerOnStack { obj, source, .. }) => {
                let a = self.objects.get(*obj)?.ability?;
                let AbilityDef::Triggered(tr) = self.pool.ability(a.ability) else {
                    return None;
                };
                let on_attack = matches!(
                    tr.trigger,
                    TriggerSpec::Attacks(crate::card::TriggerObj::This)
                        | TriggerSpec::AttacksFirstTime(crate::card::TriggerObj::This)
                        | TriggerSpec::AttacksAlone(crate::card::TriggerObj::This)
                        | TriggerSpec::AttacksPlayerAlone(crate::card::TriggerObj::This)
                        | TriggerSpec::AttacksBattle(crate::card::TriggerObj::This)
                        | TriggerSpec::AttacksOpponent(crate::card::TriggerObj::This)
                        | TriggerSpec::AttacksOrBlocks(crate::card::TriggerObj::This)
                ) && self
                    .combat
                    .as_ref()
                    .is_some_and(|c| c.attacker(*source).is_some());
                let c = self.objects.get(*source)?;
                (on_attack
                    && c.controller == w.controller
                    && self
                        .characteristics(*source)
                        .is_some_and(|ch| ch.is_creature()))
                .then_some((Some(*obj), Some(w.controller)))
            }
            _ => None,
        }
    }

    // ----- putting triggers on the stack -----------------------------------------------

    /// CR 603.3: before a player would receive priority, pending triggered
    /// abilities go on the stack in APNAP order, each controller choosing
    /// the order of their own (CR 603.3b). Returns whether anything was
    /// done; the caller re-enters the loop (which may yield a decision).
    pub(super) fn put_triggers_on_stack(&mut self) -> bool {
        if self.pending_triggers.is_empty() {
            return false;
        }
        let mut p = self.active_player;
        for _ in 0..self.num_players() {
            let mine: Vec<usize> = self.triggers_of(p);
            if mine.len() == 1 {
                self.put_trigger(mine[0]);
                return true;
            }
            if mine.len() > 1 {
                self.flow = Flow::OrderTriggers { player: p };
                return true;
            }
            p = self.next_player(p);
        }
        // Triggers of players who left the game are dropped.
        self.pending_triggers.clear();
        false
    }

    /// CR 603.8: state triggers whose conditions hold trigger as a player
    /// would receive priority, each only once until its ability has left
    /// the stack (or, never put there, is no longer waiting).
    pub(super) fn check_state_triggers(&mut self) {
        let mut fired: SmallVec<[PendingTrigger; 1]> = SmallVec::new();
        for &id in &self.battlefield {
            let o = &self.objects[id];
            if !self.pool.get(o.def).flags().has_state_trigger() && self.granted_state_triggers == 0
            {
                continue;
            }
            let Some(chars) = self.characteristics(id) else {
                continue;
            };
            for &ability in &chars.abilities {
                let AbilityDef::Triggered(t) = self.pool.ability(ability) else {
                    continue;
                };
                let TriggerSpec::State(cond) = t.trigger else {
                    continue;
                };
                let waiting = self
                    .pending_triggers
                    .iter()
                    .any(|p| p.ability.ability == ability && p.ability.source == id)
                    || self.stack.iter().any(|s| {
                        self.objects[*s]
                            .ability
                            .is_some_and(|a| a.ability == ability && a.source == id)
                    });
                if waiting || !self.condition_for(self.pool.condition(cond), o.controller, id, None)
                {
                    continue;
                }
                fired.push(PendingTrigger {
                    trigger_other: None,
                    controller: o.controller,
                    ability: StackAbility {
                        ability,
                        source: id,
                        def: chars.def,
                        trigger_obj: None,
                        trigger_player: None,
                        trigger_amount: 0,
                    },
                    timestamp: 0,
                });
            }
        }
        for mut t in fired {
            t.timestamp = self.tick();
            self.pending_triggers.push(t);
        }
    }

    /// Indices into `pending_triggers` controlled by `p`.
    pub(super) fn triggers_of(&self, p: PlayerId) -> Vec<usize> {
        self.pending_triggers
            .iter()
            .enumerate()
            .filter(|(_, t)| t.controller == p && self.player(p).lost.is_none())
            .map(|(i, _)| i)
            .collect()
    }

    /// Put pending trigger `i` on the stack as an ability object; targets
    /// are then chosen (CR 603.3d). An ability that needs a target with no
    /// legal choice is removed instead.
    #[allow(clippy::too_many_lines)] // one carry-over per kind of state
    pub(super) fn put_trigger(&mut self, i: usize) {
        let t = self.pending_triggers.remove(i);
        let def = t.ability.def;
        let specs = self.pool.ability(t.ability.ability).targets().to_vec();
        // CR 603.3c: a modal triggered ability with no mode whose targets
        // can be chosen is removed.
        let modal = match self.pool.ability(t.ability.ability).effects() {
            [crate::card::Effect::Modes(modes)] => Some(modes.iter().enumerate().any(|(i, m)| {
                !self.mode_used(t.ability.source, t.ability.ability, i, m)
                    && self.mode_targets_available(t.controller, m, Some(t.ability.source))
            })),
            _ => None,
        };
        if modal == Some(false)
            || !self.targets_available_for(
                t.controller,
                &specs,
                Some(t.ability.source),
                t.ability.trigger_player,
            )
        {
            // A Saga whose last chapter ability is removed for want of
            // a target is sacrificed (CR 714.4): the state-based check
            // must look again.
            self.sba_touch();
            self.emit(Event::TriggerRemoved {
                source: t.ability.source,
                def,
            });
            self.flow = Flow::Priority;
            return;
        }
        let timestamp = self.tick();
        let obj = self.objects.insert(GameObject {
            def,
            card: def,
            except: None,
            cast: CastInfo::default(),
            kind: ObjKind::Ability,
            owner: t.controller,
            controller: t.controller,
            zone: Zone::Stack,
            tapped: false,
            damage: 0,
            deathtouch_damage: false,
            controlled_since_turn_start: false,
            marks: 0,
            chosen: Chosen::None,
            alt: crate::state::AltCast::None,
            timestamp,
            targets: SmallVec::new(),
            counters: SmallVec::new(),
            attached_to: None,
            ability: Some(t.ability),
            revealed: 0,
            sized: 0,
        });
        self.stack.push(obj);
        if let Some(other) = t.trigger_other {
            self.trigger_others.push((obj, other));
        }
        // CR 107.3m: "When this creature enters, it deals X damage": the
        // ability's X is that of the spell that became the permanent, for
        // its targets ("with mana value X or less") and its effects.
        if !self.entered_x.is_empty()
            && let AbilityDef::Triggered(tr) = self.pool.ability(t.ability.ability)
            && matches!(
                tr.trigger,
                TriggerSpec::Enters(crate::card::TriggerObj::This)
                    | TriggerSpec::TurnedFaceUp(crate::card::TriggerObj::This)
            )
            && let Some(&(_, x)) = self.entered_x.iter().find(|(o, _)| *o == t.ability.source)
        {
            self.x_values.push((obj, x));
        }
        // CR 107.3m: "When you cast this spell, you gain half X life"
        // (Hydroid Krasis): the ability's X is the spell's.
        if !self.x_values.is_empty()
            && let AbilityDef::Triggered(tr) = self.pool.ability(t.ability.ability)
            && tr.trigger == TriggerSpec::CastThis
        {
            let x = self.x_of(t.ability.source);
            if x > 0 {
                self.x_values.push((obj, x));
            }
        }
        if !self.reflexive_x.is_empty()
            && let Some(i) = self
                .reflexive_x
                .iter()
                .position(|(ts, _)| *ts == t.timestamp)
        {
            let (_, x) = self.reflexive_x.swap_remove(i);
            self.x_values.push((obj, x));
        }
        if !self.pending_granters.is_empty()
            && let Some(i) = self
                .pending_granters
                .iter()
                .position(|(ts, _)| *ts == t.timestamp)
        {
            let (_, g) = self.pending_granters.swap_remove(i);
            self.granters.push((obj, g));
        }
        if !self.reflexive_moved.is_empty()
            && let Some(i) = self
                .reflexive_moved
                .iter()
                .position(|(ts, _)| *ts == t.timestamp)
        {
            let (_, moved) = self.reflexive_moved.swap_remove(i);
            self.paid_costs.push((obj, moved));
        }
        if !self.batch_kept.is_empty()
            && let Some(i) = self
                .batch_kept
                .iter()
                .position(|(ts, _)| *ts == t.timestamp)
        {
            let (_, objs) = self.batch_kept.swap_remove(i);
            self.stack_batches.push((obj, objs));
        }
        // "Cycling {X}{G}{G}" and "When you cycle this card, destroy ...
        // with mana value X": X is the value paid for cycling (CR 107.3,
        // 702.29d), carried as the trigger's amount.
        if t.ability.trigger_amount > 0
            && t.ability.trigger_obj == Some(t.ability.source)
            && let AbilityDef::Triggered(tr) = self.pool.ability(t.ability.ability)
            && tr.trigger.cycles_this()
        {
            self.x_values.push((obj, t.ability.trigger_amount));
        }
        // "When this creature becomes monstrous, put a lifelink counter on
        // each of up to X target creatures" (Vitality Hunter): X is the
        // monstrosity's N (CR 701.37c), for its targets and its effects.
        if t.ability.trigger_amount > 0
            && let AbilityDef::Triggered(tr) = self.pool.ability(t.ability.ability)
            && matches!(
                tr.trigger,
                TriggerSpec::Acts {
                    action: crate::card::KeywordAction::Monstrous,
                    ..
                }
            )
        {
            self.x_values.push((obj, t.ability.trigger_amount));
        }
        self.consecutive_passes = 0;
        self.bump();
        self.emit(Event::TriggerOnStack {
            obj,
            source: t.ability.source,
            def,
        });
        self.flow = if modal.is_some() {
            Flow::ChoosingMode {
                spell: obj,
                sacrifice: None,
                discard: None,
            }
        } else if specs.is_empty() {
            Flow::Priority
        } else {
            Flow::Casting {
                spell: obj,
                next_target: 0,
                sacrifice: None,
                discard: None,
            }
        };
    }

    // ----- resolution --------------------------------------------------------------

    /// CR 608.2 for an ability object (triggered or activated) on top of
    /// the stack: check its intervening "if" (CR 603.4) and targets, apply
    /// its effects, and remove it (CR 608.2n).
    #[allow(clippy::too_many_lines)]
    pub(super) fn resolve_ability(&mut self, id: ObjId) {
        let obj = self.objects[id].clone();
        let sa = obj.ability.expect("ability object");
        let (condition, limit, reflexive) = match self.pool.ability(sa.ability) {
            AbilityDef::Triggered(t) => (t.condition, t.limit, t.trigger == TriggerSpec::Reflexive),
            AbilityDef::Activated(_) => (None, crate::card::TurnLimit::None, false),
            _ => unreachable!("only triggered and activated abilities use the stack"),
        };
        // A modal ability's targets and effects are its chosen mode's.
        let pool = std::sync::Arc::clone(&self.pool);
        let targets = crate::state::targets_in(&pool, &obj);
        let effects = crate::state::effects_in(&pool, &obj);
        let split = self.mode_splits_of(id);
        if let Some(cond) = condition
            && !self.condition_holds(cond, sa.source, sa.trigger_obj, sa.trigger_player)
        {
            // A Saga whose last chapter ability is removed for want of
            // a target is sacrificed (CR 714.4): the state-based check
            // must look again.
            self.sba_touch();
            self.emit(Event::TriggerRemoved {
                source: sa.source,
                def: obj.def,
            });
            self.remove_from_game(id);
            return;
        }
        let mut legal = self.targets_legal(
            obj.controller,
            targets,
            &obj.targets,
            Some(sa.source),
            sa.trigger_player,
            sa.trigger_obj,
            sa.trigger_amount,
        );
        // An activated ability's X (CR 107.3): "target artifact with mana
        // value X" is judged with it.
        let x = if self.x_values.is_empty() {
            0
        } else {
            self.x_of(id)
        };
        if x > 0 || self.x_chosen(id).is_some() {
            for (i, l) in legal.iter_mut().enumerate() {
                if let (Some(spec), Some(t)) =
                    (crate::card::spec_for(targets, i), obj.targets.get(i))
                {
                    *l = *l
                        && self.is_legal_target_x(
                            obj.controller,
                            spec,
                            *t,
                            Some(sa.source),
                            Some(x),
                        );
                }
            }
        }
        if super::casting::all_illegal(&legal, &obj.targets) {
            self.emit(Event::Fizzle {
                spell: id,
                def: obj.def,
            });
            self.remove_from_game(id);
            return;
        }
        self.emit(Event::Resolve {
            spell: id,
            def: obj.def,
        });
        let mut ctx = EffectCtx {
            source: sa.source,
            controller: obj.controller,
            targets: obj.targets.to_vec(),
            division: self.division_of(id),
            legal,
            trigger_obj: sa.trigger_obj,
            trigger_player: sa.trigger_player,
            trigger_other: if self.trigger_others.is_empty() {
                None
            } else {
                self.trigger_others
                    .iter()
                    .find(|(s, _)| *s == id)
                    .map(|(_, o)| *o)
            },
            trigger_amount: sa.trigger_amount,
            // A reflexive ability's "that token" (see `Effect::Reflexive`).
            created: if reflexive { sa.trigger_obj } else { None },
            revealed: Vec::new(),
            x,
            did: true,
            chosen: Chosen::None,
            couldnt: 0,
            created_tokens: SmallVec::new(),
            counts: self.pool.counts_owner(sa.ability),
            source_left: matches!(self.pool.ability(sa.ability), AbilityDef::Activated(_))
                && !self.objects.contains_key(sa.source)
                && match self.cost_moved_source.iter().position(|o| *o == id) {
                    Some(i) => {
                        self.cost_moved_source.swap_remove(i);
                        false
                    }
                    None => true,
                },
        };
        let outer = self.begin_this_way(id);
        // "Whenever one or more creatures attack you, those creatures get
        // -1/-0": the attackers at that player are the ability's group.
        if let AbilityDef::Triggered(t) = self.pool.ability(sa.ability)
            && let TriggerSpec::PlayersAttacked { whose, each } = t.trigger
        {
            self.note_attackers(obj.controller, whose, each, sa.trigger_player);
        }
        // "Whenever one or more creatures you control attack, they gain
        // indestructible until end of turn" (Angelic Guardian): the
        // controller's matching attackers.
        if let AbilityDef::Triggered(t) = self.pool.ability(sa.ability)
            && let TriggerSpec::AttacksWithFilter { .. }
            | TriggerSpec::AttacksWith { this: false, .. } = t.trigger
        {
            let trigger = t.trigger.clone();
            self.note_own_attackers(obj.controller, &trigger, sa.trigger_player);
        }
        // "Do this only once each turn.": its "you may" asks only until it
        // is done (`Effect::YouMay`).
        let doing = if limit == crate::card::TurnLimit::Do {
            self.doing_once.replace((sa.source, sa.ability))
        } else {
            self.doing_once.take()
        };
        // "If this is the second time this ability has resolved this
        // turn": this resolution counts.
        let key = (sa.source, sa.ability);
        self.resolved_this_turn.push(key);
        let number = self
            .resolved_this_turn
            .iter()
            .filter(|k| **k == key)
            .count();
        let outer_number = std::mem::replace(
            &mut self.resolution_number,
            u8::try_from(number).unwrap_or(u8::MAX),
        );
        // CR 607.2a: what this ability exiles is linked to its source if
        // the source's card refers to "cards exiled with" it.
        let links = self
            .objects
            .get(sa.source)
            .map(|o| o.def)
            .or_else(|| self.lki.get(&sa.source).map(|l| l.object.def))
            .is_some_and(|d| self.pool.get(d).links_exile);
        let outer_linking = if links {
            self.linking.replace(sa.source)
        } else {
            self.linking.take()
        };
        self.apply_effects(&mut ctx, effects, &split);
        self.linking = outer_linking;
        self.resolution_number = outer_number;
        self.doing_once = doing;
        self.end_this_way(outer);
        if self.objects.contains_key(id) {
            self.remove_from_game(id);
        }
    }

    /// "Those creatures" in a `TriggerSpec::PlayersAttacked` ability (CR
    /// 508.1m): the creatures attacking the player attacked (with `each`)
    /// or any matching player, as the ability resolves, are the group its
    /// effects name (`Recipient::ThoseObjects`).
    #[cold]
    fn note_attackers(
        &mut self,
        controller: PlayerId,
        whose: Who,
        each: bool,
        attacked: Option<PlayerId>,
    ) {
        let (Some(log), Some(c)) = (&mut self.this_way, &self.combat) else {
            return;
        };
        log.group.clear();
        log.group.extend(
            c.attackers
                .iter()
                .filter(|a| match a.attacking {
                    Target::Player(q) if each => Some(q) == attacked,
                    Target::Player(q) => match whose {
                        Who::Any => true,
                        Who::You => q == controller,
                        Who::Opponents => q != controller,
                    },
                    Target::Object(_) => false,
                })
                .map(|a| a.id),
        );
    }

    /// "They" in a `TriggerSpec::AttacksWithFilter` or `AttacksWith`
    /// ability: the creatures `controller` attacks with that match the
    /// filter (and attack the triggering player, with `player`), as the
    /// ability resolves (`Recipient::ThoseObjects`).
    #[cold]
    fn note_own_attackers(
        &mut self,
        controller: PlayerId,
        trigger: &TriggerSpec,
        attacked: Option<PlayerId>,
    ) {
        if self.this_way.is_none() {
            return;
        }
        let group = self.own_attackers(controller, trigger, attacked);
        if let Some(log) = &mut self.this_way {
            log.group.clear();
            log.group.extend(group);
        }
    }

    /// The creatures `controller` attacks with that match a
    /// `TriggerSpec::AttacksWithFilter` (attacking `attacked`, with
    /// `player`), or all of them for `AttacksWith`.
    #[cold]
    fn own_attackers(
        &self,
        controller: PlayerId,
        trigger: &TriggerSpec,
        attacked: Option<PlayerId>,
    ) -> Vec<ObjId> {
        let Some(c) = &self.combat else {
            return Vec::new();
        };
        c.attackers
            .iter()
            .filter(|a| {
                let Some(o) = self.objects.get(a.id) else {
                    return false;
                };
                match trigger {
                    // The filter says whose (see `trigger_matches`).
                    TriggerSpec::AttacksWithFilter { filter, player, .. } => {
                        (!*player
                            || matches!(a.attacking, Target::Player(q) if Some(q) == attacked))
                            && self.characteristics(a.id).is_some_and(|ch| {
                                filter.matches(a.id, o.controller, &ch, None, Some(controller))
                            })
                            && self.status_ok(filter, a.id)
                    }
                    _ => o.controller == controller,
                }
            })
            .map(|a| a.id)
            .collect()
    }

    /// An ability's intervening "if", evaluated against the current state.
    fn condition_holds(
        &self,
        cond: Condition,
        source: ObjId,
        trigger_obj: Option<ObjId>,
        trigger_player: Option<PlayerId>,
    ) -> bool {
        match cond {
            Condition::SourceUntapped => self
                .objects
                .get(source)
                .is_some_and(|o| o.zone == Zone::Battlefield && !o.tapped),
            Condition::SourceTapped => self
                .objects
                .get(source)
                .is_some_and(|o| o.zone == Zone::Battlefield && o.tapped),
            Condition::NoCreatures => self.no_creatures(),
            Condition::Kicked => self.was_kicked(source),
            // "Whenever this or another creature you control dies, if it
            // had a +1/+1 counter on it" (Basri's Lieutenant): the dying
            // creature's, as it last existed.
            Condition::HadNoCounters(k) => self.had_no_counters(trigger_obj.unwrap_or(source), k),
            Condition::HadCounters(k) => self.had_counters(trigger_obj.unwrap_or(source), k),
            Condition::TriggerHadCounters => trigger_obj.is_some_and(|o| self.had_any_counters(o)),
            Condition::NoSpellsLastTurn => self.spells_last_turn.iter().all(|n| *n == 0),
            Condition::TwoSpellsLastTurn => self.spells_last_turn.iter().any(|n| *n >= 2),
            Condition::EchoDue => self
                .objects
                .get(source)
                .is_some_and(crate::state::GameObject::echo_due),
            Condition::NotRenowned => self.objects.get(source).is_some_and(|o| !o.renowned()),
            Condition::ChoseOtherRingBearer => trigger_obj.is_some_and(|o| o != source),
            Condition::WasBlocking(b) => self.was_blocking(source) == b,
            Condition::NotPrepared => self.objects.get(source).is_some_and(|o| !o.prepared()),

            Condition::Harnessed => self
                .objects
                .get(source)
                .is_some_and(|o| o.marks & crate::state::OBJ_HARNESSED != 0),
            Condition::Evolves => {
                let this = self.characteristics_or_lki(source);
                self.evolves(this.as_ref(), trigger_obj)
            }
            Condition::Increments => {
                let this = self.characteristics_or_lki(source);
                self.increments(this.as_ref(), trigger_obj)
            }
            Condition::SpentOverPower => {
                let this = self.characteristics_or_lki(source);
                self.spent_over_power(this.as_ref(), trigger_obj)
            }
            Condition::Evoked => self
                .objects
                .get(source)
                .map(|o| o.cast.evoked())
                .or_else(|| self.lki.get(&source).map(|l| l.object.cast.evoked()))
                .unwrap_or(false),
            Condition::Blitzed => self.blitzed(source),
            Condition::MeldPair => self
                .objects
                .get(source)
                .is_some_and(|o| self.meld_partner(source, o.controller).is_some()),
            Condition::TributeNotPaid => !self.tribute_paid(source),
            // Judged only as the ability triggered.
            // `FirstTime`: a fact about the triggering event, judged as it
            // triggered.
            Condition::While(_)
            | Condition::WhileSecond(_)
            | Condition::AlsoOnBattlefield(_)
            | Condition::Trains
            | Condition::Dethrones
            | Condition::AttackedOpponent
            | Condition::FirstTime { .. } => true,
            Condition::Static(i) => {
                let you = self
                    .objects
                    .get(source)
                    .map(|o| o.controller)
                    .or_else(|| self.lki.get(&source).map(|l| l.object.controller));
                you.is_some_and(|p| {
                    self.condition_about(
                        self.pool.condition(i),
                        p,
                        source,
                        trigger_obj,
                        trigger_player,
                    )
                })
            }
        }
    }

    /// The same, as the ability would trigger, for a watcher whose state
    /// was captured with the event.
    fn condition_holds_for(
        &self,
        cond: Condition,
        w: &Watcher,
        trigger_obj: Option<ObjId>,
        trigger_player: Option<PlayerId>,
    ) -> bool {
        match cond {
            Condition::SourceUntapped => !w.tapped,
            Condition::SourceTapped => w.tapped,
            Condition::NoCreatures => self.no_creatures(),
            Condition::Kicked => self.was_kicked(w.source),
            Condition::HadNoCounters(k) => self.had_no_counters(trigger_obj.unwrap_or(w.source), k),
            Condition::HadCounters(k) => self.had_counters(trigger_obj.unwrap_or(w.source), k),
            Condition::TriggerHadCounters => trigger_obj.is_some_and(|o| self.had_any_counters(o)),
            Condition::NoSpellsLastTurn => self.spells_last_turn.iter().all(|n| *n == 0),
            Condition::TwoSpellsLastTurn => self.spells_last_turn.iter().any(|n| *n >= 2),
            Condition::EchoDue => self
                .objects
                .get(w.source)
                .is_some_and(crate::state::GameObject::echo_due),
            Condition::NotRenowned => self.objects.get(w.source).is_some_and(|o| !o.renowned()),
            Condition::ChoseOtherRingBearer => trigger_obj.is_some_and(|o| o != w.source),
            Condition::WasBlocking(b) => self.was_blocking(w.source) == b,
            Condition::NotPrepared => self.objects.get(w.source).is_some_and(|o| !o.prepared()),

            Condition::FirstTime { what, your_turn } => {
                (!your_turn || self.active_player == w.controller)
                    && trigger_obj.is_some_and(|o| {
                        self.object_events
                            .iter()
                            .any(|(x, k, n)| *x == o && *k == what && *n == 1)
                    })
            }
            Condition::Harnessed => self
                .objects
                .get(w.source)
                .is_some_and(|o| o.marks & crate::state::OBJ_HARNESSED != 0),
            Condition::Evolves => self.evolves(Some(&w.chars), trigger_obj),
            Condition::Increments => self.increments(Some(&w.chars), trigger_obj),
            Condition::SpentOverPower => self.spent_over_power(Some(&w.chars), trigger_obj),
            Condition::Evoked => self.objects.get(w.source).is_some_and(|o| o.cast.evoked()),
            Condition::Static(i) | Condition::While(i) | Condition::WhileSecond(i) => self
                .condition_about(
                    self.pool.condition(i),
                    w.controller,
                    w.source,
                    trigger_obj,
                    trigger_player,
                ),
            // The restriction is the graveyard's only: on the battlefield
            // the ability triggers as printed.
            Condition::AlsoOnBattlefield(i) => {
                !w.in_graveyard
                    || i.is_none_or(|i| {
                        self.condition_about(
                            self.pool.condition(i),
                            w.controller,
                            w.source,
                            trigger_obj,
                            trigger_player,
                        )
                    })
            }
            Condition::Trains => self.trains(w),
            Condition::Blitzed => self.blitzed(w.source),
            Condition::TributeNotPaid => !self.tribute_paid(w.source),
            Condition::Dethrones => self.dethrones(w.source),
            Condition::AttackedOpponent => self.attacked_opponent(w.controller),
            Condition::MeldPair => self.meld_partner(w.source, w.controller).is_some(),
        }
    }

    /// Tribute (CR 702.104b): an opponent put the tribute counters on the
    /// source as it entered.
    fn tribute_paid(&self, source: ObjId) -> bool {
        self.enter_notes
            .iter()
            .any(|(o, n)| *o == source && *n == crate::state::EnterNote::TributePaid)
    }

    /// Blitz (CR 702.152a): the source (as it last existed, once it has
    /// died) was cast for its blitz cost.
    fn blitzed(&self, source: ObjId) -> bool {
        self.objects
            .get(source)
            .map(|o| o.alt)
            .or_else(|| self.lki.get(&source).map(|l| l.object.alt))
            == Some(crate::state::AltCast::Blitz)
    }

    /// Training (CR 702.149a): another creature attacking under the same
    /// player's control has greater power than the source.
    fn trains(&self, w: &Watcher) -> bool {
        let Some(combat) = &self.combat else {
            return false;
        };
        let power = w.chars.power();
        combat.attackers.iter().any(|a| {
            a.id != w.source
                && self
                    .objects
                    .get(a.id)
                    .is_some_and(|o| o.controller == w.controller)
                && self
                    .characteristics(a.id)
                    .is_some_and(|c| c.power() > power)
        })
    }

    /// Dethrone (CR 702.105a): the source attacks a player with the most
    /// life or tied for the most.
    fn dethrones(&self, source: ObjId) -> bool {
        let Some(crate::state::Target::Player(p)) = self
            .combat
            .as_ref()
            .and_then(|c| c.attacker(source))
            .map(|a| a.attacking)
        else {
            return false;
        };
        let life = self.player(p).life;
        self.players_in_game().all(|q| self.player(q).life <= life)
    }

    /// Whether `you` attacked an opponent (a player, not a planeswalker or
    /// battle) with a creature this combat (melee, CR 702.121a).
    fn attacked_opponent(&self, you: PlayerId) -> bool {
        self.combat.as_ref().is_some_and(|c| {
            c.attackers.iter().any(|a| {
                matches!(a.attacking, crate::state::Target::Player(p) if p != you)
                    && self.objects.get(a.id).is_some_and(|o| o.controller == you)
            })
        })
    }

    /// Evolve (CR 702.100a): the entering creature (as it last existed, if
    /// it has left) has greater power or greater toughness than the
    /// creature with evolve. Neither can be a noncreature (CR 702.100c).
    fn evolves(&self, this: Option<&Characteristics>, other: Option<ObjId>) -> bool {
        let Some(this) = this.filter(|c| c.is_creature()) else {
            return false;
        };
        other
            .and_then(|o| self.characteristics_or_lki(o))
            .filter(Characteristics::is_creature)
            .is_some_and(|c| c.power() > this.power() || c.toughness() > this.toughness())
    }

    /// Increment (CR 702.191a): the creature with increment is a creature
    /// and the mana spent to cast the triggering spell is greater than its
    /// power or its toughness.
    fn increments(&self, this: Option<&Characteristics>, spell: Option<ObjId>) -> bool {
        let Some(this) = this.filter(|c| c.is_creature()) else {
            return false;
        };
        let spent = spell.map_or(0, |s| {
            i64::from(self.spent_on(s).count(crate::card::SpentKind::Total))
        });
        spent > i64::from(this.power()) || spent > i64::from(this.toughness())
    }

    /// `Condition::SpentOverPower`: the mana spent to cast `spell` is
    /// greater than the power of `this`.
    fn spent_over_power(&self, this: Option<&Characteristics>, spell: Option<ObjId>) -> bool {
        let Some(this) = this else {
            return false;
        };
        let spent = spell.map_or(0, |s| {
            i64::from(self.spent_on(s).count(crate::card::SpentKind::Total))
        });
        spent > i64::from(this.power())
    }

    /// CR 702.33c: whether the object (or, once it has moved, the object it
    /// was) was kicked.
    pub(super) fn was_kicked(&self, id: ObjId) -> bool {
        self.objects
            .get(id)
            .map(|o| o.cast.kicked())
            .or_else(|| self.lki.get(&id).map(|l| l.object.cast.kicked()))
            .unwrap_or(false)
    }

    /// Persist and undying: the source, as it last existed on the
    /// battlefield, had no counters of this kind.
    fn had_no_counters(&self, id: ObjId, k: crate::card::CounterKind) -> bool {
        self.lki
            .get(&id)
            .map(|l| l.object.counters(k) == 0)
            .or_else(|| self.objects.get(id).map(|o| o.counters(k) == 0))
            .unwrap_or(false)
    }

    /// Whether the object had any counter, as it last existed.
    fn had_any_counters(&self, id: ObjId) -> bool {
        self.lki
            .get(&id)
            .map(|l| l.object.counters.iter().any(|(_, n)| *n > 0))
            .or_else(|| {
                self.objects
                    .get(id)
                    .map(|o| o.counters.iter().any(|(_, n)| *n > 0))
            })
            .unwrap_or(false)
    }

    /// Whether `id` was a blocking creature as it left the battlefield
    /// (or is one now, if it hasn't left).
    fn was_blocking(&self, id: ObjId) -> bool {
        match self.lki.get(&id) {
            Some(l) => l.blocking,
            None => self
                .combat
                .as_ref()
                .is_some_and(|c| c.attackers.iter().any(|a| a.blockers.contains(&id))),
        }
    }

    fn had_counters(&self, id: ObjId, k: crate::card::CounterKind) -> bool {
        self.lki
            .get(&id)
            .map(|l| l.object.counters(k) > 0)
            .or_else(|| self.objects.get(id).map(|o| o.counters(k) > 0))
            .unwrap_or(false)
    }

    fn no_creatures(&self) -> bool {
        !self
            .battlefield
            .iter()
            .any(|id| self.is_creature_on_battlefield(*id))
    }

    /// Remove an object that ceases to exist (an ability leaving the stack).
    pub(super) fn remove_from_game(&mut self, id: ObjId) {
        if !self.trigger_others.is_empty() {
            self.trigger_others.retain(|(s, _)| *s != id);
        }
        if !self.divisions.is_empty() {
            self.divisions.retain(|(s, _)| *s != id);
        }
        if !self.x_values.is_empty() {
            self.x_values.retain(|(s, _)| *s != id);
        }
        self.remove_from_zone_list(id);
        // A copy of a card made in exile and not cast (CR 707.12) leaves
        // the cards an exile-reading static counts (`new_object`).
        if self
            .objects
            .remove(id)
            .is_some_and(|o| o.zone == Zone::Exile)
            && self.exile_static_sources > 0
        {
            self.cbump();
        } else {
            self.bump();
        }
        // CR 714.4: a Saga waits for its chapter abilities to leave the
        // stack, which changes nothing else a state-based action sees.
        if self.saga_count > 0 {
            self.sba_touch();
        }
    }
}

/// How many times a triggered ability triggers on `event`: once, but a
/// chapter ability once for each chapter number its lore counters reach
/// (CR 714.2c).
fn chapter_copies(trigger: &TriggerSpec, event: &Event) -> usize {
    match (trigger, event) {
        (TriggerSpec::Chapter(mask), Event::CountersAdded { n, before, .. }) => {
            chapters_crossed(*mask, *before, *n).count_ones() as usize
        }
        (
            TriggerSpec::CountersRemoved {
                one_or_more: false, ..
            },
            Event::CountersRemoved { n, .. },
        ) => *n as usize,
        // "Whenever a +1/+1 counter is put on this creature" (Fathom Mage):
        // once for each counter (the `Any` kind is the older wording of
        // "one or more counters").
        (TriggerSpec::Each(inner), Event::CountersAdded { n, .. })
            if matches!(&**inner, TriggerSpec::CountersPut { kind, .. }
                if *kind != crate::card::CounterKind::Any) =>
        {
            *n as usize
        }
        _ => 1,
    }
}

/// The chapter numbers in `mask` (bit `n` for chapter `n`) that `n` lore
/// counters put on a Saga with `before` of them reach (CR 714.2c): those
/// above `before` and at most `before + n`.
fn chapters_crossed(mask: u16, before: u32, n: u32) -> u16 {
    let bits = |k: u32| -> u16 {
        if k >= 15 {
            u16::MAX
        } else {
            (1u16 << (k + 1)) - 1
        }
    };
    mask & bits(before.saturating_add(n)) & !bits(before)
}
