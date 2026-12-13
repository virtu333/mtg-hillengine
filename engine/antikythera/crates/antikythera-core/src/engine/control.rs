//! Control-changing effects (CR 613.1b, layer 2). Control is not a
//! characteristic: it lives in `GameObject::controller`, which the rest of
//! the engine reads directly. `sync_control` derives it from the owner plus
//! every control-changing effect in timestamp order, and is run whenever
//! such an effect can have started or stopped applying: when one is
//! created, when "until end of turn" effects end, and before state-based
//! actions are checked (so an Aura entering or leaving, or Humility
//! removing Control Magic's ability, takes effect before anyone gets
//! priority).

use smallvec::SmallVec;

use crate::card::{AbilityDef, Modification};
use crate::event::Event;
use crate::ids::{ObjId, PlayerId, Timestamp};
use crate::state::{Affected, GameState, Zone};

impl GameState {
    /// Bring every permanent's controller in line with the control-changing
    /// effects in force. Does nothing on boards without any.
    pub(super) fn sync_control(&mut self) {
        if self.control_sources == 0 && self.control_effects == 0 && !self.control_dirty {
            return;
        }
        self.sync_control_slow();
    }

    #[inline(never)]
    #[allow(clippy::too_many_lines)] // the effects, then each permanent
    fn sync_control_slow(&mut self) {
        self.control_dirty = false;
        debug_assert_eq!(
            self.control_sources as usize,
            self.battlefield
                .iter()
                .filter(|id| self.flags_of(&self.objects[**id]).has_control_static())
                .count(),
            "control source count out of sync with the battlefield"
        );
        // Every control effect: when it started, what it applies to, who
        // gets control.
        let mut effects: Vec<(Timestamp, SmallVec<[ObjId; 2]>, PlayerId)> = Vec::new();
        for e in &self.effects {
            if !e.parts.contains(&Modification::Control) {
                continue;
            }
            // Spell effects lock their affected set when created (CR
            // 611.2c); a filter here would be a static ability's job.
            if let Affected::Objects(set) = &e.affected {
                effects.push((e.timestamp, set.clone(), e.controller));
            }
        }
        for id in &self.battlefield {
            let o = &self.objects[*id];
            if !self.flags_of(o).has_control_static() {
                continue;
            }
            // Read through current characteristics: an ability Humility
            // removed does not apply.
            let Some(c) = self.characteristics(*id) else {
                continue;
            };
            for a in &c.abilities {
                let AbilityDef::Static(sa) = self.pool.ability(*a) else {
                    continue;
                };
                if !sa.parts.contains(&Modification::Control) {
                    continue;
                }
                let targets: SmallVec<[ObjId; 2]> = if sa.affected.enchanted {
                    o.attached_to
                        .filter(|t| {
                            self.objects
                                .get(*t)
                                .is_some_and(|x| x.zone == Zone::Battlefield)
                        })
                        .into_iter()
                        .collect()
                } else {
                    self.battlefield
                        .iter()
                        .copied()
                        .filter(|t| {
                            let x = &self.objects[*t];
                            self.characteristics(*t).is_some_and(|tc| {
                                sa.affected.matches(
                                    *t,
                                    x.controller,
                                    &tc,
                                    Some(*id),
                                    Some(o.controller),
                                )
                            })
                        })
                        .collect()
                };
                effects.push((o.timestamp, targets, o.controller));
            }
        }
        effects.sort_by_key(|(t, _, _)| *t);
        // CR 110.2a: a permanent's controller is the player it entered
        // under, before control effects.
        if !self.entered_under.is_empty() {
            let objects = &self.objects;
            self.entered_under.retain(|(id, _)| {
                objects
                    .get(*id)
                    .is_some_and(|o| o.zone == Zone::Battlefield)
            });
        }
        let mut desired: Vec<(ObjId, PlayerId)> = self
            .battlefield
            .iter()
            .map(|id| {
                let base = self
                    .entered_under
                    .iter()
                    .find(|(e, _)| e == id)
                    .map_or(self.objects[*id].owner, |(_, p)| *p);
                (*id, base)
            })
            .collect();
        for (_, ids, controller) in &effects {
            for id in ids {
                if let Some(slot) = desired.iter_mut().find(|(d, _)| d == id) {
                    slot.1 = *controller;
                }
            }
        }
        for (id, to) in desired {
            let o = &mut self.objects[id];
            if o.controller == to {
                continue;
            }
            let from = o.controller;
            o.controller = to;
            // CR 302.6: not controlled continuously since the new
            // controller's turn began.
            o.controlled_since_turn_start = false;
            // CR 506.4: a permanent that changes control leaves combat.
            self.remove_from_combat(id);
            // "You control" filters read the controller.
            self.cbump();
            self.emit(Event::ControlChanged { obj: id, from, to });
            if !self.linked_exiles.is_empty() {
                self.grant_exile_looks(id, to);
            }
        }
    }

    /// CR 506.4: remove a creature from combat. An attacker it was blocking
    /// stays blocked (CR 509.1h).
    pub(super) fn remove_from_combat(&mut self, id: ObjId) {
        let Some(c) = self.combat.as_mut() else {
            return;
        };
        // It and its blockers still attacked or blocked this combat.
        if let Some(i) = c.attackers.iter().position(|a| a.id == id) {
            let a = c.attackers.remove(i);
            c.left.push(id);
            c.left.extend(a.blockers.iter().copied());
            c.left_attackers.push(a);
        } else if c.attackers.iter().any(|a| a.blockers.contains(&id)) {
            c.left.push(id);
        }
        for a in &mut c.attackers {
            a.blockers.retain(|b| *b != id);
        }
        // Filters on attacking and blocking creatures see the change (a
        // regenerated attacker is no longer attacking).
        self.combat_bump();
    }
}
