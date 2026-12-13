//! Canonical DSL text for a syntax tree: what `parse` accepts, laid out one
//! statement per line. `parse(format(card))` compiles to the same
//! definition as `card`.

use std::fmt::Write as _;

use antikythera_core::card::{
    CounterKind, Keyword, Num, PtValue, Relation, Replacement as Outcome, RuleKind, Supertype, Who,
};
use antikythera_core::mana::Mana;
use antikythera_core::turn::Step;

use crate::ast::{
    Ability, Affects, Card, ChoiceKind, Cost, CostItem, DamageWording, Effect, Filter, Join, Kind,
    Mod, Recipient, Replaces, Restrict, SacCost, Sentence, StaticCond, Target, Trigger, TriggerObj,
};
use crate::render::{basic_land_name, color_name, keyword_name, target_phrase};

pub fn format(card: &Card) -> String {
    let outer = COUNTS.with(|c| c.replace(card.counts.clone()));
    // `this spell` on an instant or sorcery (`Recipient::SourceNamed`).
    let own = if card.types.iter().any(|t| {
        matches!(
            t,
            antikythera_core::card::CardType::Instant | antikythera_core::card::CardType::Sorcery
        )
    }) {
        "spell".to_string()
    } else {
        crate::render::self_noun(card)
    };
    let noun = NOUN.with(|n| n.replace(own));
    let out = format_inner(card);
    COUNTS.with(|c| c.replace(outer));
    NOUN.with(|n| n.replace(noun));
    out
}

#[allow(clippy::too_many_lines)] // one line per header field
fn format_inner(card: &Card) -> String {
    let mut out = String::new();
    let kind = match card.kind {
        Kind::Card => "card",
        Kind::Token => "token",
        Kind::Emblem => "emblem",
    };
    let _ = writeln!(out, "{kind} {:?} {{", card.name);
    if let Some(n) = &card.display_name {
        let _ = writeln!(out, "  name {n:?}");
    }
    if let Some(id) = &card.oracle_id {
        let _ = writeln!(out, "  oracle_id {id}");
    }
    match card.layout {
        antikythera_core::card::Layout::Normal => {}
        antikythera_core::card::Layout::ModalDfc => {
            let _ = writeln!(out, "  layout modal_dfc");
        }
        l => {
            let _ = writeln!(out, "  layout {}", format!("{l:?}").to_lowercase());
        }
    }
    let cost = card.cost.to_string();
    if !cost.is_empty() {
        let _ = writeln!(out, "  cost {cost}");
    }
    let mut type_line: Vec<String> = card
        .supertypes
        .iter()
        .map(|s| format!("{s:?}"))
        .chain(card.types.iter().map(|t| format!("{t:?}")))
        .collect();
    if !card.subtypes.is_empty() {
        type_line.push("—".to_string());
        type_line.extend(card.subtypes.iter().cloned());
    }
    if !type_line.is_empty() {
        let _ = writeln!(out, "  type {}", type_line.join(" "));
    }
    if let Some((p, t)) = card.pt {
        let _ = writeln!(out, "  pt {p}/{t}");
    }
    if let Some(n) = card.loyalty {
        let _ = writeln!(out, "  loyalty {n}");
    }
    if let Some(n) = card.defense {
        let _ = writeln!(out, "  defense {n}");
    }
    if let Some(colors) = &card.color_indicator {
        let names: Vec<&str> = colors.iter().map(|c| color_name(*c)).collect();
        let _ = writeln!(out, "  color {}", names.join(" "));
    }
    if !card.keywords.is_empty() {
        let _ = writeln!(out, "  keywords {}", keywords(&card.keywords));
    }
    if let Some(c) = &card.additional {
        let _ = writeln!(out, "  additional cost {}", cost_text(c));
    }
    if let Some(c) = &card.additional_or {
        let _ = writeln!(out, "  additional cost or {}", cost_text(c));
    }
    if let Some(c) = &card.optional_cost {
        let _ = writeln!(out, "  additional cost may {}", cost_text(c));
    }
    if let Some((f, n)) = &card.hand_exile_less {
        let _ = writeln!(
            out,
            "  additional cost may exile any number {} cards from hand less {{{n}}} each",
            filter(f)
        );
    }
    if let Some(a) = &card.alt_cost {
        let mut text = cost_text(&a.cost);
        if a.count > 1 {
            // `{W}, tap 4 untapped creature ...` (Sephara, Sky's Blade).
            let verb = match a.cost.chosen {
                antikythera_core::card::ChosenCost::Tap => "tap ",
                antikythera_core::card::ChosenCost::Return => "return ",
                _ => "sacrifice ",
            };
            text = text.replacen(verb, &format!("{verb}{} ", a.count), 1);
        }
        if a.others_gain > 0 {
            let gain = format!("each other player gains {} life", a.others_gain);
            text = if text.is_empty() {
                gain
            } else {
                format!("{gain}, {text}")
            };
        }
        let late = if a.cond_late { " late" } else { "" };
        let label = a
            .label
            .as_ref()
            .map(|l| format!("label {l:?} "))
            .unwrap_or_default();
        let _ = writeln!(out, "  {label}alternative cost {text}{late}");
    }
    if let Some(c) = &card.flash_if {
        let how = if card.flash_if_may && card.flash_if_named && card.flash_if_long {
            "first as long as"
        } else if card.flash_if_may && card.flash_if_named {
            "first if"
        } else if card.flash_if_may {
            "if"
        } else if card.flash_if_named {
            "named as long as"
        } else {
            "as long as"
        };
        let label = card
            .flash_label
            .as_ref()
            .map_or_else(String::new, |l| format!("label {l:?} "));
        let _ = writeln!(out, "  {label}flash {how} {}", static_cond(c));
    }
    if let Some((ks, c)) = &card.keywords_if {
        let label = card
            .keywords_if_label
            .as_ref()
            .map_or_else(String::new, |l| format!("label {l:?} "));
        let ks: Vec<String> = ks.iter().map(|k| keywords(&[*k])).collect();
        let cond = if *c == StaticCond::Kicked {
            "if kicked".to_string()
        } else {
            format!("as long as {}", static_cond(c))
        };
        let _ = writeln!(out, "  {label}spell has {} {cond}", ks.join(" and "));
    }
    if card.flash_cleanup {
        let _ = writeln!(out, "  flash with cleanup sacrifice");
    }
    if card.opponent_discard_enters {
        let _ = writeln!(
            out,
            "  discarded by opponent enters{}",
            if card.opponent_discard_counters > 0 {
                format!(
                    " with {} +1/+1 counter{}",
                    card.opponent_discard_counters,
                    if card.opponent_discard_counters == 1 {
                        ""
                    } else {
                        "s"
                    }
                )
            } else {
                String::new()
            }
        );
    }
    if let Some(n) = &card.short_name {
        let _ = writeln!(out, "  short_name {n:?}");
    }
    if let Some(n) = &card.self_noun {
        let _ = writeln!(out, "  noun {n}");
    }
    match card.pronoun {
        Some(crate::ast::Pronoun::He) => {
            let _ = writeln!(out, "  pronoun he");
        }
        Some(crate::ast::Pronoun::She) => {
            let _ = writeln!(out, "  pronoun she");
        }
        Some(crate::ast::Pronoun::They) => {
            let _ = writeln!(out, "  pronoun they");
        }
        None => {}
    }
    if let Some(c) = &card.cast_only {
        let early = matches!(c, StaticCond::Not(a) if **a == StaticCond::EarlyTurn);
        let c = static_cond(c);
        let pre = card
            .cast_only_label
            .as_ref()
            .map_or_else(String::new, |l| format!("label {l:?} "));
        if early {
            let _ = writeln!(out, "  {pre}cast only not early turn");
        } else if card.cast_only_cant {
            let _ = writeln!(out, "  {pre}cast only unless {c}");
        } else if c.starts_with("during") || c.starts_with("before") {
            let _ = writeln!(out, "  {pre}cast only {c}");
        } else {
            let _ = writeln!(out, "  {pre}cast only if {c}");
        }
    }
    if let Some(k) = &card.kicker {
        match &card.kicker2 {
            Some(k2) => {
                let _ = writeln!(out, "  kicker {k} and {k2}");
            }
            None => {
                let _ = writeln!(out, "  kicker {k}");
            }
        }
    }
    if let Some(c) = &card.kicker_cost {
        let _ = writeln!(out, "  kicker {}", cost_text(c));
    }
    if let Some(c) = &card.flashback {
        let _ = writeln!(out, "  flashback {}", cost_text(c));
    }
    if let Some(n) = &card.graveyard_alias {
        let _ = writeln!(out, "  counts as named {n:?} in graveyard");
    }
    if card.exile_cast {
        let first = if card.exile_cast_first { " first" } else { "" };
        let _ = writeln!(out, "  cast from exile{first}");
    }
    if let Some(g) = &card.graveyard_cast {
        let mut line = "  cast from graveyard".to_string();
        if g.lead {
            line.push_str(" first");
        }
        if g.max_speed {
            line.push_str(" at max speed");
        } else if let Some(c) = &g.cond {
            let _ = write!(
                line,
                " {} {}",
                if g.as_long_as { "while" } else { "if" },
                static_cond(c)
            );
        }
        if let Some((per, times)) = g.more {
            let _ = write!(line, " more {{{per}}} {}", num(times));
        }
        if let Some(m) = &g.mana {
            let _ = write!(line, " for {m}");
        } else if let Some(c) = &g.extra {
            let _ = write!(line, " with {}", cost_text(c));
        }
        if g.counter {
            line.push_str(" enters with counter");
        }
        if g.exile {
            line.push_str(" exile instead");
        }
        let _ = writeln!(out, "{line}");
    }
    for a in &card.abilities {
        ability(&mut out, a, "  ", &card.groups);
    }
    for (head, x) in [
        ("except", card.except.as_ref()),
        ("except alt", card.except_alt.as_ref()),
    ]
    .into_iter()
    .filter_map(|(h, x)| x.map(|x| (h, x)))
    {
        let _ = writeln!(out, "  {head} {{");
        if x.the_token {
            out.push_str("    the token\n");
        }
        if x.and_is {
            out.push_str("    and is\n");
        }
        if x.own_name {
            out.push_str("    named this\n");
        }
        if x.creature_noun {
            out.push_str("    noun creature\n");
        }
        if x.permanent_noun {
            out.push_str("    noun permanent\n");
        }
        if x.token_noun {
            out.push_str("    noun token\n");
        }
        if x.pt_apart {
            out.push_str("    pt apart\n");
        }
        if x.keywords_with {
            out.push_str("    keywords with\n");
        }
        if x.if_legendary {
            out.push_str("    if legendary\n");
        }
        if x.not_legendary && x.its_not {
            out.push_str("    its not legendary\n");
        } else if x.not_legendary {
            out.push_str("    not legendary\n");
        }
        if x.legendary && x.legendary_addition {
            out.push_str("    legendary addition\n");
        } else if x.legendary {
            out.push_str("    legendary\n");
        }
        if x.exactly {
            out.push_str("    exactly\n");
        }
        if x.creature_types {
            out.push_str("    creature types\n");
        }
        if let Some((p, t)) = x.pt {
            let _ = writeln!(out, "    pt {p}/{t}");
        }
        if !x.colors.is_empty() {
            let cs: Vec<&str> = x
                .colors
                .iter()
                .map(|c| crate::render::color_name(*c))
                .collect();
            let _ = writeln!(out, "    colors {}", cs.join(" "));
        }
        if !x.types.is_empty() {
            let ts: Vec<String> = x.types.iter().map(|t| format!("{t:?}")).collect();
            let _ = writeln!(out, "    types {}", ts.join(" "));
        }
        if !x.subtypes.is_empty() {
            let _ = writeln!(out, "    subtypes {}", x.subtypes.join(" "));
        }
        if !x.keywords.is_empty() {
            let _ = writeln!(out, "    keywords {}", keywords(&x.keywords));
        }
        for a in &x.abilities {
            ability(&mut out, a, "    ", &card.groups);
        }
        out.push_str("  }\n");
    }
    if let Some(m) = &card.mismatch {
        let _ = writeln!(out, "  oracle_mismatch \"{m}\"");
    }
    for face in &card.faces {
        let text = format(face);
        for (i, line) in text.lines().enumerate() {
            if i == 0 {
                let _ = writeln!(out, "  face \"{}\" {{", face.name);
            } else {
                let _ = writeln!(out, "  {line}");
            }
        }
    }
    out.push_str("}\n");
    out
}

fn keywords(ks: &[Keyword]) -> String {
    ks.iter()
        .map(|k| keyword_name(*k))
        .collect::<Vec<_>>()
        .join(", ")
}

struct Fmt {
    mentioned: Vec<bool>,
    groups: Vec<Filter>,
}

impl Fmt {
    #[allow(clippy::too_many_lines)] // one arm per recipient kind
    fn recipient(&mut self, r: Recipient, targets: &[Target]) -> String {
        match r {
            Recipient::Target(i) => {
                if self.mentioned[i] {
                    format!("target {}", i + 1)
                } else {
                    self.mentioned[i] = true;
                    let up_to = matches!(targets[i], Target::UpTo(_));
                    // `1 to 2 target creature`, `any number of targets`.
                    if let Target::Many {
                        min,
                        max,
                        total,
                        different,
                        each_type,
                        each_color,
                        ..
                    } = &targets[i]
                    {
                        // `up to 1 target ... per card type`.
                        let prefix = if *each_type || *each_color {
                            "up to 1".to_string()
                        } else {
                            many_prefix(*min, *max)
                        };
                        if let Target::Spec(antikythera_core::card::TargetSpec::Any) =
                            targets[i].base()
                        {
                            return format!("{prefix} targets");
                        }
                        let mut inner = targets.to_vec();
                        inner[i] = targets[i].base().clone();
                        let mut f = Fmt {
                            mentioned: vec![false; inner.len()],
                            groups: self.groups.clone(),
                        };
                        // `... with total mana value 3 or less`.
                        let mut total = total.map_or(String::new(), |n| {
                            format!(" with total mana value {} or less", num(n))
                        });
                        if *different {
                            total.push_str(" with different names");
                        }
                        if *each_type {
                            total.push_str(" per card type");
                        }
                        if *each_color {
                            total.push_str(" per color");
                        }
                        return format!(
                            "{prefix} {}{total}",
                            f.recipient(Recipient::Target(i), &inner)
                        );
                    }
                    let phrase = match targets[i].base() {
                        Target::Spec(s) => target_phrase(*s),
                        Target::CreatureOfSubtype(sub) => format!("target {sub} creature"),
                        // "target other creature you control" would read as
                        // "target other creature" and a stray "you control".
                        Target::Filter(f)
                            if f.relation == Relation::Other
                                && f.who.is_some()
                                && !f.other_than_this =>
                        {
                            let mut g = f.clone();
                            crate::format::relation_any(&mut g);
                            format!("another target {}", filter(&g))
                        }
                        // `target of chosen type creature you control`
                        // (Mirror of the Forebears): a target's "of chosen
                        // type" reads before the noun; after "you control"
                        // the target ends at the noun.
                        Target::Filter(f)
                            if f.who.is_some()
                                && !f.status.not_chosen
                                && f.or.is_none()
                                && matches!(f.chosen, Some(crate::ast::OfChosen::ChosenType)) =>
                        {
                            let g = Filter {
                                chosen: None,
                                ..f.clone()
                            };
                            format!("target of chosen type {}", filter(&g))
                        }
                        Target::Filter(f) => format!("target {}", filter(f)),
                        Target::Spell(f) => spell_target(f),
                        Target::SpellOr(f) => format!("target spell or {}", filter(f)),
                        Target::OrSpell(f) if f.relation == Relation::Other => {
                            let mut g = f.clone();
                            crate::format::relation_any(&mut g);
                            format!("another target {} or spell", filter(&g))
                        }
                        Target::OrSpell(f) => format!("target {} or spell", filter(f)),
                        Target::PermanentOrGraveyard(f) if f.relation == Relation::Other => {
                            let mut g = f.clone();
                            crate::format::relation_any(&mut g);
                            format!("another target battlefield or graveyard {}", filter(&g))
                        }
                        Target::PermanentOrGraveyard(f) => {
                            format!("target battlefield or graveyard {}", filter(f))
                        }
                        Target::GraveyardOrExile { grave, exile } => format!(
                            "{} or {}",
                            graveyard_target(grave, Who::You, false),
                            exile_target(exile, Who::You, false).replacen("target ", "", 1)
                        ),
                        Target::PermanentOrSuspended(f) => {
                            format!("target suspended card or {}", filter(f))
                        }
                        Target::GraveyardCard {
                            filter: f,
                            who,
                            graveyards,
                        } if f.relation == Relation::Other => {
                            let mut g = f.clone();
                            crate::format::relation_any(&mut g);
                            format!("another {}", graveyard_target(&g, *who, *graveyards))
                        }
                        Target::GraveyardCard {
                            filter: f,
                            who,
                            graveyards,
                        } => graveyard_target(f, *who, *graveyards),
                        Target::ExileCard {
                            filter: f,
                            who,
                            linked,
                        } => exile_target(f, *who, *linked),
                        Target::UpTo(_) | Target::Random(_) | Target::Many { .. } => {
                            unreachable!("base")
                        }
                    };
                    if up_to {
                        format!("up to 1 {phrase}")
                    } else if matches!(targets[i], Target::Random(_)) {
                        format!("{phrase} at random")
                    } else {
                        phrase
                    }
                }
            }
            Recipient::ThatTarget(i) => {
                self.mentioned[i] = true;
                format!("that target {}", i + 1)
            }
            Recipient::TheTarget(i) => {
                self.mentioned[i] = true;
                format!("the target {}", i + 1)
            }
            Recipient::OtherTarget(i) => {
                self.mentioned[i] = true;
                format!("the other target {}", i + 1)
            }
            Recipient::ChosenTarget(i) => {
                self.mentioned[i] = true;
                format!("the chosen target {}", i + 1)
            }
            Recipient::TheTargetFull(i, chosen) => {
                self.mentioned[i] = true;
                format!(
                    "the {}full target {}",
                    if chosen { "chosen " } else { "" },
                    i + 1
                )
            }
            Recipient::ChosenTargets(..) => "the chosen targets".to_string(),
            Recipient::EachChosenTargets(..) => "each chosen targets".to_string(),
            // "up to 2 target creature": declares them together.
            Recipient::Targets(a, n) if self.mentioned[a] => {
                format!("targets {} to {}", a + 1, a + n)
            }
            // "up to 1 target artifact card ... and up to 1 target land
            // card ...": different kinds, one at a time (Relive the Past).
            Recipient::Targets(a, n)
                if targets
                    .get(a..a + n)
                    .is_some_and(|ts| ts.iter().any(|t| *t != ts[0])) =>
            {
                let each: Vec<String> = (a..a + n)
                    .map(|i| self.recipient(Recipient::Target(i), targets))
                    .collect();
                each.join(" and ")
            }
            Recipient::Targets(a, n) => {
                let first = self.recipient(Recipient::Target(a), targets);
                for m in &mut self.mentioned[a..a + n] {
                    *m = true;
                }
                match first.strip_prefix("up to 1 ") {
                    // "for each player, ... up to 1 target creature that
                    // player controls": one per player.
                    Some(_) if first.ends_with(" that player controls") => first,
                    Some(rest) => format!("up to {n} {rest}"),
                    // `2 another target creature`: "two other target
                    // creatures" (Betrayal at the Vault).
                    None if first.starts_with("target ")
                        || first.starts_with("another target ") =>
                    {
                        format!("{n} {first}")
                    }
                    None => first,
                }
            }
            Recipient::You => "you".to_string(),
            Recipient::YouAndTarget(a) => {
                format!("you and {}", self.recipient(Recipient::Target(a), targets))
            }
            Recipient::SourceAndTarget(a) => {
                format!("this and {}", self.recipient(Recipient::Target(a), targets))
            }
            Recipient::SourceAnd(g) => {
                format!("this and {}", self.recipient(Recipient::Group(g), targets))
            }
            Recipient::EachOpponent => "each opponent".to_string(),
            Recipient::EachOtherPlayer => "each other player".to_string(),
            Recipient::EachOfYourOpponents => "each of your opponents".to_string(),
            Recipient::AnOpponent => "an opponent".to_string(),
            Recipient::AnotherPlayer => "another player".to_string(),
            Recipient::Source => "this".to_string(),
            // The parser takes only its own list of nouns here; the
            // renderer prints the card's own ("this Spacecraft") whatever
            // is written.
            Recipient::SourceNamed => NOUN.with(|n| {
                let n = n.borrow();
                if crate::parse::SELF_NOUNS.contains(&n.as_str()) || *n == "spell" {
                    format!("this {n}")
                } else {
                    "this permanent".to_string()
                }
            }),
            Recipient::SourceCard => "this card".to_string(),
            Recipient::TriggeringObject | Recipient::SameThat => "that creature".to_string(),
            Recipient::TheTriggeringObject => "the creature".to_string(),
            Recipient::TriggeringOneOfThem => "one of them".to_string(),
            Recipient::TriggeringOneOfOthers => "one of the other creatures".to_string(),
            Recipient::TriggeringCard => "triggering card".to_string(),
            Recipient::TriggeringController { that: true } => {
                "controller of that creature".to_string()
            }
            Recipient::TheTriggeringController => "controller of the creature".to_string(),
            Recipient::TriggeringPlayer
            | Recipient::ThatOwner(_)
            | Recipient::ThatController(_) => "that player".to_string(),
            Recipient::ThatOpponent(_) => "that opponent".to_string(),
            Recipient::TriggeringThey => "they".to_string(),
            Recipient::DefendingPlayer => "defending player".to_string(),
            Recipient::AttackingPlayer => "attacking player".to_string(),
            Recipient::DefendingPlayerWord => "that defending player".to_string(),
            Recipient::ControllerOf(_) | Recipient::TriggeringController { that: false } => {
                "its controller".to_string()
            }
            Recipient::ThatControllerOf(i) => format!("controller of that target {}", i + 1),
            Recipient::TargetController(i) => format!(
                "controller of {}",
                self.recipient(Recipient::Target(i), targets)
            ),
            Recipient::TheControllerOf(i) => format!("controller of the target {}", i + 1),
            Recipient::OwnerOf(_) => "its owner".to_string(),
            Recipient::SourceOwner => "owner of this".to_string(),
            Recipient::EachCreature => "each creature".to_string(),
            Recipient::Attached => "attached".to_string(),
            Recipient::AttachedController => "controller of enchanted".to_string(),
            Recipient::AttachedOwner => "owner of enchanted".to_string(),
            Recipient::ChosenPlayer => "chosen player".to_string(),
            Recipient::ChosenLinked => "the chosen creature".to_string(),
            Recipient::BlockingIt => "each creature blocking it".to_string(),
            Recipient::Convoked => "each creature that convoked it".to_string(),
            Recipient::ExiledCard => "exiled card".to_string(),
            Recipient::ExiledCardOwner => "exiled card owner".to_string(),
            Recipient::ExiledCards => "exiled cards".to_string(),
            Recipient::Granter => "granter".to_string(),
            Recipient::GranterIt => "granter as it".to_string(),
            Recipient::GranterController => "controller of granter".to_string(),
            Recipient::SourceController => "controller of this".to_string(),
            Recipient::OthersThanTriggeringPlayer => "each other than that player".to_string(),
            Recipient::TriggeringPlayersOpponents => "each opponent of that player".to_string(),
            Recipient::ThoseCards(..) | Recipient::SameCards => "those cards".to_string(),
            Recipient::SameCreatures | Recipient::CreatedCreatures => "those creatures".to_string(),
            Recipient::EachExiledThisWay(_, _, false) => "each card exiled this way".to_string(),
            Recipient::EachExiledThisWay(_, _, true) => {
                "each creature card exiled this way".to_string()
            }
            Recipient::SameExiledCards => "the exiled cards".to_string(),
            Recipient::SameExiledCard => "the exiled card".to_string(),
            Recipient::ThoseTargets(..) => "those targets".to_string(),
            Recipient::RandomTarget(..) => "one of them at random".to_string(),
            Recipient::ThoseTargetsWhere(_, g)
                if self
                    .groups
                    .get(usize::from(g))
                    .is_some_and(|f| !those_you_dont_control(f)) =>
            {
                let f = self.groups[usize::from(g)].clone();
                format!("those targets that are {}", filter(&f))
            }
            Recipient::ThoseTargetsWhere(..) => "those targets you don't control".to_string(),
            Recipient::Those(t) => those_word(t).to_string(),
            Recipient::EachPlayer => "each player".to_string(),
            Recipient::EachCreatureYouControl => "each creature you control".to_string(),
            Recipient::EachPermanentYouControl => "each permanent you control".to_string(),
            Recipient::SameObject | Recipient::SourceIt => "it".to_string(),
            // `triggering it`: the triggering object even after a target
            // ("attach any number of target Equipment you control to it").
            Recipient::TriggeringIt => "triggering it".to_string(),
            Recipient::CreatedObject | Recipient::SameToken => "that token".to_string(),
            Recipient::SameTheToken => "the token".to_string(),
            Recipient::CreatedThat => "that created creature".to_string(),
            Recipient::CreatedThatToken => "that created token".to_string(),
            Recipient::CreatedThatLand => "that created land".to_string(),
            Recipient::CreatedThatCard => "that created card".to_string(),
            Recipient::CreatedThatNonland => "that created nonland card".to_string(),
            Recipient::CreatedIt => "that created it".to_string(),
            Recipient::CreatedExiledCard => "that exiled card".to_string(),
            Recipient::Blighted => "blighted creature".to_string(),
            Recipient::ACardExiledWith => "a card exiled with this".to_string(),
            Recipient::SameCard => "that card".to_string(),
            Recipient::SameThem => "them".to_string(),
            Recipient::CreatedTokens | Recipient::SameTokens => "those tokens".to_string(),
            Recipient::PutLands | Recipient::SameLands => "those lands".to_string(),
            Recipient::TappedToPay => "the creature tapped to pay".to_string(),
            Recipient::CreatedThem => "each of them".to_string(),
            Recipient::CreatedThose => "those copies".to_string(),
            Recipient::Manifested => "manifested creature".to_string(),
            // `all`, not `each`: "each creature you control" is the
            // built-in recipient, which prints differently.
            // `all` prints with the filter.
            // `target creature and all other creature with same name as
            // target 1`.
            Recipient::AttachedAnd(i) => {
                let group = self.recipient(Recipient::Group(i), targets);
                format!("enchanted creature and {group}")
            }
            Recipient::YouAnd(i) => {
                let group = self.recipient(Recipient::Group(i), targets);
                format!("you and {group}")
            }
            Recipient::TargetAnd(t, i) => {
                let first = self.recipient(Recipient::Target(t), targets);
                let group = self.recipient(Recipient::Group(i), targets);
                // `... from your graveyard and all other card with same
                // name as target 1`.
                if matches!(
                    targets[t].base(),
                    Target::Spec(antikythera_core::card::TargetSpec::CreatureCardInYourGraveyard)
                        | Target::GraveyardCard { .. }
                ) {
                    let rest = group.strip_prefix("all other").unwrap_or(&group);
                    return format!("{first} and all other card{rest}");
                }
                format!("{first} and {group}")
            }
            Recipient::DamagedThisWay => "creature dealt damage this way".to_string(),
            Recipient::DamagedThisWayEach => "each creature dealt damage this way".to_string(),
            Recipient::DamagedThisWayPlural => "creatures dealt damage this way".to_string(),
            Recipient::TriggerSpellCreatures => "those targeted creatures".to_string(),
            Recipient::TheChosenCreatures => "the chosen creatures".to_string(),
            Recipient::Rest => "the rest".to_string(),
            Recipient::Declined(d) => format!(
                "each {} who {}",
                if d.player { "player" } else { "opponent" },
                match (d.tense, d.tail) {
                    (crate::ast::DeclinedTense::Didnt, true) => "didn't sacrifice or discard",
                    (crate::ast::DeclinedTense::Does, true) => "discarded",
                    _ => d.verb(),
                }
            ),
            Recipient::MostControl(i) => match self.groups.get(usize::from(i)) {
                Some(f) => format!("each player who controls most {}", filter(f)),
                None => "each player".to_string(),
            },
            Recipient::WithoutMaxSpeed => "each player who doesn't have max speed".to_string(),
            Recipient::OpponentsStack => {
                "all spells and abilities your opponents control".to_string()
            }
            Recipient::OtherSpells => "all other spells".to_string(),
            Recipient::StackAbilities => "all abilities".to_string(),
            Recipient::CounteredSources(i) => {
                let f = self.groups.get(usize::from(i)).cloned().unwrap_or_default();
                format!("countered source {}", filter(&f))
            }
            Recipient::PlayersWhere { opponents, test } => {
                let who = if opponents {
                    "each opponent"
                } else {
                    "each player"
                };
                match test {
                    antikythera_core::card::PlayerTest::Controls(i) => {
                        let f = self.groups.get(usize::from(i)).cloned().unwrap_or_default();
                        format!("{who} who controls {}", filter(&f))
                    }
                    antikythera_core::card::PlayerTest::PoisonAtLeast(n) => {
                        format!("{who} with poison {n}")
                    }
                    antikythera_core::card::PlayerTest::LifeExactly(n) => {
                        format!("{who} with life exactly {n}")
                    }
                    antikythera_core::card::PlayerTest::DidntDiscard(i) => {
                        let f = self.groups.get(usize::from(i)).cloned().unwrap_or_default();
                        format!("{who} who didn't discard {} card this way", filter(&f))
                    }
                }
            }
            Recipient::OpponentsWithout(i) => match self.groups.get(usize::from(i)) {
                Some(f) => format!("each opponent who doesn't control {}", filter(f)),
                None => "each opponent".to_string(),
            },
            Recipient::BatchKept => "the batch".to_string(),
            Recipient::Batch(i) => {
                let f = self.groups.get(usize::from(i)).cloned().unwrap_or_default();
                format!("each entering {}", filter(&f))
            }
            Recipient::ExiledWith(i) => {
                let f = self.groups.get(usize::from(i)).cloned().unwrap_or_default();
                let all = f.all;
                let it = f.exiled_it;
                let g = Filter {
                    all: false,
                    all_word: false,
                    each: false,
                    exiled_it: false,
                    ..f
                };
                let noun = if g == Filter::default() {
                    "card".to_string()
                } else {
                    format!("{} card", card_filter_words(&g))
                };
                format!(
                    "{} {noun} exiled with {}",
                    if all { "all" } else { "each" },
                    if it { "it" } else { "this" }
                )
            }
            Recipient::OneExiledWith(i, it) => {
                let mut f = self.groups.get(usize::from(i)).cloned().unwrap_or_default();
                // `1 card you own exiled with this` (Endless Horizons).
                let own = std::mem::take(&mut f.status.you_own);
                let noun = if f == Filter::default() {
                    "card".to_string()
                } else {
                    format!("{} card", filter(&f))
                };
                let noun = if own { format!("{noun} you own") } else { noun };
                match it {
                    crate::ast::ExiledWord::This => format!("1 {noun} exiled with this"),
                    crate::ast::ExiledWord::It => format!("1 {noun} exiled with it"),
                    crate::ast::ExiledWord::Craft => format!("1 {noun} used to craft"),
                }
            }
            Recipient::RandomExiledWith(i) => {
                let f = self.groups.get(usize::from(i)).cloned().unwrap_or_default();
                let noun = if f == Filter::default() {
                    "card".to_string()
                } else {
                    format!("{} card", filter(&f))
                };
                format!("1 {noun} exiled with this at random")
            }
            Recipient::RandomOf(i) => match self.groups.get(usize::from(i)) {
                Some(f) => format!("random {}", filter(f)),
                None => "random permanent".to_string(),
            },
            Recipient::ChosenOf(i) => match self.groups.get(usize::from(i)) {
                Some(f) => format!("chosen {}", filter(f)),
                None => "chosen permanent".to_string(),
            },
            Recipient::GroupExceptTarget(t, i) => format!(
                "{} except target {}",
                self.recipient(Recipient::Group(i), targets),
                t + 1
            ),
            Recipient::ChosenOne(i) => match self.groups.get(usize::from(i)) {
                Some(f) => format!("1 chosen {}", filter(f)),
                None => "1 chosen permanent".to_string(),
            },
            Recipient::Group(i) => {
                let text = match self.groups.get(usize::from(i)) {
                    Some(f) if f.those => "those creatures".to_string(),
                    Some(f) if f.all => filter(f),
                    Some(f) if f.each => format!(
                        "each single {}",
                        filter(&Filter {
                            each: false,
                            ..f.clone()
                        })
                    ),
                    Some(f) => format!("each {}", filter(f)),
                    None => "each permanent".to_string(),
                };
                // `all Aura attached to target creature`: the target is
                // declared inside the group's filter.
                let attached = self.groups.get(usize::from(i)).and_then(|f| f.attached_to);
                match attached {
                    Some(crate::ast::AttachedRef::Target(n)) if !self.mentioned[n] => {
                        let declared = self.recipient(Recipient::Target(n), targets);
                        text.replace(
                            &format!("attached to target {}", n + 1),
                            &format!("attached to {declared}"),
                        )
                    }
                    _ => text,
                }
            }
        }
    }

    fn recipients(&mut self, rs: &[Recipient], targets: &[Target]) -> String {
        // "for each player, destroy up to 1 target creature that player
        // controls": the second target is the first's twin, written once.
        let twin = |k: usize| match (rs[k], k.checked_sub(1).map(|j| rs[j])) {
            (Recipient::Target(i), Some(Recipient::Target(p))) => {
                p + 1 == i
                    && matches!(targets.get(i).map(Target::base),
                        Some(Target::Filter(f)) if f.per_player)
            }
            _ => false,
        };
        let keep: Vec<Recipient> = (0..rs.len())
            .filter(|k| {
                if twin(*k) {
                    if let Recipient::Target(i) = rs[*k] {
                        self.mentioned[i] = true;
                    }
                    false
                } else {
                    true
                }
            })
            .map(|k| rs[k])
            .collect();
        // "deals 6 damage to each of up to six targets" (`up to 6 target
        // any`, Chandra, the Firebrand): the targets the count declared,
        // written once as they were.
        if let [Recipient::Target(first), ..] = keep.as_slice()
            && keep.len() > 1
            && keep
                .iter()
                .enumerate()
                .all(|(k, r)| *r == Recipient::Target(first + k))
            && !self.mentioned[*first..*first + keep.len()]
                .iter()
                .any(|m| *m)
            && targets.get(*first..*first + keep.len()).is_some_and(|ts| {
                matches!(ts[0], Target::UpTo(_)) && ts.iter().all(|t| *t == ts[0])
            })
        {
            let n = keep.len();
            let s = self.recipient(Recipient::Targets(*first, n), targets);
            // "any target" is written `target any` after a count.
            return s.replace(
                &format!("up to {n} any target"),
                &format!("up to {n} target any"),
            );
        }
        keep.iter()
            .map(|r| self.recipient(*r, targets))
            .collect::<Vec<_>>()
            .join(" and ")
    }

    fn affects(&mut self, a: &Affects, targets: &[Target]) -> String {
        match a {
            Affects::Any => "any".to_string(),
            Affects::This => "this".to_string(),
            Affects::You => "you".to_string(),
            Affects::Players(Who::Opponents) => "each opponent".to_string(),
            Affects::Players(_) => "each player".to_string(),
            // A damage source written with its article (`a Wizard you
            // control`).
            Affects::Objects(f) if f.article => format!("a {}", filter(f)),
            Affects::Objects(f) => filter(f),
            Affects::YouAnd(f) => format!("you and {}", filter(f)),
            Affects::YouAndOr(f) => format!("you andor {}", filter(f)),
            Affects::YouOr(f) => format!("you or {}", filter(f)),
            Affects::OpponentsAnd(f) => format!("opponent and {}", filter(f)),
            Affects::Target(i) => self.recipient(Recipient::Target(*i), targets),
            Affects::ThatTarget(i) => self.recipient(Recipient::ThatTarget(*i), targets),
            Affects::Targets(a, n) => self.recipient(Recipient::Targets(*a, *n), targets),
            Affects::OtherThanTarget(f, i) => format!(
                "{} except {}",
                filter(f),
                self.recipient(Recipient::Target(*i), targets)
            ),
            Affects::Chosen(f) => {
                let f = filter(f);
                if f == "permanent" {
                    "chosen source".to_string()
                } else {
                    let f = f
                        .strip_suffix(" permanent")
                        .map_or(f.clone(), |p| format!("{p} source"));
                    format!("chosen {f}")
                }
            }
            Affects::DamagedThisWay => "creature dealt damage this way".to_string(),
            Affects::PermanentDamagedThisWay => "permanent dealt damage this way".to_string(),
            Affects::DamagedByThis => "permanent dealt damage by this".to_string(),
            Affects::ThatPlayerAnd => "that player and permanent that player controls".to_string(),
            Affects::Except(f) => format!("except from {}", filter(f)),
        }
    }

    /// A damage event after `damage` (see `Parser::damage_event`); `turn`
    /// is " this turn" for an effect's `prevent all`, where it also places
    /// a late source.
    fn damage_event(&mut self, r: &Replaces, targets: &[Target], turn: &str) -> String {
        match r {
            Replaces::DamageToAndBy { what, .. } => {
                format!(" to and from {}{turn}", self.affects(what, targets))
            }
            Replaces::Damage {
                from, to, wording, ..
            } => {
                let mut s = String::new();
                let to_any_written = turn.is_empty();
                match (from, wording) {
                    (Some(f), DamageWording::WouldDeal | DamageWording::WouldDealBare) => {
                        let bare = if *wording == DamageWording::WouldDealBare {
                            " bare"
                        } else {
                            ""
                        };
                        let _ = write!(s, "{bare} {} would deal", self.affects(f, targets));
                        if *to != Affects::Any {
                            let _ = write!(s, " to {}", self.affects(to, targets));
                        }
                        s.push_str(turn);
                    }
                    (None, DamageWording::WouldBeDealt) => {
                        let _ = write!(s, " would be dealt to {}", self.affects(to, targets));
                        s.push_str(turn);
                    }
                    // `damage source would deal to you` (Nine Lives).
                    (None, DamageWording::WouldDeal) => {
                        s.push_str(" source would deal");
                        if *to != Affects::Any {
                            let _ = write!(s, " to {}", self.affects(to, targets));
                        }
                        s.push_str(turn);
                    }
                    // `prevent all combat damage this turn except from
                    // <filter>` (Inspire Awe).
                    (Some(f @ Affects::Except(_)), _) if !turn.is_empty() => {
                        if *to != Affects::Any {
                            let _ = write!(s, " to {}", self.affects(to, targets));
                        }
                        let _ = write!(s, "{turn} {}", self.affects(f, targets));
                    }
                    (_, DamageWording::TurnFirst) if !turn.is_empty() => {
                        let _ = write!(s, "{turn} to {}", self.affects(to, targets));
                        if let Some(f) = from {
                            let _ = write!(s, " from {}", self.affects(f, targets));
                        }
                    }
                    (Some(f), DamageWording::DealtLate) if !turn.is_empty() => {
                        if *to != Affects::Any {
                            let _ = write!(s, " to {}", self.affects(to, targets));
                        }
                        let _ = write!(s, "{turn} from {}", self.affects(f, targets));
                    }
                    // A replacement's event (`Parser::replaces`).
                    (_, DamageWording::TurnFirst) => {
                        let _ = write!(s, " this turn to {}", self.affects(to, targets));
                        if let Some(f) = from {
                            let _ = write!(s, " from {}", self.affects(f, targets));
                        }
                    }
                    (Some(f), DamageWording::DealtLate) => {
                        let _ = write!(
                            s,
                            " to {} this turn from {}",
                            self.affects(to, targets),
                            self.affects(f, targets)
                        );
                    }
                    _ => {
                        if let Some(f) = from {
                            let source = if *wording == DamageWording::FromSource {
                                " source"
                            } else {
                                ""
                            };
                            let _ = write!(s, " from{source} {}", self.affects(f, targets));
                        }
                        if *to != Affects::Any || to_any_written {
                            let _ = write!(s, " to {}", self.affects(to, targets));
                        }
                        s.push_str(turn);
                    }
                }
                s
            }
            _ => unreachable!("a damage event"),
        }
    }

    fn damage_kind(r: &Replaces) -> &'static str {
        match r {
            Replaces::Damage { combat, .. } | Replaces::DamageToAndBy { combat, .. } => {
                match combat {
                    Some(true) => "combat damage",
                    Some(false) => "noncombat damage",
                    None => "damage",
                }
            }
            _ => unreachable!("a damage event"),
        }
    }

    #[allow(clippy::too_many_lines)] // one arm per event
    fn replaces(&mut self, r: &Replaces, targets: &[Target]) -> String {
        match r {
            Replaces::Damage { .. } | Replaces::DamageToAndBy { .. } => {
                let kind = Self::damage_kind(r);
                format!("{kind}{}", self.damage_event(r, targets, ""))
            }
            Replaces::GainLifeByOwn => {
                "a spell or ability causes its controller to gain life".to_string()
            }
            Replaces::GainLife { whose } => match whose {
                Who::You => "you gain life",
                Who::Any => "a player gains life",
                Who::Opponents => "an opponent gains life",
            }
            .to_string(),
            Replaces::LoseLife { whose, your_turn } => format!(
                "{}{}",
                match whose {
                    Who::You => "you lose life",
                    Who::Any => "a player loses life",
                    Who::Opponents => "an opponent loses life",
                },
                if *your_turn { " during your turn" } else { "" }
            ),
            Replaces::Draw {
                whose,
                library_empty,
                except_first,
                target,
            } => {
                let mut s = match (whose, target) {
                    (_, Some(_)) => "target player draws",
                    (Who::You, _) => "you draw",
                    (Who::Opponents, _) => "an opponent draws",
                    (Who::Any, _) => "a player draws",
                }
                .to_string();
                if *library_empty {
                    s.push_str(" with empty library");
                }
                if *except_first {
                    s.push_str(" a card except first in draw step");
                }
                s
            }
            Replaces::DrawMany { whose } => match whose {
                Who::You => "you draw cards",
                Who::Opponents => "an opponent draws cards",
                Who::Any => "a player draws cards",
            }
            .to_string(),
            Replaces::Mill { whose } => match whose {
                Who::You => "you mill",
                Who::Opponents => "an opponent mills",
                Who::Any => "a player mills",
            }
            .to_string(),
            Replaces::Connive { what } => format!("{} connives", filter(what)),
            Replaces::Explore { what } => format!("{} explores", filter(what)),
            Replaces::FilteredToGraveyard(f) => {
                format!("{} card put into a graveyard", filter(f))
            }
            Replaces::ToGraveyard {
                not_yours: true, ..
            } => "card you didnt control put into an opponent's graveyard".to_string(),
            Replaces::ToGraveyard {
                enchanted: true, ..
            } => "card put into enchanted player's graveyard".to_string(),
            Replaces::ToGraveyard {
                whose,
                from_battlefield,
                tokens,
                ..
            } => {
                let mut s = match whose {
                    Who::Any => "card put into a graveyard",
                    Who::You => "card put into your graveyard",
                    Who::Opponents => "card put into an opponent's graveyard",
                }
                .to_string();
                if *tokens && *whose != Who::Any {
                    s = s.replacen("card", "card or token", 1);
                }
                if *from_battlefield {
                    s.push_str(" from the battlefield");
                }
                s
            }
            Replaces::ThisToGraveyard => "this put into a graveyard".to_string(),
            Replaces::FlipCoins => "you flip coins".to_string(),
            Replaces::Proliferate => "you proliferate".to_string(),
            Replaces::BeginExtraTurn => "a player begins extra turn".to_string(),
            Replaces::TappedForMana { what } => format!("tapped for mana {}", filter(what)),
            Replaces::CreateTokens {
                creature,
                effect,
                artifact,
                you: true,
                treasure,
            } => format!(
                "{}{}{}tokens you create{}",
                if *creature { "creature " } else { "" },
                if *artifact { "artifact " } else { "" },
                if *treasure { "Treasure " } else { "" },
                if *effect { " by an effect" } else { "" }
            ),
            Replaces::CreateTokens {
                creature,
                effect,
                artifact,
                you: false,
                ..
            } => format!(
                "{}{}tokens created under your control{}",
                if *creature { "creature " } else { "" },
                if *artifact { "artifact " } else { "" },
                if *effect { " by an effect" } else { "" }
            ),
            Replaces::PlusCounters { on, you: false, .. } => {
                format!("+1/+1 counters put on {}", filter(on))
            }
            Replaces::PlusCounters { on, you: true, .. } => {
                format!("+1/+1 counters you put on {}", filter(on))
            }
            Replaces::AnyCounters {
                by: antikythera_core::card::CountersBy::YouOrPlayers,
                ..
            } => "counters you put on permanent or player".to_string(),
            Replaces::AnyCounters {
                by: antikythera_core::card::CountersBy::OpponentsOrPlayers,
                ..
            } => "counters an opponent puts on permanent or player".to_string(),
            Replaces::AnyCounters { on, by, kind } => format!(
                "{}counters {} {}",
                kind.map_or(String::new(), |k| format!("{} ", k.name())),
                match by {
                    antikythera_core::card::CountersBy::Any => "put on",
                    antikythera_core::card::CountersBy::Effect => "put by effect on",
                    antikythera_core::card::CountersBy::You
                    | antikythera_core::card::CountersBy::YouOrPlayers => {
                        "you put on"
                    }
                    antikythera_core::card::CountersBy::OpponentsOrPlayers => {
                        "an opponent puts on"
                    }
                },
                filter(on)
            ),
            Replaces::Destroy { to } => format!("destroy {}", self.affects(to, targets)),
            Replaces::Dies { to } => format!("{} dies", self.affects(to, targets)),
            Replaces::Enters => "enters".to_string(),
            Replaces::OthersEnter { what, each: true } => format!("each {} enters", filter(what)),
            Replaces::OthersEnter { what, each: false } => format!("{} enter", filter(what)),
            Replaces::EntersUncast(what) => format!("{} enter not cast", filter(what)),
        }
    }

    fn sentence(&mut self, s: &Sentence, targets: &[Target]) -> String {
        let mut out = String::new();
        if let Some(l) = &s.label {
            let _ = write!(out, "label \"{l}\" ");
        }
        if s.then_first {
            out.push_str("then ");
        }
        if s.per_opponent && s.per_player {
            out.push_str("for each other player, ");
        } else if s.per_opponent {
            out.push_str("for each opponent, ");
        } else if s.per_player {
            out.push_str("for each player, ");
        }
        if s.eot_first {
            let lead = match s.lasting {
                Some(antikythera_core::card::Lasting::YourNextTurn) => {
                    "until your next turn, ".to_string()
                }
                Some(antikythera_core::card::Lasting::EndOfCombat) => {
                    "until end of combat, ".to_string()
                }
                Some(antikythera_core::card::Lasting::EndOfYourNextTurn) => {
                    "until the end of your next turn, ".to_string()
                }
                Some(antikythera_core::card::Lasting::WhileCounter(k)) => {
                    format!("for as long as it has {} counter, ", k.name())
                }
                Some(antikythera_core::card::Lasting::SourceOnBattlefield) => {
                    "for as long as this remains, ".to_string()
                }
                _ => "until end of turn, ".to_string(),
            };
            out.push_str(&lead);
        }
        for (i, e) in s.effects.iter().enumerate() {
            if i > 0 {
                out.push_str(match s.joins.get(i - 1) {
                    Some(Join::Then) => " then ",
                    Some(Join::AndRepeat) => ", and ",
                    Some(Join::ThenRepeat) => " and then ",
                    Some(Join::Comma) => ", ",
                    _ => " and ",
                });
                // "gets +0/+1 and gains all creature types": the subject
                // is implied (written again, a group naming "target
                // player" would declare a second target).
                if let Effect::CreatureTypes { to, all } = e
                    && matches!(&s.effects[i - 1],
                        Effect::Pump { to: p, .. }
                        | Effect::SetBasePt { to: p, .. }
                        | Effect::SetBasePtVar { to: p, .. } if p == to)
                {
                    out.push_str(if *all { "gains" } else { "loses" });
                    out.push_str(" all creature types");
                    continue;
                }
                // "Creatures target player controls get +1/+1 and gain
                // haste": likewise for a grant after the group's pump.
                if let Effect::Pump { to, .. } = &s.effects[i - 1] {
                    let text = self.effect(e, targets);
                    let subject = format!("{} gain ", self.recipient(*to, targets));
                    match text.strip_prefix(&subject) {
                        Some(rest) if subject.starts_with("all ") => {
                            out.push_str("gain ");
                            out.push_str(rest);
                        }
                        // `each creature target player controls gets
                        // +2/+0 and gains haste` (Torrent of Souls).
                        Some(rest) if subject.starts_with("each ") => {
                            out.push_str("gains ");
                            out.push_str(rest);
                        }
                        _ => out.push_str(&text),
                    }
                    continue;
                }
            }
            // `until your next turn, replace ...` (Lightning, Army of
            // One): the sentence's duration, not "this turn".
            if i == 0
                && s.eot_first
                && s.lasting == Some(antikythera_core::card::Lasting::YourNextTurn)
                && matches!(e, Effect::CreateReplacement(_))
            {
                let text = self.effect(e, targets);
                out.push_str(text.strip_prefix("this turn, ").unwrap_or(&text));
                continue;
            }
            out.push_str(&self.effect(e, targets));
        }
        if !s.eot_first
            && let Some(antikythera_core::card::Lasting::WhileCounter(k)) = s.lasting
        {
            let _ = write!(out, " for as long as it has {} counter", k.name());
        } else if !s.eot_first
            && let Some(l) = s.lasting
        {
            out.push_str(match l {
                antikythera_core::card::Lasting::YourNextTurn => " until your next turn",
                antikythera_core::card::Lasting::SourceOnBattlefield => {
                    " for as long as this remains"
                }
                antikythera_core::card::Lasting::WhileTapped => " for as long as it remains tapped",
                antikythera_core::card::Lasting::YouControlSource => {
                    " for as long as you control this"
                }
                antikythera_core::card::Lasting::SourceTapped => {
                    " for as long as this remains tapped"
                }
                antikythera_core::card::Lasting::UntilCastFromExile => {
                    " until this is cast from exile"
                }
                antikythera_core::card::Lasting::Forever => " indefinitely",
                antikythera_core::card::Lasting::EndOfCombat => " until end of combat",
                antikythera_core::card::Lasting::EndOfYourNextTurn => {
                    " until the end of your next turn"
                }
                antikythera_core::card::Lasting::WhileCounter(_) => unreachable!("printed above"),
                antikythera_core::card::Lasting::WhileAttached => " for as long as aura attached",
                antikythera_core::card::Lasting::WhileEnchanted => {
                    " for as long as it is enchanted"
                }
            });
        }
        out
    }

    fn line(&mut self, ss: &[Sentence], targets: &[Target]) -> String {
        ss.iter()
            .map(|s| self.sentence(s, targets))
            .collect::<Vec<_>>()
            .join("; ")
    }

    #[allow(clippy::too_many_lines)]
    fn effect(&mut self, effect: &Effect, t: &[Target]) -> String {
        match effect {
            Effect::LoyaltyAnyTime(f) => {
                format!("loyalty abilities any time this turn of {}", filter(f))
            }
            Effect::LoyaltyTwice(f) => {
                format!("loyalty abilities twice this turn of {}", filter(f))
            }
            Effect::LoyaltyAgain => "loyalty abilities again this turn".to_string(),
            Effect::LookFaceDownThisTurn => "may look face-down this turn".to_string(),
            Effect::MayLookRemains(k) => match k {
                0 => "may look remains it",
                1 => "may look remains that card",
                _ => "may look remains those cards",
            }
            .to_string(),
            Effect::TopPermission(tp) => format!(
                "play from top this turn{}",
                top_play_body(tp.lands, tp.spells.as_ref(), &tp.more)
            ),
            Effect::DealDamage {
                amount,
                to,
                by,
                that_amount,
            } => {
                let verb = match by {
                    Recipient::Source => "deal".to_string(),
                    r => format!("{} deals", self.recipient(*r, t)),
                };
                // `deal count equal hand of target player damage to target
                // 1` (Gaze of Adamaro): the count, written first, declares
                // the target.
                if let Num::Count(i) = amount
                    && let Some(n) = COUNTS.with(|c| {
                        c.borrow().get(usize::from(*i)).and_then(|c| match &c.expr {
                            crate::ast::CountExpr::TargetHandDeclared { n, .. } => Some(*n),
                            // `deal count equal nonbasic land controller of
                            // target creature controls damage to target 1`
                            // (Weight of Spires).
                            crate::ast::CountExpr::Permanents(f) if f.creature_controller => {
                                match f.that_player {
                                    Some(antikythera_core::card::ThatPlayer::ControllerOf(n)) => {
                                        Some(usize::from(n))
                                    }
                                    _ => None,
                                }
                            }
                            _ => None,
                        })
                    })
                    && let Some(m) = self.mentioned.get_mut(n)
                {
                    *m = true;
                }
                if *that_amount {
                    format!("{verb} that amount of damage to {}", self.recipients(to, t))
                } else if to.is_empty() {
                    format!("{verb} {} damage", num(*amount))
                } else if let Some(expr) = equal_before(*amount) {
                    format!("{verb} damage equal {expr} to {}", self.recipients(to, t))
                } else {
                    format!(
                        "{verb} {} damage to {}",
                        num(*amount),
                        self.recipients(to, t)
                    )
                }
            }
            Effect::Pump {
                power,
                toughness,
                to,
            } => {
                let each = if matches!(to, Recipient::SourceAndTarget(_)) {
                    "each get"
                } else {
                    "gets"
                };
                format!("{} {each} {power:+}/{toughness:+}", self.recipient(*to, t))
            }
            Effect::Destroy {
                to,
                no_regen,
                joined,
                this_way,
                named,
            } => {
                let mut s = format!("destroy {}", self.recipients(to, t));
                if *no_regen {
                    s.push_str(" without regeneration");
                }
                if *joined {
                    s.push_str(" joined");
                }
                if *this_way {
                    s.push_str(" this way");
                }
                match named {
                    crate::ast::RegenNoun::Pronoun => {}
                    crate::ast::RegenNoun::That => s.push_str(" that"),
                    crate::ast::RegenNoun::The => s.push_str(" the"),
                }
                s
            }
            Effect::GainLife { amount, who } => {
                let v = if *who == Recipient::You {
                    "gain"
                } else {
                    "gains"
                };
                format!("{} {v} {} life", self.recipient(*who, t), num(*amount))
            }
            Effect::Proliferate { times, again } => match times {
                Some(Num::N(2)) if *again => "proliferate twice again".to_string(),
                Some(Num::N(2)) => "proliferate twice".to_string(),
                Some(n) => format!("proliferate {} times", num(*n)),
                None => "proliferate".to_string(),
            },
            Effect::RingTempts => "the ring tempts you".to_string(),
            Effect::BecomeMonarch => "become monarch".to_string(),
            Effect::TakeInitiative => "take initiative".to_string(),
            Effect::Venture { undercity: false } => "venture".to_string(),
            Effect::Venture { undercity: true } => "venture into undercity".to_string(),
            Effect::Explore { what, twice, times } => format!(
                "{} explores{}{}",
                self.recipient(*what, t),
                if *twice { " twice" } else { "" },
                times.map_or(String::new(), |n| format!(" {} times", num(n)))
            ),
            Effect::PhaseOut { what } => format!("{} phases out", self.recipient(*what, t)),
            Effect::AddCounterByType {
                creature,
                other,
                to,
            } => format!(
                "put 1 {} counter or {} counter on {}",
                creature.name(),
                other.name(),
                self.recipient(*to, t)
            ),
            Effect::NoPhaseIn { what } => format!("{} can't phase in", self.recipient(*what, t)),
            Effect::Endure { what, count } => {
                format!("{} endures {}", self.recipient(*what, t), num(*count))
            }
            Effect::Amass { kind, count } => format!("amass {kind} {}", num(*count)),
            Effect::EmpowerJace { count } => format!("empower jace {}", num(*count)),
            Effect::CreatedAttack => String::new(),
            Effect::ClearEcho => "clear echo".to_string(),
            Effect::Manifest => "manifest".to_string(),
            Effect::ManifestTop(n) => format!("manifest {n}"),
            Effect::PlayOneExiledWith => "play 1 card exiled with this this turn".to_string(),
            // `choose card exiled with this` (Muse Vessel): any card, no
            // "permanent".
            Effect::ChooseLinked(f) if *f == Filter::default() => {
                "choose card exiled with this".to_string()
            }
            Effect::ChooseLinked(f) => format!("choose {} card exiled with this", filter(f)),
            Effect::ExileHandOrTarget { who, filter: f, or } => format!(
                "reveal hand of {} and exile may {}card or {} until this leaves",
                self.recipient(*who, t),
                f.as_ref()
                    .map_or_else(String::new, |f| format!("{} ", filter(f))),
                self.recipient(*or, t)
            ),
            Effect::ManifestDread => "manifest dread".to_string(),
            Effect::ManifestOneOfTopTwo => "manifest one of top 2 rest top or bottom".to_string(),
            Effect::ManifestDreadTimes(n) => format!("manifest dread {} times", num(*n)),
            Effect::ManifestDreadBy { who } => {
                format!("{} manifests dread", self.recipient(*who, t))
            }
            Effect::DreadCardToHand => "dread card to hand".to_string(),
            Effect::ReduceSpeed { who } => format!("reduce speed of {}", self.recipient(*who, t)),
            Effect::Behold {
                filter: f,
                hand: true,
                ..
            } => format!("reveal {} card from hand", filter(f)),
            Effect::Behold {
                filter: f, n: 1, ..
            } => format!("behold {}", filter(f)),
            Effect::Behold { filter: f, n, .. } => format!("behold {n} {}", filter(f)),
            Effect::Blight(n) => format!("blight {n}"),
            Effect::CollectEvidence(antikythera_core::card::COLLECT_EVIDENCE_X) => {
                "collect evidence X".to_string()
            }
            Effect::CollectEvidence(n) => format!("collect evidence {n}"),
            Effect::Forage => "forage".to_string(),
            Effect::BecomeAura => "become aura".to_string(),
            Effect::ManifestAttach => "manifest and attach this".to_string(),
            Effect::Adapt(n) => format!("adapt {n}"),
            Effect::Bolster(n) => format!("bolster {}", num(*n)),
            Effect::ReduceMaxHandSize(n) => {
                format!("maximum hand size reduced by {n} for the rest of the game")
            }
            Effect::CreatedPt { power, toughness } => {
                format!("created pt {} and {}", num(*power), num(*toughness))
            }
            Effect::Monstrosity(n) => format!("monstrosity {}", num(*n)),
            Effect::Suspect { what, on: true } => format!("suspect {}", self.recipient(*what, t)),
            Effect::Suspect { what, on: false } => {
                format!("{} no longer suspected", self.recipient(*what, t))
            }
            Effect::BlightBy { who, n } => format!("{} blights {n}", self.recipient(*who, t)),
            Effect::Firebend(_) => unreachable!("only in expansions"),
            Effect::Earthbend {
                count,
                delayed: true,
                ..
            } => format!("you earthbend {}", num(*count)),
            Effect::Earthbend { count, .. } => format!("earthbend {}", num(*count)),
            Effect::Support(to) => format!("support {}", to.len()),
            Effect::Populate => "populate".to_string(),
            Effect::Repeat(n) => format!("repeat {} more times", num(*n)),
            Effect::RepeatProcess { once, any_number } => {
                if *once {
                    "repeat this process once".to_string()
                } else if *any_number {
                    "repeat this process any number of times".to_string()
                } else {
                    "repeat this process".to_string()
                }
            }
            Effect::Harness => "harness this".to_string(),
            Effect::TurnFaceUpExiled => {
                "turn face up exiled card put creature onto battlefield".to_string()
            }
            Effect::ReturnThoseExiled => "return those exiled cards to hand".to_string(),
            Effect::DigFaceDown {
                count,
                then,
                them,
                any_order,
            } => format!(
                "dig face down {count}{}{}{}",
                if *then { " then" } else { "" },
                if *any_order { " any order" } else { "" },
                if *them { " them" } else { "" }
            ),
            Effect::EndTurn => "end the turn".to_string(),
            Effect::Recruit { you: false } => "recruit".to_string(),
            Effect::CloakTop => "cloak top".to_string(),
            Effect::CloakTopOf(who) => format!("cloak top of {}", self.recipient(*who, t)),
            Effect::Cloak(antikythera_core::card::CloakFrom::Hand) => "cloak from hand".to_string(),
            Effect::Cloak(antikythera_core::card::CloakFrom::Disguised) => {
                "cloak disguised".to_string()
            }
            Effect::ExilePile {
                what,
                graveyard_of,
                top,
                cloak,
                tapped,
            } => {
                let mut s = "exile pile ".to_string();
                if let Some((who, f)) = graveyard_of {
                    let _ = write!(
                        s,
                        "{} card from graveyard of {}",
                        filter(f),
                        self.recipient(*who, t)
                    );
                } else if let Some(w) = what {
                    s.push_str(&self.recipient(*w, t));
                }
                if *top > 0 {
                    let _ = write!(s, " and top {top}");
                }
                s.push_str(if *cloak {
                    " then cloak"
                } else {
                    " then manifest"
                });
                if *tapped {
                    s.push_str(" tapped");
                }
                s
            }
            Effect::Recruit { you: true } => "you recruit".to_string(),
            Effect::Incubate {
                count,
                you: false,
                times: Num::N(1),
            } => format!("incubate {}", num(*count)),
            Effect::Incubate {
                count,
                you: false,
                times,
            } => format!("incubate {} {} times", num(*count), num(*times)),
            Effect::Incubate {
                count, you: true, ..
            } => format!("you incubate {}", num(*count)),
            Effect::Discover(n) => format!("discover {}", num(*n)),
            Effect::DiscoverAgain => "discover again".to_string(),
            Effect::MoveSourceCounters { .. }
            | Effect::CumulativeUpkeep(_)
            | Effect::CumulativeUpkeepCost(_)
            | Effect::CumulativeUpkeepDo(_)
            | Effect::Soulbond { .. } => {
                unreachable!("only in expansions")
            }
            Effect::Connive { what } => format!("{} connives", self.recipient(*what, t)),
            Effect::ConniveN { what, n } => {
                format!("{} connives {}", self.recipient(*what, t), num(*n))
            }
            Effect::BecomePlotted { what } => {
                format!("{} becomes plotted", self.recipient(*what, t))
            }
            Effect::Door { own: true, .. } => {
                "unlock a locked door of a Room you control".to_string()
            }
            Effect::Door { what, lock, .. } => format!(
                "{} {}",
                if *lock {
                    "lock or unlock a door of"
                } else {
                    "unlock a locked door of"
                },
                self.recipient(*what, t)
            ),
            Effect::ExileWithCounter {
                kind, on_resolve, ..
            } => {
                if *on_resolve {
                    format!(
                        "exile that card with {} as it resolves",
                        counter(*kind, Num::N(1))
                    )
                } else {
                    format!("exile it from graveyard with {}", counter(*kind, Num::N(1)))
                }
            }
            Effect::PlotOnResolve { what } => {
                if *what == Recipient::TriggeringObject {
                    "plot that spell as it resolves".to_string()
                } else {
                    format!("plot {} as it resolves", self.recipient(*what, t))
                }
            }
            Effect::BecomePrepared { what, on } => format!(
                "{} becomes {}",
                self.recipient(*what, t),
                if *on { "prepared" } else { "unprepared" }
            ),
            Effect::BecomeSaddledTarget { what } => {
                format!("{} becomes saddled", self.recipient(*what, t))
            }
            Effect::LookAtTop {
                count,
                of,
                by,
                only,
            } => {
                let mut s = String::new();
                if let Some(b) = by {
                    s.push_str(&self.recipient(*b, t));
                    s.push_str(" looks");
                } else {
                    s.push_str("look");
                }
                let _ = write!(s, " at top {}", num(*count));
                if let Some(o) = of {
                    let _ = write!(s, " of {}", self.recipient(*o, t));
                }
                if *only {
                    s.push_str(" only");
                }
                s
            }
            Effect::Piles {
                count,
                reveal,
                face_down,
                separator,
                opponent_chooses,
                the_piles,
                form,
            } => {
                use antikythera_core::card::PileForm;
                let mut s = match form {
                    PileForm::ExiledToBattlefield => "piles exiled".to_string(),
                    PileForm::TwoFaceDown | PileForm::PlayFree => {
                        format!("piles exile {}", num(*count))
                    }
                    _ => format!(
                        "piles {} {}",
                        if *reveal { "reveal" } else { "look" },
                        num(*count)
                    ),
                };
                if *form == PileForm::TwoFaceDown {
                    s.push_str(" twice");
                }
                if *face_down {
                    s.push_str(" face-down");
                }
                match separator {
                    Some(Recipient::EachOpponent) => s.push_str(" separated by opponent"),
                    Some(o) => {
                        let _ = write!(s, " separated by {}", self.recipient(*o, t));
                    }
                    None => {}
                }
                if *opponent_chooses {
                    s.push_str(" chosen by opponent");
                }
                if *the_piles {
                    s.push_str(" the piles");
                }
                match form {
                    PileForm::OneToHandRestBottom => s.push_str(" one to hand rest bottom"),
                    PileForm::ExiledToBattlefield => s.push_str(" onto battlefield"),
                    PileForm::PlayFree => s.push_str(" play free"),
                    PileForm::HandGraveyard | PileForm::TwoFaceDown => {}
                }
                s
            }
            Effect::DigSplit {
                count,
                of,
                reveal,
                opponent,
                piles,
                rest,
                then,
                alternate,
            } => {
                let dest = |d: &antikythera_core::card::SplitDest| {
                    use antikythera_core::card::SplitDest;
                    match d {
                        SplitDest::Hand => "hand",
                        SplitDest::Graveyard => "graveyard",
                        SplitDest::Top => "top",
                        SplitDest::Bottom => "bottom",
                        SplitDest::Exile => "exile",
                    }
                };
                let mut s = format!("split top {}", num(*count));
                if let Some(o) = of {
                    let _ = write!(s, " of {}", self.recipient(*o, t));
                }
                if *reveal {
                    s.push_str(" reveal");
                }
                if *opponent {
                    s.push_str(" opponent");
                }
                if *alternate {
                    s.push_str(" alternate");
                }
                s.push_str(" into ");
                s.push_str(&piles.iter().map(dest).collect::<Vec<_>>().join(", "));
                if let Some(r) = rest {
                    let _ = write!(s, " rest {}", dest(r));
                }
                if *then {
                    s.push_str(" then");
                }
                s
            }
            Effect::RevealTop { who, look, of } => match (who, look, of) {
                (None, true, _) => "look at top card".to_string(),
                (None, false, _) => "reveal top card".to_string(),
                (Some(w), true, true) => format!("look at top card of {}", self.recipient(*w, t)),
                (Some(w), false, true) => format!("reveal top card of {}", self.recipient(*w, t)),
                (Some(w), _, false) => {
                    let v = if *w == Recipient::You {
                        "reveal"
                    } else {
                        "reveals"
                    };
                    format!("{} {v} top card", self.recipient(*w, t))
                }
            },
            Effect::Shuffle {
                who, have: true, ..
            } => format!("have {} shuffle", self.recipient(*who, t)),
            Effect::Shuffle {
                who,
                rest: true,
                library: true,
                ..
            } => format!("{} shuffles all other revealed", self.recipient(*who, t)),
            Effect::Shuffle {
                who, rest: true, ..
            } => format!("{} shuffles the rest", self.recipient(*who, t)),
            // `shuffle then scry 1` (Peregrination).
            Effect::Shuffle {
                who: Recipient::You,
                library: false,
                ..
            } => "shuffle".to_string(),
            Effect::Shuffle { who, library, .. } => format!(
                "{} shuffles{}",
                self.recipient(*who, t),
                if *library { " library" } else { "" }
            ),
            Effect::MoveCounters {
                from,
                to,
                moved: true,
                ..
            } => format!(
                "move all counters from {} onto {}",
                self.recipient(*from, t),
                self.recipient(*to, t)
            ),
            Effect::MoveCounters {
                from,
                to,
                kind,
                count,
                ..
            } => match (kind, count) {
                (None, None) if *from == Recipient::SourceNamed => {
                    format!("put this creature counters on {}", self.recipient(*to, t))
                }
                (None, None) if matches!(from, Recipient::Source | Recipient::TriggeringIt) => {
                    format!("put its counters on {}", self.recipient(*to, t))
                }
                (None, None) if *from == Recipient::TriggeringObject => {
                    format!("put those counters on {}", self.recipient(*to, t))
                }
                (Some(k), None) if *from == Recipient::Source => format!(
                    "put its {} on {}",
                    counter(*k, Num::N(2)),
                    self.recipient(*to, t)
                ),
                (Some(k), Some(antikythera_core::card::MOVE_X)) => format!(
                    "move X {} from {} onto {}",
                    counter(*k, Num::N(2)),
                    self.recipient(*from, t),
                    self.recipient(*to, t)
                ),
                (Some(k), Some(antikythera_core::card::MOVE_ANY_NUMBER)) => format!(
                    "move any number {} from {} onto {}",
                    counter(*k, Num::N(2)),
                    self.recipient(*from, t),
                    self.recipient(*to, t)
                ),
                (Some(k), Some(n)) => format!(
                    "move {n} {} from {} onto {}",
                    counter(*k, Num::N(*n)),
                    self.recipient(*from, t),
                    self.recipient(*to, t)
                ),
                (None, Some(n)) => format!(
                    "move {n} {} from {} onto {}",
                    if *n == 1 { "counter" } else { "counters" },
                    self.recipient(*from, t),
                    self.recipient(*to, t)
                ),
                _ => format!(
                    "move all counters from {} onto {}",
                    self.recipient(*from, t),
                    self.recipient(*to, t)
                ),
            },
            Effect::MayCastExiled {
                play,
                until,
                spells,
                one: true,
                ..
            } => format!(
                "may {} one {} {}",
                if *play { "play" } else { "cast" },
                spells.as_ref().map_or_else(
                    || "of those cards".to_string(),
                    |f| format!("{} spell from among those exiled cards", filter(f))
                ),
                play_until_text(*until),
            ),
            Effect::MayCastExiled {
                those,
                the_exiled,
                lesser,
                among,
                them,
                free,
                play,
                until,
                owner,
                joined,
                players,
                rider,
                spells,
                one: false,
            } => format!(
                "{}may {} {}{}{} {}{}{}",
                if *players {
                    "players "
                } else if *owner {
                    "owner "
                } else {
                    ""
                },
                if *play { "play" } else { "cast" },
                spells
                    .as_ref()
                    .map_or(String::new(), |f| format!("{} ", filter(f))),
                if *them {
                    "them"
                } else if *those && *among {
                    "spells from among those cards"
                } else if *those {
                    "those cards"
                } else if *the_exiled {
                    "exiled cards"
                } else if *lesser {
                    "own and lesser cards exiled this way"
                } else if *among {
                    "spells from among them"
                } else {
                    "cards exiled this way"
                },
                if *joined { " joined" } else { "" },
                play_until_text(*until),
                if *free { " free" } else { "" },
                rider_text(rider.as_ref())
            ),
            Effect::ExileUntilTotal {
                who,
                total,
                that_player,
            } => match who {
                None => format!("exile until total mana value {}", num(*total)),
                Some(w) => format!(
                    "{} exiles until total mana value {}{}",
                    self.recipient(*w, t),
                    num(*total),
                    if *that_player { " that player" } else { "" }
                ),
            },
            Effect::CastAmong {
                words,
                count,
                filter: f,
                mv,
                below,
                cost,
            } => {
                use crate::ast::AmongWords;
                use antikythera_core::card::AmongCost;
                let mut s = if *cost == AmongCost::PlayFree {
                    "play free "
                } else if *cost == AmongCost::Free {
                    "cast free "
                } else {
                    "cast now "
                }
                .to_string();
                match words {
                    AmongWords::It => {
                        s.push_str("it");
                        if let Some(f) = f {
                            let _ = write!(s, " that is {} spell", filter(f));
                        }
                    }
                    AmongWords::ThatCard => s.push_str("that card"),
                    AmongWords::ExiledCard if *cost == AmongCost::Free => {
                        s.push_str("just exiled card");
                    }
                    AmongWords::ExiledCard => s.push_str("exiled card"),
                    AmongWords::DiscardedCard => s.push_str("discarded card"),
                    AmongWords::AExiled => s.push_str("a spell from among exiled cards"),
                    AmongWords::YourGraveyard => {
                        match count {
                            Some(n) => {
                                let _ = write!(s, "up to {n} ");
                            }
                            None => s.push_str("any number "),
                        }
                        if let Some(f) = f {
                            s.push_str(&filter(f));
                            s.push(' ');
                        }
                        s.push_str("card from your graveyard");
                    }
                    AmongWords::Them
                    | AmongWords::ThemAll
                    | AmongWords::Those
                    | AmongWords::TheExiled
                    | AmongWords::ThisWay => {
                        match count {
                            Some(n) => {
                                let _ = write!(s, "up to {n} ");
                            }
                            None if *words == AmongWords::ThemAll => s.push_str("all "),
                            None => s.push_str("any number "),
                        }
                        if let Some(f) = f {
                            s.push_str(&filter(f));
                            s.push(' ');
                        }
                        s.push_str("spell from among ");
                        s.push_str(match words {
                            AmongWords::Them | AmongWords::ThemAll => "them",
                            AmongWords::Those => "those cards",
                            AmongWords::ThisWay => "cards exiled this way",
                            _ => "exiled cards",
                        });
                    }
                }
                if let Some(n) = mv {
                    let _ = write!(
                        s,
                        " with mana value {} {}",
                        if *below { "below" } else { "up to" },
                        num(*n)
                    );
                }
                if *cost == AmongCost::Discard {
                    s.push_str(" by discarding");
                }
                s
            }
            Effect::ExileUntilCard { who, filter: f } => match who {
                None => format!("exile until {} card", filter(f)),
                Some(w) => format!("{} exiles until {} card", self.recipient(*w, t), filter(f)),
            },
            Effect::MayCastThisFromExile => "may cast this while exiled".to_string(),
            Effect::MayPlayTarget {
                what,
                until,
                cast,
                adventure,
                owner,
                remains,
                rider,
            } => format!(
                "{}may {} {}{} {}{}",
                if *owner { "owner " } else { "" },
                if *cast { "cast" } else { "play" },
                self.recipient(*what, t),
                if *adventure {
                    " from graveyard as adventure"
                } else {
                    ""
                },
                match until {
                    _ if *remains => "remains",
                    antikythera_core::card::PlayUntil::ThisTurn => "this turn",
                    antikythera_core::card::PlayUntil::EndOfYourNextTurn => "next turn",
                    antikythera_core::card::PlayUntil::YourNextEndStep => "next end step",
                    antikythera_core::card::PlayUntil::Forever => "forever",
                    antikythera_core::card::PlayUntil::WhileYouControlSource =>
                        "while you control this",
                    antikythera_core::card::PlayUntil::UntilYourNextTurn => "before next turn",
                    antikythera_core::card::PlayUntil::UntilAnotherExiled => "until another exiled",
                    antikythera_core::card::PlayUntil::LoreCounterTurns => "lore turns",
                    antikythera_core::card::PlayUntil::DuringYourNextTurn => "during next turn",
                },
                rider_text(rider.as_ref()),
            ),
            Effect::MayPlayCard {
                until,
                cast,
                free,
                first,
                it,
                from_exile,
                remains,
                owner,
                exiled,
                nonland,
                eot,
                rider,
            } => {
                let mut s = format!(
                    "{}may {} {}{} {}",
                    if *owner { "owner " } else { "" },
                    if *cast { "cast" } else { "play" },
                    if *it {
                        "it"
                    } else if *nonland {
                        "exiled nonland card"
                    } else if *exiled {
                        "exiled card"
                    } else {
                        "that card"
                    },
                    if *from_exile { " from exile" } else { "" },
                    match until {
                        _ if *remains => "remains",
                        antikythera_core::card::PlayUntil::WhileYouControlSource if *eot =>
                            "while you control this creature",
                        _ if *eot => "until end of turn",
                        antikythera_core::card::PlayUntil::ThisTurn => "this turn",
                        antikythera_core::card::PlayUntil::EndOfYourNextTurn => "next turn",
                        antikythera_core::card::PlayUntil::YourNextEndStep => "next end step",
                        antikythera_core::card::PlayUntil::Forever => "forever",
                        antikythera_core::card::PlayUntil::WhileYouControlSource =>
                            "while you control this",
                        antikythera_core::card::PlayUntil::UntilYourNextTurn => "before next turn",
                        antikythera_core::card::PlayUntil::UntilAnotherExiled =>
                            "until another exiled",
                        antikythera_core::card::PlayUntil::LoreCounterTurns => "lore turns",
                        antikythera_core::card::PlayUntil::DuringYourNextTurn => "during next turn",
                    }
                );
                if *first {
                    s.push_str(" first");
                }
                if *free {
                    s.push_str(" free");
                }
                s.push_str(&rider_text(rider.as_ref()));
                s
            }
            Effect::RevealUntil {
                who,
                filter: f,
                passive,
                the_player,
                count,
            } => match who {
                // `reveal until nonland card with mana value 3 or less`.
                None if f.mana_value.is_some()
                    && !f.status.mana_value_x
                    && f.status.bound.is_none()
                    && f.types.is_empty() =>
                {
                    let g = Filter {
                        mana_value: None,
                        ..f.clone()
                    };
                    let h = Filter {
                        mana_value: f.mana_value,
                        ..Filter::default()
                    };
                    let quality = filter(&h);
                    let quality = quality.strip_prefix("permanent ").unwrap_or(&quality);
                    format!("reveal until {} card {quality}", filter(&g))
                }
                None => format!("reveal until {} card", filter(f)),
                Some(w) => {
                    let v = if *w == Recipient::You {
                        "reveal"
                    } else {
                        "reveals"
                    };
                    let tail = if *passive {
                        " is revealed"
                    } else if *the_player {
                        " worded the player"
                    } else {
                        ""
                    };
                    let many = count.map_or(String::new(), |k| format!("{} ", num(k)));
                    format!(
                        "{} {v} until {many}{} card{tail}",
                        self.recipient(*w, t),
                        filter(f)
                    )
                }
            },
            Effect::RevealIt { that } => if *that {
                "reveal that card"
            } else {
                "reveal it"
            }
            .to_string(),
            Effect::IfYouDont {
                then,
                words: crate::ast::DontWords::ThePlayer,
                ..
            } => format!("if the player doesnt, {}", self.line(then, t)),
            Effect::IfYouDont {
                then,
                words: crate::ast::DontWords::ThatPlayer,
                ..
            } => format!("if that player doesnt, {}", self.line(then, t)),
            Effect::IfYouDont { cant, then, words } => format!(
                "if you {}, {}",
                match words {
                    crate::ast::DontWords::Plain if *cant => "cant",
                    crate::ast::DontWords::Plain => "dont",
                    crate::ast::DontWords::Draw => "dont draw this way",
                    crate::ast::DontWords::PutHand => "dont put into hand this way",
                    crate::ast::DontWords::DidntPutHand => "didnt put into hand this way",
                    crate::ast::DontWords::CantSacrificeCreature => "cant sacrifice creature",
                    crate::ast::DontWords::ThePlayer | crate::ast::DontWords::ThatPlayer => {
                        unreachable!("formatted above")
                    }
                },
                self.line(then, t)
            ),
            Effect::IfYouDontPut {
                to,
                then,
                it,
                this_way,
            } => format!(
                "if you dont put it {}{}{}, {}",
                if *it { "itself " } else { "" },
                match to {
                    antikythera_core::card::CardDest::Hand => "into hand",
                    antikythera_core::card::CardDest::Graveyard => "into graveyard",
                    antikythera_core::card::CardDest::Battlefield { .. } => "onto battlefield",
                    antikythera_core::card::CardDest::LibraryBottom => "on bottom of library",
                },
                if *this_way { " this way" } else { "" },
                self.line(then, t)
            ),
            Effect::DrawReveal => "draw 1 card and reveal it".to_string(),
            Effect::DrawAnother => "draw another card".to_string(),
            Effect::DiscardIt => "discard it".to_string(),
            Effect::IfCard {
                shares_type: true,
                then,
                ..
            } => format!(
                "if it shares creature type with this, {}",
                self.line(then, t)
            ),
            Effect::IfCard {
                filter: f,
                revealed: true,
                then,
                ..
            } => format!("if revealed {} card, {}", filter(f), self.line(then, t)),
            Effect::IfCard {
                filter: f,
                exiled: true,
                that: true,
                then,
                ..
            } => format!(
                "if the exiled card is {} card, {}",
                filter(f),
                self.line(then, t)
            ),
            Effect::IfCard {
                filter: f,
                exiled: true,
                then,
                ..
            } => format!("if exiled {} card, {}", filter(f), self.line(then, t)),
            Effect::IfCard {
                filter: f,
                negated,
                token: true,
                that,
                then,
                ..
            } => format!(
                "if {} token {} {}, {}",
                if *that { "that" } else { "the" },
                if *negated { "isnt" } else { "is" },
                filter(f),
                self.line(then, t)
            ),
            Effect::IfCard {
                filter: f,
                negated,
                card,
                after: true,
                then,
                ..
            } => format!(
                "{} if it {} {}{}",
                self.line(then, t),
                if *negated { "isnt" } else { "is" },
                filter(f),
                if *card { " card" } else { "" },
            ),
            Effect::IfCard {
                filter: f,
                negated,
                card,
                that,
                then,
                ..
            } => format!(
                "if {} {} {}{}, {}",
                if *that { "that card" } else { "it" },
                if *negated { "isnt" } else { "is" },
                filter(f),
                if *card { " card" } else { "" },
                self.line(then, t)
            ),
            Effect::PutCard {
                what,
                to,
                who,
                that_player,
                their,
                random,
                rest,
                attacking,
            } => {
                use crate::ast::CardWords;
                use antikythera_core::card::CardDest;
                let w = match what {
                    CardWords::It => "it",
                    CardWords::ThatCard => "that card",
                    CardWords::AllRevealed => "all revealed",
                    CardWords::RevealedNotCast => "all revealed not cast this way",
                    CardWords::Those => "those revealed",
                    CardWords::TheRevealed => "the revealed",
                    CardWords::TheRest => "the rest",
                    CardWords::OtherRevealed => "all other revealed",
                    CardWords::NoncreatureRevealed => "all noncreature revealed",
                    CardWords::TheNonland => "the nonland card",
                    CardWords::TheCreature => "the creature card",
                    CardWords::TheRevealedCard => "the revealed card",
                    CardWords::ExiledUnlessCast => {
                        return "put exiled card into hand unless cast".to_string();
                    }
                    CardWords::ExiledIfNotCast => {
                        return "put exiled card into hand if not cast".to_string();
                    }
                    CardWords::ExiledOtherwise => {
                        return "put exiled card into hand otherwise".to_string();
                    }
                    CardWords::ExiledIfNotCastThisWay => {
                        return "put exiled card into hand if not cast this way".to_string();
                    }
                    CardWords::RestOfExiled => {
                        return "put rest of exiled cards into hand".to_string();
                    }
                    CardWords::NotCastThisWay if *to == CardDest::Graveyard => {
                        return "put exiled cards not cast this way into graveyard".to_string();
                    }
                    CardWords::NotCastThisWay if *that_player => {
                        return "put exiled cards not cast this way on bottom of that library random"
                            .to_string();
                    }
                    CardWords::NotCastThisWay => {
                        return "put exiled cards not cast this way on bottom of library random"
                            .to_string();
                    }
                };
                let d = match to {
                    CardDest::Hand => "into hand",
                    CardDest::Graveyard if *that_player && *their => "into graveyard of owners",
                    CardDest::Graveyard if *that_player => "into graveyard of that player",
                    CardDest::Graveyard if *their => "into graveyard of their",
                    CardDest::Graveyard => "into graveyard",
                    CardDest::Battlefield { tapped: false } => "onto battlefield",
                    CardDest::Battlefield { tapped: true } => "onto battlefield tapped",
                    CardDest::LibraryBottom if *that_player => {
                        "on bottom of library of that player"
                    }
                    CardDest::LibraryBottom => "on bottom of library",
                };
                let dest = |to: &CardDest| match to {
                    CardDest::Hand => "into hand",
                    CardDest::Graveyard => "into graveyard",
                    CardDest::Battlefield { .. } => "onto battlefield",
                    CardDest::LibraryBottom => "on bottom of library",
                };
                let mut d = d.to_string();
                if *attacking {
                    d.push_str(" and attacking");
                }
                if *their && matches!(to, CardDest::Battlefield { .. }) {
                    d.push_str(" under your control");
                }
                if *random {
                    d.push_str(" random");
                }
                if let Some((to, random)) = rest {
                    let _ = write!(d, " and the rest {}", dest(to));
                    if *random {
                        d.push_str(" random");
                    }
                }
                match who {
                    None => format!("put {w} {d}"),
                    Some(r) => format!("{} puts {w} {d}", self.recipient(*r, t)),
                }
            }
            Effect::ExilePlayable {
                count,
                until,
                first,
                it,
                choose,
                choose_one,
                choose_then,
                from,
                possessive,
                this_way,
                remains,
                face_down,
                look_first,
                look_those,
                look_then,
                cond,
                rider,
                alt,
                by,
                spells,
                this_creature,
                equal,
                dig,
                dig_graveyard,
            } => {
                let mut s = format!(
                    "impulse {}{} {}",
                    if *equal { "equal " } else { "" },
                    num(*count),
                    match until {
                        _ if *remains => "remains",
                        antikythera_core::card::PlayUntil::ThisTurn => "this turn",
                        antikythera_core::card::PlayUntil::EndOfYourNextTurn => "next turn",
                        antikythera_core::card::PlayUntil::YourNextEndStep => "next end step",
                        antikythera_core::card::PlayUntil::Forever => "forever",
                        antikythera_core::card::PlayUntil::WhileYouControlSource =>
                            "while you control this",
                        antikythera_core::card::PlayUntil::UntilYourNextTurn => "before next turn",
                        antikythera_core::card::PlayUntil::UntilAnotherExiled =>
                            "until another exiled",
                        antikythera_core::card::PlayUntil::LoreCounterTurns => "lore turns",
                        antikythera_core::card::PlayUntil::DuringYourNextTurn => "during next turn",
                    }
                );
                if *this_creature {
                    s.push_str(" creature");
                }
                if *spells {
                    s.push_str(" spells");
                }
                if *dig > 0 {
                    let _ = write!(s, " dig {dig}");
                }
                if *dig_graveyard {
                    s.push_str(" graveyard");
                }
                if *first {
                    s.push_str(" first");
                }
                if *it {
                    s.push_str(" it");
                }
                if *choose {
                    s.push_str(" choose");
                }
                if *choose_one {
                    s.push_str(" one");
                }
                if *choose_then {
                    s.push_str(" then");
                }
                if *this_way {
                    s.push_str(" this way");
                }
                if *look_first && *face_down {
                    s.push_str(if *look_those {
                        " look those"
                    } else if *look_then {
                        " look then"
                    } else {
                        " look"
                    });
                }
                if *face_down {
                    s.push_str(" face down");
                }
                if let Some(w) = from {
                    let of = if *possessive { "from" } else { "of" };
                    let _ = write!(s, " {of} {}", self.recipient(*w, t));
                }
                if let Some(w) = by {
                    let _ = write!(s, " by {}", self.recipient(*w, t));
                }
                if let Some(c) = cond {
                    let _ = write!(s, " if {}", static_cond(c));
                }
                s.push_str(&rider_text(rider.as_ref()));
                if let Some(a) = alt {
                    let _ = write!(
                        s,
                        " instead count {} if {}",
                        num(a.1),
                        instead_cond_text(&a.0)
                    );
                }
                s
            }
            Effect::ExileTop {
                count,
                who,
                face,
                of,
                their,
            } => {
                let n = num(*count);
                let cs = if *count == Num::N(1) { "card" } else { "cards" };
                let face = match face {
                    antikythera_core::card::ExileFace::Up => "",
                    antikythera_core::card::ExileFace::Down => " face down",
                    antikythera_core::card::ExileFace::Look => " face down look",
                };
                match who {
                    Some(_) if *their => format!("exile top {n} {cs} of their{face}"),
                    Some(w) if *of => {
                        format!("exile top {n} {cs} of {}{face}", self.recipient(*w, t))
                    }
                    None => format!("exile top {n} {cs}{face}"),
                    Some(w) => format!("{} exiles top {n} {cs}{face}", self.recipient(*w, t)),
                }
            }
            Effect::Dig {
                count,
                filter: f,
                optional,
                all,
                rest_graveyard,
                reveal_top,
                revealing,
                take,
                take_num,
                total_mv,
                also,
                also2,
                random,
                then,
                top,
                onto,
                that_card,
                short,
                reword,
                rest_revealed,
                shuffle,
                at_random,
                split,
                among,
                alt,
                until,
                field,
                second,
                exile_plot,
                rest_hand,
                rest_exile,
                onto_counters,
                else_hand,
                exile,
                cast,
                cloak,
                graveyard,
                transform,
                joined,
                per,
            } => {
                let mut s = format!("dig {}", num(*count));
                if *until {
                    s.push_str(" until");
                }
                if *then {
                    s.push_str(" then");
                }
                if *reveal_top {
                    s.push_str(" reveal");
                }
                s.push_str(" take");
                match per {
                    Some(antikythera_core::card::DigPer::CardType) => s.push_str(" each type"),
                    Some(antikythera_core::card::DigPer::YourPermanentsColor) => {
                        s.push_str(" each color");
                    }
                    None => {}
                }
                if *all {
                    s.push_str(" all");
                }
                if let Some(n) = take_num {
                    let _ = write!(s, " {}", num(*n));
                } else if *take == crate::ast::ANY_NUMBER {
                    s.push_str(" any");
                } else if *take != 1 {
                    let _ = write!(s, " {take}");
                }
                match f {
                    Some(f) => {
                        // `take with kicker card`: no type, not "permanent"
                        // (which a dig reads as "permanent card").
                        let words = filter(f);
                        let words = words
                            .strip_prefix("permanent with ")
                            .map_or(words.clone(), |w| format!("with {w}"));
                        let _ = write!(s, " {words} card");
                    }
                    None => s.push_str(" card"),
                }
                if let Some(t) = total_mv {
                    let _ = write!(s, " with total mana value {} or less", num(*t));
                }
                if let Some(a) = also {
                    let _ = write!(s, " and {} card", filter(a));
                }
                if let Some(a) = also2 {
                    let _ = write!(s, " and {} card", filter(a));
                }
                if *at_random {
                    s.push_str(" at random");
                }
                if *optional {
                    s.push_str(" may");
                }
                if *revealing {
                    s.push_str(" revealing");
                }
                if *that_card {
                    s.push_str(" that card");
                }
                if let Some(fd) = field {
                    s.push_str(" field");
                    if let Some(c) = &fd.cond {
                        let _ = write!(s, " if {}", static_cond(c));
                    }
                    if let Some(m) = fd.max_mv {
                        let _ = write!(s, " with mana value {m} or less");
                    }
                    if fd.haste {
                        s.push_str(" haste");
                    }
                }
                if *top {
                    s.push_str(" top");
                }
                if *exile_plot {
                    s.push_str(" exile plotted");
                }
                if *exile {
                    s.push_str(" exile");
                }
                if *cast {
                    s.push_str(" cast free");
                }
                if *cloak {
                    s.push_str(" cloak");
                }
                if *graveyard {
                    s.push_str(" into graveyard");
                }
                if let Some(tapped) = onto {
                    s.push_str(" onto battlefield");
                    if *tapped {
                        s.push_str(" tapped");
                    }
                    if *transform {
                        s.push_str(" transform");
                    }
                    if *else_hand {
                        s.push_str(" else hand");
                    }
                    if let Some((m, n)) = onto_counters {
                        let _ = write!(s, " counters {n} if mana value {m} or less");
                    }
                }
                if let Some(sec) = second {
                    let _ = write!(s, " then any {} card onto battlefield", filter(&sec.0));
                    if sec.1 {
                        s.push_str(" tapped");
                    }
                }
                if let Some((a, b)) = split {
                    let _ = write!(s, " split {} card {} card", filter(a), filter(b));
                }
                s.push_str(if *shuffle {
                    " rest shuffle"
                } else if *rest_graveyard {
                    " rest graveyard"
                } else if *rest_hand {
                    " rest hand"
                } else if *rest_exile {
                    " rest exile"
                } else {
                    " rest bottom"
                });
                if *random {
                    s.push_str(" random");
                }
                if *reword {
                    s.push_str(" reword");
                }
                if *short {
                    s.push_str(" short");
                }
                if *joined {
                    s.push_str(" joined");
                }
                if *rest_revealed {
                    s.push_str(" revealed");
                }
                if *among {
                    s.push_str(" among");
                }
                if let Some(a) = alt {
                    s.push_str(" instead");
                    if let Some(l) = &a.label {
                        let _ = write!(s, " label {l:?}");
                    }
                    match a.wording {
                        crate::ast::InsteadWording::Lead => s.push_str(" lead"),
                        crate::ast::InsteadWording::After => s.push_str(" after"),
                        _ => {}
                    }
                    if a.otherwise {
                        s.push_str(" otherwise");
                    }
                    if a.end {
                        s.push_str(" end");
                    }
                    if a.rest {
                        s.push_str(" rest");
                    }
                    if let Some(c) = a.count {
                        let _ = write!(s, " count {}", num(c));
                    }
                    if a.all {
                        s.push_str(" take all");
                    } else if a.take == Some(crate::ast::ANY_NUMBER) {
                        s.push_str(" take any");
                    } else if let Some(k) = a.take {
                        let _ = write!(s, " take {k}");
                    }
                    if let Some(tapped) = a.onto {
                        s.push_str(" otherwise onto battlefield");
                        if tapped {
                            s.push_str(" tapped");
                        }
                    }
                    let _ = write!(s, " if {}", instead_cond_text(&a.cond));
                }
                s
            }
            Effect::Modes(modes) | Effect::ModesTwo(modes) => {
                let mut s = if matches!(effect, Effect::ModesTwo(_)) {
                    "choose two {\n".to_string()
                } else {
                    "choose one {\n".to_string()
                };
                for m in modes {
                    let mut inner = String::new();
                    body(
                        &mut inner,
                        "    ",
                        &mode_head(m),
                        &m.effects,
                        &m.targets,
                        &self.groups,
                    );
                    s.push_str(&inner);
                }
                s.push_str("  }");
                s
            }
            Effect::ModesOf(..) | Effect::ModesIf(..) => {
                let (head, modes) = match effect {
                    Effect::ModesOf(h, m) => (mode_head_dsl(*h), m),
                    Effect::ModesIf(c, m) => {
                        (format!("choose one or more if {}", static_cond(c)), m)
                    }
                    _ => unreachable!(),
                };
                let mut s = format!("{head} {{\n");
                for m in modes {
                    let mut inner = String::new();
                    body(
                        &mut inner,
                        "    ",
                        &mode_head(m),
                        &m.effects,
                        &m.targets,
                        &self.groups,
                    );
                    s.push_str(&inner);
                }
                s.push_str("  }");
                s
            }
            Effect::SwitchPt { to } => format!("switch pt of {}", self.recipient(*to, t)),
            Effect::GrantFlashback {
                to,
                that_card,
                harmonize,
                free,
                embalm,
            } => format!(
                "{} gains {}{}{}",
                self.recipient(*to, t),
                if *embalm {
                    "embalm"
                } else if *harmonize {
                    "harmonize"
                } else {
                    "flashback"
                },
                if *free { " {0}" } else { "" },
                if *that_card { " that card" } else { "" }
            ),
            Effect::GrantGraveyardCast(f) => format!("grant graveyard cast to {} cards", filter(f)),
            Effect::GrantFlashbackAll(f) => format!("grant flashback to {} cards", filter(f)),
            Effect::GraveCastTurn {
                cards,
                rider,
                subtype,
            } => format!(
                "graveyard {} this turn {}cards{}{}{}{}",
                if rider.lands { "play" } else { "cast" },
                if *cards == Filter::default() {
                    String::new()
                } else {
                    format!("{} ", filter(cards))
                },
                grave_rider(rider),
                if rider.this_turn_after { " after" } else { "" },
                if rider.one { " one" } else { "" },
                subtype
                    .as_ref()
                    .map_or(String::new(), |s| format!(" is {s}"))
            ),
            Effect::ProtectionOr { to, filter: f } => format!(
                "{} gains protection from {} or from color of choice",
                self.recipient(*to, t),
                filter(f)
            ),
            Effect::AllLandTypes { to } => {
                format!("{} gains all basic land types", self.recipient(*to, t))
            }
            Effect::LosesLandTypes { to, abilities, has } => format!(
                "{} loses all land types{}{}",
                self.recipient(*to, t),
                if *abilities { " and abilities" } else { "" },
                has.as_ref().map_or_else(String::new, |a| format!(
                    " and has ability {{ {} }}",
                    nested(a, &self.groups)
                )),
            ),
            Effect::CreatureTypes { to, all } => format!(
                "{} {} all creature types",
                self.recipient(*to, t),
                if *all { "gains" } else { "loses" }
            ),
            Effect::GainsAndLoses {
                to,
                abilities,
                indefinite,
                keeps,
            } => {
                let parts: Vec<String> = abilities
                    .iter()
                    .map(|a| {
                        granted_mechanic(a)
                            .unwrap_or_else(|| format!("ability {{ {} }}", nested(a, &self.groups)))
                    })
                    .collect();
                format!(
                    "{} gains {}{}{}",
                    self.recipient(*to, t),
                    parts.join(" and "),
                    if *keeps {
                        ""
                    } else {
                        " and loses all other abilities"
                    },
                    if *indefinite { " indefinitely" } else { "" }
                )
            }
            Effect::GrantAbility { ability, to } => match granted_mechanic(ability) {
                Some(m) => format!("{} gains {m}", self.recipient(*to, t)),
                None => format!(
                    "{} gains ability {{ {} }}",
                    self.recipient(*to, t),
                    nested(ability, &self.groups)
                ),
            },
            Effect::ReturnChosen {
                count,
                filter: f,
                who: Some(who),
            } => format!(
                "{} returns {} {}",
                self.recipient(*who, t),
                num(*count),
                filter(f)
            ),
            Effect::ReturnChosen {
                count, filter: f, ..
            } => {
                format!("return {} {} chosen", num(*count), filter(f))
            }
            Effect::BlocksIfAble { blocker, attacker } => format!(
                "{} blocks {} if able",
                self.recipient(*blocker, t),
                self.recipient(*attacker, t)
            ),
            Effect::CantBlockThis { blocker, attacker } => format!(
                "{} can't block {}",
                self.recipient(*blocker, t),
                self.recipient(*attacker, t)
            ),
            Effect::CantBeRegenerated { to } => {
                format!("{} can't be regenerated", self.recipient(*to, t))
            }
            Effect::SkipNext {
                bare: true,
                what: antikythera_core::card::SkipWhat::Turns(Num::N(1)),
                ..
            } => "skip next turn".to_string(),
            Effect::SkipNext {
                bare: true,
                what: antikythera_core::card::SkipWhat::UntapStep,
                ..
            } => "skip untap step of that turn".to_string(),
            Effect::SkipNext {
                who,
                what: antikythera_core::card::SkipWhat::ControlledCreatureUntap,
                bare: true,
            } => format!(
                "{} skips next controlled creature untap worded the player",
                self.recipient(*who, t)
            ),
            Effect::SkipNext { who, what, .. } => {
                let v = if *who == Recipient::You {
                    "skip"
                } else {
                    "skips"
                };
                let w = match what {
                    antikythera_core::card::SkipWhat::DrawStep => "draw step",
                    antikythera_core::card::SkipWhat::CombatPhase => "combat phase",
                    antikythera_core::card::SkipWhat::CombatPhaseThisTurn => {
                        "combat phase this turn"
                    }
                    antikythera_core::card::SkipWhat::CreatureUntap => "creature untap",
                    antikythera_core::card::SkipWhat::ControlledCreatureUntap => {
                        "controlled creature untap"
                    }
                    antikythera_core::card::SkipWhat::UntapStep => "untap step",
                    antikythera_core::card::SkipWhat::Turns(Num::N(1)) => "turn",
                    antikythera_core::card::SkipWhat::Turns(_) => "",
                };
                let w = match what {
                    antikythera_core::card::SkipWhat::Turns(n) if w.is_empty() => {
                        format!("{} turns", num(*n))
                    }
                    _ => w.to_string(),
                };
                format!("{} {v} next {w}", self.recipient(*who, t))
            }
            Effect::AssignsNoCombatDamage { to } => {
                format!(
                    "{} assigns no combat damage this turn",
                    self.recipient(*to, t)
                )
            }
            Effect::ExtraTurns { who, n, no_powerup } => {
                let v = if *who == Recipient::You {
                    "take"
                } else {
                    "takes"
                };
                let rider = if *no_powerup { " without power-up" } else { "" };
                if *n == Num::N(1) {
                    format!("{} {v} extra turn{rider}", self.recipient(*who, t))
                } else {
                    format!(
                        "{} {v} {} extra turns{rider}",
                        self.recipient(*who, t),
                        num(*n)
                    )
                }
            }
            Effect::AddedCombatAttackers(f) => {
                format!("only {} can attack during that combat phase", filter(f))
            }
            Effect::ExtraSteps {
                step,
                n,
                after_phase,
                who,
            } => {
                let noun = match step {
                    antikythera_core::turn::Step::Untap => "beginning phase",
                    antikythera_core::turn::Step::End => "end step",
                    _ => "upkeep step",
                };
                let plural = if *n == Num::N(1) { "" } else { "s" };
                let after = if *after_phase { "phase" } else { "step" };
                let rest = format!("additional {noun}{plural} after this {after}");
                match who {
                    None => rest,
                    Some(w) => {
                        let v = if *w == Recipient::You { "get" } else { "gets" };
                        let count = if *n == Num::N(1) {
                            String::new()
                        } else {
                            format!("{} ", num(*n))
                        };
                        format!("{} {v} {count}{rest}", self.recipient(*w, t))
                    }
                }
            }
            Effect::AdditionalPhases {
                combats,
                main,
                leading,
                main_phase,
            } => {
                let phases = if *combats == 1 {
                    "additional combat phase".to_string()
                } else {
                    format!("{combats} additional combat phases")
                };
                let then = if *main { " then main phase" } else { "" };
                if *leading {
                    let m = if *main_phase { "main " } else { "" };
                    format!("after this {m}phase, {phases}{then}")
                } else {
                    format!("{phases} after this phase{then}")
                }
            }
            Effect::SkipNextUntap { to, steps } => format!(
                "{} doesn't untap next untap step{}",
                self.recipient(*to, t),
                if *steps { "s" } else { "" }
            ),
            Effect::PutFromHand {
                filter: f,
                tapped,
                also,
                attacking,
                blocking,
            } => format!(
                "put {}{} from hand onto battlefield{}",
                put_from_hand_words(f),
                also.as_ref()
                    .map_or_else(String::new, |g| format!(" and {} card", filter(g))),
                match (*tapped, *attacking, *blocking) {
                    (true, true, _) => " tapped and attacking",
                    (true, false, _) => " tapped",
                    (false, _, true) => " blocking that creature",
                    _ => "",
                }
            ),
            Effect::AddEnergy { count, who } => {
                let v = if *who == Recipient::You {
                    "get"
                } else {
                    "gets"
                };
                format!("{} {v} {} energy", self.recipient(*who, t), num(*count))
            }
            Effect::PayEnergy(antikythera_core::card::PAY_ANY_ENERGY) => {
                "pay any energy".to_string()
            }
            Effect::PayEnergy(n) => format!("pay {n} energy"),
            Effect::AddPoison { count, who } => {
                let v = if *who == Recipient::You {
                    "get"
                } else {
                    "gets"
                };
                format!(
                    "{} {v} {} poison counters",
                    self.recipient(*who, t),
                    num(*count)
                )
            }
            Effect::LoseLife { amount, who } => {
                let v = if *who == Recipient::You {
                    "lose"
                } else {
                    "loses"
                };
                if let Some(h) = half(*amount) {
                    return format!("{} {v} {h}", self.recipient(*who, t));
                }
                format!("{} {v} {} life", self.recipient(*who, t), num(*amount))
            }
            Effect::LoseGame { who } => {
                let v = if *who == Recipient::You {
                    "lose"
                } else {
                    "loses"
                };
                format!("{} {v} game", self.recipient(*who, t))
            }
            Effect::GroupDamagesOwn {
                by,
                amount,
                attached,
            } => format!(
                "{} deals {} damage to {}",
                self.recipient(*by, t),
                num(*amount),
                if *attached {
                    "its attached"
                } else {
                    "its controller"
                }
            ),
            Effect::LoseHalfLife { who } => {
                let v = if *who == Recipient::You {
                    "lose"
                } else {
                    "loses"
                };
                format!("{} {v} half life", self.recipient(*who, t))
            }
            Effect::DrawCards { count, who } => match who {
                None => format!("draw {} {}", num(*count), cards(*count)),
                Some(w) => {
                    let v = match w {
                        Recipient::You => "draw",
                        Recipient::YouAndTarget(_) => "each draw",
                        _ => "draws",
                    };
                    format!(
                        "{} {v} {} {}",
                        self.recipient(*w, t),
                        num(*count),
                        cards(*count)
                    )
                }
            },
            Effect::Mill {
                count: Num::N(antikythera_core::card::MILL_BOTTOM),
                who: Some(w),
            } => {
                let v = if *w == Recipient::You { "put" } else { "puts" };
                format!("{} {v} bottom card into graveyard", self.recipient(*w, t))
            }
            Effect::Mill { count, who } => match who {
                None => format!("mill {} {}", num(*count), cards(*count)),
                Some(w) => {
                    let v = if *w == Recipient::You {
                        "mill"
                    } else {
                        "mills"
                    };
                    if let Some(h) = half(*count) {
                        return format!("{} {v} {h}", self.recipient(*w, t));
                    }
                    format!(
                        "{} {v} {} {}",
                        self.recipient(*w, t),
                        num(*count),
                        cards(*count)
                    )
                }
            },
            Effect::AddCounters { kind, count, to } if equal_before(*count).is_some() => format!(
                "put {} equal {} on {}",
                counter(*kind, *count),
                equal_before(*count).unwrap_or_default(),
                self.recipient(*to, t)
            ),
            Effect::AddCounters { kind, count, to } => format!(
                "put {} {} on {}",
                num(*count),
                counter(*kind, *count),
                self.recipient(*to, t)
            ),
            Effect::AddCountersChosen {
                kind,
                count,
                filter: f,
            } => format!(
                "put {} {} on 1 chosen {}",
                num(*count),
                counter(*kind, *count),
                filter(f)
            ),
            Effect::CountersEachColor {
                kind,
                count,
                filter: f,
                win_at,
            } => {
                let win = if *win_at > 0 {
                    format!(" win {win_at}")
                } else {
                    String::new()
                };
                format!(
                    "for each color put {} {} on chosen {} of that color{win}",
                    num(*count),
                    counter(*kind, *count),
                    filter(f)
                )
            }
            Effect::AddCountersOneOf {
                kind,
                count,
                either,
                ..
            } => format!(
                "put {} {} on {} of them",
                num(*count),
                counter(*kind, *count),
                if *either { "either" } else { "one" }
            ),
            Effect::AddCountersCapped {
                kind,
                count,
                to,
                cap: u32::MAX,
            } => format!(
                "put up to {} {} on {}",
                num(*count),
                counter(*kind, Num::N(2)),
                self.recipient(*to, t)
            ),
            Effect::AddCountersCapped {
                kind,
                count,
                to,
                cap,
            } => format!(
                "put up to {} {} on {} capped {cap}",
                num(*count),
                counter(*kind, Num::N(2)),
                self.recipient(*to, t)
            ),
            Effect::AddCounterList { counters, to } => format!(
                "put {} on {}",
                counters
                    .iter()
                    .map(|(k, n)| format!("{} {}", num(*n), counter(*k, *n)))
                    .collect::<Vec<_>>()
                    .join(" and "),
                self.recipient(*to, t)
            ),
            Effect::DealDamageEvenly { amount, to } => format!(
                "deal {} damage divided evenly among {}",
                num(*amount),
                self.recipient(*to, t)
            ),
            Effect::DealDamageDivided { amount, to } => format!(
                "deal {} damage divided among {}",
                num(*amount),
                self.recipient(*to, t)
            ),
            Effect::DistributeCountersChosen {
                kind,
                count,
                filter: f,
            } => format!(
                "distribute {} {} among any number of {}",
                num(*count),
                counter(*kind, *count),
                filter(f)
            ),
            Effect::DistributeCounters { kind, count, to } => format!(
                "distribute {} {} among {}",
                num(*count),
                counter(*kind, *count),
                self.recipient(*to, t)
            ),
            Effect::RemoveAllWorded {
                kind,
                to,
                all,
                them_all,
            } => format!(
                "remove all {} from {} worded {}them{}",
                counter(*kind, Num::N(2)),
                self.recipient(*to, t),
                if *all { "all of " } else { "" },
                if *them_all { " all" } else { "" }
            ),
            Effect::RemoveCounters { kind, count, to } => format!(
                "remove {} {} from {}",
                if *count == Num::N(antikythera_core::card::REMOVE_ALL) {
                    "all".to_string()
                } else {
                    num(*count)
                },
                counter(*kind, *count),
                self.recipient(*to, t)
            ),
            Effect::TriggerAgainWhileTapped { to } => {
                format!("trigger again while tapped {}", self.recipient(*to, t))
            }
            Effect::ChosenCounterKind { kinds, to } => format!(
                "put choice {} counter on {}",
                kinds
                    .iter()
                    .map(|k| k.name())
                    .collect::<Vec<_>>()
                    .join(", "),
                self.recipient(*to, t)
            ),
            Effect::RandomCounterKind { kinds, to } => format!(
                "random counter kind on {} from {}",
                self.recipient(*to, t),
                kinds
                    .iter()
                    .map(|k| k.name())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Effect::AddOrRemoveEachKind { to } => {
                format!(
                    "add or remove counter of each kind on {}",
                    self.recipient(*to, t)
                )
            }
            Effect::AddCounterChosen { to, additional } => {
                format!(
                    "put {} counter of chosen kind on {}",
                    if *additional { "additional" } else { "another" },
                    self.recipient(*to, t)
                )
            }
            Effect::RemoveCounterChosen {
                to, up_to_x: true, ..
            } => format!("remove up to X counters from {}", self.recipient(*to, t)),
            Effect::RemoveCounterChosen {
                to,
                up_to,
                kind: Some(k),
                ..
            } => format!(
                "remove up to {up_to} {} from {}",
                counter(*k, Num::N(2)),
                self.recipient(*to, t)
            ),
            Effect::RemoveCounterChosen { to, up_to: 0, .. } => {
                format!("remove 1 counter from {}", self.recipient(*to, t))
            }
            Effect::RemoveCounterChosen {
                to, up_to: u8::MAX, ..
            } => {
                format!("remove any number counters from {}", self.recipient(*to, t))
            }
            Effect::RemoveCounterChosen { to, up_to, .. } => {
                format!(
                    "remove up to {up_to} counters from {}",
                    self.recipient(*to, t)
                )
            }
            Effect::KeywordCountersFrom { from, kinds } => format!(
                "keyword counters {} from {}",
                kinds
                    .iter()
                    .map(|k| k.name())
                    .collect::<Vec<_>>()
                    .join(", "),
                self.recipient(*from, t)
            ),
            Effect::RemoveAllCounters { to } => {
                format!("remove all counters from {}", self.recipient(*to, t))
            }
            Effect::ReturnToHand {
                what,
                put: true,
                owner_hand,
                your_hand,
                ..
            } => format!(
                "put {} into {}hand",
                self.recipients(what, t),
                if *owner_hand {
                    "owner's "
                } else if *your_hand {
                    "your "
                } else {
                    ""
                }
            ),
            Effect::ReturnToHand {
                what,
                owner_hand,
                your_hand,
                ..
            } => format!(
                "return {} to {}",
                self.recipients(what, t),
                if *owner_hand {
                    "owner's hand"
                } else if *your_hand {
                    "your hand"
                } else {
                    "hand"
                }
            ),
            Effect::ReturnToBattlefield {
                what,
                counters,
                tapped,
                under_you,
                under_opponent,
                attached,
                put,
                attacking,
                additional,
                more,
                if_creature,
                if_creature_late,
                if_creature_way,
                transformed,
                owners,
                front_up,
                first,
                enters_attacking,
                no_zone,
            } => {
                let mut s = if *put {
                    format!("put {} onto battlefield", self.recipient(*what, t))
                } else if *no_zone {
                    format!("return {}", self.recipient(*what, t))
                } else {
                    format!("return {} to battlefield", self.recipient(*what, t))
                };
                if *first {
                    s.push_str(" first");
                }
                if *tapped && !*enters_attacking {
                    s.push_str(" tapped");
                }
                if *attacking && !*enters_attacking {
                    s.push_str(if *tapped {
                        " and attacking"
                    } else {
                        " attacking"
                    });
                }
                if *transformed {
                    s.push_str(if *tapped {
                        " and transformed"
                    } else {
                        " transformed"
                    });
                }
                if *front_up {
                    s.push_str(" front face up");
                }
                if *owners {
                    s.push_str(" under owners' control");
                }
                if *under_you {
                    s.push_str(" under your control");
                }
                if *under_opponent {
                    s.push_str(" under an opponent's control");
                }
                if let Some((kind, antikythera_core::card::RETURN_ONE_FEWER)) = counters {
                    let _ = write!(s, " with one fewer {}", counter(*kind, Num::N(1)));
                } else if let Some((kind, antikythera_core::card::RETURN_X)) = counters {
                    let _ = write!(s, " with x additional {}", counter(*kind, Num::N(1)));
                } else if let Some((kind, n)) = counters {
                    let add = if *additional { "additional " } else { "" };
                    let _ = write!(s, " with {n} {add}{}", counter(*kind, Num::N(*n)));
                    if let Some((k, m)) = more {
                        let _ = write!(s, " and {m} {}", counter(*k, Num::N(*m)));
                    }
                    if *if_creature {
                        s.push_str(" if creature");
                    }
                    if *if_creature_late {
                        s.push_str(" late");
                    }
                    if *if_creature_way {
                        s.push_str(" this way");
                    }
                }
                if let Some(a) = attached {
                    let _ = write!(s, " attached to {}", self.recipient(*a, t));
                }
                if *enters_attacking {
                    s.push_str("; it enters tapped and attacking that player");
                }
                s
            }
            Effect::Regenerate { to } => format!("regenerate {}", self.recipient(*to, t)),
            Effect::Assimilate { what } => format!("assimilate {}", self.recipient(*what, t)),
            Effect::Exile { what } => format!("exile {}", self.recipients(what, t)),
            Effect::Airbend { what } => format!("airbend {}", self.recipients(what, t)),
            Effect::ExchangeControl { what } => {
                format!("exchange control of {}", self.recipients(what, t))
            }
            Effect::ExchangeLifeBetween { who } => {
                format!("{} exchange life totals", self.recipient(*who, t))
            }
            Effect::OwnerMayTop { what, damage } => format!(
                "owner may top {} dealing {damage} damage else bottom",
                self.recipient(*what, t)
            ),
            Effect::CantAttackThisTurn { who } => {
                format!("{} can't attack this turn", self.recipient(*who, t))
            }
            Effect::CantAttackYouThisTurn { who } => format!(
                "{} can't attack you or planeswalkers this turn",
                self.recipient(*who, t)
            ),
            Effect::OpponentsCastFromHandOnly => {
                "opponents cast only from hand until your next turn".to_string()
            }
            Effect::ControlPlayer { who, combat_only } => format!(
                "you control {} during their next {}",
                self.recipient(*who, t),
                if *combat_only { "combat phase" } else { "turn" }
            ),
            Effect::CrossReveal { who } => {
                format!("{} cross reveal top card", self.recipient(*who, t))
            }
            Effect::ExchangeLife { with } => {
                format!("exchange life totals with {}", self.recipient(*with, t))
            }
            Effect::ExchangeLifePt {
                who,
                with,
                toughness,
            } => format!(
                "exchange life total{} with {} {}",
                if *who == Recipient::You {
                    String::new()
                } else {
                    format!(" of {}", self.recipient(*who, t))
                },
                self.recipient(*with, t),
                if *toughness { "toughness" } else { "power" }
            ),
            Effect::GiveControl {
                of,
                to: Recipient::You,
                ..
            } => format!(
                "you gain control of {} indefinitely",
                self.recipient(*of, t)
            ),
            Effect::GiveControl {
                of,
                to,
                untap,
                they_own,
            } => format!(
                "{} gains control of {}{}{}",
                self.recipient(*to, t),
                self.recipient(*of, t),
                if *they_own { " they own" } else { "" },
                if *untap { " and untaps it" } else { "" }
            ),
            Effect::GraveyardToBattlefield {
                filter: f,
                each_player: true,
                each: true,
                counters: Some((k, n)),
                ..
            } => format!(
                "each player returns each {} card from their graveyard to battlefield with additional {n} {}",
                filter(f),
                counter(*k, Num::N(*n))
            ),
            Effect::GraveyardToBattlefield {
                filter: f,
                tapped,
                all_graveyards: true,
                each_player: true,
                each: true,
                ..
            } => format!(
                "return all {} card from all graveyards to battlefield{} under owners control",
                filter(f),
                if *tapped { " tapped" } else { "" }
            ),
            Effect::GraveyardToBattlefield {
                filter: f,
                tapped,
                each_player: true,
                each: true,
                ..
            } => format!(
                "each player returns all {} card from their graveyard to battlefield{}",
                filter(f),
                if *tapped { " tapped" } else { "" }
            ),
            Effect::GraveyardToBattlefield {
                filter: f,
                tapped,
                each_player: true,
                ..
            } => format!(
                "each player returns all {} card from their graveyard not this way to battlefield{}",
                filter(f),
                if *tapped { " tapped" } else { "" }
            ),
            Effect::GraveyardToBattlefield {
                filter: f,
                tapped,
                all_graveyards: true,
                ..
            } if f.who == Some(Who::Opponents) => {
                let mut g = f.clone();
                g.who = None;
                g.status.put_there_this_turn = false;
                g.status.from_battlefield = false;
                g.put_there_anywhere = false;
                let put = if f.status.put_there_this_turn {
                    if f.status.from_battlefield {
                        " put there from battlefield this turn"
                    } else if f.put_there_anywhere {
                        " put there from anywhere this turn"
                    } else {
                        " put there this turn"
                    }
                } else {
                    ""
                };
                let what = if g == Filter::default() {
                    "card".to_string()
                } else {
                    format!("{} card", filter(&g))
                };
                format!(
                    "put all {what} from opponents graveyards{put} onto battlefield{} under your control",
                    if *tapped { " tapped" } else { "" }
                )
            }
            Effect::GraveyardToBattlefield {
                filter: f,
                tapped,
                all_graveyards: true,
                ..
            } => format!(
                "put all {} card from all graveyards onto battlefield{} under your control",
                filter(f),
                if *tapped { " tapped" } else { "" }
            ),
            // `return all card ...`: any card (an empty filter would
            // print "permanent").
            Effect::GraveyardToHand {
                filter: f,
                each_player: true,
            } => format!(
                "each player returns all {} card from their graveyard to hand",
                filter(f)
            ),
            Effect::GraveyardToHand { filter: f, .. } if *f == Filter::default() => {
                "return all card from your graveyard to hand".to_string()
            }
            // `return all creature card from your graveyard put there from
            // battlefield this turn to hand` (the condition after the zone).
            Effect::GraveyardToHand { filter: f, .. } if f.status.put_there_this_turn => {
                format!("return all {} to hand", put_there_group(f, filter))
            }
            Effect::GraveyardToBattlefield {
                filter: f,
                tapped,
                each: false,
                all_graveyards: false,
                each_player: false,
                ..
            } if f.status.put_there_this_turn => format!(
                "return all {} to battlefield{}",
                put_there_group(f, filter),
                if *tapped { " tapped" } else { "" }
            ),
            Effect::GraveyardToHand { filter: f, .. } => {
                format!("return all {} card from your graveyard to hand", filter(f))
            }
            Effect::GraveyardToBattlefield {
                filter: f,
                tapped,
                each,
                ..
            } => format!(
                "return {} {} card from your graveyard to battlefield{}",
                if *each { "each" } else { "all" },
                filter(f),
                if *tapped { " tapped" } else { "" }
            ),
            Effect::ExileUntil { what } => {
                format!("exile {} until this leaves", self.recipient(*what, t))
            }
            Effect::ExileUntilHost { what, host } => {
                let w = self.recipient(*what, t);
                format!("exile {w} until {} leaves", self.recipient(*host, t))
            }
            Effect::ExileAllGraveyards => "exile all graveyards".to_string(),
            Effect::SuspendSpell(n) => format!("exile that spell suspended {n}"),
            Effect::SuspendSelf(n) => format!("exile this suspended {n}"),
            Effect::SuspendCard { what, n } => {
                format!("exile {} suspended {n}", self.recipient(*what, t))
            }
            Effect::ExileAllCardsFromAllGraveyards => {
                "exile all cards from all graveyards".to_string()
            }
            Effect::ExileAllHandsAndGraveyards => {
                "exile all cards from all hands and graveyards".to_string()
            }
            Effect::BattlefieldAndGraveyards { filter: f, to_hand } => {
                if *to_hand {
                    format!(
                        "return all {} from battlefield and graveyards to hand",
                        filter(f)
                    )
                } else {
                    format!("exile all {} from battlefield and graveyards", filter(f))
                }
            }
            Effect::ExileOpponentsGraveyards => "exile graveyards of all opponents".to_string(),
            Effect::ExileGraveyard {
                who,
                filter: Some(f),
                hand,
            } => {
                let raw = f;
                let mut f = f.clone();
                f.status.put_there_this_turn = false;
                f.status.from_battlefield = false;
                f.put_there_anywhere = false;
                // `all card`: no filter (Identity Crisis).
                let f = if f == crate::ast::Filter::default() {
                    String::new()
                } else {
                    format!("{} ", filter(&f))
                };
                // The `put there` rider after the players (Cry of the
                // Carnarium).
                let put = if raw.status.put_there_this_turn {
                    if raw.status.from_battlefield {
                        " put there from battlefield this turn"
                    } else if raw.put_there_anywhere {
                        " put there from anywhere this turn"
                    } else {
                        " put there this turn"
                    }
                } else {
                    ""
                };
                format!(
                    "exile all {f}card from {}graveyard of {}{put}",
                    if *hand { "hand and " } else { "" },
                    self.recipient(*who, t)
                )
            }
            Effect::ExileGraveyard {
                who, filter: None, ..
            } => {
                format!("exile graveyard of {}", self.recipient(*who, t))
            }
            Effect::Sacrifice { what } => format!("sacrifice {}", self.recipient(*what, t)),
            Effect::SacrificedByController { what } => {
                format!(
                    "{} is sacrificed by its controller",
                    self.recipient(*what, t)
                )
            }
            Effect::SacrificeBy { who, what } => format!(
                "{} sacrifices {}",
                self.recipient(*who, t),
                self.recipient(*what, t)
            ),
            Effect::Tap { to } => format!("tap {}", self.recipients(to, t)),
            Effect::TapOrUntap { to } => format!("tap or untap {}", self.recipient(*to, t)),
            Effect::ExileSameName { what, any, draw } => format!(
                "exile {}same name as {} from its controller zones{}",
                if *any { "any number " } else { "" },
                self.recipient(*what, t),
                if *draw {
                    " then draws for each from hand"
                } else {
                    ""
                }
            ),
            Effect::ExileChosenName {
                who,
                limit,
                per_hand,
            } => format!(
                "exile {} with chosen name from zones of {}{}",
                match limit {
                    antikythera_core::card::NameSearch::All => "all".to_string(),
                    antikythera_core::card::NameSearch::AnyNumber => "any number".to_string(),
                    antikythera_core::card::NameSearch::UpTo(n) => format!("up to {n}"),
                },
                self.recipient(*who, t),
                match per_hand {
                    None => String::new(),
                    Some(crate::ast::PerHand::Draw) => " then draws for each from hand".to_string(),
                    Some(crate::ast::PerHand::Create(tok)) => {
                        format!(" then creates \"{tok}\" for each from hand")
                    }
                }
            ),
            Effect::BanOwnerName { what } => format!(
                "ban name of {} for owner until your next turn",
                self.recipient(*what, t)
            ),
            Effect::BanChosenName {
                opponents,
                lands,
                late,
            } => format!(
                "ban chosen name until your next turn{}{}{}",
                match opponents {
                    None => "",
                    Some(true) => " your opponents",
                    Some(false) => " opponents",
                },
                if *lands { " and lands" } else { "" },
                if *late { " late" } else { "" }
            ),
            Effect::NextSpellLess(n) => format!("next spell costs {{{n}}} less"),
            Effect::NextSpellFree(f) => format!("next {} spell free", filter(f)),
            Effect::SpellsFreeThisTurn => "may cast spells from hand free this turn".to_string(),
            Effect::OutsidePlayThisTurn => "may play outside this turn".to_string(),
            Effect::SpellsMoreThisTurn(n) => {
                format!("spells they cast cost {{{n}}} more this turn")
            }
            Effect::SpellsCost {
                filter: f,
                opponents,
                n,
            } => {
                let subject = if *f == Filter::default() {
                    String::new()
                } else {
                    format!(" {}", filter(f))
                };
                if *opponents {
                    format!("spells{subject} your opponents cast cost {{{n}}} more")
                } else {
                    format!("spells{subject} you cast cost {{{n}}} less")
                }
            }
            Effect::NextSpellFlash { filter: f, play } => {
                if *play {
                    format!("next {} card flash play", filter(f))
                } else {
                    format!("next {} spell flash", filter(f))
                }
            }
            Effect::NextSpellUncounterable => "next spell can't be countered".to_string(),
            Effect::SpellEntersWith { count, kind, .. } => format!(
                "that spell enters with {} additional {} counters",
                num(*count),
                kind.name()
            ),
            Effect::EntersWith { kind, count } => format!(
                "enters with {} {} {}",
                num(*count),
                kind.name(),
                if *count == Num::N(1) {
                    "counter"
                } else {
                    "counters"
                }
            ),
            Effect::SpellBloodthirst(n) => format!("that spell gains bloodthirst {n}"),
            Effect::SpellGains { keywords: ks, what } => format!(
                "{} {}",
                if *what == Recipient::Those(crate::ast::Those::Spells) {
                    "those spells gain"
                } else {
                    "that spell gains"
                },
                ks.iter()
                    .map(|k| keyword_name(*k))
                    .collect::<Vec<_>>()
                    .join(" and ")
            ),
            Effect::SpellsThisTurn {
                filter: f,
                less,
                affinity,
                next,
            } => {
                let subject = if *f == Filter::default() {
                    String::new()
                } else {
                    format!(" {}", filter(f))
                };
                if *next && affinity.is_none() {
                    match less {
                        Num::N(n) => format!("next{subject} spell costs {{{n}}} less"),
                        n => format!("next{subject} spell costs {{X}} less {}", num(*n)),
                    }
                } else if *next {
                    let a = affinity.as_ref().map(filter).unwrap_or_default();
                    format!("next{subject} spell has affinity for {a}")
                } else {
                    match less {
                        Num::N(n) => format!("spells{subject} cost {{{n}}} less this turn"),
                        n => format!("spells{subject} cost {{X}} less this turn {}", num(*n)),
                    }
                }
            }
            Effect::ExtraLandPlays(1) => "play additional land this turn".to_string(),
            Effect::ExtraLandPlays(antikythera_core::card::EXTRA_LANDS_X) => {
                "play x additional land this turn".to_string()
            }
            Effect::ExtraLandPlays(n) => format!("play {n} additional land this turn"),
            Effect::FaceDownSpellsLess(n) => {
                format!("face-down spells cost {{{n}}} less this turn")
            }
            Effect::Goad { what, spelled } => format!(
                "goad {}{}",
                if *spelled { "spelled " } else { "" },
                self.recipient(*what, t)
            ),
            Effect::ExileOnLeave { what, granted } => {
                let g = if *granted { " granted" } else { "" };
                format!("leaving exiles {}{g}", self.recipient(*what, t))
            }
            Effect::TurnFaceUp { what } => format!("turn face up {}", self.recipient(*what, t)),
            Effect::TurnFaceUpChosen { filter: f } => {
                format!("turn face up 1 {} chosen", filter(f))
            }
            Effect::ColorOfChoiceHexproof { to } => format!(
                "{} becomes color of choice and gains hexproof from that color",
                self.recipient(*to, t)
            ),
            Effect::TurnFaceDown { what } => {
                format!("turn face down {}", self.recipient(*what, t))
            }
            Effect::FlickerWith { also } => {
                format!("flicker this and up to 1 {} chosen", filter(also))
            }
            Effect::ReturnFaceDown {
                what,
                yours,
                either,
            } => format!(
                "return {} {}{}",
                self.recipient(*what, t),
                if *either {
                    "face up or face down"
                } else {
                    "face down"
                },
                if *yours { " yours" } else { "" }
            ),
            Effect::ReturnFaceDownTurnUp { what } => {
                format!(
                    "return {} face down then turn face up",
                    self.recipient(*what, t)
                )
            }
            Effect::RevealFaceDown { what } => {
                format!("reveal face-down {}", self.recipient(*what, t))
            }
            Effect::LookAtFaceDown { what } => {
                format!("look at face-down {}", self.recipient(*what, t))
            }
            Effect::LookAtPlayer { who } => {
                format!(
                    "look at hand top and face-down of {}",
                    self.recipient(*who, t)
                )
            }
            Effect::Detain { what, spelled } => format!(
                "detain {}{}",
                if *spelled { "spelled " } else { "" },
                self.recipient(*what, t)
            ),
            Effect::Untap { to, you } => format!(
                "{}untap {}",
                if *you { "you " } else { "" },
                self.recipients(to, t)
            ),
            Effect::RemoveFromCombat { what } => {
                format!("remove {} from combat", self.recipient(*what, t))
            }
            Effect::BecomeBlocked { what } => {
                format!("{} becomes blocked", self.recipient(*what, t))
            }
            Effect::Grant {
                keywords: ks,
                to,
                each,
                no_also,
                each_combat,
            } => {
                if *each_combat {
                    return format!(
                        "{} must be blocked each combat this turn if able",
                        self.recipient(*to, t)
                    );
                }
                let v = if matches!(
                    to,
                    Recipient::You
                        | Recipient::EachCreature
                        | Recipient::EachCreatureYouControl
                        | Recipient::EachPermanentYouControl
                        | Recipient::Group(_)
                        | Recipient::Those(_)
                ) {
                    "gain"
                } else {
                    "gains"
                };
                let each = if *each { " each" } else { "" };
                let no_also = if *no_also { "noalso " } else { "" };
                format!(
                    "{no_also}{}{each} {v} {}",
                    self.recipient(*to, t),
                    keywords(ks)
                )
            }
            Effect::GainControl { of, forever, you } => format!(
                "{}gain control of {}{}",
                if *you { "you " } else { "" },
                self.recipient(*of, t),
                if *forever { " indefinitely" } else { "" }
            ),
            Effect::Attach {
                what: Recipient::Source,
                to,
            } => format!("attach to {}", self.recipient(*to, t)),
            Effect::Attach { what, to } => format!(
                "attach {} to {}",
                self.recipient(*what, t),
                self.recipient(*to, t)
            ),
            Effect::Unattach { what } => format!("unattach {}", self.recipient(*what, t)),
            Effect::CreateToken {
                token,
                count,
                tapped,
                attacking,
                who,
                it_has,
                attached,
                sized,
                blocking,
            } => {
                let mut s = match who {
                    None => String::from("create"),
                    Some(Recipient::You) => String::from("you create"),
                    Some(w @ Recipient::YouAndTarget(_)) => {
                        format!("{} each create", self.recipient(*w, t))
                    }
                    Some(w) => format!("{} creates", self.recipient(*w, t)),
                };
                // A token name holding quotes ("... with \"{1}, Sacrifice
                // this token: ...\"", Mage's Attendant) escapes them.
                let token = token.replace('\\', "\\\\").replace('"', "\\\"");
                let _ = write!(
                    s,
                    " {}{} \"{token}\"",
                    num(*count),
                    match (*tapped, *attacking) {
                        (true, true) => " tapped and attacking",
                        (true, false) => " tapped",
                        (false, true) => " attacking",
                        (false, false) => "",
                    }
                );
                if *it_has {
                    s.push_str(" it has");
                }
                if let Some(a) = attached {
                    let _ = write!(s, " attached to {}", self.recipient(*a, t));
                }
                if let Some(n) = sized {
                    let _ = write!(s, " sized {}", num(*n));
                }
                if let Some(b) = blocking {
                    let _ = write!(s, " blocking {}", self.recipient(*b, t));
                }
                s
            }
            Effect::CreateTokenCopy {
                of,
                except,
                count,
                tapped,
                attacking,
                trailing,
                token_enters,
                who,
                each_opponent,
                alt_except,
            } => {
                let entry = match (*tapped && !*trailing, *attacking) {
                    (false, _) => "",
                    (true, false) => "tapped ",
                    (true, true) => "tapped and attacking ",
                };
                let create = match who {
                    None => String::from("create"),
                    Some(w) => format!("{} creates", self.recipient(*w, t)),
                };
                let mut s = if *count == Num::N(1) {
                    format!("{create} {entry}token copy of {}", self.recipient(*of, t))
                } else {
                    format!(
                        "{create} {} {entry}token copies of {}",
                        num(*count),
                        self.recipient(*of, t)
                    )
                };
                if *except {
                    s.push_str(" with exceptions");
                }
                if *alt_except {
                    s.push_str(" with exceptions alt");
                }
                if *trailing {
                    s.push_str(" entering tapped and attacking");
                }
                if *token_enters {
                    s.push_str(" entering after");
                }
                if *each_opponent {
                    s.push_str(" attacking each opponent");
                }
                s
            }
            Effect::CastCopy {
                what,
                free,
                wording,
                many,
                ..
            } if *wording == crate::ast::CopyCastWording::Create => format!(
                "create copy of {} may cast{}",
                self.recipient(*what, t),
                if *free { " free" } else { "" }
            ),
            Effect::CastCopy {
                what,
                free,
                wording,
                many,
                times,
            } => format!(
                "copy {}{}{} {}{}{}",
                match wording {
                    crate::ast::CopyCastWording::ThoseExiledCards => {
                        "those exiled cards".to_string()
                    }
                    crate::ast::CopyCastWording::ThoseCards => "those cards".to_string(),
                    crate::ast::CopyCastWording::ThatCard => "that card".to_string(),
                    _ => self.recipient(*what, t),
                },
                if *times == Num::N(1) {
                    String::new()
                } else {
                    format!(" times {}", num(*times))
                },
                if *wording == crate::ast::CopyCastWording::Then {
                    " then"
                } else {
                    ""
                },
                if *many == crate::ast::CopyMany::Must {
                    "cast if able"
                } else {
                    "may cast"
                },
                match many {
                    crate::ast::CopyMany::One | crate::ast::CopyMany::Must => String::new(),
                    crate::ast::CopyMany::Any => " any number".to_string(),
                    crate::ast::CopyMany::UpTo(n) => format!(" up to {n}"),
                    crate::ast::CopyMany::TotalMv(n) => format!(" total mana value {n}"),
                },
                if *free { " free" } else { "" }
            ),
            Effect::CopyForEachTarget {
                among: Recipient::Source,
                ..
            } => "copy that spell targets this".to_string(),
            Effect::CopyForEachTarget { among, the, one } => {
                let Recipient::Group(i) = among else {
                    unreachable!("a group")
                };
                format!(
                    "copy that spell for {} other {} {} spell could target",
                    if *one { "one" } else { "each" },
                    self.groups
                        .get(usize::from(*i))
                        .map_or_else(String::new, filter),
                    if *the { "the" } else { "that" }
                )
            }
            Effect::CopySpells {
                what,
                times,
                new_targets,
                except,
                and_may,
                targets_at,
            } => {
                let what = match what {
                    Recipient::TriggeringObject => "that spell".to_string(),
                    r => self.recipient(*r, t),
                };
                let mut s = format!("copy {what}");
                if *times != Num::N(1) {
                    let _ = write!(s, " times {}", num(*times));
                }
                if *and_may && *targets_at == crate::ast::NewTargetsAt::AndOne {
                    s.push_str(" and new target");
                } else if *and_may {
                    s.push_str(" and new targets");
                } else if *new_targets {
                    if *targets_at == crate::ast::NewTargetsAt::Additional {
                        s.push_str(" additional");
                    }
                    s.push_str(" new targets");
                    s.push_str(match targets_at {
                        crate::ast::NewTargetsAt::Copy
                        | crate::ast::NewTargetsAt::AndOne
                        | crate::ast::NewTargetsAt::Additional => "",
                        crate::ast::NewTargetsAt::IfYouDo => " if you do",
                        crate::ast::NewTargetsAt::Later => " later",
                    });
                }
                if *except {
                    s.push_str(" with exceptions");
                }
                s
            }
            Effect::BecomeCopy {
                of,
                except,
                who,
                until,
            } => {
                let subject = match who {
                    Recipient::Source | Recipient::SourceIt => "this".to_string(),
                    w => self.recipient(*w, t),
                };
                // A cast trigger's spell (`that spell`, The Myriad Pools):
                // with a target, `that creature` reads as the target.
                let of = match of {
                    Recipient::TriggeringObject => "that spell".to_string(),
                    r => self.recipient(*r, t),
                };
                let mut s = format!("{subject} becomes a copy of {of}");
                if *except {
                    s.push_str(" with exceptions");
                }
                match until {
                    antikythera_core::card::CopyUntil::Permanent => {}
                    antikythera_core::card::CopyUntil::EndOfTurn => {
                        s.push_str(" until end of turn")
                    }
                    antikythera_core::card::CopyUntil::YourNextTurn => {
                        s.push_str(" until your next turn")
                    }
                    antikythera_core::card::CopyUntil::ThisLeaves => {
                        s.push_str(" until this leaves")
                    }
                    antikythera_core::card::CopyUntil::NextEndStep => {
                        s.push_str(" until the next end step");
                    }
                    antikythera_core::card::CopyUntil::WhileAttached => {
                        s.push_str(" while attached")
                    }
                }
                s
            }
            Effect::CreateEmblem { emblem, who: None } => format!("emblem \"{emblem}\""),
            Effect::CreateEmblem {
                emblem,
                who: Some(w),
            } => format!("emblem \"{emblem}\" for {}", self.recipient(*w, t)),
            // A cast trigger's spell, as written (`that spell`).
            Effect::Counter {
                to: Recipient::TriggeringObject,
                dest,
            } => format!("counter that spell{}", countered_to(*dest)),
            Effect::Counter { to, dest } => {
                // A cast trigger's spell, as written (`that spell`, Lunar
                // Force).
                let what = match to {
                    Recipient::TriggeringObject => "that spell".to_string(),
                    r => self.recipient(*r, t),
                };
                format!("counter {what}{}", countered_to(*dest))
            }
            Effect::ChangeTarget { what } => {
                format!("change target of {}", self.recipient(*what, t))
            }
            Effect::TypeChange {
                to,
                add,
                types,
                supertype,
            } => {
                let what = match (supertype, types.first()) {
                    (Some(_), _) => "snow".to_string(),
                    (None, Some(t)) => format!("{t:?}").to_lowercase(),
                    (None, None) => String::new(),
                };
                format!(
                    "{} {} {what} until end of turn",
                    self.recipient(*to, t),
                    if *add { "becomes" } else { "isnt" }
                )
            }
            Effect::ChangeTargetTo { what, to } => format!(
                "change target of {} to {}",
                // A cast trigger's spell, as written (`that spell`).
                if *what == Recipient::TriggeringObject {
                    "that spell".to_string()
                } else {
                    self.recipient(*what, t)
                },
                self.recipient(*to, t)
            ),
            Effect::ChangeTargetToThis { what, a } => format!(
                "change {}target of {} to this",
                if *a { "a " } else { "" },
                self.recipient(*what, t)
            ),
            Effect::NewTargets { what, how } if *how > 0 => format!(
                "change {} targets of {}",
                if *how == 1 { "any" } else { "the" },
                self.recipient(*what, t)
            ),
            Effect::NewTargets { what, .. } => {
                // A cast trigger's spell, as written (`that spell`).
                if *what == Recipient::TriggeringObject {
                    "choose new targets for that spell".to_string()
                } else {
                    format!("choose new targets for {}", self.recipient(*what, t))
                }
            }
            Effect::CounterUnlessPays {
                to, dest, discard, ..
            } if *discard > 0 => format!(
                "counter {} unless its controller discards {}{}",
                self.recipient(*to, t),
                if *discard == u8::MAX {
                    "hand".to_string()
                } else {
                    format!("{discard} card{}", if *discard == 1 { "" } else { "s" })
                },
                countered_to(*dest)
            ),
            Effect::CounterUnlessPays {
                to, mana, x, dest, ..
            } => format!(
                "counter {} unless its controller pays {mana}{}{}",
                self.recipient(*to, t),
                if *x == Num::X {
                    String::new()
                } else {
                    format!(" {}", num(*x))
                },
                countered_to(*dest)
            ),
            Effect::Scry(n) => format!("scry {}", num(*n)),
            Effect::Fateseal(n) => format!("fateseal {}", num(*n)),
            Effect::ExchangeHandGraveyard => "exchange hand and graveyard".to_string(),
            Effect::RedistributeLife => "redistribute life totals".to_string(),
            Effect::NextSpellHas { filter: f, keyword } => {
                let subject = if *f == Filter::default() {
                    String::new()
                } else {
                    format!(" {}", filter(f))
                };
                format!("next{subject} spell has {}", keyword_name(*keyword))
            }
            Effect::BecomeDayNight { night } => match night {
                Some(true) => "it becomes night".to_string(),
                Some(false) => "it becomes day".to_string(),
                None => "it becomes day if night else night".to_string(),
            },
            Effect::ScryEach { who, count, may } => format!(
                "{} {} {}",
                self.recipient(*who, t),
                if *may { "may scry" } else { "scries" },
                num(*count)
            ),
            Effect::Investigate(1) => "investigate".to_string(),
            Effect::Investigates(w) => format!("{} investigates", self.recipient(*w, t)),
            Effect::Investigate(2) => "investigate twice".to_string(),
            Effect::Investigate(n) => format!("investigate {n} times"),
            Effect::InvestigateCount { count, once } => format!(
                "investigate {}{}",
                if *once { "once " } else { "" },
                num(*count)
            ),
            Effect::PumpVar {
                power,
                toughness,
                times,
                to,
            } => format!(
                "{} gets {power:+}/{toughness:+} {}",
                self.recipient(*to, t),
                num(*times)
            ),
            Effect::PumpXy { x, y, to } => format!(
                "{} gets +1/+1 {} y {}",
                self.recipient(*to, t),
                num(*x),
                num(*y)
            ),
            Effect::PutInGraveyard(what, false) => {
                format!("put {} into graveyard", self.recipient(*what, t))
            }
            Effect::PutInGraveyard(what, true) => {
                format!("return {} to graveyard", self.recipient(*what, t))
            }
            Effect::PutInLibrary {
                what,
                place,
                wording,
            } => {
                use crate::ast::{LibraryPlace as P, LibraryWording as W};
                let what = self.recipient(*what, t);
                let shuffle = *place == P::Shuffle;
                let place = match place {
                    P::Top => "on top of library".to_string(),
                    P::Bottom => "on bottom of library".to_string(),
                    P::TopOrBottom => "on top or bottom of library".to_string(),
                    P::ChosenTopOrBottom => "on your top or bottom of library".to_string(),
                    P::FromTop(n) => format!("into library {n} from top"),
                    P::FromTopOrBottom(n) => format!("into library {n} from top or bottom"),
                    P::Shuffle => "into library".to_string(),
                    P::BeneathTop(n) => format!("into library beneath top {}", num(*n)),
                };
                let (put, puts) = if shuffle {
                    ("shuffle", "shuffles")
                } else {
                    ("put", "puts")
                };
                match wording {
                    W::Put => format!("{put} {what} {place}"),
                    W::Owner => format!("owner {puts} {what} {place}"),
                    W::OwnerOf => format!("owner of {what} {puts} it {place}"),
                    W::Owners => format!("owners of {what} {put} them {place}"),
                    W::By(who) => format!("{} {puts} {what} {place}", self.recipient(*who, t)),
                    W::Topped => format!("{put} {what} {place} topped"),
                    W::TopThenShuffle => {
                        format!("put {what} on top of library then those players shuffle")
                    }
                }
            }
            Effect::SacrificeChosen {
                who,
                count,
                filter: f,
                and,
                choice_first,
                bare,
            } => {
                if let Some(h) = half(*count) {
                    if *who == Recipient::You {
                        return format!("sacrifice {h}");
                    }
                    return format!("{} sacrifices {h}", self.recipient(*who, t));
                }
                let mut s = format!("{} sacrifices {} ", self.recipient(*who, t), num(*count));
                // `1 creature of their choice with flying`.
                if *choice_first && !f.keywords.is_empty() && f.or.is_none() {
                    let mut g = f.clone();
                    let ks = std::mem::take(&mut g.keywords);
                    s.push_str(&filter(&g));
                    s.push_str(" of their choice with ");
                    s.push_str(&keywords(&ks).replace(", ", " and "));
                } else if *choice_first && f.not_attached && f.keywords.is_empty() {
                    // `1 creature of their choice other than enchanted`.
                    let g = Filter {
                        not_attached: false,
                        ..f.clone()
                    };
                    s.push_str(&filter(&g));
                    s.push_str(" of their choice other than enchanted");
                } else if *choice_first && let Some((cmp, n)) = f.mana_value {
                    // `1 creature of their choice with mana value 3 or less`.
                    let g = Filter {
                        mana_value: None,
                        ..f.clone()
                    };
                    s.push_str(&filter(&g));
                    let _ = write!(s, " of their choice with mana value {n}{}", cmp_suffix(cmp));
                } else if *choice_first && f.chosen == Some(crate::ast::OfChosen::ThatType) {
                    // `1 permanent of their choice of that type`.
                    let g = Filter {
                        chosen: None,
                        ..f.clone()
                    };
                    s.push_str(&filter(&g));
                    s.push_str(" of their choice of that type");
                } else {
                    s.push_str(&filter(f));
                }
                if let Some(b) = and {
                    let _ = write!(s, " and {} {}", num(b.0), filter(&b.1));
                }
                if *bare {
                    s.push_str(" bare");
                }
                s
            }
            Effect::CastFree {
                what,
                filter: f,
                max,
                exile,
                play,
                more,
                exile_words,
                among,
            } => {
                let mut s = if *play {
                    "play free "
                } else if more.paid {
                    "cast now "
                } else {
                    "cast free "
                }
                .to_string();
                if let Some(r) = what {
                    let o = self.recipient(*r, t);
                    // `cast free card exiled with this`: one of them.
                    let o = match r {
                        Recipient::ExiledWith(_) => {
                            let o = o.strip_prefix("each ").unwrap_or(&o).to_string();
                            // `Ally spell from among owned cards exiled
                            // with this`.
                            if *among {
                                let it = o.ends_with("exiled with it");
                                let o = o
                                    .strip_suffix("card exiled with this")
                                    .or_else(|| o.strip_suffix("card exiled with it"))
                                    .unwrap_or(&o);
                                format!(
                                    "{o}spell from among {}cards exiled with {}",
                                    if more.owned { "owned " } else { "" },
                                    if it { "it" } else { "this" }
                                )
                            } else {
                                o
                            }
                        }
                        _ => o,
                    };
                    s.push_str(&o);
                    // `cast free exiled card that is instant spell ...`.
                    if let Some(f) = f {
                        let _ = write!(s, " that is {} spell", filter(f));
                    }
                    // `cast free exiled card with mana value up to 4`.
                    if let Some(n) = max {
                        let _ = write!(s, " with mana value up to {}", num(*n));
                    }
                } else {
                    // `spell from exile owned with dream counter`.
                    let counted = match (more.from, f) {
                        (antikythera_core::card::CastFreeFrom::Exile, Some(spells)) => {
                            let mut spells = spells.clone();
                            let kind = match spells.status.counter.take() {
                                Some(antikythera_core::card::CounterQual::Kind(kind)) => kind,
                                _ => antikythera_core::card::CounterKind::Any,
                            };
                            Some((spells, kind))
                        }
                        _ => None,
                    };
                    let f = match &counted {
                        Some((spells, _)) if *spells == Filter::default() => None,
                        Some((spells, _)) => Some(spells),
                        None => f.as_ref(),
                    };
                    if let Some(f) = f {
                        s.push_str(&filter(f));
                        s.push(' ');
                    }
                    s.push_str(match more.from {
                        antikythera_core::card::CastFreeFrom::Exile => "spell from exile",
                        antikythera_core::card::CastFreeFrom::Hand => "spell from hand",
                        antikythera_core::card::CastFreeFrom::Graveyard => "spell from graveyard",
                        antikythera_core::card::CastFreeFrom::OpponentGraveyards => {
                            "spell from graveyard of each opponent"
                        }
                    });
                    if let Some((_, k)) = counted {
                        if more.owned {
                            s.push_str(" owned");
                        }
                        let _ = write!(s, " with {} counter", k.name());
                    }
                    if let Some(n) = max {
                        let _ = write!(
                            s,
                            " with mana value {} {}",
                            if more.exact_mv { "equal to" } else { "up to" },
                            num(*n)
                        );
                    }
                }
                if more.spend == antikythera_core::card::SpendAs::AnyType {
                    s.push_str(" any type");
                }
                if more.bottom {
                    s.push_str(" bottom instead");
                }
                if *exile && more.exile_instants {
                    s.push_str(" exile instant or sorcery instead");
                } else if *exile {
                    s.push_str(match exile_words {
                        crate::ast::CastExileWords::Your => " exile instead",
                        crate::ast::CastExileWords::A => " exile instead a",
                        crate::ast::CastExileWords::ThisWay => " exile instead this way",
                    });
                }
                s
            }
            Effect::LoseAllAbilities { to, indefinite } => format!(
                "{} loses all abilities{}",
                self.recipient(*to, t),
                if *indefinite { " indefinitely" } else { "" }
            ),
            Effect::IsNow { to, types } => format!(
                "{} is now {}",
                self.recipient(*to, t),
                types
                    .iter()
                    .map(|k| format!("{k:?}").to_lowercase())
                    .collect::<Vec<_>>()
                    .join(" ")
            ),
            Effect::Strip { keywords: ks, to } => {
                format!("{} loses {}", self.recipient(*to, t), keywords(ks))
            }
            Effect::RevealHand { who } => format!("{} reveals hand", self.recipient(*who, t)),
            Effect::RevealRandom { who } => format!(
                "{} reveals 1 card at random from hand",
                self.recipient(*who, t)
            ),
            Effect::LookAtHand { who } => format!("look at hand of {}", self.recipient(*who, t)),
            Effect::RollDie { sides, .. } => format!("roll d{sides}"),
            Effect::FlipCoin => "flip coin".to_string(),
            Effect::FlipCoins(n) => format!("flip {n} coins"),
            Effect::FlipUntilLose => "flip coin until lose".to_string(),
            Effect::FlipUntilLoseOrStop => "flip coin until lose or stop".to_string(),
            Effect::IfWonFlips(n, inner) => {
                format!("if won {n} flips, {}", self.line(inner, t))
            }
            Effect::DestroyOnTails(to) => format!("destroy on tails {}", self.recipient(*to, t)),
            Effect::ScrambleControl(of) => {
                format!("scramble control of {}", self.recipient(*of, t))
            }
            Effect::IfRolledAtLeast(n, inner) => {
                format!("if any result {n} or higher, {}", self.line(inner, t))
            }
            Effect::ReorderGraveyard => "reorder your graveyard".to_string(),
            Effect::SearchRandomOfDifferent { filter: f, n } => {
                format!(
                    "search {n} {} card reveal random of different names",
                    filter(f)
                )
            }
            Effect::RevealRandomLandOrCast(who) => format!(
                "{} reveals 1 card at random from hand then land onto battlefield else cast free",
                self.recipient(*who, t)
            ),
            Effect::RandomGraveyardCard => {
                "put random card from your graveyard onto battlefield if creature else hand"
                    .to_string()
            }
            Effect::SacrificeRandomUntilLand(who) => format!(
                "{} sacrifices at random until land",
                self.recipient(*who, t)
            ),
            Effect::FlipDamageUntilHeads(with) => format!(
                "flip coins with {} damaging tails until both heads",
                self.recipient(*with, t)
            ),
            Effect::LookExileRandom { look, exile } => {
                format!("look at top {look} exile {exile} at random rest top")
            }
            Effect::RevealRandomDiscardNonland { who, count } => format!(
                "{} reveals {count} cards at random from hand then discards nonland",
                self.recipient(*who, t)
            ),
            Effect::Clash => "clash".to_string(),
            Effect::IfWonClash(inner) => format!("if you win, {}", self.line(inner, t)),
            Effect::Vote(words) => format!("vote {}", words.join(" or ")),
            Effect::VoteReturn(f) => format!("vote return {} card", filter(f)),
            Effect::IfWonFlip(inner) => format!("if you win the flip, {}", self.line(inner, t)),
            Effect::IfFlipHeads(inner) => format!("if heads, {}", self.line(inner, t)),
            Effect::IfFlipTails(inner) => format!("if tails, {}", self.line(inner, t)),
            Effect::IfLostFlip(inner) => {
                format!("if you lose the flip, {}", self.line(inner, t))
            }
            Effect::WhenFlip { won, reflexive } => {
                let body = self.effect(reflexive, t);
                let body = body.strip_prefix("when you do").unwrap_or(&body);
                format!(
                    "when you {} the flip{body}",
                    if *won { "win" } else { "lose" }
                )
            }
            // "Choose target creature you control and target creature you
            // don't control."
            // `choose 2 target creature controlled by different players`.
            Effect::ChooseTarget(r @ Recipient::Targets(a, 2)) if t.get(*a) == t.get(a + 1) => {
                format!("choose {}", self.recipient(*r, t))
            }
            Effect::ChooseTarget(Recipient::Targets(a, 2)) => {
                let first = self.recipient(Recipient::Target(*a), t);
                let second = self.recipient(Recipient::Target(a + 1), t);
                format!("choose {first} and {second}")
            }
            // `choose target nonland permanent you control and up to 2
            // target nonland permanent you don't control`.
            Effect::ChooseTarget(Recipient::Targets(a, n))
                if *n > 2 && t.get(*a) != t.get(a + 1) =>
            {
                let first = self.recipient(Recipient::Target(*a), t);
                let rest = self.recipient(Recipient::Targets(a + 1, n - 1), t);
                format!("choose {first} and {rest}")
            }
            Effect::ChooseTarget(r) => format!("choose {}", self.recipient(*r, t)),
            Effect::DiscardRandom {
                count, who: None, ..
            } => format!("discard {} cards at random", num(*count)),
            Effect::DiscardRandom {
                who: Some(who),
                another: true,
                ..
            } => format!(
                "{} discards another card at random",
                self.recipient(*who, t)
            ),
            Effect::DiscardRandom {
                count,
                who: Some(who),
                ..
            } => format!(
                "{} discards {} cards at random",
                self.recipient(*who, t),
                num(*count)
            ),
            Effect::PlayerChooses { who, filter: f } => format!(
                "{} chooses {} they control",
                self.recipient(*who, t),
                filter(f)
            ),
            Effect::ChooseFor {
                who,
                by,
                filter: f,
                count,
                up_to,
                types,
                each_type,
                among,
                total_power,
            } => {
                use crate::ast::ChooseBy;
                let owner = match by {
                    ChooseBy::Each => "they control",
                    ChooseBy::StartingWithYou => "",
                    _ => "that player controls",
                };
                let mut what = String::new();
                let any = *up_to && *count == Num::N(crate::ast::ANY_NUMBER);
                if any {
                    what.push_str("any number ");
                } else if *up_to {
                    what.push_str("up to ");
                }
                // `destroy up to 1 nonbasic land that player controls`:
                // the count after `up to` (Krenko's Buzzcrusher).
                if !any && (*count != Num::N(1) || *up_to) {
                    what.push_str(&num(*count));
                    what.push(' ');
                }
                if types.is_empty() {
                    what.push_str(&filter(f));
                } else {
                    what.push_str("each of ");
                    what.push_str(
                        &types
                            .iter()
                            .map(|t| crate::render::type_noun(*t))
                            .collect::<Vec<_>>()
                            .join(", "),
                    );
                }
                let among = among.as_ref().map(|a| {
                    format!("from among {} {owner}", filter(a))
                        .trim_end()
                        .to_string()
                });
                let mut out = match by {
                    ChooseBy::Each => format!("{} chooses ", self.recipient(*who, t)),
                    ChooseBy::StartingWithYou => {
                        "starting with you, each player chooses ".to_string()
                    }
                    ChooseBy::You => "for each player, you choose ".to_string(),
                    ChooseBy::Bare => "for each player, choose ".to_string(),
                    ChooseBy::Destroy => "for each player, destroy ".to_string(),
                };
                match among {
                    Some(a) if !matches!(by, ChooseBy::Each | ChooseBy::StartingWithYou) => {
                        out.push_str(&a);
                        out.push(' ');
                        out.push_str(&what);
                    }
                    Some(a) => {
                        out.push_str(&what);
                        out.push(' ');
                        out.push_str(&a);
                    }
                    None if types.is_empty() => {
                        out.push_str(&what);
                        out.push(' ');
                        out.push_str(owner);
                    }
                    None => out.push_str(&what),
                }
                if *each_type {
                    out.push_str(" of each permanent type");
                }
                if let Some(n) = total_power {
                    let _ = write!(out, " with total power {n} or less");
                }
                out
            }
            Effect::CantBeTargeted { what, ban } => format!(
                "{} can't be targeted by {} this turn",
                self.recipient(*what, t),
                match ban {
                    antikythera_core::card::TargetBan::Opponents => "opponents".to_string(),
                    antikythera_core::card::TargetBan::Spells => "spells".to_string(),
                    antikythera_core::card::TargetBan::OpponentSpellsColored(c) => format!(
                        "{} spells your opponents control",
                        c.iter()
                            .map(|x| format!("{x:?}").to_lowercase())
                            .collect::<Vec<_>>()
                            .join(" or ")
                    ),
                }
            ),
            Effect::PickTarget {
                by_controller,
                act,
                wording,
                ..
            } => {
                use antikythera_core::card::{PickAct, PickWording};
                match (*by_controller, *act, *wording) {
                    (false, PickAct::Exile, _) => "exile one of those targets".to_string(),
                    (false, PickAct::Sacrifice, _) => "sacrifice one of those targets".to_string(),
                    (false, PickAct::Choose, _) => "choose one of those targets".to_string(),
                    (true, PickAct::Sacrifice, PickWording::OfTheirChoice) => {
                        "that player sacrifices one of them of their choice".to_string()
                    }
                    (true, PickAct::Sacrifice, PickWording::TheirController) => {
                        "their controller chooses and sacrifices one of them".to_string()
                    }
                    (true, PickAct::Sacrifice, _) => {
                        "that player chooses and sacrifices one of those targets".to_string()
                    }
                    (true, PickAct::Exile, _) => {
                        "that player chooses and exiles one of those targets".to_string()
                    }
                    (true, PickAct::Choose, _) => {
                        "that player chooses one of those targets".to_string()
                    }
                }
            }
            Effect::ExileChosen {
                who,
                filter: f,
                chooses: true,
                ..
            } => format!(
                "{} chooses and exiles 1 {} they control",
                self.recipient(*who, t),
                filter(f),
            ),
            Effect::ExileChosen {
                who,
                count,
                filter: f,
                graveyard,
                ..
            } => format!(
                "{} exiles {} {} they control{}",
                self.recipient(*who, t),
                num(*count),
                filter(f),
                if *graveyard {
                    " and their graveyard"
                } else {
                    ""
                }
            ),
            Effect::ExileFromHand {
                count,
                who,
                graveyard,
                face,
                all,
                all_cards,
                filter: f,
            } => {
                let face = match face {
                    antikythera_core::card::ExileFace::Up => "",
                    antikythera_core::card::ExileFace::Down => " face down",
                    antikythera_core::card::ExileFace::Look => " face down look",
                };
                let zone = if *graveyard { "graveyard" } else { "hand" };
                let what = if *all_cards {
                    "all cards from hand".to_string()
                } else if *all {
                    zone.to_string()
                } else if let Some(f) = f {
                    format!(
                        "{} {} {} from {zone}",
                        num(*count),
                        filter(f),
                        cards(*count)
                    )
                } else {
                    format!("{} {} from {zone}", num(*count), cards(*count))
                };
                if *who == Recipient::You && (*all || !face.is_empty()) {
                    format!("exile {what}{face}")
                } else {
                    format!("{} exiles {what}{face}", self.recipient(*who, t))
                }
            }
            Effect::ExileLibrary {
                who,
                keep,
                face,
                of_each,
            } => {
                let face = match face {
                    antikythera_core::card::ExileFace::Up => "",
                    antikythera_core::card::ExileFace::Down => " face down",
                    antikythera_core::card::ExileFace::Look => " face down look",
                };
                let keep = if *keep > 0 {
                    format!(" but bottom {keep}")
                } else {
                    String::new()
                };
                match who {
                    None => format!("exile library{keep}{face}"),
                    // `exile library but bottom 1 of each opponent`.
                    Some(w) if *of_each => {
                        format!("exile library{keep} of {}{face}", self.recipient(*w, t))
                    }
                    Some(w) => format!("{} exiles library{keep}{face}", self.recipient(*w, t)),
                }
            }
            Effect::DrawDiscardDrawn { draw, discard } => format!(
                "draw {} {} then discard {} of them",
                num(*draw),
                cards(*draw),
                num(*discard)
            ),
            Effect::ExileFromGraveyardOrHand {
                who,
                filter: f,
                hand_only,
            } => {
                let what = if *f == Filter::default() {
                    "card".to_string()
                } else {
                    format!("{} card", filter(f))
                };
                format!(
                    "{} reveals hand exiling {what} from {}",
                    self.recipient(*who, t),
                    if *hand_only {
                        "hand or graveyard"
                    } else {
                        "graveyard or hand"
                    }
                )
            }
            // A revealed count (`reveals count ..., cards exiling card`,
            // Taster of Wares) is the arm below.
            Effect::DiscardChosen {
                who,
                filter: f,
                exile: Some(joined),
                reveal: None,
                until,
                and_choose,
                look,
                may,
                words,
                ..
            } => {
                let what = match f {
                    None => "card".to_string(),
                    Some(f) => format!("{} card", filter(f)),
                };
                let until = if *until { " until this leaves" } else { "" };
                let until = if *words == crate::ast::HandWords::TheyExile {
                    " they exile"
                } else {
                    until
                };
                if *look {
                    let may = if *may { "may " } else { "" };
                    let they = if *joined { " they exile" } else { "" };
                    return format!(
                        "look at hand of {} exiling {may}{what}{until}{they}",
                        self.recipient(*who, t)
                    );
                }
                let split = if *joined || *and_choose { "" } else { " split" };
                let and = if *and_choose { "and " } else { "" };
                let may = if *may { "may " } else { "" };
                format!(
                    "{} reveals hand {and}exiling {may}{what}{split}{until}",
                    self.recipient(*who, t)
                )
            }
            Effect::DiscardChosen {
                who,
                filter: f,
                reveal: Some((n, take)),
                may,
                exile,
                ..
            } => {
                let count = if let Num::Count(_) = n {
                    format!("{},", num(*n))
                } else {
                    num(*n)
                };
                let take = if *take == 1 {
                    String::new()
                } else {
                    format!("{take} ")
                };
                let may = if *may { "may " } else { "" };
                let what = match f {
                    None => "card".to_string(),
                    Some(f) => format!("{} card", filter(f)),
                };
                format!(
                    "{} reveals {count} cards {} {take}{may}{what}",
                    self.recipient(*who, t),
                    if *exile == Some(true) {
                        "exiling"
                    } else {
                        "discarding"
                    }
                )
            }
            Effect::DiscardChosen {
                who,
                filter: f,
                may,
                look,
                and_choose,
                top,
                place,
                words,
                ..
            } => {
                if *words == crate::ast::HandWords::Battlefield {
                    let may = if *may { "may " } else { "" };
                    return match f {
                        None => format!(
                            "{} reveals hand battlefield {may}card",
                            self.recipient(*who, t)
                        ),
                        Some(f) => format!(
                            "{} reveals hand battlefield {may}{} card",
                            self.recipient(*who, t),
                            filter(f)
                        ),
                    };
                }
                if let Some(p) = place {
                    let verb = match p {
                        antikythera_core::card::LibraryPlace::Shuffle => "shuffling",
                        antikythera_core::card::LibraryPlace::Bottom => "bottoming",
                        _ => "third",
                    };
                    let may = if *may { "may " } else { "" };
                    let lead = if *look {
                        format!("look at hand of {}", self.recipient(*who, t))
                    } else {
                        format!("{} reveals hand", self.recipient(*who, t))
                    };
                    return match f {
                        None => format!("{lead} {verb} {may}card"),
                        Some(f) => format!("{lead} {verb} {may}{} card", filter(f)),
                    };
                }
                let joined = if *words == crate::ast::HandWords::Joined {
                    " joined"
                } else if *words == crate::ast::HandWords::JoinedTwo {
                    // Gruesome Discovery.
                    return match f {
                        None => format!(
                            "{} reveals hand discarding 2 card joined",
                            self.recipient(*who, t)
                        ),
                        Some(f) => format!(
                            "{} reveals hand discarding 2 {} card joined",
                            self.recipient(*who, t),
                            filter(f)
                        ),
                    };
                } else {
                    ""
                };
                let lead = if *look {
                    format!("look at hand of {}", self.recipient(*who, t))
                } else {
                    format!("{} reveals hand", self.recipient(*who, t))
                };
                let may = if *may { "may " } else { "" };
                let verb = match (and_choose, top) {
                    (_, true) if *words == crate::ast::HandWords::TopTwo => "topping 2",
                    (_, true) => "topping",
                    (true, _) => "and discarding",
                    _ => "discarding",
                };
                match f {
                    None => format!("{lead} {verb} {may}card{joined}"),
                    Some(f) => format!("{lead} {verb} {may}{} card{joined}", filter(f)),
                }
            }
            Effect::Transform { what } => format!("transform {}", self.recipient(*what, t)),
            Effect::Flip { what } => format!("flip {}", self.recipient(*what, t)),
            Effect::Meld { partner, into, pay } => format!(
                "meld with {partner:?} into {into:?}{}",
                pay.as_ref()
                    .map_or(String::new(), |m| format!(" paying {m}"))
            ),
            Effect::AddMana(m) if m == &[Mana::Chosen] => "add chosen".to_string(),
            Effect::AddMana(m) => format!("add {}", crate::render::mana_symbols(m, "any")),
            Effect::AddManaCommander { rider } => match rider {
                1 => "add commander rider counters".to_string(),
                2 => "add commander rider scry".to_string(),
                _ => "add commander".to_string(),
            },
            Effect::AddManaTwoColors(n) => format!("add any {n} and any {n} other"),
            Effect::AddManaProduced => "add produced".to_string(),
            Effect::AddManaExiledColors => "add exiled color".to_string(),
            Effect::AddManaOneOfTimes { mana, count, each } => {
                let syms: Vec<String> = mana
                    .iter()
                    .map(|m| crate::render::mana_symbols(&[*m], "any"))
                    .collect();
                if *each {
                    format!("add {} {}", syms.join(" or "), num(*count))
                } else {
                    let xs: Vec<String> = syms.iter().map(|s| format!("x {s}")).collect();
                    format!("add {} {}", xs.join(" or "), num(*count))
                }
            }
            Effect::AddManaColorsAmong(f) => format!("add each color among {}", filter(f)),
            Effect::AddManaColorAmong {
                filter: f,
                graveyard,
            } => format!(
                "add any color among {}{}",
                if *graveyard { "graveyard " } else { "" },
                filter(f)
            ),
            Effect::AddManaSourceColor => "add own color".to_string(),
            Effect::DoublePool => "double unspent mana".to_string(),
            Effect::SpellGainsForever(ks) => format!(
                "that spell gains {} indefinitely",
                ks.iter()
                    .map(|k| keyword_name(*k))
                    .collect::<Vec<_>>()
                    .join(" and ")
            ),
            Effect::SpellUncounterable => "that spell can't be countered".to_string(),
            Effect::TargetUncounterable(r) => {
                format!("{} can't be countered", self.recipient(*r, t))
            }
            Effect::AddManaCraftColors => {
                "add each color among exiled cards used to craft".to_string()
            }
            Effect::AddManaLandCould {
                whose,
                basic,
                any_type,
                gate,
                times,
            } => format!(
                "add any {}that {}{} {} could produce{}",
                if *any_type { "type " } else { "" },
                if *basic { "basic " } else { "" },
                if *gate { "Gate" } else { "land" },
                match whose {
                    Who::Opponents => "opponent controls",
                    _ => "you control",
                },
                if *times > 1 {
                    format!(" {times}")
                } else {
                    String::new()
                }
            ),
            Effect::AddManaOneOf(m) => format!(
                "add {}",
                m.iter()
                    .map(|x| crate::render::mana_symbols(&[*x], "any"))
                    .collect::<Vec<_>>()
                    .join(" or ")
            ),
            Effect::AddManaTimes {
                mana: Mana::Chosen,
                count: Num::N(n),
            } => format!("add chosen {n}"),
            Effect::AddManaTimes {
                mana: Mana::Chosen,
                count: c @ Num::Count(_),
            } => format!("add chosen {}", num(*c)),
            Effect::AddManaResolvedColor { count } => format!("add chosen color {}", num(*count)),
            Effect::AddManaTimes { mana, count } => {
                format!(
                    "add {} {}",
                    crate::render::mana_symbols(&[*mana], "any"),
                    num(*count)
                )
            }
            Effect::AddManaCombination {
                listed: true,
                colors,
                ..
            } => {
                let (a, b) = crate::render::listed_pair(*colors);
                format!("add {{{a}}}{{{a}}} or {{{a}}}{{{b}}} or {{{b}}}{{{b}}}")
            }
            Effect::AddManaCombination {
                count,
                colors,
                different,
                ..
            } => {
                // "Add X mana ..., where X is ...": the count after.
                let (n, tail) = match count {
                    Num::Count(_) => ("X".to_string(), format!(" {}", num(*count))),
                    n => (num(*n), String::new()),
                };
                if *different {
                    format!("add {n} mana different colors{tail}")
                } else if colors.count() == 5 {
                    format!("add {n} mana any combination{tail}")
                } else {
                    let syms = colors
                        .iter()
                        .map(|c| format!("{{{}}}", c.letter()))
                        .collect::<Vec<_>>()
                        .concat();
                    format!("add {n} mana any combination of {syms}{tail}")
                }
            }
            Effect::Search {
                filter: f,
                count,
                up_to,
                to,
                reveal,
                that_card,
                or_card,
                who,
                may,
                graveyard,
                name,
                old,
                those,
                more,
            } => {
                let searcher = who.map(|w| self.recipient(w, t));
                let library = more
                    .as_ref()
                    .and_then(|m| m.library)
                    .map(|r| self.recipient(r, t));
                let attach = more
                    .as_ref()
                    .and_then(|m| m.attach)
                    .map(|r| self.recipient(r, t));
                let picker = more
                    .as_ref()
                    .and_then(|m| m.pick)
                    .and_then(|(_, by, _)| by)
                    .map(|r| self.recipient(r, t));
                let mut t = String::new();
                if let Some(w) = &searcher {
                    let _ = write!(t, "{w} ");
                }
                t.push_str(match (*may, searcher.is_some()) {
                    (true, _) => "may search ",
                    (false, true) => "searches ",
                    (false, false) => "search ",
                });
                if let Some(l) = &library {
                    let _ = write!(t, "library of {l}, ");
                }
                let zones = more
                    .as_ref()
                    .map_or(crate::ast::SearchZones::Library, |m| m.zones);
                match zones {
                    crate::ast::SearchZones::HandOr { comma: true } => {
                        t.push_str("graveyard, hand, or library ");
                    }
                    crate::ast::SearchZones::HandOr { comma: false } => {
                        t.push_str("graveyard, hand or library ");
                    }
                    crate::ast::SearchZones::HandAnd => t.push_str("graveyard, hand, and library "),
                    crate::ast::SearchZones::HandLibrary => t.push_str("hand or library "),
                    crate::ast::SearchZones::LibraryAnd => t.push_str("library and graveyard "),
                    crate::ast::SearchZones::GraveyardLibrary => {
                        t.push_str("graveyard or library ");
                    }
                    crate::ast::SearchZones::LibraryHandOr => {
                        t.push_str("library, hand, or graveyard ");
                    }
                    crate::ast::SearchZones::Library if *graveyard => {
                        t.push_str("library or graveyard ");
                    }
                    crate::ast::SearchZones::Library => {}
                }
                if *up_to {
                    t.push_str("up to ");
                }
                if more.as_ref().is_some_and(|m| m.exactly) {
                    t.push_str("exactly ");
                }
                if *count == Num::N(crate::ast::ANY_NUMBER) {
                    t.push_str("any number ");
                } else if let Num::Count(_) = count {
                    // `search up to count where land you control, basic
                    // land card`: the comma ends the count's filter.
                    let _ = write!(t, "{}, ", num(*count));
                } else if *count != Num::N(1) {
                    let _ = write!(t, "{} ", num(*count));
                }
                // "a card named ~": the name after `card`.
                let mut g = f.clone();
                g.same = None;
                let alt = if *or_card == crate::ast::OrCard::No {
                    None
                } else {
                    g.or.take()
                };
                // "card with mana value 3 or less": after the noun (after
                // the names with `mana_value_last`).
                let mv_last = more.as_ref().is_some_and(|m| m.mana_value_last);
                let mut mv = None;
                if g.or.is_none() {
                    mv = g.mana_value.take().map(|(cmp, n)| {
                        let n = if g.status.mana_value_x {
                            "X".to_string()
                        } else if g.status.spent_colors {
                            "colors spent".to_string()
                        } else {
                            n.to_string()
                        };
                        format!(" with mana value {n}{}", cmp_suffix(cmp))
                    });
                    if mv.is_some() {
                        g.status.mana_value_x = false;
                        g.status.spent_colors = false;
                    }
                }
                // `Room card that doesn't have same name as Room you
                // control`: after the noun.
                let unlike = g.name_unlike.take();
                if g != Filter::default() {
                    let _ = write!(t, "{} ", filter(&g));
                }
                t.push_str("card");
                if let Some(u) = &unlike {
                    let _ = write!(t, " that doesn't have same name as {}", filter(u));
                }
                if let Some(r) = f.same {
                    let _ = write!(t, " {}", same_ref(r));
                }
                if let Some(n) = name {
                    let names: Vec<String> =
                        n.split('|').map(|n| format!("named \"{n}\"")).collect();
                    let _ = write!(t, " {}", names.join(" or "));
                }
                if let Some(mv) = mv.as_ref().filter(|_| !mv_last) {
                    t.push_str(mv);
                }
                if let Some(a) = alt {
                    let art = if *or_card == crate::ast::OrCard::Article {
                        "a "
                    } else {
                        ""
                    };
                    let _ = write!(t, " or {art}{} card", filter(&a));
                }
                if let Some(m) = more {
                    for (f, n) in &m.slots {
                        // `and instant card with mana value 2`: the mana
                        // value after the noun.
                        let mut f = f.clone();
                        let mv = if f.or.is_none() && !f.status.mana_value_x {
                            f.mana_value.take()
                        } else {
                            None
                        };
                        let and = if m.and_or { "andor" } else { "and" };
                        if f == Filter::default() {
                            let _ = write!(t, " {and} card");
                        } else {
                            let _ = write!(t, " {and} {} card", filter(&f));
                        }
                        if let Some((cmp, k)) = mv {
                            let _ = write!(t, " with mana value {k}{}", cmp_suffix(cmp));
                        }
                        if let Some(n) = n {
                            let _ = write!(t, " named \"{n}\"");
                        }
                    }
                    if m.different_names {
                        t.push_str(match m.names {
                            crate::ast::NamesWording::With => " with different names",
                            crate::ast::NamesWording::ThatHave => " that have different names",
                            crate::ast::NamesWording::ThatEachHave => {
                                " that each have different names"
                            }
                        });
                    }
                    if mv_last && let Some(mv) = &mv {
                        let _ = write!(
                            t,
                            " that each have{}",
                            mv.strip_prefix(" with").unwrap_or(mv)
                        );
                    }
                }
                if *reveal {
                    t.push_str(" reveal");
                }
                // `to battlefield tapped if land else hand`.
                match more.as_ref().and_then(|m| m.split.as_ref()) {
                    Some((f, alt)) => {
                        let _ = write!(
                            t,
                            " to {} if {} else {}",
                            search_to(*alt),
                            filter(f),
                            search_to(*to)
                        );
                    }
                    None => match more.as_ref().and_then(|m| m.split_cond.as_ref()) {
                        // `to hand if you control Assassin else top`.
                        Some((c, alt, may)) => {
                            let _ = write!(
                                t,
                                " to {} if {}{} else {}",
                                search_to(*alt),
                                static_cond(c),
                                if *may { " may" } else { "" },
                                search_to(*to)
                            );
                        }
                        None => {
                            let _ = write!(t, " to {}", search_to(*to));
                        }
                    },
                }
                if let Some(a) = &attach {
                    let _ = write!(t, " attached to {a}");
                }
                if let Some((k, n, additional)) = more.as_ref().and_then(|m| m.counters) {
                    let _ = write!(
                        t,
                        " with {} {}{}",
                        num(n),
                        if additional { "additional " } else { "" },
                        counter(k, n)
                    );
                }
                if let Some((n, by, chosen)) = more.as_ref().and_then(|m| m.pick) {
                    let by = match (by, &picker) {
                        (Some(_), Some(p)) => p.as_str(),
                        _ => "opponent",
                    };
                    let _ = write!(t, " except {n} chosen by {by} to {}", search_to(chosen));
                }
                if *that_card {
                    t.push_str(" that card");
                }
                if *old {
                    t.push_str(" then");
                }
                if *those {
                    t.push_str(" those");
                }
                match more.as_ref().map(|m| m.wording) {
                    Some(crate::ast::SearchWording::Short) => t.push_str(" short"),
                    Some(crate::ast::SearchWording::Sentence) => t.push_str(" sentence"),
                    Some(crate::ast::SearchWording::OfThem) => t.push_str(" of them"),
                    Some(crate::ast::SearchWording::Rest) => t.push_str(" rest"),
                    Some(crate::ast::SearchWording::InsteadOf(n)) => {
                        let _ = write!(t, " instead of {n}");
                    }
                    Some(crate::ast::SearchWording::Unshuffled) => t.push_str(" unshuffled"),
                    Some(crate::ast::SearchWording::PutInstead { then, of }) => {
                        t.push_str(" put instead");
                        if let Some(of) = of {
                            let _ = write!(t, " of {}", search_to(of));
                        }
                        if then {
                            t.push_str(" then");
                        }
                    }
                    Some(crate::ast::SearchWording::Repeat) => t.push_str(" repeat"),
                    Some(crate::ast::SearchWording::Plain) | None => {}
                }
                t
            }
            Effect::Surveil(n) => format!("surveil {}", num(*n)),
            Effect::SurveilYou(n) => format!("you surveil {}", num(*n)),
            Effect::Learn => "learn".to_string(),
            Effect::DoublePt {
                to,
                toughness,
                of,
                triple,
                times,
            } => {
                let pt = if *toughness {
                    "power and toughness"
                } else {
                    "power"
                };
                let who = self.recipient(*to, t);
                let verb = if *triple { "triple" } else { "double" };
                let times = times.map_or(String::new(), |n| format!(" {} times", num(n)));
                if *of {
                    format!("{verb} the {pt} of {who}{times}")
                } else {
                    format!("{verb} {who} {pt}{times}")
                }
            }
            Effect::DoubleCounters {
                kind: Some(antikythera_core::card::CounterKind::Any),
                to,
            } => format!(
                "give another counter of each kind to {}",
                self.recipient(*to, t)
            ),
            Effect::DoubleCounters { kind, to } => format!(
                "double the number of {} on {}",
                kind.map_or("each kind of counter".to_string(), |k| counter(
                    k,
                    Num::N(2)
                )),
                self.recipient(*to, t)
            ),
            Effect::EnterTappedAttacking => "they enter tapped and attacking".to_string(),
            Effect::ChooseExiledPlay(f) => {
                format!("choose per opponent {} card to play remains", filter(f))
            }
            Effect::NoMaxHandSize {
                who,
                until_next_turn,
            } => format!(
                "{} have no maximum hand size {}",
                self.recipient(*who, t),
                if *until_next_turn {
                    "until your next turn"
                } else {
                    "for the rest of the game"
                }
            ),
            Effect::LifeBecomesHalfStarting { .. } => {
                "your life total becomes half starting".to_string()
            }
            Effect::LifeBecomes { who, to } => {
                let who = if *who == Recipient::You {
                    "your".to_string()
                } else {
                    self.recipient(*who, t)
                };
                let to = match to {
                    antikythera_core::card::LifeTo::Amount(n) => num(*n),
                    antikythera_core::card::LifeTo::Starting => "starting".to_string(),
                    antikythera_core::card::LifeTo::Highest => "highest".to_string(),
                    antikythera_core::card::LifeTo::Lowest => "lowest".to_string(),
                    antikythera_core::card::LifeTo::HalfStartingDown => {
                        "half starting down".to_string()
                    }
                };
                format!("{who} life total becomes {to}")
            }
            Effect::WinGame { who } => {
                let v = if *who == Recipient::You {
                    "win"
                } else {
                    "wins"
                };
                format!("{} {v} game", self.recipient(*who, t))
            }
            Effect::DoubleLife { who } => {
                if *who == Recipient::You {
                    "double your life total".to_string()
                } else {
                    format!("double {} life total", self.recipient(*who, t))
                }
            }
            Effect::Discard { count, who } => match who {
                None => format!("discard {} {}", num(*count), cards(*count)),
                Some(w) => {
                    let v = if *w == Recipient::You {
                        "discard"
                    } else {
                        "discards"
                    };
                    if let Some(h) = half(*count) {
                        return format!("{} {v} {h}", self.recipient(*w, t));
                    }
                    format!(
                        "{} {v} {} {}",
                        self.recipient(*w, t),
                        num(*count),
                        cards(*count)
                    )
                }
            },
            Effect::HandToLibrary {
                count,
                who,
                shuffle: true,
                ..
            } => {
                let rest = format!("{} {} from hand into library", num(*count), cards(*count));
                match who {
                    None => format!("shuffle {rest}"),
                    Some(w) => {
                        let v = if *w == Recipient::You {
                            "shuffle"
                        } else {
                            "shuffles"
                        };
                        format!("{} {v} {rest}", self.recipient(*w, t))
                    }
                }
            }
            Effect::ShuffleZone {
                who,
                of,
                hand,
                both,
                filter: fl,
                cards,
                this,
                permanents,
            } => {
                let mut s = match who {
                    None if *this => "shuffle this and".to_string(),
                    None => "shuffle".to_string(),
                    Some(w) => {
                        let v = if *w == Recipient::You {
                            "shuffle"
                        } else {
                            "shuffles"
                        };
                        format!("{} {v}", self.recipient(*w, t))
                    }
                };
                if let Some(fl) = fl {
                    // `all card from graveyard`: "all cards from your
                    // graveyard" (Inverter of Truth).
                    if *fl == Filter::default() {
                        s.push_str(" all card from");
                    } else {
                        let _ = write!(s, " all {} card from", filter(fl));
                    }
                } else if *cards {
                    s.push_str(" cards from");
                }
                s.push_str(if *both {
                    " hand and graveyard"
                } else if *hand {
                    " hand"
                } else {
                    " graveyard"
                });
                if *permanents {
                    s.push_str(" and permanents");
                }
                if let Some(o) = of {
                    let _ = write!(s, " of {}", self.recipient(*o, t));
                }
                s.push_str(" into library");
                s
            }
            Effect::HandToLibrary {
                count, who, bottom, ..
            } => {
                let place = if *bottom { "bottom" } else { "top" };
                let rest = if *count == Num::N(antikythera_core::card::HAND_ALL) {
                    format!("hand on {place} of library")
                } else {
                    format!(
                        "{} {} from hand on {place} of library",
                        num(*count),
                        cards(*count)
                    )
                };
                match who {
                    None => format!("put {rest}"),
                    Some(w) => {
                        let v = if *w == Recipient::You { "put" } else { "puts" };
                        format!("{} {v} {rest}", self.recipient(*w, t))
                    }
                }
            }
            Effect::DiscardAllButOne(who) => format!(
                "{} chooses a card in hand and discards the rest",
                self.recipient(*who, t)
            ),
            Effect::ToughnessEachOther(a) => format!(
                "{} each deal toughness damage to the other",
                self.recipient(*a, t)
            ),
            Effect::Fight { a, b } if a == b => {
                format!("{} fight each other", self.recipient(*a, t))
            }
            Effect::Fight { a, b } => {
                format!("{} fights {}", self.recipient(*a, t), self.recipient(*b, t))
            }
            Effect::Bite { source, to, twice } if source == to => format!(
                "{} bites {}itself",
                self.recipient(*source, t),
                if *twice { "twice " } else { "" }
            ),
            Effect::Bite { source, to, twice } => {
                format!(
                    "{} bites {}{}",
                    self.recipient(*source, t),
                    if *twice { "twice " } else { "" },
                    self.recipient(*to, t)
                )
            }
            Effect::Animate {
                to,
                types,
                subtypes,
                pt,
                base,
                colors,
                keywords: ks,
                indefinite,
                loses_abilities,
                in_addition,
                is_word,
                ability,
                supertype,
                name,
                gains,
                bare,
            } => {
                // `target 1 is Spirit in addition and has no abilities`.
                if *is_word {
                    let mut what: Vec<String> = Vec::new();
                    if let Some((p, q)) = pt {
                        what.push(format!("{p}/{q}"));
                    }
                    what.extend(colors.iter().map(|c| format!("{c:?}").to_lowercase()));
                    what.extend(subtypes.iter().cloned());
                    what.extend(types.iter().map(|t| format!("{t:?}").to_lowercase()));
                    let with = match ability {
                        Some(a) => format!(
                            "{} ability {{ {} }}",
                            if ks.is_empty() { " with" } else { " and" },
                            nested(a, &self.groups)
                        ),
                        None => String::new(),
                    };
                    let with = if ks.is_empty() {
                        with
                    } else {
                        format!(" with {}{with}", keywords(ks))
                    };
                    return format!(
                        "{} is {}{with}{}{}",
                        self.recipient(*to, t),
                        what.join(" "),
                        if *in_addition {
                            " in addition"
                        } else if *bare {
                            ""
                        } else if *gains {
                            " and loses other types"
                        } else {
                            " and loses other card types"
                        },
                        if *loses_abilities {
                            " and has no abilities"
                        } else {
                            ""
                        }
                    );
                }
                // `loses all abilities and has base power and toughness 0/1`.
                if let (Some((p, q)), true, true) = (pt, base, *loses_abilities)
                    && types.is_empty()
                    && subtypes.is_empty()
                    && colors.is_empty()
                    && ks.is_empty()
                    && !*in_addition
                    && !*indefinite
                {
                    return format!(
                        "{} loses all abilities and has base power and toughness {p}/{q}",
                        self.recipient(*to, t)
                    );
                }
                let mut words: Vec<String> = Vec::new();
                if supertype.is_some() {
                    words.push("legendary".to_string());
                }
                if let (Some((p, q)), false) = (pt, base) {
                    words.push(format!("{p}/{q}"));
                }
                words.extend(colors.iter().map(|c| format!("{c:?}").to_lowercase()));
                let every = subtypes
                    .iter()
                    .any(|s| s == crate::ast::EVERY_CREATURE_TYPE);
                words.extend(
                    subtypes
                        .iter()
                        .filter(|s| *s != crate::ast::EVERY_CREATURE_TYPE)
                        .cloned(),
                );
                words.extend(types.iter().map(|t| format!("{t:?}").to_lowercase()));
                if let Some(n) = name {
                    words.push(format!("named \"{n}\""));
                }
                if let (Some((p, q)), true) = (pt, base) {
                    words.push(format!("base {p}/{q}"));
                }
                if *gains {
                    let names: Vec<String> = ks.iter().map(|k| keywords(&[*k])).collect();
                    words.push(format!("and gains {}", names.join(" and ")));
                } else if !ks.is_empty() {
                    words.push(format!("with {}", keywords(ks)));
                }
                if let Some(a) = ability {
                    words.push(format!(
                        "{} ability {{ {} }}",
                        if ks.is_empty() { "with" } else { "and" },
                        nested(a, &self.groups)
                    ));
                }
                // `becomes Treasure artifact with ability { ... } and loses
                // all other abilities` (Kitesail Larcenist).
                let loses_other = *loses_abilities && ability.is_some();
                if loses_other {
                    words.push("and loses all other abilities".to_string());
                }
                if every {
                    words.push(
                        if ks.is_empty() {
                            "with all creature types"
                        } else {
                            "and all creature types"
                        }
                        .to_string(),
                    );
                }
                if *in_addition {
                    words.push("in addition".to_string());
                }
                if *indefinite {
                    words.push("indefinitely".to_string());
                }
                format!(
                    "{} {}becomes {}",
                    self.recipient(*to, t),
                    if *loses_abilities && !loses_other {
                        "loses all abilities and "
                    } else {
                        ""
                    },
                    words.join(" ")
                )
            }
            Effect::BecomeColor {
                to,
                colors,
                indefinite,
                in_addition,
            } => {
                let c: Vec<String> = colors
                    .iter()
                    .map(|c| format!("{c:?}").to_lowercase())
                    .collect();
                format!(
                    "{} becomes {}{}{}",
                    self.recipient(*to, t),
                    if c.is_empty() {
                        "colorless".to_string()
                    } else if c.len() == 5 {
                        "all colors".to_string()
                    } else {
                        c.join(" and ")
                    },
                    if *in_addition { " in addition" } else { "" },
                    if *indefinite { " indefinitely" } else { "" }
                )
            }
            Effect::OfChoice {
                to,
                kind,
                protection,
                in_addition,
            } => {
                let verb = if *protection {
                    "gains protection from"
                } else {
                    "becomes"
                };
                // `gains protection from card type of choice`.
                let of = if *protection && matches!(kind, ChoiceKind::CardType { .. }) {
                    " of choice"
                } else {
                    ""
                };
                format!(
                    "{} {verb} {}{of}{}",
                    self.recipient(*to, t),
                    choice_kind(kind, true),
                    if *in_addition { " in addition" } else { "" }
                )
            }
            Effect::BecomeLandType {
                to,
                land,
                indefinite,
            } => format!(
                "{} becomes {}{}",
                self.recipient(*to, t),
                crate::render::basic_land_name(*land),
                if *indefinite { " indefinitely" } else { "" }
            ),
            Effect::Choose(kind) => format!("choose {}", choice_kind(kind, false)),
            Effect::ChooseKept(kind) => format!("choose {} for this", choice_kind(kind, false)),
            Effect::ChooseSecretly(kind) => format!("secretly choose {}", choice_kind(kind, false)),
            Effect::FromOutside {
                reveal,
                keep,
                legendary_creature,
                library,
            } => {
                let mut s = "wish".to_string();
                if *library {
                    s.push_str(" search");
                }
                if *legendary_creature {
                    s.push_str(" legendary creature");
                }
                if *reveal > 1 || *keep > 1 {
                    let _ = write!(s, " reveal {reveal} keep {keep}");
                }
                s
            }
            Effect::WishCard { filter, exile, top } => match filter {
                None if *top => "wish top".to_string(),
                None => "wish".to_string(),
                Some(f) => {
                    let named = f.same == Some(crate::ast::SameRef::NamedThis);
                    let base = Filter {
                        same: None,
                        ..f.clone()
                    };
                    let kind = if base == Filter::default() {
                        String::new()
                    } else {
                        format!("{} ", self::filter(&base))
                    };
                    format!(
                        "wish reveal {kind}card{}{}",
                        if named { " named this" } else { "" },
                        if *exile { " or exile" } else { "" }
                    )
                }
            },
            Effect::ProtectionFromChosen { to } => format!(
                "{} gains protection from chosen color",
                self.recipient(*to, t)
            ),
            Effect::HexproofFromChosenColor { to, unblockable } => format!(
                "{} gains hexproof from chosen color until end of turn{}",
                self.recipient(*to, t),
                if *unblockable {
                    " and can't be blocked by chosen color creature this turn"
                } else {
                    ""
                }
            ),
            Effect::ProtectionOfControllersChoice { to } => format!(
                "{} gains protection from color of its controller's choice",
                self.recipient(*to, t)
            ),
            Effect::BecomeChosen {
                to,
                indefinite: true,
                ..
            } => format!(
                "{} becomes chosen color indefinitely",
                self.recipient(*to, t)
            ),
            Effect::BecomeChosen { to, color, .. } => format!(
                "{} becomes that {}",
                self.recipient(*to, t),
                if *color { "color" } else { "type" }
            ),
            Effect::YouMay(inner) => format!("you may {}", self.line(inner, t)),
            Effect::PlayerMay {
                who,
                inner,
                have_you,
            } => {
                let who = self.recipient(*who, t);
                let have = if *have_you { "have you " } else { "" };
                let line = self.line(inner, t);
                // `that player may have this deal 1 damage to target 1`.
                if !*have_you
                    && let [one] = inner.as_slice()
                    && let [Effect::DealDamage { by, .. }] = one.effects.as_slice()
                    && matches!(by, Recipient::Source | Recipient::SourceNamed)
                    && let Some(rest) = line
                        .strip_prefix("deal ")
                        .or_else(|| line.split_once(" deals ").map(|(_, r)| r))
                {
                    return format!("{who} may have this deal {rest}");
                }
                format!("{who} may {have}{line}")
            }
            Effect::PlayerDoes { who, inner } => {
                let who = self.recipient(*who, t);
                format!("{who} does {}", self.line(inner, t))
            }
            Effect::UnlessAnyPlayer { act, effect } => format!(
                "{} unless any player may {}",
                self.effect(effect, t),
                self.effect(act, t)
            ),
            Effect::UnlessPlayer { who, act, effect } => {
                let e = self.effect(effect, t);
                // `unless its controller may this deals ... damage to you`:
                // the parser takes the act with its subject (Combustion
                // Man).
                let act = self.effect(act, t);
                let act = match act.strip_prefix("deal ") {
                    Some(rest) => format!("this deals {rest}"),
                    None => act,
                };
                format!("{e} unless {} may {act}", self.recipient(*who, t))
            }
            Effect::AnyPlayerMay {
                opponents,
                inner,
                they,
                have_you,
            } => format!(
                "any {}{} may {}{}",
                if *opponents { "opponent" } else { "player" },
                if *they { " worded they" } else { "" },
                if *have_you { "have you " } else { "" },
                self.line(inner, t)
            ),
            Effect::IfKicked(inner) => format!("if kicked, {}", self.line(inner, t)),
            Effect::KeepMana(inner) => format!("keep mana {}", self.line(inner, t)),
            Effect::KeepRedManaThisTurn => "keep red mana this turn".to_string(),
            Effect::SpendRider {
                inner,
                spells,
                then,
                wording,
            } => format!(
                "{} {}spent on {} spell: {}",
                self.line(inner, t),
                match wording {
                    1 => "when ",
                    2 => "if ",
                    3 => "if any ",
                    _ => "",
                },
                filter(spells),
                self.line(then, t)
            ),
            Effect::SpendOnly { inner, restriction } => {
                format!("{} {}", self.line(inner, t), restriction_text(restriction))
            }
            Effect::EachPutsFromGraveyard {
                who,
                filter: f,
                count: 1,
            } => format!(
                "{} puts 1 {} card from graveyard onto battlefield",
                self.recipient(*who, t),
                filter(f)
            ),
            Effect::EachPutsFromGraveyard {
                who,
                filter: f,
                count,
            } => format!(
                "{} returns {count} {} card from their graveyard to battlefield",
                self.recipient(*who, t),
                filter(f)
            ),
            Effect::IfTheyCant(inner, player) => format!(
                "if {} can't, {}",
                if *player { "the player" } else { "they" },
                self.line(inner, t)
            ),
            Effect::ForEachMovedController {
                verb,
                filter: f,
                inner,
            } => format!(
                "for each {} {} this way its controller: {}",
                filter(f),
                crate::ast::this_way_word(*verb),
                self.line(inner, t)
            ),
            Effect::ForEachTargetController(inner) => format!(
                "for each of those targets its controller: {}",
                self.line(inner, t)
            ),
            Effect::RepeatEach { times, inner } => {
                format!("repeat {}, {}", num(*times), self.line(inner, t))
            }
            Effect::ForEachCouldnt { opponent, inner } => format!(
                "for each {} who can't, {}",
                if *opponent { "opponent" } else { "player" },
                self.line(inner, t)
            ),
            // The triggering object: `if it is Spider, ...`, `if that land
            // is Mountain, ...`, `draw 1 card if it was attacking`.
            // `if target attacking creature token is of chosen type, ...`.
            Effect::IfTarget(n, f, inner, check) if check.declared => {
                let what = self.recipient(Recipient::Target(*n), t);
                format!("if {what} is {}, {}", filter(f), self.line(inner, t))
            }
            Effect::IfTarget(n, f, inner, check) if *n == crate::ast::IT_TRIGGER => {
                use crate::ast::TargetTense;
                let subject = it_subject(check);
                let was = matches!(check.tense, TargetTense::Was | TargetTense::ThatWas);
                let verb = match (was, check.negated) {
                    _ if check.tense == TargetTense::ThatHad => "had",
                    (true, false) => "was",
                    (true, true) => "wasnt",
                    (false, false) => "is",
                    (false, true) => "isnt",
                };
                let spell = match (check.spell, check.card) {
                    (true, _) => " spell",
                    (false, true) => " card",
                    (false, false) => "",
                };
                if check.after {
                    format!(
                        "{} if {subject} {verb} {}{spell}",
                        self.line(inner, t),
                        filter(f)
                    )
                } else {
                    format!(
                        "if {subject} {verb} {}{spell}, {}",
                        filter(f),
                        self.line(inner, t)
                    )
                }
            }
            Effect::IfTarget(_, f, inner, check)
                if check.tense == crate::ast::TargetTense::Is
                    && !check.after
                    && *f == Filter::controlled_by_you() =>
            {
                format!("if you controlled it, {}", self.line(inner, t))
            }
            Effect::IfTarget(n, f, inner, check)
                if matches!(
                    check.tense,
                    crate::ast::TargetTense::Was | crate::ast::TargetTense::ThatWas
                ) && *f == Filter::controlled_by_you() =>
            {
                format!(
                    "if you controlled {}target {}, {}",
                    if check.tense == crate::ast::TargetTense::ThatWas {
                        "that "
                    } else {
                        ""
                    },
                    n + 1,
                    self.line(inner, t)
                )
            }
            Effect::IfTarget(n, f, inner, check)
                if check.tense == crate::ast::TargetTense::Is
                    && !check.after
                    && (*f == Filter::warped() || *f == Filter::underpaid()) =>
            {
                format!(
                    "if target {} {}, {}{}",
                    n + 1,
                    if *f == Filter::warped() {
                        "warped"
                    } else {
                        "underpaid"
                    },
                    if check.also { "also " } else { "" },
                    self.line(inner, t)
                )
            }
            Effect::IfTarget(n, f, inner, check)
                if check.tense == crate::ast::TargetTense::Is
                    && !check.after
                    && let Some(who) = f.status.protector
                    && *f == Filter::protected_by(who) =>
            {
                format!(
                    "if {} target {}, {}",
                    if who == Who::You {
                        "you protect"
                    } else {
                        "an opponent protects"
                    },
                    n + 1,
                    self.line(inner, t)
                )
            }
            Effect::IfTarget(n, f, inner, check) if check.after => format!(
                "{} if {}target {} {}is {}{}",
                self.line(inner, t),
                if check.tense == crate::ast::TargetTense::ThatIs {
                    "that "
                } else {
                    ""
                },
                n + 1,
                if check.last { "last " } else { "" },
                filter(f),
                if check.card { " card" } else { "" }
            ),
            Effect::IfTarget(n, f, inner, check) => {
                use crate::ast::TargetTense;
                let (that, verb) = match check.tense {
                    TargetTense::Was if check.negated => ("", "wasnt"),
                    TargetTense::ThatWas if check.negated => ("that ", "wasnt"),
                    TargetTense::Was => ("", "was"),
                    TargetTense::Had => ("", "had"),
                    TargetTense::ThatHad => ("that ", "had"),
                    TargetTense::Is => ("", "is"),
                    TargetTense::ThatIs => ("that ", "is"),
                    TargetTense::TheFullIs => ("the full ", "is"),
                    TargetTense::ThatWas => ("that ", "was"),
                };
                // `if target 1 isnt creature`: the check's negated types.
                let (verb, f) = match check.not {
                    Some(w) => (
                        match w {
                            crate::ast::NotWording::Isnt => "isnt",
                            crate::ast::NotWording::IsNot => "is not",
                        },
                        // `if that target 1 isnt legendary`: a negated
                        // supertype (Coiling Rebirth).
                        // `isnt creature or Vehicle` (Lifecraft Awakening).
                        &Filter {
                            types: f.not_types.clone(),
                            supertypes: f.not_supertypes.clone(),
                            or: (!f.not_subtypes.is_empty()).then(|| {
                                Box::new(Filter {
                                    subtypes: f.not_subtypes.clone(),
                                    ..Filter::default()
                                })
                            }),
                            ..Filter::default()
                        },
                    ),
                    None => (verb, f),
                };
                if check.it {
                    return format!(
                        "if it {verb} {}, {}{}",
                        filter(f),
                        if check.also { "also " } else { "" },
                        self.line(inner, t)
                    );
                }
                format!(
                    "if {that}target {} {verb} {}, {}{}",
                    n + 1,
                    filter(f),
                    if check.also { "also " } else { "" },
                    self.line(inner, t)
                )
            }
            Effect::IfCondition(c, inner, crate::ast::IfWording::After) => {
                format!("{} if {}", self.line(inner, t), static_cond(c))
            }
            Effect::SameFor {
                base,
                keywords: ks,
                has,
            } => {
                format!(
                    "{} same {}for {}",
                    self.line(&[Sentence::new(vec![(**base).clone()])], t),
                    if *has { "has " } else { "" },
                    keywords(ks)
                )
            }
            Effect::IfCondition(c, inner, crate::ast::IfWording::AlsoAfter) => {
                format!("{} also if {}", self.line(inner, t), static_cond(c))
            }
            Effect::IfCondition(c, inner, crate::ast::IfWording::Unless) => {
                format!("{} unless {}", self.line(inner, t), static_cond(c))
            }
            Effect::IfCondition(
                StaticCond::NthResolution { n, .. },
                inner,
                crate::ast::IfWording::Reflexive,
            ) => {
                let body = self.line(inner, t);
                format!(
                    "when resolution {n}, {}",
                    body.strip_prefix("when you do, ").unwrap_or(&body)
                )
            }
            Effect::IfCondition(c, inner, also) => format!(
                "if {}, {}{}",
                static_cond(c),
                if *also == crate::ast::IfWording::Also {
                    "also "
                } else {
                    ""
                },
                self.line(inner, t)
            ),
            Effect::IfYouDo(inner) => format!("if you do, {}", self.line(inner, t)),
            Effect::IfYouDoOr(c, inner) => {
                format!("if you do or {}, {}", static_cond(c), self.line(inner, t))
            }
            Effect::Otherwise(inner) => format!("otherwise, {}", self.line(inner, t)),
            Effect::IfThisWay(c, inner) => {
                format!("if {}, {}", this_way_cond(c), self.line(inner, t))
            }
            Effect::EntersTappedAttacking => "it enters tapped and attacking".to_string(),
            Effect::PutDiscardedIt => "put it from graveyard onto battlefield tapped".to_string(),
            Effect::ExileDiscardedIt => "exile it from graveyard".to_string(),
            Effect::PutMilledThatCardToHand => "put that card from graveyard into hand".to_string(),
            // `either if A, if B, <sentence>`: written nested, A's sentence
            // being B.
            Effect::Either { conds, then, same } => {
                let mut nested = conds[1].clone();
                if let Some(b) = nested.either_body_mut() {
                    b.clone_from(then);
                }
                let mut outer = conds[0].clone();
                if let Some(b) = outer.either_body_mut() {
                    *b = vec![crate::ast::Sentence::new(vec![nested])];
                }
                format!(
                    "either {}{}",
                    if *same { "same " } else { "" },
                    self.effect(&outer, t)
                )
            }
            Effect::IfExcessDamage(inner, to_that) => format!(
                "if excess damage dealt {}this way, {}",
                if *to_that { "to that permanent " } else { "" },
                self.line(inner, t)
            ),
            Effect::ChooseAct {
                act,
                count,
                up_to,
                filter: f,
                among_them,
                among_those,
                this_way,
                returns,
                by,
            } => {
                use antikythera_core::card::ChooseAct;
                if let Some(w) = by
                    && *act != ChooseAct::ReturnFromGraveyard
                {
                    return format!(
                        "{} puts all {} card from among milled this way cards into hand chosen",
                        self.recipient(*w, t),
                        filter(f)
                    );
                }
                let n = if *count == Num::N(crate::ast::ANY_NUMBER) && !*up_to {
                    "all".to_string()
                } else if *count == Num::N(crate::ast::ANY_NUMBER) {
                    "any number".to_string()
                } else if *count == Num::N(crate::ast::ONE_OR_MORE) {
                    "one or more".to_string()
                } else if let Some(up) = half_bounce(*act, *count) {
                    // Split the Party.
                    format!("half {}", if up { "up" } else { "down" })
                } else {
                    format!("{}{}", if *up_to { "up to " } else { "" }, num(*count))
                };
                let unfiltered = *f == Filter::default();
                let filter_ref = f;
                let f = filter(f);
                let cs = cards(*count);
                match act {
                    ChooseAct::Tap | ChooseAct::Enlist => format!("tap {n} {f} chosen"),
                    ChooseAct::Choose if *this_way => format!("choose exactly {n} {f} chosen"),
                    ChooseAct::Choose => format!("choose {n} {f} chosen"),
                    ChooseAct::FromBatch => {
                        format!(
                            "choose {n} {} card from among the batch chosen",
                            card_words(filter_ref)
                        )
                    }
                    // Written as its recipient (`1 card exiled with this`).
                    ChooseAct::ExiledWith => format!("choose {n} {f} card exiled with this chosen"),
                    ChooseAct::ExiledWithRandom => {
                        format!("choose {n} {f} card exiled with this at random")
                    }
                    ChooseAct::Untap => format!("untap {n} {f} chosen"),
                    ChooseAct::RemoveCounter(k) => {
                        format!("remove 1 {} from {n} {f} chosen", counter(*k, Num::N(1)))
                    }
                    ChooseAct::Transform => format!("transform {n} {f} chosen"),
                    ChooseAct::Sacrifice => format!("sacrifice {n} {f} chosen"),
                    ChooseAct::Bounce => format!("return {n} {f} to hand chosen"),
                    ChooseAct::Discard if unfiltered => format!("discard {n} {cs} chosen"),
                    ChooseAct::Discard => format!("discard {n} {f} {cs} chosen"),
                    ChooseAct::RevealFromHand if unfiltered => format!(
                        "reveal {n} {cs} {} hand chosen",
                        if *among_them { "from" } else { "in" }
                    ),
                    ChooseAct::RevealFromHand => format!(
                        "reveal {n} {f} {cs} {} hand chosen",
                        if *among_them { "from" } else { "in" }
                    ),
                    // "put a card from your hand": no filter, no word for it.
                    ChooseAct::HandToBottom if unfiltered => {
                        format!("put {n} {cs} from hand on bottom of library chosen")
                    }
                    ChooseAct::HandToBottom => {
                        format!("put {n} {f} {cs} from hand on bottom of library chosen")
                    }
                    ChooseAct::GraveyardToBottom if unfiltered => {
                        format!("put {n} {cs} from your graveyard on bottom of library chosen")
                    }
                    ChooseAct::GraveyardToBottom => {
                        format!("put {n} {f} {cs} from your graveyard on bottom of library chosen")
                    }
                    ChooseAct::GraveyardShuffle if unfiltered => {
                        format!("shuffle {n} {cs} from your graveyard into library chosen")
                    }
                    ChooseAct::GraveyardShuffle => {
                        format!("shuffle {n} {f} {cs} from your graveyard into library chosen")
                    }
                    ChooseAct::PermanentToTop => format!("put {n} {f} on top of library chosen"),
                    // "exile eight cards from your graveyard": no filter.
                    ChooseAct::ExileFromGraveyard if unfiltered => {
                        format!("exile {n} {cs} from your graveyard chosen")
                    }
                    ChooseAct::ExileFromGraveyard => {
                        format!("exile {n} {f} {cs} from your graveyard chosen")
                    }
                    ChooseAct::ExileFromHand if unfiltered => {
                        format!("exile {n} {cs} from your hand chosen")
                    }
                    ChooseAct::ExileFromHand => {
                        format!("exile {n} {f} {cs} from your hand chosen")
                    }
                    // `exile up to 1 noncreature, nonland card from that
                    // player's graveyard chosen`.
                    ChooseAct::ExileFromAnyGraveyard if filter_ref.that_player.is_some() => {
                        let g = Filter {
                            that_player: None,
                            ..filter_ref.clone()
                        };
                        if g == Filter::default() {
                            format!("exile {n} {cs} from that player's graveyard chosen")
                        } else {
                            format!(
                                "exile {n} {} {cs} from that player's graveyard chosen",
                                filter(&g)
                            )
                        }
                    }
                    ChooseAct::ExileFromAnyGraveyard if unfiltered => {
                        format!("exile {n} {cs} from a graveyard chosen")
                    }
                    // `exile 1 card from an opponent's graveyard chosen`.
                    ChooseAct::ExileFromAnyGraveyard
                        if *filter_ref
                            == (Filter {
                                who: Some(Who::Opponents),
                                ..Filter::default()
                            }) =>
                    {
                        format!("exile {n} {cs} from an opponent's graveyard chosen")
                    }
                    ChooseAct::ExileFromAnyGraveyard => {
                        format!("exile {n} {f} {cs} from a graveyard chosen")
                    }
                    ChooseAct::ExileTopOfGraveyard if unfiltered => {
                        format!("exile top {n} {cs} from your graveyard chosen")
                    }
                    ChooseAct::ExileTopOfGraveyard => {
                        format!("exile top {n} {f} {cs} from your graveyard chosen")
                    }
                    ChooseAct::Exile => format!("exile {n} {f} chosen"),
                    ChooseAct::ExileUntil { it } => format!(
                        "exile {n} {f} until {} leaves chosen",
                        if *it { "it" } else { "this" }
                    ),
                    ChooseAct::ExileWithThisSpell if unfiltered => {
                        format!("exile this spell and {n} {cs} from your graveyard chosen")
                    }
                    ChooseAct::ExileWithThisSpell => {
                        format!("exile this spell and {n} {f} {cs} from your graveyard chosen")
                    }
                    ChooseAct::GraveyardToTop if unfiltered => {
                        format!("put {n} {cs} from your graveyard on top of library chosen")
                    }
                    ChooseAct::GraveyardToTop => {
                        format!("put {n} {f} {cs} from your graveyard on top of library chosen")
                    }
                    ChooseAct::ExileFaceUpToGraveyard => {
                        let mut rest = filter_ref.clone();
                        rest.who = None;
                        if rest == Filter::default() {
                            format!(
                                "put {n} face up exiled {cs} they own into their graveyard chosen"
                            )
                        } else {
                            format!(
                                "put {n} face up exiled {} {cs} they own into their graveyard chosen",
                                filter(&rest)
                            )
                        }
                    }
                    ChooseAct::ExileToGraveyard => {
                        let mut rest = filter_ref.clone();
                        rest.who = None;
                        if rest == Filter::default() {
                            format!(
                                "put {n} {cs} an opponent owns from exile into graveyard chosen"
                            )
                        } else {
                            format!(
                                "put {n} {} {cs} an opponent owns from exile into graveyard chosen",
                                filter(&rest)
                            )
                        }
                    }
                    // "return two cards at random from your graveyard": no
                    // filter.
                    ChooseAct::ReturnFromGraveyard if unfiltered && by.is_none() => {
                        format!("return {n} {cs} from your graveyard to hand chosen")
                    }
                    ChooseAct::ReturnRandomFromGraveyard if unfiltered => {
                        format!("return {n} {cs} from your graveyard to hand at random")
                    }
                    ChooseAct::ReturnFromGraveyard if by.is_some() => {
                        format!("you return {n} {f} {cs} from your graveyard to hand chosen")
                    }
                    ChooseAct::ReturnFromGraveyard => {
                        format!("return {n} {f} {cs} from your graveyard to hand chosen")
                    }
                    ChooseAct::ReturnRandomFromGraveyard => {
                        format!("return {n} {f} {cs} from your graveyard to hand at random")
                    }
                    ChooseAct::RandomGraveyardToBattlefield => {
                        format!("return {n} {f} {cs} from your graveyard to battlefield at random")
                    }
                    ChooseAct::ReturnFromGraveyardOpponentChooses => {
                        format!(
                            "return {n} {f} {cs} from your graveyard to hand chosen by opponent"
                        )
                    }
                    ChooseAct::ExileRandomFromGraveyard if unfiltered => format!(
                        "exile {n} {cs} from your graveyard at random{}",
                        if *this_way { " last" } else { "" }
                    ),
                    ChooseAct::ExileRandomFromGraveyard => format!(
                        "exile {n} {f} {cs} from your graveyard at random{}",
                        if *this_way { " last" } else { "" }
                    ),
                    ChooseAct::MilledToHand if *returns => {
                        format!("return {n} {f} {cs} from among them to hand chosen")
                    }
                    ChooseAct::MilledToHand
                    | ChooseAct::MilledToBattlefield
                    | ChooseAct::MilledToTop => format!(
                        // `put 1 card from among those cards into hand
                        // chosen` (Ripples of Undeath): no filter.
                        "put {n} {}{cs} from among {} {} chosen",
                        if unfiltered {
                            String::new()
                        } else {
                            format!("{f} ")
                        },
                        if *among_them && *this_way {
                            "short milled this way cards"
                        } else if *among_them {
                            "them"
                        } else if *among_those {
                            "those cards"
                        } else if *this_way {
                            "milled this way cards"
                        } else {
                            "milled cards"
                        },
                        match act {
                            ChooseAct::MilledToHand => "into hand",
                            ChooseAct::MilledToTop => "on top of library",
                            _ => "onto battlefield",
                        }
                    ),
                    ChooseAct::DiscardedToBattlefield => format!(
                        "put {n} {f} {cs} discarded this way onto battlefield tapped chosen"
                    ),
                    // `Effect::ExileDiscardedIt`'s own wording.
                    ChooseAct::DiscardedToExile => "exile it from graveyard".to_string(),
                    ChooseAct::AnyGraveyardToBattlefield => format!(
                        "put {n} {f} {cs} from a graveyard onto battlefield under your control chosen"
                    ),
                    ChooseAct::AnyGraveyardToBattlefieldTapped => format!(
                        "put {n} {f} {cs} from a graveyard onto battlefield tapped under your control chosen"
                    ),
                    ChooseAct::GraveyardToBattlefield {
                        tapped: false,
                        counter: None,
                        total_mv: None,
                    } if *this_way => {
                        format!("put {n} {f} {cs} from your graveyard onto battlefield chosen")
                    }
                    ChooseAct::GraveyardToBattlefield {
                        tapped,
                        counter: c,
                        total_mv,
                    } => format!(
                        "return {n} {f} {cs} from your graveyard to battlefield{}{}{} chosen",
                        if *tapped { " tapped" } else { "" },
                        c.map_or_else(String::new, |k| format!(
                            " with 1 {}",
                            counter(k, Num::N(1))
                        )),
                        total_mv.map_or_else(String::new, |t| format!(
                            " with total mana value {t} or less"
                        ))
                    ),
                    ChooseAct::HandToBattlefield {
                        tapped,
                        graveyard,
                        counter: c,
                    } => format!(
                        "put {n} {f} {cs} from hand{} onto battlefield{}{} chosen",
                        if *graveyard { " or graveyard" } else { "" },
                        if *tapped { " tapped" } else { "" },
                        c.map_or_else(String::new, |k| format!(
                            " with 1 {}",
                            counter(k, Num::N(1))
                        ))
                    ),
                    ChooseAct::ThisWayHandToBattlefield => format!(
                        "put {n} {f} {cs} returned this way onto battlefield instead of hand chosen"
                    ),
                    ChooseAct::ExiledThisWayToBattlefield => format!(
                        "put {n} {f} {cs} exiled this way onto battlefield{} chosen",
                        if *among_them {
                            " under your control"
                        } else {
                            ""
                        }
                    ),
                    // `return all card put into a graveyard this way ...`
                    // (Sorin, Lord of Innistrad): no filter.
                    ChooseAct::ThisWayToBattlefield { any } if unfiltered => format!(
                        "return {n} {cs} put into {} graveyard this way{} to battlefield under your control chosen",
                        if *any { "a" } else { "your" },
                        if *among_them { " it" } else { "" }
                    ),
                    ChooseAct::ThisWayToBattlefield { any } => format!(
                        "return {n} {f} {cs} put into {} graveyard this way{} to battlefield under your control chosen",
                        if *any { "a" } else { "your" },
                        if *among_them { " it" } else { "" }
                    ),
                    ChooseAct::Destroy => format!("destroy {n} {f} chosen"),
                    ChooseAct::AttachToCreated => format!("attach {n} {f} to it chosen"),
                    ChooseAct::AttachThisWayTo(g) => format!(
                        "attach {n} {f} put onto battlefield this way to {} chosen",
                        self.groups
                            .get(usize::from(*g))
                            .map_or_else(String::new, filter)
                    ),
                    ChooseAct::AttachToTarget(i) => {
                        let host = self.recipient(Recipient::Target(usize::from(*i)), t);
                        let that = if *returns { "that " } else { "" };
                        format!("attach {n} {f} to {that}{host} chosen")
                    }
                }
            }
            Effect::OneOf(options) => options
                .iter()
                .map(|o| self.effect(o, t))
                .collect::<Vec<_>>()
                .join(" or "),
            Effect::GrantChoice { to, keywords: ks } => {
                let v = if matches!(to, Recipient::Group(_)) {
                    "gain"
                } else {
                    "gains"
                };
                format!(
                    "{} {v} choice of {}",
                    self.recipient(*to, t),
                    ks.iter()
                        .map(|k| keyword_name(*k))
                        .collect::<Vec<_>>()
                        .join(" or ")
                )
            }
            Effect::DiscardUnless {
                who,
                count,
                filter: f,
            } => match who {
                None => format!(
                    "discard {} {} unless you discard {} card",
                    num(*count),
                    cards(*count),
                    filter(f)
                ),
                Some(w) => format!(
                    "{} discards {} {} unless they discard {} card",
                    self.recipient(*w, t),
                    num(*count),
                    cards(*count),
                    filter(f)
                ),
            },
            Effect::DiscardAll {
                who,
                filter: f,
                all_cards,
                one,
            } => {
                let what = match (f, all_cards) {
                    (Some(f), _) if *one => format!("1 {} card", filter(f)),
                    (Some(f), _) => format!("all {} card", filter(f)),
                    (None, true) => "all cards in hand".to_string(),
                    (None, false) => "hand".to_string(),
                };
                match who {
                    None => format!("discard {what}"),
                    Some(w) => format!("{} discards {what}", self.recipient(*w, t)),
                }
            }
            Effect::WhenYouDo {
                targets,
                effects,
                discarded,
                when,
                many,
            } => {
                // Its own targets, declared afresh (CR 603.12).
                let outer = std::mem::replace(&mut self.mentioned, vec![false; targets.len()]);
                let body = self.line(effects, targets);
                self.mentioned = outer;
                match (discarded, when) {
                    (Some(f), _) => format!(
                        "when you discard {}{} card this way, {body}",
                        if *many { "one or more " } else { "" },
                        filter(f)
                    ),
                    (None, Some(c)) => format!(
                        "when {}{}, {body}",
                        if *many { "many " } else { "" },
                        this_way_cond(c)
                    ),
                    (None, None) if *many => format!("when many you do, {body}"),
                    (None, None) => format!("when you do, {body}"),
                }
            }
            Effect::Instead {
                cond,
                wording,
                label,
                effects,
            } => {
                let cond = match cond {
                    crate::ast::InsteadCond::Kicked => "kicked".to_string(),
                    crate::ast::InsteadCond::KickedIt => "it was kicked".to_string(),
                    crate::ast::InsteadCond::Static(c) => static_cond(c),
                    crate::ast::InsteadCond::Target { n, that, filter: f } => format!(
                        "{}target {} is {}",
                        if *that { "that " } else { "" },
                        n + 1,
                        filter(f)
                    ),
                    crate::ast::InsteadCond::ThisWay(c) => this_way_cond(c),
                    crate::ast::InsteadCond::It { filter: f, check } => it_cond_text(f, check),
                };
                let body = self.line(effects, t);
                let text = match wording {
                    crate::ast::InsteadWording::Lead => format!("if {cond}, instead {body}"),
                    crate::ast::InsteadWording::LeadOnly => {
                        format!("if {cond}, instead only {body}")
                    }
                    // `instead of 2`, `put instead [then]`: the search says
                    // "instead" itself.
                    crate::ast::InsteadWording::Trail
                        if body.contains(" instead of ")
                            || body.ends_with(" put instead")
                            || body.ends_with(" put instead then") =>
                    {
                        format!("if {cond}, {body}")
                    }
                    crate::ast::InsteadWording::Trail => format!("if {cond}, {body} instead"),
                    crate::ast::InsteadWording::After => format!("{body} instead if {cond}"),
                    crate::ast::InsteadWording::AfterBare => {
                        format!("{body} instead bare if {cond}")
                    }
                };
                match label {
                    Some(l) => format!("label \"{l}\" {text}"),
                    None => text,
                }
            }
            Effect::Pay {
                life_count: Some(n),
                ..
            } => format!("pay life {}", num(*n)),
            Effect::Pay {
                mana,
                life,
                any_times,
                max_times,
                ..
            } => format!(
                "pay {}{}",
                pay_amount(mana, *life),
                if *max_times > 0 {
                    format!(" up to {max_times} times")
                } else if *any_times {
                    " any times".to_string()
                } else {
                    String::new()
                }
            ),
            Effect::Waterbend(mana) => format!("waterbend {mana}"),
            // No syntax of its own: written as the ward keyword.
            Effect::UnlessPaysCost { alts, effect, .. } => {
                let inner = self.effect(effect, t);
                format!("{inner} unless ward {}", ward_alts(alts))
            }
            Effect::MayOr {
                who,
                sacrifice,
                sacrifice_first,
            } => {
                let who = self.recipient(*who, t);
                if *sacrifice_first {
                    format!(
                        "{who} may sacrifice {} or discard 1 card",
                        filter(sacrifice)
                    )
                } else {
                    format!(
                        "{who} may discard 1 card or sacrifice {}",
                        filter(sacrifice)
                    )
                }
            }
            Effect::UnlessSacrifices {
                filter: f,
                discard_first: true,
                effect,
                ..
            } => {
                let inner = self.effect(effect, t);
                format!(
                    "{inner} unless they discard 1 card else sacrifice {}",
                    filter(f)
                )
            }
            Effect::UnlessSacrifices {
                payer,
                filter: f,
                or_discard,
                or_life,
                effect,
                ..
            } => {
                let inner = self.effect(effect, t);
                format!(
                    "{inner} unless {} sacrifices {}{}{}",
                    self.recipient(*payer, t),
                    filter(f),
                    if *or_discard {
                        " else discards 1 card"
                    } else {
                        ""
                    },
                    if *or_life > 0 {
                        format!(" else pays {or_life} life")
                    } else {
                        String::new()
                    }
                )
            }
            Effect::UnlessYou { act, effect } => {
                let inner = self.effect(effect, t);
                let act = self.effect(act, t);
                format!("{inner} unless you {act}")
            }
            Effect::UnlessPays {
                payer,
                mana,
                life,
                discard,
                discard_random,
                effect,
                ..
            } if *discard > 0 => {
                let inner = self.effect(effect, t);
                let n = if *discard == 1 { "card" } else { "cards" };
                let random = if *discard_random { " at random" } else { "" };
                format!(
                    "{inner} unless {} discards {discard} {n}{random}",
                    self.recipient(*payer, t)
                )
            }
            Effect::UnlessPays {
                payer,
                mana,
                life,
                waterbend,
                energy,
                x,
                effect,
                ..
            } => {
                let inner = self.effect(effect, t);
                // `{X} count each other creature you control`.
                let count = if *x == Num::X {
                    String::new()
                } else {
                    format!(" {}", num(*x))
                };
                let who = if *payer == Recipient::You {
                    "you pay".to_string()
                } else if *payer == Recipient::EachPlayer {
                    "any player pays".to_string()
                } else {
                    format!("{} pays", self.recipient(*payer, t))
                };
                let amount = if *energy > 0 {
                    format!("{energy} energy")
                } else if *life > 0 && *mana != antikythera_core::mana::ManaCost::default() {
                    format!("{mana} or {life} life")
                } else if *waterbend {
                    format!("waterbend {}", pay_amount(mana, *life))
                } else {
                    pay_amount(mana, *life)
                };
                format!("{inner} unless {who} {amount}{count}")
            }
            Effect::SetBasePtVar { to, n } => format!(
                "{} has base power and toughness {}",
                self.recipient(*to, t),
                num(*n)
            ),
            Effect::AnimateBase { animate, n, xx } => {
                if *xx {
                    format!("{} size {}", self.effect(animate, t), num(*n))
                } else {
                    // `... base count ... and gains indestructible`
                    // (Gideon, Champion of Justice): the size before the
                    // keywords. (Formatting declares targets: once only.)
                    let a = self.effect(animate, t);
                    match a.split_once(" and gains ") {
                        Some((head, gains)) => {
                            format!("{head} base {} and gains {gains}", num(*n))
                        }
                        None => format!("{a} base {}", num(*n)),
                    }
                }
            }
            Effect::BasePtBecome {
                to,
                power,
                toughness,
            } => format!(
                "{} base pt becomes {}{}",
                self.recipient(*to, t),
                num(*power),
                toughness.map_or_else(String::new, |n| format!(" and {}", num(n)))
            ),
            Effect::AnimateNoLonger { animate, subtype } => {
                format!("{} no longer {subtype}", self.effect(animate, t))
            }
            Effect::SetBaseToughness { to, n } => {
                format!("{} has base toughness {}", self.recipient(*to, t), num(*n))
            }
            Effect::SetBasePower { to, n, becomes } => format!(
                "{} {} {}",
                self.recipient(*to, t),
                if *becomes {
                    "base power becomes"
                } else {
                    "has base power"
                },
                num(*n)
            ),
            Effect::SetBasePt {
                to,
                power,
                toughness,
            } => format!(
                "{} has base power and toughness {power}/{toughness}",
                self.recipient(*to, t)
            ),
            Effect::Delayed {
                about,
                trigger,
                effects,
                trigger_first,
                this_turn,
                it,
                dies_word,
                closed,
                ..
            } => {
                let noun = if *about == Recipient::CreatedObject {
                    "token"
                } else {
                    "creature"
                };
                let about = self.recipient(*about, t);
                let body = self.line(effects, t);
                let event = if matches!(trigger, Trigger::Dies(_)) {
                    "dies"
                } else {
                    "leaves the battlefield"
                };
                let trig = if *dies_word == crate::ast::DiesWord::Source {
                    "when this leaves the battlefield this turn".to_string()
                } else if *dies_word == crate::ast::DiesWord::SourceOrUntapped {
                    "when this leaves the battlefield or becomes untapped".to_string()
                } else if *dies_word == crate::ast::DiesWord::About {
                    format!("when that {noun} {event}")
                } else if *dies_word == crate::ast::DiesWord::FirstTime {
                    let t = trigger_text(trigger, true).replacen(
                        "when next you cast ",
                        "when first you cast ",
                        1,
                    );
                    if *this_turn {
                        format!("{t} this turn")
                    } else {
                        t
                    }
                } else if *dies_word == crate::ast::DiesWord::DamagedThisWay {
                    "when creature dealt damage this way dies this turn".to_string()
                } else if *dies_word == crate::ast::DiesWord::The {
                    "when the permanent dies this turn".to_string()
                } else if *it && matches!(trigger, Trigger::Next(_)) {
                    // `when you cast your next instant or sorcery spell
                    // this turn` (Twinferno).
                    let t = trigger_text(trigger, true).replacen(
                        "when next you cast ",
                        "when you cast your next ",
                        1,
                    );
                    if *this_turn {
                        format!("{t} this turn")
                    } else {
                        t
                    }
                } else if *it && about_that_creature(trigger) {
                    this_turn_trigger(trigger).replacen("that creature", "it", 1)
                } else if *it {
                    // `whenever it deals combat damage to a player this turn`
                    let t = trigger_text(trigger, true).replacen(" this ", " it ", 1);
                    if *this_turn {
                        format!("{t} this turn")
                    } else {
                        t
                    }
                } else if *this_turn && !about_that_creature(trigger) {
                    let next = !matches!(trigger, Trigger::BeginningOfStep { .. });
                    format!("{} this turn", trigger_text(trigger, next))
                } else if *this_turn {
                    this_turn_trigger(trigger).to_string()
                } else {
                    trigger_text(trigger, true)
                };
                if *closed {
                    format!("delayed {about}: {{ {trig}, {body} }}")
                } else if *trigger_first {
                    format!("delayed {about}: {trig}, {body}")
                } else {
                    format!("delayed {about}: {body} {trig}")
                }
            }
            Effect::CreateReplacementNext(rep) => self
                .effect(&Effect::CreateReplacement(rep.clone()), t)
                .replacen("replace ", "replace next time ", 1),
            Effect::CreateReplacement(rep) if !rep.then.is_empty() => {
                let bare = crate::ast::Replacement {
                    then: Vec::new(),
                    ..rep.clone()
                };
                let head = self.effect(&Effect::CreateReplacement(bare), t);
                let how = match rep.wording {
                    crate::ast::ThenWording::Sentence
                    | crate::ast::ThenWording::CondFirst
                    | crate::ast::ThenWording::AdditionalToken => "",
                    crate::ast::ThenWording::Joined => " and",
                    crate::ast::ThenWording::JoinedCard => " that card and",
                    crate::ast::ThenWording::Card => " that card",
                    crate::ast::ThenWording::ForEachFirst => " for each",
                    crate::ast::ThenWording::When => " when",
                    crate::ast::ThenWording::IfPrevented => " if",
                };
                format!("{head}{how} {{ {} }}", self.line(&rep.then, t))
            }
            Effect::CreateReplacement(rep) if rep.wording == crate::ast::ThenWording::Card => {
                let bare = crate::ast::Replacement {
                    wording: crate::ast::ThenWording::Sentence,
                    ..rep.clone()
                };
                format!(
                    "{} that card",
                    self.effect(&Effect::CreateReplacement(bare), t)
                )
            }
            Effect::CreateReplacement(rep) => match (&rep.event, &rep.outcome) {
                (Replaces::Damage { .. } | Replaces::DamageToAndBy { .. }, Outcome::Prevent)
                    if rep.then.is_empty() =>
                {
                    let kind = Self::damage_kind(&rep.event);
                    format!(
                        "prevent all {kind}{}",
                        self.damage_event(&rep.event, t, " this turn")
                    )
                }
                (
                    Replaces::Damage {
                        from,
                        to,
                        combat,
                        wording,
                    },
                    Outcome::PreventNext(n),
                ) => {
                    let mut s = format!("prevent next {} ", num(*n));
                    match combat {
                        Some(true) => s.push_str("combat "),
                        Some(false) => s.push_str("noncombat "),
                        None => {}
                    }
                    if *wording == DamageWording::TurnFirst {
                        let _ = write!(s, "damage this turn to {}", self.affects(to, t));
                    } else {
                        let _ = write!(s, "damage to {} this turn", self.affects(to, t));
                    }
                    if let Some(f) = from {
                        let _ = write!(s, " from {}", self.affects(f, t));
                    }
                    s
                }
                // A redirection to a target declares the target after the
                // event's.
                (_, Outcome::Redirect { to, next }) => {
                    let event = self.replaces(&rep.event, t);
                    let next = match next {
                        None => String::new(),
                        Some(antikythera_core::card::REDIRECT_NEXT_TIME) => {
                            "next time ".to_string()
                        }
                        Some(n) => format!("next {n} "),
                    };
                    let to = match to {
                        antikythera_core::card::RedirectTo::This => "this".to_string(),
                        antikythera_core::card::RedirectTo::You => "you".to_string(),
                        antikythera_core::card::RedirectTo::ChosenCreatureOrPlaneswalker => {
                            "chosen creature or planeswalker you control".to_string()
                        }
                        antikythera_core::card::RedirectTo::Target(i) => {
                            self.recipient(Recipient::Target(*i), t)
                        }
                    };
                    format!("this turn, replace {event}: redirect {next}to {to}")
                }
                _ => format!(
                    "this turn, replace {}: {}",
                    self.replaces(&rep.event, t),
                    outcome(&rep.outcome)
                ),
            },
            Effect::Rule(RuleKind::NoLifeGain) => "players can't gain life this turn".to_string(),
            Effect::Rule(RuleKind::NoDraw) => "players can't draw cards this turn".to_string(),
            Effect::Rule(RuleKind::NoPlayFromHand) => {
                "players can't play cards from hand this turn".to_string()
            }
            Effect::Rule(RuleKind::NoSearch) => {
                "players can't search libraries this turn".to_string()
            }
            Effect::Rule(RuleKind::NoDrawOrLifeGain) => {
                "players can't draw cards or gain life this turn".to_string()
            }
            Effect::Rule(RuleKind::NoPhaseIn) => "permanents can't phase in this turn".to_string(),
            Effect::Rule(RuleKind::DamageCantBePrevented) => {
                "damage can't be prevented this turn".to_string()
            }
            Effect::Rule(RuleKind::CombatDamageCantBePrevented) => {
                "combat damage can't be prevented this turn".to_string()
            }
            // Not written as an effect (only a static ability).
            Effect::Rule(RuleKind::NothingCountered) => {
                "spells and abilities can't be countered this turn".to_string()
            }
            // Not written as an effect (only a static ability).
            Effect::Rule(RuleKind::GraveyardUntargetable) => {
                "graveyard cards can't be targeted this turn".to_string()
            }
            Effect::DamageUnpreventable => "the damage can't be prevented".to_string(),
            Effect::ExcessToController => "excess damage to its controller instead".to_string(),
            Effect::PlayerRule {
                who,
                kind: antikythera_core::card::PlayerRuleKind::NoLegendRule,
            } => format!("{} ignore legend rule this turn", self.recipient(*who, t)),
            Effect::PlayerRule {
                who,
                kind: antikythera_core::card::PlayerRuleKind::CantGainLifeForGame,
            } => format!(
                "{} can't gain life for rest of game",
                self.recipient(*who, t)
            ),
            Effect::PlayerRule {
                who,
                kind: antikythera_core::card::PlayerRuleKind::LifeFloorOne,
            } => format!("{} life floor this turn", self.recipient(*who, t)),
            Effect::PlayerRule { who, kind } => format!(
                "{} can't {} this turn",
                self.recipient(*who, t),
                player_rule_words(*kind)
            ),
            Effect::OneMoreSpell => "you can cast only one more spell this turn".to_string(),
            Effect::CastBan {
                who,
                filter: f,
                until,
            } => {
                let f = if *f == Filter::default() {
                    String::new()
                } else {
                    format!("{} ", filter(f))
                };
                format!(
                    "{} can't cast {f}spell {}",
                    self.recipient(*who, t),
                    match until {
                        antikythera_core::card::BanUntil::EndOfTurn => "this turn",
                        antikythera_core::card::BanUntil::YourNextTurn => "until your next turn",
                        antikythera_core::card::BanUntil::EndOfYourNextTurn => {
                            "until end of your next turn"
                        }
                        antikythera_core::card::BanUntil::TheirNextTurn => "during their next turn",
                    }
                )
            }
        }
    }
}

thread_local! {
    /// The counts of the card being formatted (`Num::Count` indexes them).
    static COUNTS: std::cell::RefCell<Vec<crate::ast::Count>> =
        const { std::cell::RefCell::new(Vec::new()) };
    /// The noun the card being formatted uses for itself (`this creature`).
    static NOUN: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// A play permission's `Rider`, with its leading space; empty for none.
/// A dig's or impulse's `instead ... if <cond>` condition.
fn instead_cond_text(c: &crate::ast::InsteadCond) -> String {
    match c {
        crate::ast::InsteadCond::Kicked => "kicked".to_string(),
        crate::ast::InsteadCond::KickedIt => "it was kicked".to_string(),
        crate::ast::InsteadCond::Static(c) => static_cond(c),
        crate::ast::InsteadCond::Target { n, that, filter: f } => format!(
            "{}target {} is {}",
            if *that { "that " } else { "" },
            n + 1,
            filter(f)
        ),
        crate::ast::InsteadCond::ThisWay(c) => this_way_cond(c),
        crate::ast::InsteadCond::It { filter: f, check } => it_cond_text(f, check),
    }
}

/// `that land is Mountain`, `it was Goblin or Orc`: an `instead` check of
/// the triggering object.
fn it_cond_text(f: &Filter, check: &crate::ast::TargetCheck) -> String {
    use crate::ast::TargetTense;
    let verb = match check.tense {
        TargetTense::Was | TargetTense::ThatWas => "was",
        TargetTense::ThatHad => "had",
        _ => "is",
    };
    format!("{} {verb} {}", it_subject(check), filter(f))
}

/// `it`, `that land`, `the creature`: the triggering object as a check
/// names it.
fn it_subject(check: &crate::ast::TargetCheck) -> String {
    match check.noun {
        None => "it".to_string(),
        Some(w) if check.the => format!("the {w}"),
        Some(w) => format!("that {w}"),
    }
}

/// A permission's duration as written (`PlayUntil`); `remains` for
/// `Forever`.
fn play_until_text(until: antikythera_core::card::PlayUntil) -> &'static str {
    match until {
        antikythera_core::card::PlayUntil::ThisTurn => "this turn",
        antikythera_core::card::PlayUntil::EndOfYourNextTurn => "next turn",
        antikythera_core::card::PlayUntil::YourNextEndStep => "next end step",
        antikythera_core::card::PlayUntil::Forever => "remains",
        antikythera_core::card::PlayUntil::WhileYouControlSource => "while you control this",
        antikythera_core::card::PlayUntil::UntilYourNextTurn => "before next turn",
        antikythera_core::card::PlayUntil::UntilAnotherExiled => "until another exiled",
        antikythera_core::card::PlayUntil::LoreCounterTurns => "lore turns",
        antikythera_core::card::PlayUntil::DuringYourNextTurn => "during next turn",
    }
}

fn rider_text(rider: Option<&crate::ast::Rider>) -> String {
    use crate::ast::SpendWording;
    use antikythera_core::card::SpendAs;
    let Some(r) = rider else {
        return String::new();
    };
    let kind = match r.spend {
        SpendAs::Normal => "",
        SpendAs::AnyColor => "any color",
        SpendAs::AnyType => "any type",
    };
    let mut s = String::new();
    if r.your_turn {
        s.push_str(" during your turn");
    }
    if r.waterbend {
        s.push_str(" waterbend");
    }
    if !kind.is_empty() {
        let spend = match r.wording {
            SpendWording::CanBeSpent => format!(" {kind}"),
            SpendWording::CanBeSpentIt => format!(" {kind} it"),
            SpendWording::AsThough => format!(" spend {kind}"),
            SpendWording::AsThoughBare => format!(" spend {kind} bare"),
            SpendWording::AsThoughIt => format!(" spend {kind} it"),
            SpendWording::ThisWay => format!(" spend {kind} this way"),
            SpendWording::Bare => format!(" {kind} bare"),
            SpendWording::ThoseSpells => format!(" {kind} those spells"),
            SpendWording::SpellsThisWay => format!(" {kind} spells this way"),
            SpendWording::ASpellThisWay => format!(" {kind} a spell this way"),
            SpendWording::IfThisWay => format!(" {kind} if this way"),
        };
        s.push_str(&spend);
    }
    if r.more > 0 {
        let _ = write!(s, " costs {{{}}} more", r.more);
        if r.more_opponents {
            s.push_str(" opponent");
        } else if r.each {
            s.push_str(" each");
        }
    }
    if r.land_tapped {
        s.push_str(" lands tapped");
    }
    if r.exile {
        s.push_str(match r.exile_words {
            1 => " exile instead your",
            2 => " exile instead this way",
            _ => " exile instead",
        });
    }
    if r.life {
        s.push_str(" pay life");
    }
    if r.free_equipment {
        s.push_str(" free equipment");
    }
    s
}

fn pay_amount(mana: &antikythera_core::mana::ManaCost, life: u32) -> String {
    if life > 0 && !mana.is_empty() {
        format!("{mana} and {life} life")
    } else if life > 0 {
        format!("{life} life")
    } else {
        mana.to_string()
    }
}

/// The count of a variable target group: `X`, `1 to 2`, `any number of`.
fn many_prefix(min: Num, max: Option<Num>) -> String {
    match max {
        None => "any number of".to_string(),
        Some(m) if m == min => num(m),
        // `up to X target card`: "up to X target cards" (CR 601.2c).
        Some(Num::X) if min == Num::N(0) => "up to X".to_string(),
        // `up to x times 2 target card`: "up to twice X target cards".
        Some(Num::XTimes(n)) if min == Num::N(0) => format!("up to x times {n}"),
        Some(Num::ThatMuch) if min == Num::N(0) => "up to that much".to_string(),
        // `up to count where times kicked target ...` (Marshal's Anthem).
        Some(m @ Num::Count(_)) if min == Num::N(0) => format!("up to {}", num(m)),
        Some(m) => format!("{} to {}", num(min), num(m)),
    }
}

/// ` to exile`, ` to library top`, or nothing for the graveyard.
fn countered_to(d: crate::ast::CounteredTo) -> String {
    use crate::ast::CounteredTo;
    match d {
        CounteredTo::Graveyard => String::new(),
        CounteredTo::Exile => " to exile".to_string(),
        CounteredTo::ExilePermanent => " to exile if permanent".to_string(),
        CounteredTo::LibraryTop => " to library top".to_string(),
        CounteredTo::LibraryTopOrBottom => " to library top or bottom".to_string(),
        CounteredTo::Hand => " to hand".to_string(),
        CounteredTo::Suspended(n) => format!(" to exile suspended {n}"),
    }
}

/// A ward cost's alternatives: `pay count equal power life`, `get 5
/// poison counters`, `discard 1 card or {2}`.
fn ward_alts(alts: &[crate::ast::WardAlt]) -> String {
    alts.iter()
        .map(|a| {
            if let Some(n) = a.life {
                format!("pay {} life", num(n))
            } else if a.poison > 0 {
                format!(
                    "{}get {} poison counters",
                    if a.you { "you " } else { "" },
                    a.poison
                )
            } else {
                cost_text(&a.cost)
            }
        })
        .collect::<Vec<_>>()
        .join(" or ")
}

/// `you`, `opponents`, `players`, `enchanted player` for a player-level
/// "can't" (`RulePlayers`).
/// "graveyards and libraries", "graveyards or exile" (`LockZones`).
pub(crate) fn lock_zones_words(z: antikythera_core::card::LockZones, join: &str) -> String {
    let mut v = Vec::new();
    if z.graveyard {
        v.push("graveyards");
    }
    if z.library {
        v.push("libraries");
    }
    if z.exile {
        v.push("exile");
    }
    v.join(&format!(" {join} "))
}

fn cant_players_word(ps: antikythera_core::card::RulePlayers) -> &'static str {
    match ps {
        antikythera_core::card::RulePlayers::You => "you",
        antikythera_core::card::RulePlayers::Opponents => "opponents",
        antikythera_core::card::RulePlayers::Each => "players",
        antikythera_core::card::RulePlayers::Enchanted => "enchanted player",
        antikythera_core::card::RulePlayers::AttackedYou => "opponents who attacked you",
    }
}

fn num(n: Num) -> String {
    match n {
        Num::N(n) => n.to_string(),
        Num::X => "X".to_string(),
        Num::XPlus(n) => format!("X plus {n}"),
        Num::XTimes(n) => format!("{n} times X"),
        Num::ThatMuchTimes(n) => format!("{n} times that much"),
        Num::NMinusX(n) => format!("{n} minus X"),
        Num::ThatMuch => "that much".to_string(),
        Num::Count(i) => COUNTS.with(|c| {
            c.borrow()
                .get(usize::from(i))
                .map_or_else(|| "count where life".to_string(), count_text)
        }),
    }
}

/// A count written right after a per-player verb (`CountStyle::Half`):
/// `half up hand`, `half down library`, `half down life`, `half up
/// creature`.
fn half(n: Num) -> Option<String> {
    use crate::ast::CountExpr;
    let Num::Count(i) = n else {
        return None;
    };
    COUNTS.with(|counts| {
        let counts = counts.borrow();
        let count = counts
            .get(usize::from(i))
            .filter(|c| c.style == crate::ast::CountStyle::Half)?;
        // `third up life`: "a third of their life, rounded up".
        if let CountExpr::Divided { by: 3, up, inner } = &count.expr
            && **inner == CountExpr::Their(antikythera_core::card::PlayerCount::Life)
        {
            return Some(format!("third {} life", if *up { "up" } else { "down" }));
        }
        let CountExpr::Divided { by: 2, up, inner } = &count.expr else {
            return None;
        };
        let what = match &**inner {
            CountExpr::Their(antikythera_core::card::PlayerCount::Hand) => "hand".to_string(),
            CountExpr::Their(antikythera_core::card::PlayerCount::Library) => "library".to_string(),
            CountExpr::Their(antikythera_core::card::PlayerCount::Life) => "life".to_string(),
            CountExpr::Permanents(theirs) => filter(&Filter {
                they_control: false,
                that_player: None,
                who: None,
                ..theirs.clone()
            }),
            _ => return None,
        };
        Some(format!("half {} {what}", if *up { "up" } else { "down" }))
    })
}

/// A count printed before the recipient (`deal damage equal <expr> to
/// ...`), as its expression.
fn equal_before(n: Num) -> Option<String> {
    let Num::Count(i) = n else {
        return None;
    };
    COUNTS.with(|c| {
        c.borrow()
            .get(usize::from(i))
            .filter(|c| c.style == crate::ast::CountStyle::EqualBefore)
            .map(|c| count_expr_text(&c.expr))
    })
}

/// `creature card was exiled this way`, `you discarded card this way`,
/// `the sacrificed creature was Human` (after `if`).
fn this_way_cond(c: &crate::ast::ThisWayCond) -> String {
    use crate::ast::ThisWayWording;
    if c.verb == antikythera_core::card::ThisWay::Countered {
        return "that spell is countered this way".to_string();
    }
    let verb = crate::ast::this_way_word(c.verb);
    let what = match (&c.filter, c.card) {
        (Some(f), true) => format!("{} card", filter(f)),
        (Some(f), false) => filter(f),
        (None, _) if c.verb == antikythera_core::card::ThisWay::DamagedPlayer => {
            "player".to_string()
        }
        (None, _) => "card".to_string(),
    };
    match &c.wording {
        ThisWayWording::TheMv(noun) => {
            let (cmp, n) = c
                .filter
                .as_ref()
                .and_then(|f| f.mana_value)
                .unwrap_or((antikythera_core::card::Cmp::Exactly, 0));
            let tail = match cmp {
                antikythera_core::card::Cmp::AtMost => " or less",
                antikythera_core::card::Cmp::AtLeast => " or greater",
                _ => "",
            };
            format!("the {verb} {noun} is mana value {n}{tail}")
        }
        ThisWayWording::IsDealtExcess => format!("{what} is excess damaged this way"),
        ThisWayWording::TwoShareType => {
            format!("two cards that share card type were {verb} this way")
        }
        ThisWayWording::TwoShareTypeAre => {
            format!("two cards that share card type are {verb} this way")
        }
        ThisWayWording::TwoShareColor => format!(
            "two {}cards that share a color were {verb} this way",
            c.filter
                .as_ref()
                .map_or_else(String::new, |f| format!("{} ", filter(f)))
        ),
        ThisWayWording::BecomeAttached => format!("{what} attached this way"),
        _ if c.verb == antikythera_core::card::ThisWay::ExcessDamaged => {
            format!("excess damage dealt to {what} this way")
        }
        ThisWayWording::Was => format!("{what} was {verb} this way"),
        ThisWayWording::AtLeastOne => format!("at least one {what} was {verb} this way"),
        ThisWayWording::AtLeastOneIs => format!("at least one {what} is {verb} this way"),
        ThisWayWording::Is => format!("{what} is {verb} this way"),
        ThisWayWording::IsPutIntoExile => format!("{what} is put into exile this way"),
        ThisWayWording::IsLate => format!("{what} is {verb} this way late"),
        ThisWayWording::YouAtLeast { n, late } => format!(
            "you {verb} {n} or more cards this way{}",
            if *late { " late" } else { "" }
        ),
        ThisWayWording::You
            if c.verb == antikythera_core::card::ThisWay::PutInHand && c.negated =>
        {
            "you put no cards into hand this way".to_string()
        }
        ThisWayWording::You if c.verb == antikythera_core::card::ThisWay::PutInHand => {
            format!("you put {what} into hand this way")
        }
        ThisWayWording::You if c.verb == antikythera_core::card::ThisWay::PutOntoBattlefield => {
            format!("you put {what} onto battlefield this way")
        }
        ThisWayWording::You if c.verb == antikythera_core::card::ThisWay::PutInGraveyard => {
            format!("you put {what} into graveyard this way")
        }
        ThisWayWording::You if c.verb == antikythera_core::card::ThisWay::Searched => {
            "you search library this way".to_string()
        }
        ThisWayWording::You => format!("you {verb} {what} this way"),
        ThisWayWording::Returned => format!("you returned {what} to hand this way"),
        ThisWayWording::ReturnedNow => format!("you return {what} to hand this way"),
        ThisWayWording::Drew => "you drew cards this way".to_string(),
        ThisWayWording::DrewAtLeast(n) => format!("you drew {n} or more cards this way"),
        ThisWayWording::ThatCardIs => format!("that card put is {what}"),
        ThisWayWording::ItIs => format!("it {verb} is {what}"),
        ThisWayWording::ThatIs(noun) => format!("that {noun} is {verb} this way"),
        ThisWayWording::ThatDies(noun) => format!("that {noun} dies this way"),
        ThisWayWording::YouNow if c.verb == antikythera_core::card::ThisWay::Exiled => {
            format!("you exile {what} this way")
        }
        ThisWayWording::YouNow => format!("you discard {what} this way"),
        ThisWayWording::ThatPlayerNow => format!("that player discards {what} this way"),
        ThisWayWording::The(noun) => format!(
            "the {verb} {noun} {} {what}",
            if c.negated { "wasn't" } else { "was" }
        ),
        ThisWayWording::TheLate(noun) => format!(
            "the {verb} {noun} {} {what} late",
            if c.negated { "wasn't" } else { "was" }
        ),
    }
}

fn count_text(c: &crate::ast::Count) -> String {
    use crate::ast::CountStyle;
    // `half up x`: "half X, rounded up".
    if c.style == CountStyle::Half
        && let crate::ast::CountExpr::Divided { by: 2, up, inner } = &c.expr
        && **inner == crate::ast::CountExpr::X
    {
        return format!("half {} x", if *up { "up" } else { "down" });
    }
    let style = match c.style {
        CountStyle::Where => "where",
        // `Half` is printed by the verb (`half`); elsewhere as `equal`.
        CountStyle::Equal | CountStyle::Half => "equal",
        CountStyle::Each => "each",
        CountStyle::EachFirst => "eachfirst",
        CountStyle::ForEach => "foreach",
        CountStyle::ThatMany => "that many",
        CountStyle::Counted => "counted",
        // Printed by the damage clause: `deal damage equal <expr> to`.
        CountStyle::EqualBefore => return count_expr_text(&c.expr),
    };
    format!("count {style} {}", count_expr_text(&c.expr))
}

#[allow(clippy::too_many_lines)] // one arm per count
fn count_expr_text(e: &crate::ast::CountExpr) -> String {
    use crate::ast::CountExpr;
    match e {
        CountExpr::LibraryTop => "that card".to_string(),
        CountExpr::Times(n, inner) => format!("{n} {}", count_expr_text(inner)),
        CountExpr::Divided { by: 2, up, inner } => format!(
            "half {} {}",
            if *up { "up" } else { "down" },
            count_expr_text(inner)
        ),
        CountExpr::Divided { by, inner, .. } => {
            format!("every {by} {}", count_expr_text(inner))
        }
        CountExpr::Difference { n, inner } => {
            format!("difference {n} {}", count_expr_text(inner))
        }
        CountExpr::Minus { a, b, difference } => format!(
            "{}{} minus {}",
            if *difference { "difference " } else { "" },
            count_expr_text(a),
            count_expr_text(b)
        ),
        CountExpr::Const { n, word: false } => n.to_string(),
        CountExpr::Const { n, word: true } => crate::parse::NUMBER_WORDS
            .get(*n as usize - 1)
            .map_or_else(|| n.to_string(), |w| (*w).to_string()),
        CountExpr::HighestLife => "highest life".to_string(),
        CountExpr::HighestLifeAll => "highest life all".to_string(),
        CountExpr::AllHands => "all hands".to_string(),
        CountExpr::ScryLooked => "looked at while scrying".to_string(),
        CountExpr::TargetPowerDeclared {
            target, possessive, ..
        } => {
            let base = match target {
                Target::Spec(s) => format!("power of {}", target_phrase(*s)),
                Target::Filter(f) => format!("power of target {}", filter(f)),
                _ => "power of target creature".to_string(),
            };
            if *possessive {
                format!("{base} possessive")
            } else {
                base
            }
        }
        CountExpr::OpponentMostCards => "opponent most cards".to_string(),
        CountExpr::AttachedToThem(f) => format!("attached to them {}", filter(f)),
        CountExpr::HighestOpponentLife => "highest opponent life".to_string(),
        CountExpr::MostLifeOpponentLife => "life of opponent with most life".to_string(),
        CountExpr::MostControlled(f) => format!("most controlled {}", filter(f)),
        CountExpr::AmassedPower => "power of amassed Army".to_string(),
        CountExpr::MostThisWay(verb) => {
            format!("most {} this way", crate::ast::this_way_word(*verb))
        }
        CountExpr::MovedSymbols { color, verb, noun } => format!(
            "{} symbols of the {} {noun}",
            crate::render::color_name(*color),
            crate::ast::this_way_word(*verb)
        ),
        CountExpr::RevealedSymbols { color, long } => format!(
            "{} symbols revealed this way{}",
            crate::render::color_name(*color),
            if *long { " long" } else { "" }
        ),
        CountExpr::GraveyardSymbols(c) => {
            format!(
                "{} mana symbols in graveyard",
                crate::render::color_name(*c)
            )
        }
        CountExpr::DifferentManaCosts(None) => "different mana costs among graveyard".to_string(),
        CountExpr::DifferentManaCosts(Some(f)) => {
            format!("different mana costs among graveyard {}", card_filter(f))
        }
        CountExpr::DiscardedByTarget(_) => "discarded by target opponent this turn".to_string(),
        CountExpr::TheirGraveyardOf { n, filter: None } => {
            format!("their graveyard of target {}", n + 1)
        }
        CountExpr::TheirGraveyardOf { n, filter: Some(f) } => {
            format!("their graveyard of target {} {}", n + 1, card_filter(f))
        }
        CountExpr::RemovedThisWay(k) => format!("{} removed this way", counter(*k, Num::X)),
        CountExpr::Removed(k) => format!("{} removed", counter(*k, Num::X)),
        CountExpr::CardsInOpponentsHands => "opponents hands".to_string(),
        CountExpr::CardTypesInOpponentsGraveyards => {
            "card types in opponents graveyards".to_string()
        }
        CountExpr::TargetPlayerCards {
            n,
            graveyard,
            controller,
            filter,
        } => format!(
            "{} of {}target {}{}",
            if *graveyard { "graveyard" } else { "hand" },
            if *controller { "controller of " } else { "" },
            n + 1,
            filter
                .as_ref()
                .map_or_else(String::new, |f| format!(" {}", card_filter(f)))
        ),
        CountExpr::Plus {
            n,
            word,
            after,
            inner,
        } => {
            let n = if *word {
                crate::render::NUMBER_WORDS
                    .get(*n as usize - 1)
                    .map_or_else(|| n.to_string(), |w| (*w).to_string())
            } else {
                n.to_string()
            };
            let after = if *after { " after" } else { "" };
            format!("plus {n}{after} {}", count_expr_text(inner))
        }
        CountExpr::CardsInGraveyards { filter: f, each } => {
            let place = if *each {
                "each graveyard"
            } else {
                "all graveyards"
            };
            match f {
                None => place.to_string(),
                Some(f) => format!("{place} {}", card_filter(f)),
            }
        }
        // `count each land with same name as exiled card`: "for each land
        // on the battlefield with the same name as the exiled card"
        // (Strata Scythe), no place written.
        CountExpr::Permanents(f)
            if f.who.is_none()
                && matches!(
                    f.same,
                    Some(
                        crate::ast::SameRef::ExiledName(_)
                            | crate::ast::SameRef::ExiledType(_)
                            | crate::ast::SameRef::ExiledColor(_)
                    )
                ) =>
        {
            filter(f)
        }
        // "creatures on the battlefield named ~": the name after the place.
        CountExpr::Permanents(f) if f.who.is_none() && f.same.is_some() && !f.named_first => {
            let mut g = f.clone();
            g.same = None;
            format!(
                "{} on battlefield {}",
                filter(&g),
                same_ref(f.same.expect("checked"))
            )
        }
        CountExpr::Permanents(f) if f.who.is_none() && f.named_first => {
            let mut g = f.clone();
            g.named_first = false;
            format!("{} on battlefield", filter(&g))
        }
        CountExpr::Permanents(f) if f.who.is_none() && f.that_player.is_none() => {
            format!("{} on battlefield", filter(f))
        }
        CountExpr::Permanents(f) => filter(f),
        CountExpr::ThisWay {
            verb: antikythera_core::card::ThisWay::Revealed,
            filter: Some(f),
        } => format!("{} card revealed this way", filter(f)),
        CountExpr::ThisWay {
            verb: antikythera_core::card::ThisWay::PutInGraveyard,
            filter: Some(f),
        } if *f == Filter::default() => "card graveyarded this way".to_string(),
        CountExpr::ThisWay {
            verb: antikythera_core::card::ThisWay::PutOntoBattlefield,
            filter: Some(f),
        } => format!("{} put onto battlefield this way", filter(f)),
        CountExpr::ThisWay { verb, filter: f } => {
            let verb = crate::ast::this_way_word(*verb);
            match f {
                None => format!("{verb} this way"),
                Some(f) => format!("{} {verb} this way", filter(f)),
            }
        }
        CountExpr::CardsExiledThisWay(f) => format!("{} card exiled this way", filter(f)),
        CountExpr::RevealedInIt(f) => format!("{} card in it", filter(f)),
        CountExpr::LifeLostThisWay => "life lost this way".to_string(),
        CountExpr::ChosenNumber => "chosen number".to_string(),
        CountExpr::Votes { word, .. } => format!("votes for {word}"),
        CountExpr::Domain => "domain".to_string(),
        CountExpr::CardsInHand => "hand".to_string(),
        CountExpr::CardsInGraveyard(None) => "graveyard".to_string(),
        CountExpr::HostGraveyard(None) => "attached controller graveyard".to_string(),
        CountExpr::DefendingGraveyard(None) => "defending graveyard".to_string(),
        CountExpr::DefendingGraveyard(Some(f)) => {
            format!("defending graveyard {}", card_filter(f))
        }
        CountExpr::Devotion { colors, chroma } => {
            let names: Vec<&str> = colors
                .iter()
                .map(|c| crate::render::color_name(*c))
                .collect();
            if *chroma {
                format!("{} mana symbols", names.join(" and "))
            } else {
                format!("devotion {}", names.join(" and "))
            }
        }
        CountExpr::HostGraveyard(Some(f)) => {
            format!("attached controller graveyard {}", card_filter(f))
        }
        CountExpr::HostControllerOthers(f) => format!("attached controller other {}", filter(f)),
        // `graveyard permanent card`: the parser takes `card` after a
        // permanent-card filter (CR 110.4a).
        CountExpr::CardsInGraveyard(Some(f))
            if f.not_types
                == [
                    antikythera_core::card::CardType::Instant,
                    antikythera_core::card::CardType::Sorcery,
                ] =>
        {
            format!("graveyard {} card", card_filter(f))
        }
        CountExpr::CardsInGraveyard(Some(f)) => format!("graveyard {}", card_filter(f)),
        CountExpr::SourcePower => "power".to_string(),
        CountExpr::BatchPower => "total power those creatures".to_string(),
        CountExpr::TargetStat { n, toughness, that } => format!(
            "{} of {}target {}",
            if *toughness { "toughness" } else { "power" },
            if *that { "that " } else { "" },
            n + 1
        ),
        CountExpr::Life => "life".to_string(),
        CountExpr::Speed => "speed".to_string(),
        CountExpr::ThoseStillExiled => "those cards still exiled".to_string(),
        CountExpr::BlockingIt { beyond: 0 } => "creature blocking it".to_string(),
        CountExpr::BlockingIt { beyond } => format!("creature blocking it beyond {beyond}"),
        CountExpr::GreatestPower(f) => format!("greatest power {}", filter(f)),
        CountExpr::DifferentlyNamed(f) => format!("differently named {}", filter(f)),
        CountExpr::MostSameNamed(f) => format!("most same named {}", filter(f)),
        CountExpr::Devoured(f) => format!("{} it devoured", filter(f)),
        CountExpr::Convoked => "creature that convoked it".to_string(),
        CountExpr::Party => "party".to_string(),
        CountExpr::GreatestManaValue => "greatest mana value".to_string(),
        CountExpr::CardsDrawnThisTurn => "drawn this turn".to_string(),
        CountExpr::SpellsCastThisTurn { other: false } => "spells cast this turn".to_string(),
        CountExpr::SpellsCastThisTurn { other: true } => "other spells cast this turn".to_string(),
        CountExpr::AnySpellsCastThisTurn { other } => format!(
            "{}spells cast this turn by anyone",
            if *other { "other " } else { "" }
        ),
        CountExpr::InstantSorceryCastThisTurn => {
            "instant and sorcery spells cast this turn".to_string()
        }
        CountExpr::OtherInstantSorceryCast { before: false } => {
            "other instant and sorcery spells cast this turn".to_string()
        }
        CountExpr::OtherInstantSorceryCast { before: true } => {
            "other instant and sorcery spells cast before it this turn".to_string()
        }
        CountExpr::SourceToughness => "toughness".to_string(),
        CountExpr::ExiledCardManaValue => "mana value of exiled card".to_string(),
        CountExpr::CraftCardManaValue => "mana value of exiled card used to craft".to_string(),
        CountExpr::ExiledCardStat(s) => format!("{} of exiled card", stat_word(*s)),
        CountExpr::ExiledCreatureCardStat(s) => {
            format!("{} of exiled creature card", stat_word(*s))
        }
        CountExpr::CardYouExiledStat(s) => format!("{} of the card you exiled", stat_word(*s)),
        CountExpr::CraftTotal(s) => format!(
            "total {} of exiled cards used to craft",
            match s {
                antikythera_core::card::Stat::Power => "power",
                _ => "toughness",
            }
        ),
        CountExpr::CraftColors => "colors among exiled cards used to craft".to_string(),
        CountExpr::CardManaValue(w) => match w {
            crate::ast::CardWord::ThatCard => "mana value of that card",
            crate::ast::CardWord::TheCard => "mana value of the card",
            crate::ast::CardWord::Its => "its mana value",
            crate::ast::CardWord::ItsShort => "mana value of that card short",
        }
        .to_string(),
        CountExpr::TargetManaValue { n, that, the_spell } => format!(
            "mana value of {}target {}",
            if *the_spell {
                "the spell "
            } else if *that {
                "that "
            } else {
                ""
            },
            n + 1
        ),
        CountExpr::ColorsAmongPermanents => "colors among permanents".to_string(),
        CountExpr::SpentColors(of) => match of {
            crate::ast::SpentOf::Default => "colors spent".to_string(),
            crate::ast::SpentOf::Spell => "colors spent spell".to_string(),
            crate::ast::SpentOf::Creature => "colors spent creature".to_string(),
            crate::ast::SpentOf::That => "colors spent that spell".to_string(),
        },
        CountExpr::ManaSpent { that: false } => "mana spent".to_string(),
        CountExpr::ManaSpentThis => "mana spent this".to_string(),
        CountExpr::ManaSpentTarget(n) => format!("mana spent target {}", n + 1),
        CountExpr::ManaSpent { that: true } => "mana spent that spell".to_string(),
        CountExpr::ThatSpellX => "x of that spell".to_string(),
        CountExpr::ModesChosen => "modes of that spell".to_string(),
        CountExpr::TimesResolved => "times resolved this turn".to_string(),
        CountExpr::ThatSpellSymbols(c) => {
            format!("{} symbols of that spell", format!("{c:?}").to_lowercase())
        }
        CountExpr::TimesKicked => "times kicked".to_string(),
        CountExpr::TimesMutated => "times mutated".to_string(),
        CountExpr::ThatSpellKicks => "times that spell kicked".to_string(),
        CountExpr::EnergyPaid => "energy paid".to_string(),
        CountExpr::SpentTreasure => "treasure spent".to_string(),
        CountExpr::SpentCave => "cave spent".to_string(),
        CountExpr::SpentSnow => "snow spent".to_string(),
        CountExpr::SpentPairs { color, of } => format!(
            "{} pairs spent{}",
            crate::render::color_name(*color),
            match of {
                crate::ast::SpentOf::Creature => " creature",
                crate::ast::SpentOf::Spell => " spell",
                crate::ast::SpentOf::That => " that spell",
                crate::ast::SpentOf::Default => "",
            }
        ),
        CountExpr::DevotionChosen => "devotion chosen".to_string(),
        CountExpr::UnspentMana(c) => match c {
            Some(c) => format!("unspent {} mana", crate::render::color_name(*c)),
            None => "unspent mana".to_string(),
        },
        CountExpr::CardsInOpponentsGraveyards(None) => "opponents graveyards".to_string(),
        CountExpr::ExiledWith(None) => "exiled with this".to_string(),
        CountExpr::LastChosen => "last chosen card".to_string(),
        CountExpr::ExiledWith(Some(f)) => format!("exiled with this {} card", card_filter(f)),
        CountExpr::CardsInExile {
            mana_value: true, ..
        } => "total mana value exile".to_string(),
        CountExpr::CardsInExile {
            filter, graveyard, ..
        } => {
            let mut s = if *graveyard {
                "exile and graveyard".to_string()
            } else {
                "exile".to_string()
            };
            if let Some(f) = filter {
                // `exile card with flashback` (Seize the Storm).
                if !*graveyard
                    && *f
                        == (crate::ast::Filter {
                            status: antikythera_core::card::StatusQuals {
                                has_flashback: true,
                                ..Default::default()
                            },
                            ..crate::ast::Filter::default()
                        })
                {
                    s.push_str(" card with flashback");
                } else if f.types.is_empty() && f.any_types.is_empty() {
                    s.push_str(" thatare ");
                    s.push_str(&card_filter(f));
                } else {
                    s.push(' ');
                    s.push_str(&card_filter(f));
                    s.push_str(" card");
                }
            }
            s
        }
        CountExpr::CardsInOpponentsGraveyards(Some(f)) => {
            format!("opponents graveyards {}", card_filter(f))
        }
        CountExpr::OpponentsAttacked => "opponents attacked".to_string(),
        CountExpr::Players { opponents: true } => "opponents you have".to_string(),
        CountExpr::Players { opponents: false } => "players".to_string(),
        CountExpr::CardsInLibrary => "your library".to_string(),
        CountExpr::OpponentsPoison => "poison counters opponents have".to_string(),
        CountExpr::ItsColors => "its colors".to_string(),
        CountExpr::ItsManaValue => "its mana value".to_string(),
        CountExpr::ItsCounters(kind) => format!("{} counters on them", kind.name()),
        CountExpr::ItsSymbols(c) => {
            format!("its {} mana symbols", crate::render::color_name(*c))
        }
        CountExpr::SharesTypeWithIt {
            filter: f,
            at_least_one,
        } => format!(
            "sharing {}type with it {}",
            if *at_least_one { "at least one " } else { "" },
            filter(f)
        ),
        CountExpr::LifeLostBy { all: false } => "total life opponents lost this turn".to_string(),
        CountExpr::LifeLostBy { all: true } => "life all players lost this turn".to_string(),
        CountExpr::DamageToOpponentsThisTurn => "damage to opponents this turn".to_string(),
        CountExpr::NoncombatDamageToOpponentsThisTurn => {
            "noncombat damage to opponents this turn".to_string()
        }
        CountExpr::DamageToTarget { declared: true, .. } => {
            "damage to target opponent this turn".to_string()
        }
        CountExpr::DamageToTarget { n, .. } => format!("damage to target {} this turn", n + 1),
        CountExpr::AttackedWithThisTurn => "attacked with this turn".to_string(),
        CountExpr::AndOr(inner) => format!("andor {}", count_expr_text(inner)),
        CountExpr::DiedThisTurn(f) => format!("{} died this turn", filter(f)),
        CountExpr::GreatestPowerInGraveyard(f) => {
            format!("greatest power graveyard {}", card_filter(f))
        }
        CountExpr::AttachedStat(stat) => format!("{} of attached", stat_word(*stat)),
        CountExpr::TheSpellStat(stat) => format!("{} of the spell", stat_word(*stat)),
        CountExpr::TriggerStat { stat, that, spell } => format!(
            "{} of {}",
            stat_word(*stat),
            if *spell && !*that {
                "that spell long"
            } else if *spell {
                "that spell"
            } else if *that {
                "that creature"
            } else {
                "it"
            }
        ),
        CountExpr::MovedStat {
            verb,
            stat,
            noun,
            that,
            its,
            long,
            ..
        } => format!(
            "{} of {} {} {noun}{}",
            stat_word(*stat),
            if *its {
                "its"
            } else if *that {
                "that"
            } else {
                "the"
            },
            crate::ast::this_way_word(*verb),
            if *long { " long" } else { "" }
        ),
        CountExpr::GreatestThisWay { verb, stat } => format!(
            "greatest {} {} this way",
            stat_word(*stat),
            crate::ast::this_way_word(*verb)
        ),
        CountExpr::GreatestAmongThe { verb, stat } => format!(
            "greatest {} among the {} cards",
            stat_word(*stat),
            crate::ast::this_way_word(*verb)
        ),
        CountExpr::TotalThisWay { verb, stat } => format!(
            "total {} {} this way",
            stat_word(*stat),
            crate::ast::this_way_word(*verb)
        ),
        CountExpr::TargetHand(n) => format!("hand of target {}", n + 1),
        CountExpr::TargetHandTheir(n) => format!("their hand of target {}", n + 1),
        CountExpr::GreatestToughness(f) => format!("greatest toughness {}", filter(f)),
        CountExpr::GreatestPowerOrToughness(f) => {
            format!("greatest power andor toughness {}", filter(f))
        }
        CountExpr::Sum(a, b) => format!("{} plus {}", count_expr_text(a), count_expr_text(b)),
        CountExpr::LifeLostThisTurn => "life you lost this turn".to_string(),
        CountExpr::TheyLostThisTurn => "life they lost this turn".to_string(),
        CountExpr::SourceLoyalty => "loyalty of this".to_string(),
        CountExpr::TargetLoyalty(n) => format!("loyalty of target {}", n + 1),
        CountExpr::TargetCounters(n) => format!("counters on target {}", n + 1),
        CountExpr::DamageThisWay { excess: false, .. } => "damage dealt this way".to_string(),
        CountExpr::DiscoveredMv => "discovered mana value".to_string(),
        CountExpr::CounteredThisWay => "spell and ability countered this way".to_string(),
        CountExpr::CounteredSpellsThisWay => "spell countered this way".to_string(),
        CountExpr::DamageThisWay {
            excess: true,
            to_that: true,
        } => "excess damage dealt to that creature this way".to_string(),
        CountExpr::DamageThisWay { excess: true, .. } => "excess damage dealt this way".to_string(),
        CountExpr::CardTypesInGraveyards => "card types in graveyards".to_string(),
        CountExpr::SourceCounters { kind, it } => format!(
            "{} counters on {}",
            kind.name(),
            if *it { "it" } else { "this" }
        ),
        CountExpr::TriggerCounters(CounterKind::Any) => "counters on it".to_string(),
        CountExpr::TriggerCounters(kind) => format!("{} counters on it", kind.name()),
        CountExpr::Those(t) => those_word(*t).to_string(),
        CountExpr::LifeGainedThisTurn { ve: false } => "life you gained this turn".to_string(),
        CountExpr::LifeGainedThisTurn { ve: true } => "life you've gained this turn".to_string(),
        CountExpr::CardTypesInGraveyard => "card types in your graveyard".to_string(),
        CountExpr::SourceAllCounters { it } => {
            format!("counters on {}", if *it { "it" } else { "this" })
        }
        CountExpr::SacrificedThisTurn => "permanents sacrificed this turn".to_string(),
        CountExpr::SacrificedThisTurnAnyone => "permanents anyone sacrificed this turn".to_string(),
        CountExpr::TwoToX => "two to x".to_string(),
        CountExpr::AttackedThisTurn => "creature attacked this turn".to_string(),
        CountExpr::OpponentsLostLife => "opponents lost life this turn".to_string(),
        CountExpr::CreaturesEnteredThisTurn => "creatures entered this turn".to_string(),
        CountExpr::DiscardedThisTurn => "discarded this turn".to_string(),
        CountExpr::CycledOrDiscardedThisTurn => "cycled or discarded this turn".to_string(),
        CountExpr::Tally(t) => t.words().join(" "),

        CountExpr::OpponentsMoreCards => "opponents more cards in hand".to_string(),
        CountExpr::OpponentsMoreCardsTheir => "opponents more cards in their hand".to_string(),
        CountExpr::FewerThanTheirHand(n) => format!("card fewer than {n} in their hand"),
        CountExpr::OpponentsHandAtMost(n) => format!("opponents hand {n} or less"),
        CountExpr::ChosenHand { their: false } => "hand of chosen player".to_string(),
        CountExpr::ChosenHand { their: true } => "their hand of chosen player".to_string(),
        CountExpr::Their(what) => match what {
            antikythera_core::card::PlayerCount::Hand => "their hand",
            antikythera_core::card::PlayerCount::Library => "their library",
            antikythera_core::card::PlayerCount::Life => "their life",
            antikythera_core::card::PlayerCount::Graveyard => "their graveyard",
            antikythera_core::card::PlayerCount::LifeLostThisTurn => {
                "life that player lost this turn"
            }
            antikythera_core::card::PlayerCount::Poison => "their poison",
            antikythera_core::card::PlayerCount::Drawn => "their drawn this turn",
        }
        .to_string(),
        CountExpr::ThatPlayers(antikythera_core::card::PlayerCount::Life) => {
            "that players life".to_string()
        }
        CountExpr::ThatPlayers(_) => "that players hand".to_string(),
        CountExpr::OpponentsControlledThisWay { verb, filter: f } => format!(
            "opponents controlled {} {} this way",
            filter(f),
            crate::ast::this_way_word(*verb)
        ),
        CountExpr::PlayersDidntDiscard {
            n,
            filter: f,
            those,
        } => format!(
            "{}opponents didn't discard {n} {}",
            if *those { "those " } else { "" },
            f.as_ref()
                .map_or_else(|| "card".to_string(), |f| format!("{} card", filter(f)))
        ),
        CountExpr::Total(stat, f) => format!("total {} {}", stat_word(*stat), filter(f)),
        CountExpr::TargetLibrary(n) => format!("library of target {}", n + 1),
        CountExpr::GreatestManaValueOf(f) => format!("greatest mana value among {}", filter(f)),
        CountExpr::GreatestManaValueInGraveyard(None) => {
            "greatest mana value graveyard".to_string()
        }
        CountExpr::GreatestManaValueInGraveyard(Some(f)) => {
            format!("greatest mana value graveyard {}", card_filter(f))
        }
        CountExpr::AtLeast(n, inner) => format!("max {n} {}", count_expr_text(inner)),
        CountExpr::ThatSpellColors => "colors of that spell".to_string(),
        CountExpr::SourceDamage => "damage dealt to it this turn".to_string(),
        CountExpr::TriggerAmount => "damage dealt".to_string(),
        CountExpr::TriggerAmountTo { those: false } => "damage it dealt to that player".to_string(),
        CountExpr::TriggerAmountTo { those: true } => {
            "damage those creatures dealt to that player".to_string()
        }
        CountExpr::TriggerDiscarded => "cards discarded together".to_string(),
        CountExpr::CreaturesLeftThisTurn => "creatures left this turn".to_string(),
        CountExpr::TargetColors(n) => format!("colors of target {}", n + 1),
        CountExpr::ColorsAmong(f) => format!("colors among {}", filter(f)),
        CountExpr::ColorsAmongThose(f) => format!("colors among those {}", filter(f)),
        CountExpr::CardTypesAmong(f) => format!("card types among {}", filter(f)),
        CountExpr::CreatureTypesAmong(f) => format!("creature types among {}", filter(f)),
        CountExpr::PlaneswalkerTypesAmong(f) => format!("planeswalker types among {}", filter(f)),
        CountExpr::ColorPairsAmong(f) => format!("color pairs among {}", filter(f)),
        CountExpr::OpponentsControlling(f) => format!("opponents controlling {}", filter(f)),
        CountExpr::TheirPermanents(f) => format!("their {}", filter(f)),
        CountExpr::TheirPermanentsOpponent(f) => format!("theirs opponent {}", filter(f)),
        CountExpr::UnlockedDoors => "unlocked doors".to_string(),
        CountExpr::ItsCreatureTypes(n) => format!("its creature types max {n}"),
        CountExpr::Prime(c) => format!("prime {}", count_expr_text(c)),
        CountExpr::CardTypesCastThisTurn => "card types among spells cast this turn".to_string(),
        CountExpr::CardTypesOfThe(verb) => format!(
            "card types of the {} card",
            crate::ast::this_way_word(*verb)
        ),
        CountExpr::CardTypesThisWay(verb) => format!(
            "card types among {} this way",
            crate::ast::this_way_word(*verb)
        ),
        CountExpr::PermanentTypesInGraveyard => "permanent types in your graveyard".to_string(),
        CountExpr::GraveyardsWithAtLeast(n) => format!("graveyards with {n} cards"),
        CountExpr::CountersAmong(CounterKind::Any, f) => format!("counters on {}", filter(f)),
        CountExpr::CountersAmong(kind, f) => format!("{} counters on {}", kind.name(), filter(f)),
        CountExpr::CounterKindsAmong(f) => format!("counter kinds among {}", filter(f)),
        CountExpr::DifferentPowers(f) => format!("different powers among {}", filter(f)),
        CountExpr::SharingCreatureType(f) => format!("most sharing type {}", filter(f)),
        CountExpr::TriggerPtDifference => "difference of power and toughness".to_string(),
        CountExpr::PowerOverBase => "power over base".to_string(),
        CountExpr::ChosenPowerDifference => "chosen power difference".to_string(),
        CountExpr::CoinsHeads => "coins heads".to_string(),
        CountExpr::FlipsWon => "flip you win".to_string(),
        CountExpr::FlipsYouWon => "flip you won".to_string(),
        CountExpr::CoinHeads => "coin heads".to_string(),
        CountExpr::LifeYouGained => "life you gained".to_string(),
        CountExpr::X => "x".to_string(),
        CountExpr::TargetHandDeclared { opponent, .. } => format!(
            "hand of target {}",
            if *opponent { "opponent" } else { "player" }
        ),
        CountExpr::DifferentManaValues {
            filter: f,
            graveyard: false,
        } => format!(
            "different mana values among {}",
            f.as_ref().map_or_else(String::new, filter)
        ),
        CountExpr::DifferentManaValues {
            filter: None,
            graveyard: true,
        } => "different mana values among graveyard".to_string(),
        CountExpr::DifferentManaValues {
            filter: Some(f),
            graveyard: true,
        } => format!("different mana values among graveyard {}", card_filter(f)),
        CountExpr::TheyCast(f) if *f == Filter::default() => {
            "they cast spell this turn".to_string()
        }
        CountExpr::TheyCast(f) => format!("they cast {} spell this turn", filter(f)),
        CountExpr::TargetMilled(_) => "library to graveyard of target player this turn".to_string(),
        CountExpr::SpellsCastButFirst => "spells cast this turn but first".to_string(),
        CountExpr::DiedStat(stat) => format!("{} of the creature that died", stat_word(*stat)),
        CountExpr::EnteredCount { filter: f, other } => format!(
            "entered {}{} this turn",
            if *other { "other " } else { "" },
            filter(f)
        ),
    }
}

/// `power`, `toughness`, `mana value`.
fn stat_word(s: antikythera_core::card::Stat) -> &'static str {
    match s {
        antikythera_core::card::Stat::Power => "power",
        antikythera_core::card::Stat::Toughness => "toughness",
        antikythera_core::card::Stat::ManaValue => "mana value",
    }
}

/// `put permanent card with mana value at most count where ... from hand`
/// (Venom, Lethal Protector): a permanent card as the parser reads it, and
/// an amount's bound after the noun, so the words before `from hand` stay
/// few.
fn put_from_hand_words(f: &Filter) -> String {
    let mut g = f.clone();
    let bound = g.status.bound.take();
    let permanent_card = Filter {
        not_types: vec![
            antikythera_core::card::CardType::Instant,
            antikythera_core::card::CardType::Sorcery,
        ],
        ..Filter::default()
    };
    let Some(b) = bound.filter(|_| g == permanent_card) else {
        return format!("{} card", filter(f));
    };
    format!("permanent card {}", stat_bound_words(b))
}

/// `with mana value at most count equal ...`: a stat bounded by an amount.
fn stat_bound_words(b: antikythera_core::card::StatBound) -> String {
    format!(
        "with {} {} {}",
        stat_word(b.stat),
        match (b.strict, b.cmp) {
            (true, _) => "less than",
            (false, antikythera_core::card::Cmp::Exactly) => "equal to",
            (false, antikythera_core::card::Cmp::AtLeast) => "at least",
            _ => "at most",
        },
        num(b.n)
    )
}

fn cards(n: Num) -> &'static str {
    if n == Num::N(1) { "card" } else { "cards" }
}

fn counter(k: CounterKind, n: Num) -> String {
    // `remove 1 counter from this`: any kind.
    let name = k.name();
    let name = if k == CounterKind::Any { "" } else { name };
    format!(
        "{name}{}{}",
        if name.is_empty() { "" } else { " " },
        if n == Num::N(1) {
            "counter"
        } else {
            "counters"
        }
    )
}

/// A cost change's amount, `{1}` or with colors `{2}{W}{U}`: generic
/// first, then the colors in WUBRG order (`{W}{U}{B}{R}{G}` alone).
pub fn colored_amount(generic: u32, colors: antikythera_core::mana::ColorSet) -> String {
    if colors.is_colorless() {
        return format!("{{{generic}}}");
    }
    let mut s = if generic > 0 {
        format!("{{{generic}}}")
    } else {
        String::new()
    };
    for c in colors.iter() {
        s.push('{');
        s.push(c.letter());
        s.push('}');
    }
    s
}

fn outcome(o: &Outcome) -> String {
    match o {
        Outcome::Prevent => "prevent".to_string(),
        Outcome::PreventNext(n) => format!("prevent next {}", num(*n)),
        Outcome::Double => "double".to_string(),
        Outcome::Triple => "triple".to_string(),
        Outcome::TripleToThat => "triple to that".to_string(),
        Outcome::HalfDown => "half rounded down".to_string(),
        Outcome::PreventHalfUp => "prevent half rounded up".to_string(),
        Outcome::PreventAllBut(n) => format!("prevent all but {n}"),
        Outcome::LoseInstead => "lose life".to_string(),
        Outcome::StealDraw => "skip and you draw".to_string(),
        Outcome::DrawEffects { late: false } => "effects".to_string(),
        Outcome::DrawEffects { late: true } => "effects late".to_string(),
        Outcome::WinFirstFlips => "first each turn win".to_string(),
        Outcome::FlipTwoIgnoreOne => "flip two ignore one".to_string(),
        Outcome::CopiesOfAttached { creature } => format!(
            "first each turn may copies of attached{}",
            if *creature { " creature" } else { "" }
        ),
        Outcome::PlusToken { .. } => "plus \"\"".to_string(),
        Outcome::TokensInstead { .. } => "that many \"\"".to_string(),
        Outcome::ShuffleIntoLibrary => "shuffle into library".to_string(),
        Outcome::PlusOne => "plus one".to_string(),
        Outcome::MinusOne => "minus one".to_string(),
        Outcome::PlusN { n, to_that } => {
            format!("plus {n}{}", if *to_that { " to that" } else { "" })
        }
        Outcome::PlusCount(n) => format!("plus {}", num(*n)),
        Outcome::RaiseTo(n) => format!("raise to {}", num(*n)),
        Outcome::Instead(antikythera_core::state::Zone::Hand) => "hand".to_string(),
        Outcome::IntoLibrary { top: true } => "library top".to_string(),
        Outcome::IntoLibrary { top: false } => "library bottom".to_string(),
        Outcome::Instead(_) => "exile".to_string(),
        Outcome::DrawTwo => "draw two".to_string(),
        Outcome::SkipDraw => "skip".to_string(),
        Outcome::First => "instead".to_string(),
        Outcome::DamageInstead => "instead of damage".to_string(),
        Outcome::EnterUntapped => "untapped".to_string(),
        Outcome::WinGame => "win".to_string(),
        Outcome::EnterWithCountersMay { haste: true, .. } => "riot".to_string(),
        Outcome::EnterTappedUnless(_)
        | Outcome::EnterTappedUnlessReveal { .. }
        | Outcome::EnterWithCountersIf { .. }
        | Outcome::EnterWithCountersMay { .. }
        | Outcome::EnterWithCounterChoice { .. }
        | Outcome::EnterWithTwoCountersOf { .. }
        | Outcome::EnterDevour { .. }
        | Outcome::EnterAmplify(_)
        | Outcome::EnterExileGraveyard { .. }
        | Outcome::EnterDoing
        | Outcome::EnterUnderOpponent
        | Outcome::EnterTribute(_)
        | Outcome::EnterReadAhead => {
            unreachable!("an AST ability of its own")
        }
        Outcome::EnterTapped => "tapped".to_string(),
        Outcome::EnterTappedAttacking => "tapped and attacking".to_string(),
        Outcome::EnterAsCopy { attached: false } => "copy of this".to_string(),
        Outcome::EnterAsCopy { attached: true } => "copy of attached".to_string(),
        Outcome::EnterAsCopyOfChosen => "copy of target".to_string(),
        Outcome::EnterUnderYou => "under your control".to_string(),
        Outcome::EnterPrepared => "prepared".to_string(),
        Outcome::EnterTappedUnlessPay(n) => format!("tapped unless pay {n} life"),
        Outcome::EnterWithCounters { kind, n } => {
            format!("with {} {}", num(*n), counter(*kind, *n))
        }
        Outcome::Regenerate => "regenerate".to_string(),
        Outcome::HealFirst => "heal".to_string(),
        Outcome::UmbraArmor => "umbra armor".to_string(),
        Outcome::ShedCountersHeal => "remove +1/+1 counters and heal".to_string(),
        Outcome::RedirectToAttached => "redirect to attached".to_string(),
        Outcome::PreventNextTime => "prevent next time".to_string(),
        Outcome::DestroyNextTime => "destroy next time".to_string(),
        Outcome::Redirect { to, next } => {
            let next = match next {
                None => String::new(),
                Some(antikythera_core::card::REDIRECT_NEXT_TIME) => "next time ".to_string(),
                Some(n) => format!("next {n} "),
            };
            match to {
                antikythera_core::card::RedirectTo::This => format!("redirect {next}to this"),
                antikythera_core::card::RedirectTo::You => format!("redirect {next}to you"),
                antikythera_core::card::RedirectTo::ChosenCreatureOrPlaneswalker => {
                    format!("redirect {next}to chosen creature or planeswalker you control")
                }
                antikythera_core::card::RedirectTo::Target(i) => {
                    format!("redirect {next}to target {}", i + 1)
                }
            }
        }
    }
}

fn cmp_suffix(c: antikythera_core::card::Cmp) -> &'static str {
    match c {
        antikythera_core::card::Cmp::AtMost => " or less",
        antikythera_core::card::Cmp::AtLeast => " or greater",
        // Only filled in as a game is played (`ObjFilter::with_chosen`).
        antikythera_core::card::Cmp::Exactly
        | antikythera_core::card::Cmp::Odd
        | antikythera_core::card::Cmp::Even => "",
    }
}

/// `target card from a graveyard`, `target instant card from your
/// graveyard`.
/// The mana value every alternative of `g` shares, taken out of them and
/// printed after the card noun (" with mana value 5 or less").
fn take_shared_mana_value(g: &mut Filter) -> Option<String> {
    let (cmp, n) = g.mana_value?;
    if g.or.is_none() || g.each || g.status.spent_colors {
        return None;
    }
    let mut alt = g.or.as_deref();
    while let Some(a) = alt {
        if a.mana_value != g.mana_value || a.status.mana_value_x != g.status.mana_value_x {
            return None;
        }
        alt = a.or.as_deref();
    }
    let n = if g.status.mana_value_x {
        "X".to_string()
    } else {
        n.to_string()
    };
    g.mana_value = None;
    g.status.mana_value_x = false;
    let mut alt = g.or.as_deref_mut();
    while let Some(a) = alt {
        a.mana_value = None;
        a.status.mana_value_x = false;
        alt = a.or.as_deref_mut();
    }
    Some(format!(" with mana value {n}{}", cmp_suffix(cmp)))
}

/// A target card in exile: `target creature card exiled with this`
/// (`linked`), `target exiled card with warp`, `target exiled adventurer
/// card you own`, `target exiled creature card with mana value X you don't
/// own`.
pub fn exile_target(f: &Filter, who: Who, linked: bool) -> String {
    let mut g = f.clone();
    let face_up = std::mem::take(&mut g.face_up);
    let from_exile = std::mem::take(&mut g.in_zone);
    let mut tail = String::new();
    if let Some((cmp, n)) = g.mana_value.take() {
        let n = if g.status.mana_value_x {
            "X".to_string()
        } else {
            n.to_string()
        };
        g.status.mana_value_x = false;
        tail = format!(" with mana value {n}{}", cmp_suffix(cmp));
    }
    if std::mem::take(&mut g.status.has_warp) {
        tail.push_str(" with warp");
    }
    if std::mem::take(&mut g.status.has_flashback) {
        tail.push_str(" with flashback");
    }
    match who {
        Who::Any => {}
        Who::You => tail.push_str(" you own"),
        Who::Opponents => tail.push_str(" you don't own"),
    }
    let noun = if g == Filter::default() {
        "card".to_string()
    } else {
        format!("{} card", filter(&g))
    };
    if from_exile {
        tail.push_str(" from exile");
    }
    let face = if face_up { "face-up " } else { "" };
    if linked {
        format!("target {noun}{tail} exiled with this")
    } else {
        format!("target {face}exiled {noun}{tail}")
    }
}

/// `creature card from your graveyard put there from battlefield this
/// turn`: a returned group's cards with the condition after the zone.
fn put_there_group(f: &Filter, filter: impl Fn(&Filter) -> String) -> String {
    let mut g = f.clone();
    g.status.put_there_this_turn = false;
    g.status.from_battlefield = false;
    g.put_there_anywhere = false;
    let what = if g == Filter::default() {
        "card".to_string()
    } else {
        format!("{} card", filter(&g))
    };
    let from = if f.status.from_battlefield {
        " from battlefield"
    } else if f.put_there_anywhere {
        " from anywhere"
    } else {
        ""
    };
    format!("{what} from your graveyard put there{from} this turn")
}

#[allow(clippy::too_many_lines)] // one clause per kind of graveyard
pub fn graveyard_target(f: &Filter, who: Who, graveyards: bool) -> String {
    // `... from a graveyard put there this turn`: after the zone, as it
    // prints.
    if f.status.put_there_this_turn {
        let mut g = f.clone();
        g.status.put_there_this_turn = false;
        g.put_there_anywhere = false;
        g.status.from_battlefield = false;
        let anywhere = if f.put_there_anywhere {
            " from anywhere"
        } else if f.status.from_battlefield {
            " from battlefield"
        } else {
            ""
        };
        return format!(
            "{} put there{anywhere} this turn",
            graveyard_target(&g, who, graveyards)
        );
    }
    let whose = match who {
        _ if matches!(
            f.that_player,
            Some(antikythera_core::card::ThatPlayer::Target(_))
        ) =>
        {
            if f.their {
                "their graveyard"
            } else {
                "target player's graveyard"
            }
        }
        _ if f.their => "their graveyard",
        _ if f.that_player.is_some() => "that player's graveyard",
        Who::You => "your graveyard",
        Who::Opponents if f.defending => "defending player's graveyard",
        Who::Opponents if f.per_opponent => "that player's graveyard",
        Who::Opponents => "an opponent's graveyard",
        Who::Any if graveyards => "graveyards",
        Who::Any => "a graveyard",
    };
    // "target card named this from your graveyard"; "creature card with
    // mana value at most this power".
    // `2 target creature that share creature type card`: part of the
    // filter, before `card`.
    let shares = matches!(
        f.same,
        Some(
            crate::ast::SameRef::ShareCreatureType
                | crate::ast::SameRef::ShareCardType
                | crate::ast::SameRef::SharePermanentType
                | crate::ast::SameRef::DifferentControllers
                | crate::ast::SameRef::SameController
                | crate::ast::SameRef::SameOpponent
                | crate::ast::SameRef::WithSameController
                | crate::ast::SameRef::ExiledName(_)
                | crate::ast::SameRef::ExiledType(_)
                | crate::ast::SameRef::ExiledColor(_)
                | crate::ast::SameRef::TriggeringName
                | crate::ast::SameRef::TriggeringTotalPt
        )
    );
    let named = match f.same {
        _ if shares => "",
        Some(crate::ast::SameRef::ManaValueAtMostPower) => " with mana value at most this power",
        Some(crate::ast::SameRef::LesserManaValue) => " with lesser mana value",
        Some(crate::ast::SameRef::LesserManaValueThanDied) => " with lesser mana value than died",
        Some(crate::ast::SameRef::NotNamedThis) => " not named this",
        Some(_) => " named this",
        None => "",
    };
    let from = if f.in_zone { "in" } else { "from" };
    let mut g = f.clone();
    g.in_zone = false;
    if !shares {
        g.same = None;
    }
    g.that_player = None;
    g.their = false;
    // "defending player's graveyard", "that player's graveyard" (for each
    // opponent): printed in `whose`.
    g.defending = false;
    g.per_opponent = false;
    // "creature card with mana value X or less": the mana value after the
    // noun.
    let mut mv = String::new();
    if f.same.is_none()
        && f.or.is_none()
        && let Some((cmp, n)) = g.mana_value.take()
    {
        let n = if g.status.mana_value_x {
            format!("X{}", x_plus(n))
        } else if g.status.spent_colors {
            "colors spent".to_string()
        } else {
            n.to_string()
        };
        g.status.mana_value_x = false;
        g.status.spent_colors = false;
        let each = if g.each { " each" } else { "" };
        g.each = false;
        mv = format!("{each} with mana value {n}{}", cmp_suffix(cmp));
    }
    // `creature or Spacecraft card with mana value 5 or less`: one mana
    // value for every alternative (the parser gives it to each).
    if f.same.is_none()
        && mv.is_empty()
        && let Some(shared) = take_shared_mana_value(&mut g)
    {
        mv = shared;
    }
    // "creature card with power 2 or less".
    if f.same.is_none()
        && f.or.is_none()
        && mv.is_empty()
        && let Some((cmp, n)) = g.power.take()
    {
        mv = format!(" with power {n}{}", cmp_suffix(cmp));
    }
    // `target nonland permanent card with mana value at most count equal
    // graveyard permanent card from your graveyard` (Squirming Emergence):
    // an amount's bound after the noun, so the amount's filter doesn't take
    // `card`. A power or toughness bound stays before it (`target creature
    // with power at most X card from your graveyard`, Ruthless
    // Technomancer; Thunderkin Awakener).
    if f.same.is_none()
        && f.or.is_none()
        && mv.is_empty()
        && g.status
            .bound
            .is_some_and(|b| b.stat == antikythera_core::card::Stat::ManaValue)
        && let Some(b) = g.status.bound.take()
    {
        mv = format!(" {}", stat_bound_words(b));
    }
    // `target named "Rekindling Phoenix" card from your graveyard`.
    let only_name = g.named_card.clone().filter(|_| {
        Filter {
            named_card: None,
            ..g.clone()
        } == Filter::default()
    });
    if g == Filter::default() {
        format!("target card{named}{mv} {from} {whose}")
    } else if let Some(n) = only_name {
        format!("target named {n:?} card{named}{mv} {from} {whose}")
    } else if let Some(c) = g.chosen
        && (Filter {
            chosen: None,
            ..g.clone()
        }) == Filter::default()
    {
        // `target of chosen type card`: no "permanent" for a card.
        format!("target {} card{named}{mv} {from} {whose}", of_chosen(c))
    } else {
        // `target with cycling card`: a card quality alone, no
        // "permanent".
        let what = filter(&g);
        let what = match what.strip_prefix("permanent ") {
            Some(rest) if rest.starts_with("with ") => rest.to_string(),
            _ => what,
        };
        format!("target {what} card{named}{mv} {from} {whose}")
    }
}

/// A static ability's subject: `you and other Hero you control`, `this and
/// enchantment creature you control`, or the filter.
fn static_subject(f: &Filter) -> String {
    let head = if f.and_you {
        "you and "
    } else if f.and_this {
        "this and "
    } else {
        ""
    };
    format!("{head}{}", filter(f))
}

#[allow(clippy::too_many_lines)] // one arm per filter word
pub fn filter(f: &Filter) -> String {
    if f.chosen_linked {
        return "the chosen creature".to_string();
    }
    if f.and_list {
        let g = Filter {
            and_list: false,
            ..f.clone()
        };
        // `destroy all andlist creature or enchantment`: the recipient
        // parser takes `all` first (Death Begets Life).
        let inner = filter(&g);
        // `every andlist creature or Vehicle lose ...` likewise
        // (Spectacular Pileup).
        return match (inner.strip_prefix("all "), inner.strip_prefix("every ")) {
            (Some(rest), _) => format!("all andlist {rest}"),
            (_, Some(rest)) => format!("every andlist {rest}"),
            _ => format!("andlist {inner}"),
        };
    }
    if f.and_or {
        let g = Filter {
            and_or: false,
            ..f.clone()
        };
        // `all andor thatare green or white creature` (Glistening
        // Deluge): `all` stays first.
        let inner = filter(&g);
        return match inner.strip_prefix("all ") {
            Some(rest) => format!("all andor {rest}"),
            None => format!("andor {inner}"),
        };
    }
    if f.that_are {
        // `each other thatare Wolf creature or ...` (Immerwolf): `each`
        // stays first.
        let g = Filter {
            that_are: false,
            each: false,
            ..f.clone()
        };
        // `each thatare Barbarian or Warrior creature` (Lovisa Coldeyes):
        // the parser takes `each` first.
        let inner = filter(&g);
        if f.each {
            return format!("each thatare {inner}");
        }
        return match (inner.strip_prefix("each "), inner.strip_prefix("all ")) {
            (Some(rest), _) => format!("each thatare {rest}"),
            (_, Some(rest)) => format!("all thatare {rest}"),
            _ => format!("thatare {inner}"),
        };
    }
    // `thatare orlist ...` (after `each thatare`, Sporecrown Thallid).
    if f.or_list {
        let g = Filter {
            or_list: false,
            ..f.clone()
        };
        return format!("orlist {}", filter(&g));
    }
    // "Aura or Equipment attached to target creature": after both sides.
    if f.attached_to.is_some() && f.or.is_some() {
        let base = Filter {
            attached_to: None,
            ..f.clone()
        };
        let only = Filter {
            attached_to: f.attached_to,
            ..Filter::default()
        };
        let tail = filter_one(&only);
        let tail = tail.trim_start_matches("permanent ");
        return format!("{} {tail}", filter(&base));
    }
    if let Some(alt) = &f.or {
        let mut base = f.clone();
        base.or = None;
        if let Some(rest) = attacking_or_blocking(&base, alt) {
            let late = if rest.attacking_late { " late" } else { "" };
            return format!("attacking or blocking{late} {}", filter(&rest));
        }
        if let Some(rest) = attacking_blocking_or_tapped(&base, alt) {
            return format!("attacking or blocking or tapped {}", filter(&rest));
        }
        if let Some(ks) = keyword_alternative(&base, alt) {
            let names: Vec<&str> = ks.iter().map(|k| keyword_name(*k)).collect();
            return format!("{} or {}", filter_one(&base), names.join(" or "));
        }
        // "another creature or an artifact": only the first side is
        // other.
        if base.relation == Relation::Other && alt.relation == Relation::Any {
            let a = filter(alt);
            let article = if a.starts_with(['a', 'e', 'i', 'o', 'u']) {
                "an"
            } else {
                "a"
            };
            return format!("{} or {article} {a}", filter_one(&base));
        }
        if f.alt_card {
            return format!("{} card or {}", filter_one(&base), filter(alt));
        }
        let (b, a) = factor_qualifiers(&base, alt);
        if f.alt_article {
            let a = filter(&a);
            // `land or a with X cost card` (Paradox Surveyor): a dig reads
            // "permanent with" as a permanent card.
            let a = match a.strip_prefix("permanent ") {
                Some(rest) if rest.starts_with("with ") => rest.to_string(),
                _ => a,
            };
            let article = if a.starts_with(['a', 'e', 'i', 'o', 'u']) {
                "an"
            } else {
                "a"
            };
            return format!("{} or {article} {a}", filter_one(&b));
        }
        return format!("{} or {}", filter_one(&b), filter(&a));
    }
    filter_one(f)
}

#[allow(clippy::too_many_lines)] // one clause per qualifier
fn filter_one(f: &Filter) -> String {
    let mut words: Vec<String> = Vec::new();
    // `static plural every land: ...`: the static's own word comes first.
    if f.plural {
        words.push("plural".to_string());
    }
    if f.all_word {
        words.push("every".to_string());
    } else if f.all {
        words.push("all".to_string());
    }
    if f.each {
        words.push("each".to_string());
    }
    if f.status.unchosen && f.unchosen_wording == crate::ast::UnchosenWording::Other {
        words.push("unchosen".to_string());
    }
    match f.relation {
        Relation::Other if f.other_than_this => {}
        Relation::Other => words.push("other".to_string()),
        Relation::This => words.push("this".to_string()),
        Relation::Any => {}
    }
    if f.pt_word
        && let (Some((_, p)), Some((_, t))) = (f.power, f.toughness)
    {
        words.push(format!("{p}/{t}"));
    }
    if f.enchanted {
        words.push("enchanted".to_string());
        if f.enchanted_permanent {
            words.push("permanent".to_string());
        }
    }
    match f.paired {
        Some(true) => words.push("paired named".to_string()),
        Some(false) => words.push("paired".to_string()),
        None => {}
    }
    for s in &f.supertypes {
        words.push(format!("{s:?}").to_lowercase());
    }
    // "green nontoken creature": a color before the negations unless
    // `neg_before_color` says otherwise.
    let color_first = !f.neg_before_color
        && f.colors.is_some()
        && !f.status.all_colors
        && f.color_count.is_none()
        && (f.status.token == Some(false) || !f.not_supertypes.is_empty());
    if color_first && let Some(colors) = &f.colors {
        let names: Vec<String> = colors.iter().map(|c| color_name(*c).to_string()).collect();
        words.push(names.join(" or "));
    }
    // `that isnt legendary` (written after the noun, below).
    for s in f
        .not_supertypes
        .iter()
        .filter(|s| !(f.isnt_subtypes && **s == Supertype::Legendary))
    {
        words.push(
            match s {
                Supertype::Basic => "nonbasic",
                Supertype::Legendary => "nonlegendary",
                Supertype::Snow => "nonsnow",
                Supertype::World => "nonworld",
            }
            .to_string(),
        );
    }
    let not_subtypes: Vec<String> = if f.isnt_subtypes || f.except_for {
        Vec::new()
    } else {
        f.not_subtypes.iter().map(|s| format!("non-{s}")).collect()
    };
    if f.subtype_neg_first {
        words.extend(not_subtypes.iter().cloned());
    }
    for t in f.not_types.iter().filter(|_| !f.except_for) {
        words.push(format!("non{}", format!("{t:?}").to_lowercase()));
    }
    if !f.subtype_neg_first {
        words.extend(not_subtypes);
    }
    for c in &f.not_colors {
        words.push(format!("non{}", color_name(*c)));
    }
    if f.status.token == Some(false) && !f.except_for {
        words.push("nontoken".to_string());
    }
    if f.status.not_own {
        words.push("unowned".to_string());
    }
    if f.status.nonattacking {
        words.push("nonattacking".to_string());
    }
    if let Some(t) = f.tapped {
        words.push(if t { "tapped" } else { "untapped" }.to_string());
    }
    if f.status.face_down {
        words.push("face-down".to_string());
    }
    if f.status.face_up {
        words.push("face-up".to_string());
    }
    if f.status.transformed {
        words.push("transformed".to_string());
    }
    if f.status.suspected == Some(true) {
        words.push("suspected".to_string());
    }
    if f.attacking {
        words.push(if f.attacking_late {
            "attacking late".to_string()
        } else {
            "attacking".to_string()
        });
        // "attacking equipped creature": written where it prints.
        if f.status.equipped && f.equipped_late {
            words.push("with Equipment late".to_string());
        }
    }
    if f.blocking {
        words.push("blocking".to_string());
    }
    if let Some(b) = f.status.blocked {
        words.push(if b { "blocked" } else { "unblocked" }.to_string());
    }
    if f.damaged && !f.damaged_short {
        words.push("damaged".to_string());
    }
    if f.status.modified {
        words.push("modified".to_string());
    }
    if f.status.adventure {
        words.push("adventurer".to_string());
    }
    if f.status.nameless {
        words.push("nameless".to_string());
    }
    if f.status.kicked {
        words.push("kicked".to_string());
    }
    if f.status.prepared_spell {
        words.push("prepared".to_string());
    }
    if f.status.modal {
        words.push("modal".to_string());
    }
    if let Some(cc) = f.color_count {
        words.push(if cc == antikythera_core::card::ColorCount::Colored {
            "colored".to_string()
        } else if cc == antikythera_core::card::ColorCount::TwoColors {
            "two-colored".to_string()
        } else if cc == antikythera_core::card::ColorCount::ThreeColors {
            "three-colored".to_string()
        } else if cc == antikythera_core::card::ColorCount::NotTwoColors {
            "not-two-colored".to_string()
        } else {
            format!("{cc:?}").to_lowercase()
        });
    }
    if let Some(colors) = &f.colors
        && !color_first
    {
        let names: Vec<String> = colors.iter().map(|c| color_name(*c).to_string()).collect();
        if f.status.all_colors {
            words.push("both".to_string());
        }
        words.push(names.join(" or "));
    }
    if f.status.commander.is_some() {
        words.push("commander".to_string());
    }
    words.extend(f.subtypes.iter().cloned());
    words.extend(f.types.iter().map(|t| format!("{t:?}").to_lowercase()));
    if !f.any_types.is_empty() {
        let names: Vec<String> = f
            .any_types
            .iter()
            .map(|t| format!("{t:?}").to_lowercase())
            .collect();
        words.push(names.join(" or "));
    }
    if f.status.commander == Some(true) || f.status.you_own {
        words.push("you own".to_string());
    }
    if f.status.token == Some(true) {
        words.push("token".to_string());
    } else if f.status.commander.is_some() {
    } else if f.subtypes.is_empty()
        && f.types.is_empty()
        && f.any_types.is_empty()
        && !f.enchanted
        && f.relation != Relation::This
        // "nonland permanent card" reads as not an instant or sorcery
        // either; a plain "nonland" stays "nonland" ("nonland card").
        && f.not_types != [antikythera_core::card::CardType::Land]
    {
        words.push("permanent".to_string());
    }
    if f.status.toughness_over_power {
        words.push("with toughness greater than power".to_string());
    }
    if let Some(eq) = f.status.pt_equal {
        words.push(
            if eq {
                "with power equal toughness"
            } else {
                "with power unequal toughness"
            }
            .to_string(),
        );
    }
    if f.status.power_over_base {
        words.push("with power over base".to_string());
    }
    for (name, v) in [("power", f.power), ("toughness", f.toughness)] {
        if let Some((cmp, n)) = v
            && !f.pt_word
        {
            if f.status.pt_either {
                if name == "power" {
                    words.push(format!("with power or toughness {n}{}", cmp_suffix(cmp)));
                }
            } else if f.status.spent_colors && name == "power" {
                words.push("with power colors spent or less".to_string());
            } else {
                words.push(format!("with {name} {n}{}", cmp_suffix(cmp)));
            }
        }
    }
    if let Some((cmp, n)) = f.mana_value {
        if matches!(
            cmp,
            antikythera_core::card::Cmp::Even | antikythera_core::card::Cmp::Odd
        ) {
            let even = cmp == antikythera_core::card::Cmp::Even;
            words.push(format!(
                "with {} mana value",
                if even { "even" } else { "odd" }
            ));
        } else if f.status.spent_colors {
            words.push("with mana value colors spent or less".to_string());
        } else if f.status.mana_value_x {
            words.push(format!("with mana value X{}{}", x_plus(n), cmp_suffix(cmp)));
        } else {
            words.push(format!("with mana value {n}{}", cmp_suffix(cmp)));
        }
    }
    if let Some((cmp, n)) = f.status.pt_total {
        words.push(format!(
            "with total power and toughness {n}{}",
            cmp_suffix(cmp)
        ));
    }
    if let Some((stat, lo, hi)) = f.status.stat_span {
        words.push(format!("with {} {lo} to {hi}", stat_span_word(stat)));
    }
    if let Some((lo, hi)) = f.status.mana_value_range {
        words.push(if f.status.mana_cost_generic {
            format!("with mana cost {{{lo}}} or {{{hi}}}")
        } else {
            format!("with mana value {lo} or {hi}")
        });
    }
    if let Some(stat) = f.status.greatest {
        let most = if f.status.least { "least" } else { "greatest" };
        words.push(format!(
            "with {most} {}",
            match stat {
                antikythera_core::card::Stat::Power => "power",
                antikythera_core::card::Stat::Toughness => "toughness",
                antikythera_core::card::Stat::ManaValue => "mana value",
            }
        ));
        if f.greatest_per_player {
            words.push("per player".to_string());
        }
        if f.status.greatest_all {
            words.push("of all".to_string());
        }
        if f.greatest_on_battlefield {
            words.push("on battlefield".to_string());
        }
    }
    if let Some(s) = &f.attached_sub {
        words.push(format!("with attached {s}"));
    }
    if let Some(e) = f.status.enchanted {
        words.push(
            match (e, f.enchanted_late) {
                _ if f.status.aura_yours => "enchanted by aura you control",
                (true, true) => "with aura late",
                (true, false) => "with aura",
                (false, _) => "without aura",
            }
            .to_string(),
        );
    }
    if f.status.equipped && !(f.equipped_late && f.attacking) {
        words.push(if f.equipped_late {
            "with Equipment late".to_string()
        } else {
            "with Equipment".to_string()
        });
    }
    if f.status.toxic {
        words.push("with toxic".to_string());
    }
    if f.status.morph {
        words.push("with morph".to_string());
    }
    match f.status.on {
        Some(antikythera_core::card::OnHost::Creature) => {
            words.push("attached to creature".to_string())
        }
        Some(antikythera_core::card::OnHost::Land) => words.push("attached to land".to_string()),
        Some(antikythera_core::card::OnHost::CreatureYouControl) => {
            words.push("attached to your creature".to_string());
        }
        None => {}
    }
    match f.status.counter {
        Some(antikythera_core::card::CounterQual::Any) if f.counter_some => {
            words.push("with some counters".to_string());
        }
        Some(antikythera_core::card::CounterQual::Any) if f.counter_many => {
            words.push("with counters".to_string());
        }
        Some(antikythera_core::card::CounterQual::Any) => words.push("with counter".to_string()),
        Some(antikythera_core::card::CounterQual::Kind(k)) if f.counter_many => {
            words.push(format!("with {} counters", k.name()));
        }
        Some(antikythera_core::card::CounterQual::Kind(k)) => {
            words.push(format!("with {} counter", k.name()));
        }
        Some(antikythera_core::card::CounterQual::AtLeast(k, n)) => {
            words.push(format!("with {n} or more {} counters", k.name()));
        }
        Some(antikythera_core::card::CounterQual::NoCounters) => {
            words.push("with no counters".to_string())
        }
        Some(antikythera_core::card::CounterQual::Without(k)) => match f.counter_without {
            1 => words.push(format!("without {} counter", k.name())),
            2 => words.push(format!("with no {} counters", k.name())),
            _ => words.push(format!("that doesn't have {} counter", k.name())),
        },
        None => {}
    }
    if f.status.has_modular {
        words.push("with modular".to_string());
    }
    if f.status.different_powers {
        words.push("with different powers".to_string());
    }
    if f.status.different_mana_values {
        words.push("with different mana values".to_string());
    }
    if f.status.has_kicker {
        words.push("with kicker".to_string());
    }
    if f.status.has_level_up {
        words.push("with level up".to_string());
    }
    if f.status.has_cycling {
        words.push(if f.cycling_ability {
            "with cycling ability".to_string()
        } else {
            "with cycling".to_string()
        });
    }
    if f.status.has_awaken {
        words.push("with awaken".to_string());
    }
    if f.status.has_disturb && !f.status.has_flashback {
        words.push("with disturb".to_string());
    }
    if f.status.has_activated {
        words.push("with activated abilities".to_string());
    }
    if f.status.has_mana_ability {
        words.push("with mana ability".to_string());
    }
    if f.status.has_nonmana_activated {
        words.push("with nonmana ability".to_string());
    }
    if f.status.phyrexian_cost {
        words.push("with phyrexian cost".to_string());
    }
    if f.status.no_x_cost {
        words.push("without x cost".to_string());
    }
    if f.status.could_produce_c {
        words.push("could produce colorless".to_string());
    }
    if f.status.x_in_cost {
        words.push("with X cost".to_string());
    }
    if let Some(c) = f.status.cost_symbol {
        words.push(format!("with {} symbols", format!("{c:?}").to_lowercase()));
    }
    if f.status.has_disturb && f.status.has_flashback {
        words.push("with flashback or disturb".to_string());
    }
    if !f.keywords.is_empty() {
        words.push(format!("with {}", keywords(&f.keywords)));
    }
    // `without flying without islandwalk`: the parser takes one keyword
    // after each `without`.
    for k in &f.not_keywords {
        words.push(format!("without {}", keyword_name(*k)));
    }
    if f.named_first
        && let Some(r) = f.same
    {
        words.push(same_ref(r));
    }
    match f.who {
        Some(Who::You) if f.they_control => words.push("they control".to_string()),
        Some(Who::You) => words.push("you control".to_string()),
        Some(Who::Opponents) if f.dont_control => words.push("you don't control".to_string()),
        Some(Who::Opponents) if f.your_opponents && f.per_opponent => {
            words.push("that named opponent controls".to_string());
        }
        Some(Who::Opponents) if f.your_opponents => {
            words.push("your opponents control".to_string());
        }
        Some(Who::Opponents) if f.they_control => words.push("they control".to_string()),
        Some(Who::Opponents) if f.per_opponent => words.push("that opponent controls".to_string()),
        Some(Who::Opponents) if f.defending => {
            words.push("defending player controls".to_string());
        }
        Some(Who::Opponents) => words.push("an opponent controls".to_string()),
        None if f.they_control && f.that_player.is_none() => {
            words.push("they control".to_string());
        }
        Some(Who::Any) | None => {}
    }
    if f.control_late && f.who.is_some() {
        words.push("late".to_string());
    }
    if f.control_early && f.your_opponents {
        words.push("early".to_string());
    }
    match f.that_player {
        Some(antikythera_core::card::ThatPlayer::TargetOrController {
            n,
            planeswalker: false,
        }) if f.they_control && f.who.is_none() => {
            words.push(format!("they {} control", n + 1));
        }
        Some(_) if f.they_control => words.push("they control".to_string()),
        Some(antikythera_core::card::ThatPlayer::Acting) => words.push("they control".to_string()),
        Some(antikythera_core::card::ThatPlayer::Chosen) => {
            words.push("chosen player controls".to_string());
        }
        Some(antikythera_core::card::ThatPlayer::Triggering) => {
            words.push("that player controls".to_string());
        }
        Some(antikythera_core::card::ThatPlayer::TargetOrController { n, planeswalker }) => {
            words.push(format!(
                "that player {}{} controls",
                if planeswalker { "or planeswalker " } else { "" },
                n + 1
            ));
        }
        // Weight of Spires: the filter declared the target.
        Some(antikythera_core::card::ThatPlayer::ControllerOf(_)) if f.creature_controller => {
            words.push("controller of target creature controls".to_string());
        }
        Some(antikythera_core::card::ThatPlayer::ControllerOf(n)) => {
            words.push(format!("controller of target {} controls", n + 1));
        }
        Some(antikythera_core::card::ThatPlayer::Targets) => {
            words.push("those players control".to_string());
        }
        Some(antikythera_core::card::ThatPlayer::Target(_)) => words.push(
            if f.status.that_owns {
                "target player owns"
            } else if f.that_opponent {
                "target opponent controls"
            } else {
                "target player controls"
            }
            .to_string(),
        ),
        None => {}
    }
    if f.enchanted_player {
        words.push("enchanted player controls".to_string());
    }
    if f.not_attached {
        words.push("other than enchanted".to_string());
    }
    if f.other_than_this {
        words.push(
            if f.status.unchosen && f.unchosen_wording == crate::ast::UnchosenWording::AndChosen {
                "other than this and chosen"
            } else {
                "other than this"
            }
            .to_string(),
        );
    }
    if f.not_granter {
        words.push("other than granter".to_string());
    }
    if f.no_abilities {
        words.push("with no abilities".to_string());
    }
    if f.damaged_short {
        words.push("dealt damage this turn".to_string());
    }
    if let Some(r) = f.combat_with {
        words.push(
            match r {
                crate::ast::CombatRef::BlockingThis => "blocking this",
                crate::ast::CombatRef::BlockingIt => "blocking it",
                crate::ast::CombatRef::ThatsBlockingIt => "that's blocking it",
                crate::ast::CombatRef::BlockedByThis => "blocked by this",
                crate::ast::CombatRef::BlockedByIt => "blocked by it",
                crate::ast::CombatRef::BlockingOrBlockedByThis => "blocking or blocked by this",
                crate::ast::CombatRef::BlockingOrBlockedByIt => "blocking or blocked by it",
                crate::ast::CombatRef::CrewedIt => "crewed it",
                crate::ast::CombatRef::SaddledIt => "saddled it",
                crate::ast::CombatRef::CrewedByThis => "crewed by this",
            }
            .to_string(),
        );
    }
    if f.status.entered_this_turn && f.entered_long {
        words.push("that entered the battlefield this turn".to_string());
    } else if f.status.entered_this_turn {
        words.push("that entered this turn".to_string());
    }
    if f.isnt_subtypes && !f.not_subtypes.is_empty() {
        words.push(format!("that isnt {}", f.not_subtypes.join(" or ")));
    }
    if f.isnt_subtypes && f.not_supertypes.contains(&Supertype::Legendary) {
        words.push("that isnt legendary".to_string());
    }
    if f.except_for {
        let mut names = f.not_subtypes.clone();
        names.extend(f.not_types.iter().map(|t| format!("{t:?}").to_lowercase()));
        if f.status.token == Some(false) {
            names.push("token".to_string());
        }
        let head = if f.other_than_list {
            "other than"
        } else {
            "except for"
        };
        words.push(format!("{head} {}", names.join(" or ")));
    }
    if f.status.dealt_damage {
        words.push("that dealt damage this turn".to_string());
    }
    if f.status.damaged_you {
        words.push("that dealt damage to you this turn".to_string());
    }
    if f.status.attacking_alone {
        words.push("that's attacking alone".to_string());
    }
    if f.status.attacking_you {
        words.push("that's attacking you or planeswalker you control".to_string());
    }
    if f.status.attacking_opponent {
        words.push("that's attacking one of your opponents".to_string());
    }
    if f.status.attacking_you_player {
        words.push("that's attacking you".to_string());
    }
    if f.status.counters_put {
        words.push("with counters put this turn".to_string());
    }
    if f.status.put_there_this_turn {
        words.push(if f.put_there_anywhere {
            "put there from anywhere this turn".to_string()
        } else if f.status.from_battlefield {
            "put there from battlefield this turn".to_string()
        } else {
            "put there this turn".to_string()
        });
    }
    if f.status.blocked_this_turn {
        words.push("that blocked this turn".to_string());
    }
    if f.status.attacked_this_turn {
        words.push("that attacked this turn".to_string());
    }
    if f.status.activated_this_turn {
        words.push("that was activated this turn".to_string());
    }
    if f.status.attacked_or_blocked_this_turn {
        words.push("that attacked or blocked this turn".to_string());
    }
    if f.status.entered_since_your_last_turn {
        words.push("that entered since your last turn ended".to_string());
    }
    if f.status.entered_under_you_this_turn {
        words.push("that entered under your control this turn".to_string());
    }
    if let Some(n) = f.status.nth_cast_this_turn {
        words.push(format!(
            "that's the {} spell cast this turn",
            crate::parse::spell_nth_name(n)
        ));
    }
    if f.status.unchosen {
        match f.unchosen_wording {
            crate::ast::UnchosenWording::Other | crate::ast::UnchosenWording::AndChosen => {}
            crate::ast::UnchosenWording::NotChosen => words.push("not chosen this way".to_string()),
            crate::ast::UnchosenWording::Except => {
                words.push("except chosen this way".to_string());
            }
        }
    }
    match f.status.shares_chosen {
        Some(false) => words.push("that doesn't share creature type with chosen".to_string()),
        Some(true) => words.push("that shares creature type with chosen".to_string()),
        None => {}
    }
    if f.status.damaged_by_source {
        words.push("dealt damage by this this turn".to_string());
    }
    if f.status.damaged_by_attached {
        words.push("dealt damage by enchanted this turn".to_string());
    }
    if f.status.controller_combat_damaged {
        words.push("whose controller was dealt combat damage by this this turn".to_string());
    }
    match f.attached_to {
        Some(crate::ast::AttachedRef::Source) => words.push("attached to this".to_string()),
        Some(crate::ast::AttachedRef::Host) => words.push("attached to attached".to_string()),
        Some(crate::ast::AttachedRef::You) => words.push("attached to you".to_string()),
        Some(crate::ast::AttachedRef::TriggeringObject) => {
            words.push("attached to that creature".to_string());
        }
        Some(crate::ast::AttachedRef::Target(n)) => {
            words.push(format!("attached to target {}", n + 1));
        }
        Some(crate::ast::AttachedRef::ThatTarget(n)) => {
            words.push(format!("attached to that target {}", n + 1));
        }
        None => {}
    }
    if let Some(c) = f.chosen {
        if f.status.not_chosen {
            words.push("not".to_string());
        }
        words.push(of_chosen(c).to_string());
        if f.chosen_early {
            words.push("early".to_string());
        }
    }
    if f.per_player {
        words.push("that player controls".to_string());
    } else if !f.named_first
        && let Some(r) = f.same
    {
        words.push(same_ref(r));
    }
    if let Some(n) = &f.named_card {
        words.push(format!("named \"{n}\""));
    }
    match f.status.equal_chosen {
        Some(antikythera_core::card::EqualChosen::ManaValue) => {
            words.push("with mana value equal chosen number".to_string());
        }
        Some(antikythera_core::card::EqualChosen::ManaValuePowerToughness) => {
            words.push("with mana value or power or toughness equal chosen number".to_string());
        }
        None => {}
    }
    // Last: the count's own filter would take the words after it.
    if let Some(b) = f.status.bound {
        words.push(stat_bound_words(b));
    }
    if f.status.except_your_tokens {
        words.push("except for tokens you control".to_string());
    }
    if f.basic_land_type {
        words.push("with basic land type".to_string());
    }
    // Likewise its own filter.
    if let Some(g) = &f.name_unlike {
        words.push(format!("that doesn't have same name as {}", filter(g)));
    }
    if let Some(g) = &f.name_like {
        let mut h = (**g).clone();
        let yard = std::mem::take(&mut h.status.in_graveyard);
        let their = std::mem::take(&mut h.their);
        words.push(format!(
            "{} same name as {}{}",
            if f.name_like_has { "that has" } else { "with" },
            if yard && h == Filter::default() {
                String::new()
            } else {
                filter(&h)
            },
            match (yard, their) {
                (false, _) => "",
                (true, false) if h == Filter::default() => "card in your graveyard",
                (true, true) if h == Filter::default() => "card in their graveyard",
                (true, false) => " card in your graveyard",
                (true, true) => " card in their graveyard",
            }
        ));
    }
    words.join(" ")
}

/// A filter on cards: `named this` alone rather than `permanent named
/// this`.
fn card_filter(f: &Filter) -> String {
    let mut g = f.clone();
    g.same = None;
    match f.same {
        Some(r) if g == Filter::default() => same_ref(r),
        _ => filter(f),
    }
}

/// `named this`, `with same name as target 1`, `that shares color with
/// target 1`.
pub fn same_ref(r: crate::ast::SameRef) -> String {
    use crate::ast::SameRef;
    match r {
        SameRef::NamedThis => "named this".to_string(),
        SameRef::NotNamedThis => "not named this".to_string(),
        SameRef::SameNameAs(n) => format!("with same name as target {}", n + 1),
        SameRef::SharesColorWith(n) => format!("that shares color with target {}", n + 1),
        SameRef::ShareCardType => "that share card type".to_string(),
        SameRef::SharePermanentType => "that share permanent type".to_string(),
        SameRef::ShareCreatureType => "that share creature type".to_string(),
        SameRef::DifferentControllers => "controlled by different players".to_string(),
        SameRef::SameController => "controlled by the same player".to_string(),
        SameRef::SameOpponent => "controlled by the same opponent".to_string(),
        SameRef::WithSameController => "with same controller".to_string(),
        SameRef::LesserPower => "with lesser power".to_string(),
        SameRef::GreaterPower => "with greater power".to_string(),
        SameRef::ItsColors => "its colors".to_string(),
        SameRef::LesserManaValue => "with lesser mana value".to_string(),
        SameRef::LesserManaValueThanDied => "with lesser mana value than died".to_string(),
        SameRef::NotTriggering => "other than that creature".to_string(),
        SameRef::ManaValueAtMostPower => "with mana value at most this power".to_string(),
        SameRef::ExiledName(a) => format!("with same name as {}", exiled_card(a)),
        SameRef::ExiledType(a) => format!("that shares card type with {}", exiled_card(a)),
        SameRef::ExiledColor(a) => format!("that shares color with {}", exiled_card(a)),
        SameRef::TriggeringName => "with same name as that spell".to_string(),
        SameRef::TriggeringTotalPt => "with same total power and toughness".to_string(),
    }
}

/// `exiled card`, `card exiled with this` (a relation's object).
fn exiled_card(a: bool) -> &'static str {
    if a {
        "card exiled with this"
    } else {
        "exiled card"
    }
}

/// `of chosen type`, `of that type`, `of color of choice`.
fn of_chosen(c: crate::ast::OfChosen) -> &'static str {
    use crate::ast::OfChosen;
    match c {
        OfChosen::ChosenColor => "of chosen color",
        OfChosen::ChosenType => "of chosen type",
        OfChosen::ThatType => "of that type",
        OfChosen::ThatColor => "of that color",
        OfChosen::ColorOfChoice => "of color of choice",
        OfChosen::CreatureTypeOfChoice => "of creature type of choice",
        OfChosen::ChosenQuality => "of chosen quality",
        OfChosen::ThatName => "with that name",
        OfChosen::ChosenName => "with chosen name",
    }
}

/// `target instant spell that targets a creature`.
fn spell_target(f: &Filter) -> String {
    // `target spell you control that wasnt cast` (Errant, Street Artist),
    // `target spell that wasnt cast from hand` (Wash Away).
    if f.status.not_cast || f.status.not_cast_from_hand {
        let mut g = f.clone();
        g.status.not_cast = false;
        g.status.not_cast_from_hand = false;
        return format!(
            "{} that wasnt cast{}",
            if g == Filter::default() {
                "target spell".to_string()
            } else {
                spell_target(&g)
            },
            if f.status.not_cast_from_hand {
                " from hand"
            } else {
                ""
            }
        );
    }
    // `target spell that's the second spell cast this turn` (Second
    // Guess): after the noun.
    if let Some(n) = f.status.nth_cast_this_turn {
        let mut g = f.clone();
        g.status.nth_cast_this_turn = None;
        return format!(
            "{} that's the {} spell cast this turn",
            if g == Filter::default() {
                "target spell".to_string()
            } else {
                spell_target(&g)
            },
            crate::parse::spell_nth_name(n)
        );
    }
    let mut g = f.clone();
    let t = g.targeting.take();
    // "target instant or sorcery spell you control".
    let who = spell_controller(&mut g);
    // `target with chosen name spell` (Declaration of Naught): alone, the
    // quality would print as "permanent with chosen name spell".
    let named = matches!(
        g.chosen,
        Some(crate::ast::OfChosen::ChosenName | crate::ast::OfChosen::ThatName)
    ) && !g.status.not_chosen
        && g.types.is_empty()
        && g.subtypes.is_empty()
        && g.any_types.is_empty();
    let base = match g.chosen {
        Some(chosen) if named => {
            let mut rest = g.clone();
            rest.chosen = None;
            if rest == Filter::default() {
                of_chosen(chosen).to_string()
            } else {
                filter(&g)
            }
        }
        _ => filter(&g),
    };
    // `target with X cost spell` (Frontline Medic): no noun, any spell, not
    // "permanent".
    let base = match base.strip_prefix("permanent with ") {
        Some(rest)
            if g.types.is_empty()
                && g.not_types.is_empty()
                && g.subtypes.is_empty()
                && g.any_types.is_empty() =>
        {
            format!("with {rest}")
        }
        _ => base,
    };
    let mut s = if base.is_empty() {
        "target spell".to_string()
    } else {
        format!("target {base} spell")
    };
    // `target creature spell or planeswalker spell`.
    if g.spell_each {
        s = s.replacen(" or ", " spell or ", 1);
    }
    s.push_str(who);
    if let Some(t) = t {
        s.push_str(&targeting_suffix(&t, filter));
    }
    s
}

/// Who controls a target spell, printed after "spell" (" you control",
/// " you don't control", " an opponent controls"; DSL text and Oracle text
/// alike), taken out of `f`; empty for any player's, or a controller
/// worded otherwise, which stays in the filter.
pub fn spell_controller(f: &mut Filter) -> &'static str {
    let who = match (f.who, f.dont_control) {
        (Some(Who::You), false) => " you control",
        (Some(Who::Opponents), true) => " you don't control",
        (Some(Who::Opponents), false)
            if !f.your_opponents && !f.they_control && !f.defending && !f.per_opponent =>
        {
            " an opponent controls"
        }
        _ => return "",
    };
    f.who = None;
    f.dont_control = false;
    who
}

/// " that targets you or a creature you control", " with a single target",
/// " that targets only a single creature you control" (with a leading
/// space; DSL text and Oracle text alike).
pub fn targeting_suffix(t: &crate::ast::Targeting, phrase: impl Fn(&Filter) -> String) -> String {
    if t.if_has {
        return " if it has a single target".to_string();
    }
    if t.single && !t.you && !t.player && !t.opponent && t.filter.is_none() {
        return " with a single target".to_string();
    }
    if t.single
        && let Some(f) = &t.filter
    {
        let p = phrase(f);
        // "that targets only this creature" (Reflective Golem).
        if p == "this" || p.starts_with("this ") || f.relation == Relation::This {
            return format!(" that targets only {p}");
        }
        return format!(" that targets only a single {p}");
    }
    if t.one_or_more
        && let Some(f) = &t.filter
    {
        return format!(" that targets one or more {}", phrase(f));
    }
    format!(" that targets {}", targeting(t, phrase))
}

/// "you or a creature you control", "a player", "a creature".
pub fn targeting(t: &crate::ast::Targeting, phrase: impl Fn(&Filter) -> String) -> String {
    let mut parts = Vec::new();
    if t.opponent {
        parts.push("an opponent".to_string());
    }
    if t.you {
        parts.push("you".to_string());
    }
    if t.player {
        parts.push("a player".to_string());
    }
    if let Some(f) = &t.filter {
        let p = phrase(f);
        // "that targets this creature": no article.
        if f.relation == Relation::This {
            parts.push(p);
            return parts.join(" or ");
        }
        let a = if p.starts_with(['a', 'e', 'i', 'o', 'u']) {
            "an"
        } else {
            "a"
        };
        parts.push(format!("{a} {p}"));
    }
    parts.join(" or ")
}

/// "Goblin or Orc you control", "another Wolf or Werewolf", "Elf or
/// Soldier creature": qualifiers printed once apply to both sides of an
/// `or`. Parsing shares them out (this); printing factors them back
/// (`factor_qualifiers`).
pub fn share_qualifiers(base: &mut Filter, alt: &mut Filter) {
    if base.who.is_none() && alt.who.is_some() {
        base.who = alt.who;
        base.dont_control = alt.dont_control;
        base.they_control = alt.they_control;
    }
    if base.types.is_empty()
        && !base.subtypes.is_empty()
        && !alt.subtypes.is_empty()
        && !alt.types.is_empty()
    {
        base.types.clone_from(&alt.types);
    }
    if base.relation == Relation::Other && alt.relation == Relation::Any {
        alt.relation = Relation::Other;
    }
    // "each Frog, Rabbit, Raccoon, or Squirrel you control that entered
    // the battlefield this turn" (Oakhollow Village): every side entered
    // this turn, as every side is controlled by you.
    if alt.status.entered_this_turn && !base.status.entered_this_turn {
        base.status.entered_this_turn = true;
        base.entered_long = alt.entered_long;
    }
}

/// The filter without "other", on each side of an `or` ("another Wolf or
/// Werewolf" printed as "another" and the filter).
pub fn relation_any(f: &mut Filter) {
    f.relation = Relation::Any;
    let mut cur = f.or.as_deref_mut();
    while let Some(alt) = cur {
        if alt.relation == Relation::Other {
            alt.relation = Relation::Any;
        }
        cur = alt.or.as_deref_mut();
    }
}

/// The two sides of an `or` as printed: shared qualifiers once.
pub fn factor_qualifiers(base: &Filter, alt: &Filter) -> (Filter, Filter) {
    let (mut b, mut a) = (base.clone(), alt.clone());
    b.or = None;
    if b.status.entered_this_turn && a.status.entered_this_turn {
        b.status.entered_this_turn = false;
        b.entered_long = false;
    }
    // A mana value shared out by parsing prints once, after the last side.
    if b.mana_value.is_some() && b.mana_value == a.mana_value && !a.status.mana_value_x {
        b.mana_value = None;
    }
    if b.who.is_some()
        && b.who == a.who
        && b.dont_control == a.dont_control
        && b.they_control == a.they_control
    {
        b.who = None;
        b.dont_control = false;
        b.they_control = false;
    }
    if !b.subtypes.is_empty() && !a.subtypes.is_empty() && !a.types.is_empty() && b.types == a.types
    {
        b.types.clear();
    }
    // The relation prints once, before the first side ("another Wolf or
    // Werewolf"), however the caller printed it.
    if a.relation == Relation::Other && b.relation == Relation::Other {
        a.relation = Relation::Any;
    }
    (b, a)
}

/// "creatures with flying or reach": the two sides differ only in one
/// keyword each; the base and the alternative keyword.
pub fn keyword_alternative(base: &Filter, alt: &Filter) -> Option<Vec<Keyword>> {
    // "a creature card with deathtouch, hexproof, reach, or trample"
    // (Mwonvuli Beast Tracker): a chain of such alternatives.
    let mut out = Vec::new();
    let mut alt = alt;
    loop {
        let (&[_], &[k]) = (base.keywords.as_slice(), alt.keywords.as_slice()) else {
            return None;
        };
        let mut a = alt.clone();
        a.keywords.clone_from(&base.keywords);
        a.or = None;
        if a != *base {
            return None;
        }
        out.push(k);
        match alt.or.as_deref() {
            None => return Some(out),
            Some(next) => alt = next,
        }
    }
}

/// "attacking, blocking, or tapped creature": three sides differing only
/// there (the second's alternative is the tapped one); the shared rest.
pub fn attacking_blocking_or_tapped(base: &Filter, alt: &Filter) -> Option<Filter> {
    let third = alt.or.as_deref()?;
    let mut middle = alt.clone();
    middle.or = None;
    let rest = attacking_or_blocking(base, &middle)?;
    let mut t = third.clone();
    if t.tapped != Some(true) || t.attacking || t.blocking {
        return None;
    }
    t.tapped = None;
    (t == rest && rest.tapped.is_none()).then_some(rest)
}

/// "attacking or blocking creature": the two sides differ only there; the
/// shared rest.
pub fn attacking_or_blocking(base: &Filter, alt: &Filter) -> Option<Filter> {
    if !base.attacking || base.blocking || !alt.blocking || alt.attacking {
        return None;
    }
    let mut b = base.clone();
    b.attacking = false;
    let mut a = alt.clone();
    a.blocking = false;
    (b == a && a.or.is_none()).then_some(b)
}

fn trigger_obj(o: &TriggerObj) -> String {
    match o {
        TriggerObj::This => "this".to_string(),
        TriggerObj::Filter(f) if f.article => {
            let s = filter(f);
            let a = if s.starts_with(['a', 'e', 'i', 'o', 'u', 'A', 'E', 'I', 'O', 'U']) {
                "an"
            } else {
                "a"
            };
            format!("{a} {s}")
        }
        TriggerObj::Filter(f) => filter(f),
        TriggerObj::ThisOr(f) => format!("this or {}", filter(f)),
    }
}

fn step_name(s: Step) -> &'static str {
    match s {
        Step::Untap => "untap",
        Step::Upkeep => "upkeep",
        Step::Draw => "draw",
        Step::BeginningOfCombat => "combat",
        Step::PrecombatMain => "first main",
        Step::PostcombatMain => "second main",
        _ => "end",
    }
}

/// "blocks", "becomes blocked by", or "blocks or becomes blocked by" (a
/// creature), in the DSL and in Oracle text alike.
pub fn block_pair_verb(blocks: bool, blocked: bool) -> &'static str {
    match (blocks, blocked) {
        (true, true) => "blocks or becomes blocked by",
        (false, _) => "becomes blocked by",
        (true, false) => "blocks",
    }
}

/// `whenever this blocks a creature with flying`.
fn block_pair_text(
    obj: &TriggerObj,
    other: &Filter,
    blocks: bool,
    blocked: bool,
    any: bool,
) -> String {
    let f = filter(other);
    let a = if any {
        "one or more"
    } else if f.starts_with(['a', 'e', 'i', 'o', 'u']) {
        "an"
    } else {
        "a"
    };
    format!(
        "whenever {} {} {a} {f}",
        trigger_obj(obj),
        block_pair_verb(blocks, blocked)
    )
}

/// "whenever you draw your second card each turn".
pub fn draws_nth(whose: Who, n: u8, in_a_turn: bool, or_next: bool) -> String {
    let ord = |n: u8| match n {
        1 => "first",
        2 => "second",
        _ => "third",
    };
    let nth = if or_next {
        format!("{} or {}", ord(n), ord(n + 1))
    } else {
        ord(n).to_string()
    };
    let turn = if in_a_turn { "in a turn" } else { "each turn" };
    match whose {
        Who::Opponents => format!("whenever an opponent draws their {nth} card {turn}"),
        Who::Any => format!("whenever a player draws their {nth} card {turn}"),
        Who::You => format!("whenever you draw your {nth} card {turn}"),
    }
}

/// `whenever you play a land` and kin (the same in the DSL and Oracle).
pub(crate) fn plays_land_words(
    whose: Who,
    from: antikythera_core::card::SpellFrom,
    or_cast: bool,
) -> String {
    use antikythera_core::card::SpellFrom;
    let (subject, play, cast) = match whose {
        Who::You => ("you", "play", "cast"),
        Who::Any => ("a player", "plays", "casts"),
        Who::Opponents => ("an opponent", "plays", "casts"),
    };
    let exile = if from == SpellFrom::Exile {
        " from exile"
    } else {
        ""
    };
    let mut s = format!("whenever {subject} {play} a land{exile}");
    if or_cast {
        let _ = write!(s, " or {cast} a spell{exile}");
    }
    if from == SpellFrom::NotHand {
        s.push_str(" from anywhere other than your hand");
    }
    s
}

/// `whenever enchanted player is dealt damage` and kin (the same in the
/// DSL and Oracle).
/// What can't target a permanent with `untargetable by ...`, as written
/// and as printed after "can't be the target of": "blue or black spells",
/// "nongreen spells your opponents control or abilities from nongreen
/// sources your opponents control", "abilities your opponents control".
pub(crate) fn untargetable_words(
    from: &Filter,
    spells: bool,
    abilities: bool,
    opponents: bool,
) -> String {
    let name = |c: &antikythera_core::mana::Color| format!("{c:?}").to_ascii_lowercase();
    let mut colors = if let Some(cs) = &from.colors {
        cs.iter().map(name).collect::<Vec<_>>().join(" or ")
    } else {
        from.not_colors
            .iter()
            .map(|c| format!("non{}", name(c)))
            .collect::<Vec<_>>()
            .join(" ")
    };
    // "abilities from artifact sources your opponents control" (Species
    // 8472).
    if from
        .types
        .contains(&antikythera_core::card::CardType::Artifact)
    {
        if !colors.is_empty() {
            colors.push(' ');
        }
        colors.push_str("artifact");
    }
    let opp = if opponents {
        " your opponents control"
    } else {
        ""
    };
    let spell_part = if colors.is_empty() {
        format!("spells{opp}")
    } else {
        format!("{colors} spells{opp}")
    };
    let ability_part = if colors.is_empty() {
        format!("abilities{opp}")
    } else {
        format!("abilities from {colors} sources{opp}")
    };
    match (spells, abilities) {
        (true, true) => format!("{spell_part} or {ability_part}"),
        (false, true) => ability_part,
        _ => spell_part,
    }
}

pub(crate) fn player_dealt_damage_words(enchanted: bool, combat: bool) -> &'static str {
    match (enchanted, combat) {
        (true, false) => "whenever enchanted player is dealt damage",
        (true, true) => "whenever enchanted player is dealt combat damage",
        (false, false) => "whenever you're dealt damage",
        (false, true) => "whenever you're dealt combat damage",
    }
}

/// `whenever an opponent searches their library` and kin (the same in
/// the DSL and Oracle).
pub(crate) fn searches_words(whose: Who) -> &'static str {
    match whose {
        Who::Opponents => "whenever an opponent searches their library",
        Who::Any => "whenever a player searches their library",
        Who::You => "whenever you search your library",
    }
}

/// `whenever one or more creatures attack you` and kin (the same in the
/// DSL and Oracle).
pub(crate) fn players_attacked_words(whose: Who, each: bool) -> &'static str {
    match (whose, each) {
        (Who::You, _) => "whenever one or more creatures attack you",
        (_, true) => "whenever one or more creatures attack one of your opponents",
        _ => "whenever one or more of your opponents are attacked",
    }
}

/// Who sacrifices in a sacrifice trigger: "you sacrifice", "a player
/// sacrifices", "an opponent sacrifices" (the same in the DSL and Oracle).
pub(crate) fn sacrifices_words(whose: Who) -> &'static str {
    match whose {
        Who::You => "you sacrifice",
        Who::Any => "a player sacrifices",
        Who::Opponents => "an opponent sacrifices",
    }
}

/// Triggers Oracle words "When" (the rest "Whenever", or "At").
pub fn natural_when(t: &Trigger) -> bool {
    matches!(
        t,
        Trigger::Enters(TriggerObj::This)
            | Trigger::EntersFrom {
                obj: TriggerObj::This,
                ..
            }
            | Trigger::BecomesLevel(_)
            | Trigger::Dies(TriggerObj::This)
            | Trigger::DiesOrExiled(TriggerObj::This, _)
            | Trigger::Leaves(TriggerObj::This)
            | Trigger::LosesControl(TriggerObj::This)
            | Trigger::ChosenLeaves
            | Trigger::Sacrificed {
                obj: TriggerObj::This,
                ..
            }
            | Trigger::TurnedFaceUp(TriggerObj::This)
            | Trigger::Exploits
            | Trigger::Acts {
                action: antikythera_core::card::KeywordAction::Monstrous
                    | antikythera_core::card::KeywordAction::RenownedThis,
                ..
            }
            | Trigger::HauntedDies
            | Trigger::BecomesPlotted
            | Trigger::BecomesTarget(TriggerObj::This)
            | Trigger::When(_)
            | Trigger::BeginningOfStep { .. }
            | Trigger::NextUpkeep
            | Trigger::NextMainPhase
            | Trigger::OnNextTurn(_)
            | Trigger::AttachedStep(_)
            | Trigger::ChosenStep(_)
            | Trigger::TheirNextStep(_)
            | Trigger::ThatPlayersNextStep(_)
            | Trigger::ThatTurnsStep(_)
            | Trigger::State(_)
            | Trigger::EveryStep(_)
            | Trigger::EachOfYourPostcombatMain
            | Trigger::EachOfYourMain
            | Trigger::EachPlayersEndStep
            | Trigger::EachPlayersCombat
            | Trigger::Cycles { this: true, .. }
            | Trigger::DiscardsThis
            | Trigger::DiscardedByOpponent
            | Trigger::CastThis { .. }
            | Trigger::ThisToGraveyard
            | Trigger::ThisToGraveyardFrom { .. }
            | Trigger::ThisToHandFromGraveyard
    ) || matches!(t, Trigger::Either(a, _) if natural_when(a))
        || matches!(t, Trigger::EitherOr(a, _) if natural_when(a))
        || matches!(
            t,
            Trigger::Or {
                whenever: false,
                ..
            }
        )
}

/// A card filter's words before "card", none for any card.
fn card_words(f: &Filter) -> String {
    if *f == Filter::default() {
        String::new()
    } else {
        card_filter_words(f)
    }
}

/// A card filter's words before "card": `other`, not `other permanent`,
/// for any other card. The parser reads "another permanent card" as one
/// that isn't an instant or sorcery (Deadly Brew), "another card" as any
/// card (Measure of Wickedness).
fn card_filter_words(f: &Filter) -> String {
    if f.relation == Relation::Other
        && !f.other_than_this
        && (Filter {
            relation: Relation::Any,
            ..f.clone()
        }) == Filter::default()
    {
        "other".to_string()
    } else {
        filter(f)
    }
}

/// A `PutIntoGraveyardFrom` trigger, in the DSL and (with the filter
/// phrased for Oracle text) in Oracle text alike: "whenever [one or more]
/// [creature] card[s] is/are put into ... graveyard from ...". `words` is
/// the filter's phrase (empty for any card).
pub fn graveyard_from_words(
    f: &Filter,
    whose: Who,
    from: Option<antikythera_core::state::Zone>,
    batch: bool,
    words: &str,
) -> String {
    let _ = f;
    let noun = if words.is_empty() {
        if batch { "cards" } else { "card" }.to_string()
    } else if batch {
        format!("{words} cards")
    } else {
        format!("{words} card")
    };
    let subject = if batch {
        format!("one or more {noun} are")
    } else {
        let a = if noun.starts_with(['a', 'e', 'i', 'o', 'u', 'A', 'E', 'I', 'O', 'U']) {
            "an"
        } else {
            "a"
        };
        format!("{a} {noun} is")
    };
    format!(
        "whenever {subject} put into {} graveyard from {}",
        if whose == Who::Opponents {
            "an opponent's"
        } else {
            "your"
        },
        if from.is_some() {
            "your library"
        } else {
            "anywhere"
        }
    )
}

/// "source [you control] [other than this]", the subject of a
/// `SourceDealsDamage` trigger written "a source"; `this` names the source.
pub fn source_words(from: &Filter, this: &str) -> String {
    let who = match from.who {
        Some(Who::You) => " you control",
        Some(Who::Opponents) => " an opponent controls",
        _ => "",
    };
    let other = if from.relation == antikythera_core::card::Relation::Other {
        format!(" other than {this}")
    } else {
        String::new()
    };
    // "a noncreature source you control" (Tamanoa).
    let non = if from.not_types.as_slice() == [antikythera_core::card::CardType::Creature] {
        "noncreature "
    } else {
        ""
    };
    format!("a {non}source{who}{other}")
}

/// The damaged player or permanent of a `SourceDealsDamage` trigger.
pub fn damage_victim_words(to: antikythera_core::card::DamageVictim, this: &str) -> String {
    use antikythera_core::card::DamageVictim as V;
    match to {
        V::You => "you".to_string(),
        V::YouOrYours => "you or a permanent you control".to_string(),
        V::This => this.to_string(),
        V::Opponent => "an opponent".to_string(),
        V::EnchantedPlayer => "enchanted player".to_string(),
        V::AnotherPlayer => "another player".to_string(),
        V::Any => String::new(),
    }
}

/// A keyword-action trigger (`Trigger::Acts`), in the DSL or (`oracle`)
/// in Oracle text, `this` standing for the source's noun.
pub fn acts_words(
    action: antikythera_core::card::KeywordAction,
    whose: Who,
    oracle: bool,
) -> String {
    use antikythera_core::card::KeywordAction as A;
    match action {
        A::Surveil => "whenever you surveil".to_string(),
        A::Proliferate => "whenever you proliferate".to_string(),
        A::GetEnergy if oracle => "whenever you get one or more {E}".to_string(),
        A::GetEnergy => "whenever you get one or more energy".to_string(),
        A::Monstrous => "when this becomes monstrous".to_string(),
        A::Waterbend => "whenever you waterbend".to_string(),
        A::Earthbend => "whenever you earthbend".to_string(),
        A::Firebend => "whenever you firebend".to_string(),
        A::Airbend => "whenever you airbend".to_string(),
        A::AnyBend if oracle => {
            "whenever you waterbend, earthbend, firebend, or airbend".to_string()
        }
        A::AnyBend => "whenever you waterbend earthbend firebend or airbend".to_string(),
        A::Exert => "whenever you exert a creature".to_string(),
        A::Clash => "whenever you clash".to_string(),
        A::ClashWon => "whenever you clash and win".to_string(),
        A::Shuffle => match whose {
            Who::Any => {
                "whenever a spell or ability causes a player to shuffle their library".to_string()
            }
            _ => "whenever an opponent shuffles their library".to_string(),
        },
        A::RingTempts if oracle => "whenever the Ring tempts you".to_string(),
        A::RingTempts => "whenever the ring tempts you".to_string(),
        A::RingBearer if oracle => "whenever you choose a creature as your Ring-bearer".to_string(),
        A::RingBearer => "whenever you choose a creature as your ringbearer".to_string(),
        A::Renowned => "whenever a creature you control becomes renowned".to_string(),
        A::RenownedThis => "when this becomes renowned".to_string(),
        A::Enlists => "whenever this enlists a creature".to_string(),
        A::CompletesDungeon => "whenever you complete a dungeon".to_string(),
        A::CreateToken => "whenever you create a token".to_string(),
        A::PayLife => "whenever you pay life".to_string(),
        A::Fights => "whenever a creature you control fights".to_string(),
        A::Mutates => "whenever a creature you control mutates".to_string(),
        A::MutatesThis => "whenever this mutates".to_string(),
    }
}

/// "you activate an ability of a creature", "an opponent activates a
/// loyalty ability": the same in the DSL and in Oracle text.
pub fn activates_words(whose: Who, kind: antikythera_core::card::ActivationKind) -> String {
    use antikythera_core::card::ActivationKind as K;
    let who = match whose {
        Who::You => "you activate",
        Who::Opponents => "an opponent activates",
        Who::Any => "a player activates",
    };
    let what = match kind {
        K::OfCreature => "an ability of a creature",
        K::OfChosenName => "an ability of a source with the chosen name",
        K::Exhaust => "an exhaust ability",
        K::Loyalty => "a loyalty ability",
        K::LoyaltyRemoving(n) => return format!("{who} a loyalty ability removing {n}"),
        K::Ninjutsu => "a ninjutsu ability",
        K::TargetsCreatureOrPlayer => "an ability that targets a creature or player",
        K::ExhaustNonMana => "an exhaust ability that isn't a mana ability",
        K::NonMana => "an ability that isn't a mana ability",
        K::NonManaOf(mask) => {
            use antikythera_core::card as c;
            let mut names = Vec::new();
            for (bit, name) in [
                (c::NONMANA_ARTIFACT, "artifact"),
                (c::NONMANA_CREATURE, "creature"),
                (c::NONMANA_LAND, "land"),
            ] {
                if mask & bit != 0 {
                    names.push(name);
                }
            }
            let list = match names.as_slice() {
                [a] => (*a).to_string(),
                [a, b] => format!("{a} or {b}"),
                _ => format!(
                    "{}, or {}",
                    names[..names.len() - 1].join(", "),
                    names[names.len() - 1]
                ),
            };
            let tail = if mask & c::NONMANA_WORDING_BATTLEFIELD != 0 {
                " on the battlefield, if it isn't a mana ability"
            } else if mask & c::NONMANA_WORDING_IF != 0 {
                ", if it isn't a mana ability"
            } else {
                " that isn't a mana ability"
            };
            let article = if list.starts_with('a') { "an" } else { "a" };
            return format!("{who} an ability of {article} {list}{tail}");
        }
        K::Boast => "a boast ability",
        K::OfEquippedNonMana => {
            return "an ability of equipped creature is activated, if it isn't a mana ability"
                .to_string();
        }
    };
    format!("{who} {what}")
}

/// "you activate a loyalty ability of a Chandra planeswalker", "you
/// activate an ability of an Elemental": the same in the DSL and in Oracle
/// text.
pub fn activates_of_words(whose: Who, sub: &str, loyalty: bool, planeswalker: bool) -> String {
    let who = match whose {
        Who::You => "you activate",
        Who::Opponents => "an opponent activates",
        Who::Any => "a player activates",
    };
    let what = if loyalty {
        "a loyalty ability"
    } else {
        "an ability"
    };
    let article = if sub.starts_with(['A', 'E', 'I', 'O', 'U']) {
        "an"
    } else {
        "a"
    };
    let pw = if planeswalker { " planeswalker" } else { "" };
    format!("{who} {what} of {article} {sub}{pw}")
}

/// "your second spell each turn" and kin, after "you cast" / "an opponent
/// casts": the same in the DSL and in Oracle text.
pub fn spell_ordinal(nth: antikythera_core::card::SpellOrdinal, whose: Who) -> String {
    use antikythera_core::card::SpellOrdinal;
    let (who, their) = match whose {
        Who::You => ("you cast", "your"),
        Who::Opponents => ("an opponent casts", "their"),
        Who::Any => ("a player casts", "their"),
    };
    match nth {
        SpellOrdinal::First => format!("{who} {their} first spell each turn"),
        SpellOrdinal::Second => format!("{who} {their} second spell each turn"),
        SpellOrdinal::Third => format!("{who} {their} third spell each turn"),
        SpellOrdinal::ThirdInATurn => format!("{who} {their} third spell in a turn"),
        SpellOrdinal::NotFirst => {
            format!("{who} a spell other than {their} first spell each turn")
        }
        SpellOrdinal::NotFirstOnOwnTurn => {
            format!("{who} a spell during {their} turn other than {their} first spell that turn")
        }
        SpellOrdinal::FirstOnOpponentsTurn => {
            format!("{who} {their} first spell during each opponent's turn")
        }
        SpellOrdinal::OnOpponentsTurn => format!("{who} a spell during an opponent's turn"),
        SpellOrdinal::OnOwnTurn => format!("{who} a spell during {their} turn"),
        SpellOrdinal::FirstNoncreature => {
            format!("{who} {their} first noncreature spell each turn")
        }
        SpellOrdinal::FirstInstantOrSorcery => {
            format!("{who} {their} first instant or sorcery spell each turn")
        }
        SpellOrdinal::FromExile => format!("{who} a spell from exile"),
        SpellOrdinal::FromGraveyard => format!("{who} a spell from a graveyard"),
        SpellOrdinal::FromYourGraveyard => format!("{who} a spell from your graveyard"),
        SpellOrdinal::NotFromHand => format!("{who} a spell from anywhere other than your hand"),
        SpellOrdinal::FirstInstantSorceryOrOtter => {
            format!("{who} a spell if first instant sorcery or other Otter this turn")
        }
    }
}

/// "you cycle this card", "you cycle or discard another card".
pub fn cycles_text(this: bool, another: bool, or_discard: bool) -> String {
    if this {
        return "when you cycle this card".to_string();
    }
    format!(
        "whenever you cycle {}{}",
        if or_discard { "or discard " } else { "" },
        if another { "another card" } else { "a card" }
    )
}

/// "you draw", "a player draws", "an opponent draws".
pub fn draws_words(whose: Who) -> &'static str {
    match whose {
        Who::You => "you draw",
        Who::Any => "a player draws",
        Who::Opponents => "an opponent draws",
    }
}

/// "you discard", "a player discards", "an opponent discards".
pub fn discards_words(whose: Who) -> &'static str {
    match whose {
        Who::You => "you discard",
        Who::Any => "a player discards",
        Who::Opponents => "an opponent discards",
    }
}

pub fn trigger_text(t: &Trigger, next: bool) -> String {
    if let Trigger::When(inner) = t
        && matches!(&**inner, Trigger::Next(n) if matches!(**n, Trigger::BeginningOfStep { .. }))
    {
        return "at beginning of the next combat".to_string();
    }
    if let Trigger::When(inner) = t {
        return trigger_text(inner, next).replacen("whenever", "when", 1);
    }
    trigger_text_one(t, next)
}

#[allow(clippy::too_many_lines)] // one arm per trigger kind
fn trigger_text_one(t: &Trigger, next: bool) -> String {
    match t {
        Trigger::When(_) => unreachable!("unwrapped by trigger_text"),
        // "Whenever a creature is exiled from the battlefield" (Soulherder):
        // one object at a time.
        Trigger::PutIntoExile {
            battlefield: Some(b),
            graveyard: None,
            cards: false,
        } => format!("whenever a {} is exiled from the battlefield", filter(b)),
        // Otherwise only batched (`Trigger::Batch`).
        Trigger::PutIntoExile { .. } => {
            trigger_text(&Trigger::Batch(Box::new(t.clone())), next)
        }
        Trigger::Next(inner)
            if **inner
                == Trigger::BeginningOfStep {
                    step: Step::BeginningOfCombat,
                    whose: Who::Any,
                } =>
        {
            "at beginning of the next combat phase".to_string()
        }
        Trigger::Next(inner) => trigger_text(inner, next).replacen("whenever", "when next", 1),
        Trigger::Batch(inner) => match &**inner {
            Trigger::Discards { whose, filter: f } => format!(
                "whenever {} one or more {} cards",
                discards_words(*whose),
                filter(f)
            ),
            Trigger::CountersPut {
                obj: TriggerObj::Filter(f),
                kind,
            } => format!(
                "whenever one or more {} counters put on one or more {}",
                kind.name(),
                filter(f)
            ),
            Trigger::PutIntoGraveyard(f) => format!(
                "whenever one or more {} card put into your graveyard from anywhere",
                card_filter_words(f)
            ),
            Trigger::BecomesTapped(TriggerObj::Filter(f)) => {
                format!("whenever one or more {} become tapped", filter(f))
            }
            Trigger::DiscardsBatch { .. } => {
                "whenever one or more players discard one or more cards".to_string()
            }
            Trigger::YouTap(f) => format!("whenever you tap one or more {}", filter(f)),
            Trigger::PutIntoExile {
                battlefield: Some(b),
                graveyard: Some(g),
                cards: true,
            } if **b == Filter::default() && **g == Filter::default() => {
                "whenever one or more cards are put into exile from graveyards andor the battlefield"
                    .to_string()
            }
            Trigger::PutIntoExile {
                battlefield: Some(b),
                graveyard: Some(g),
                cards: false,
            } => {
                let mut g = (**g).clone();
                g.who = None;
                format!(
                    "whenever one or more {} andor {} cards in your graveyard are put into exile",
                    filter(b),
                    card_filter_words(&g)
                )
            }
            Trigger::PutIntoGraveyardFrom {
                filter: f,
                whose,
                from,
            } => graveyard_from_words(f, *whose, *from, true, &card_words(f)),
            Trigger::LeavesWithoutDying(TriggerObj::Filter(f)) => format!(
                "whenever one or more {} leave the battlefield without dying",
                filter(f)
            ),
            t => unreachable!("no batched form of {t:?}"),
        },
        Trigger::OnNextTurn(inner) => format!("{} on your next turn", trigger_text(inner, next)),
        Trigger::Each(inner) => match &**inner {
            Trigger::LeavesGraveyard(f) => format!(
                "whenever a {}card leaves your graveyard",
                if *f == Filter::default() {
                    String::new()
                } else {
                    format!("{} ", filter(f))
                }
            ),
            Trigger::YouPutCounters { obj, kind, .. } => format!(
                "whenever you put a {}counter on {}",
                kind.map_or(String::new(), |k| format!("{} ", k.name())),
                trigger_obj(obj)
            ),
            Trigger::CountersPut {
                obj,
                kind: CounterKind::Any,
            } => format!("whenever counter put on {}", trigger_obj(obj)),
            Trigger::CountersPut { obj, kind } => {
                format!("whenever {} counter put on {}", kind.name(), trigger_obj(obj))
            }
            t => unreachable!("no per-object form of {t:?}"),
        },
        Trigger::State(c) => format!("when {}", static_cond(c)),
        Trigger::Enters(TriggerObj::Filter(f)) if f.enters_under => {
            let g = Filter {
                who: None,
                enters_under: false,
                ..f.clone()
            };
            format!("whenever {} enters under opponent's control", filter(&g))
        }
        Trigger::Enters(TriggerObj::Filter(f)) if f.enters_tapped => {
            let g = Filter {
                tapped: None,
                enters_tapped: false,
                ..f.clone()
            };
            format!("whenever {} enters tapped", filter(&g))
        }
        Trigger::Enters(o) => format!("whenever {} enters", trigger_obj(o)),
        Trigger::Dies(o) => format!("whenever {} dies", trigger_obj(o)),
        Trigger::PutInGraveyard {
            obj,
            from_battlefield,
        } => format!(
            "whenever {} is put into a graveyard{}",
            trigger_obj(obj),
            if *from_battlefield {
                " from the battlefield"
            } else {
                ""
            }
        ),
        Trigger::EachPlayersEndStep => "at beginning of each player's end step".to_string(),
        Trigger::EachPlayersCombat => "at beginning of each player's combat".to_string(),
        Trigger::DiesOrExiled(o, from_bf) => {
            format!(
                "whenever {} dies or is put into exile{}",
                trigger_obj(o),
                if *from_bf { " from battlefield" } else { "" }
            )
        }
        Trigger::EachOfYourPostcombatMain => {
            "at beginning of each of your postcombat main".to_string()
        }
        Trigger::EachOfYourMain => "at beginning of each of your main".to_string(),
        Trigger::EveryStep(step) => {
            let w = match step {
                Step::Untap => "untap",
                Step::Upkeep => "upkeep",
                Step::Draw => "draw",
                Step::BeginningOfCombat => "combat",
                _ => "end",
            };
            format!("at beginning of every {w}")
        }
        Trigger::BeginningOfStep {
            step: Step::EndOfCombat,
            whose: Who::You,
        } => "at end of combat on your turn".to_string(),
        Trigger::BeginningOfStep {
            step: Step::EndOfCombat,
            ..
        } => "at end of combat".to_string(),
        Trigger::NextUpkeep => "at beginning of next upkeep".to_string(),
        Trigger::NextMainPhase => "at beginning of your next main phase".to_string(),
        Trigger::BeginningOfStep { step, whose } => {
            let whose = match whose {
                Who::You if next => "your next",
                Who::You => "your",
                Who::Opponents => "each opponent's",
                Who::Any => {
                    if next {
                        "the next"
                    } else {
                        "each"
                    }
                }
            };
            // `your second main`: a phase, not a step.
            let tail = if matches!(step, Step::PrecombatMain | Step::PostcombatMain) {
                ""
            } else {
                " step"
            };
            format!("at beginning of {whose} {}{tail}", step_name(*step))
        }
        Trigger::AttachedStep(step) => {
            let tail = if *step == Step::End { " step" } else { "" };
            format!(
                "at beginning of enchanted controller's {}{tail}",
                step_name(*step)
            )
        }
        Trigger::ChosenStep(step) => {
            let tail = if *step == Step::End { " step" } else { "" };
            format!("at beginning of chosen player's {}{tail}", step_name(*step))
        }
        Trigger::ThatTurnsStep(step) => {
            let tail = if *step == Step::End { " step" } else { "" };
            format!("at beginning of that turn's {}{tail}", step_name(*step))
        }
        Trigger::TheirNextStep(step) => {
            let tail = if *step == Step::End { " step" } else { "" };
            format!("at beginning of their next {}{tail}", step_name(*step))
        }
        Trigger::ThatPlayersNextStep(step) => {
            let tail = if *step == Step::End { " step" } else { "" };
            format!("at beginning of that player's next {}{tail}", step_name(*step))
        }
        Trigger::Attacks(o) => format!("whenever {} attacks", trigger_obj(o)),
        Trigger::AttacksFirstTime(o) => format!(
            "whenever {} attacks for the first time each turn",
            trigger_obj(o)
        ),
        Trigger::AttacksAlone(o) => format!("whenever {} attacks alone", trigger_obj(o)),
        Trigger::AttacksPlayerAlone(o) => {
            format!("whenever {} attacks a player alone", trigger_obj(o))
        }
        Trigger::AttacksWith {
            this: false,
            min: 1,
        } => "whenever you attack".to_string(),
        Trigger::OneOrMoreAttack(f, player, min) => format!(
            "whenever {} or more {} attack{}",
            if *min > 1 {
                min.to_string()
            } else {
                "one".to_string()
            },
            filter(f),
            if *player { " a player" } else { "" }
        ),
        Trigger::CreaturesYouControlAttack => {
            "whenever one or more creatures you control attack".to_string()
        }
        Trigger::OpponentCreaturesAttack(n) => {
            format!("whenever {n} or more creatures your opponents control attack")
        }
        Trigger::CreaturesAttack(n) => format!("whenever {n} or more creatures attack"),
        Trigger::ThisToGraveyard => "when this is put into a graveyard from anywhere".to_string(),
        Trigger::PlayerAttacksWith { whose, min } => format!(
            "whenever {} attacks with {min} or more creatures",
            if *whose == Who::Opponents {
                "an opponent"
            } else {
                "a player"
            }
        ),
        Trigger::AttacksWith { this: false, min } => {
            format!("whenever you attack with {min} or more creatures")
        }
        Trigger::AttacksWithPower { power, first } => format!(
            "whenever you attack with creatures with total power {power} or greater{}",
            if *first { " first time each turn" } else { "" }
        ),
        Trigger::AttacksWith { this: true, min } => format!(
            "whenever this and at least {} other creatures attack",
            min.saturating_sub(1)
        ),
        Trigger::AttacksUnblocked(o) => {
            format!("whenever {} attacks and isn't blocked", trigger_obj(o))
        }
        Trigger::BecomesBlocked(o) => format!("whenever {} becomes blocked", trigger_obj(o)),
        Trigger::BlocksOrBlocked(o) => {
            format!("whenever {} blocks or becomes blocked", trigger_obj(o))
        }
        Trigger::Blocks(o) => format!("whenever {} blocks", trigger_obj(o)),
        Trigger::BlocksMany(o, n) => {
            format!("whenever {} blocks {n} or more creatures", trigger_obj(o))
        }
        Trigger::CreaturesBlock => "whenever one or more creatures block".to_string(),
        Trigger::BlockPair {
            obj,
            other,
            other_first: true,
            ..
        } => {
            let f = filter(other);
            let a = if f.starts_with(['a', 'e', 'i', 'o', 'u']) {
                "an"
            } else {
                "a"
            };
            format!(
                "whenever {a} {f} blocks or becomes blocked by {}",
                trigger_obj(obj)
            )
        }
        Trigger::BlockPair {
            obj,
            other,
            blocks,
            blocked,
            any,
            ..
        } => block_pair_text(obj, other, *blocks, *blocked, *any),
        Trigger::AttacksOrBlocks(o) => format!("whenever {} attacks or blocks", trigger_obj(o)),
        Trigger::Leaves(o) => format!("whenever {} leaves the battlefield", trigger_obj(o)),
        Trigger::LeavesWithoutDying(o) => format!(
            "whenever {} leaves the battlefield without dying",
            trigger_obj(o)
        ),
        Trigger::ExiledWhileCrafting => "when this is exiled while crafting".to_string(),
        Trigger::ReturnedToHand(o) => format!("whenever {} is returned to hand", trigger_obj(o)),
        Trigger::DealsCombatDamageToPlayer(o) => {
            format!(
                "whenever {} deals combat damage to a player",
                trigger_obj(o)
            )
        }
        Trigger::DealsCombatDamageToPlayerOrBattle(o) => {
            format!(
                "whenever {} deals combat damage to a player or battle",
                trigger_obj(o)
            )
        }
        Trigger::DealsCombatDamageToPlayerOrPlaneswalker(o) => {
            format!(
                "whenever {} deals combat damage to a player or planeswalker",
                trigger_obj(o)
            )
        }
        Trigger::AttacksBattle(o) => format!("whenever {} attacks a battle", trigger_obj(o)),
        Trigger::AttacksOpponent(o) => {
            format!("whenever {} attacks an opponent", trigger_obj(o))
        }
        Trigger::UnlocksDoor => "when you unlock this door".to_string(),
        Trigger::BecomesLevel(n) => format!("when this becomes level {n}"),
        Trigger::Chapter(ns) => format!(
            "chapter {}",
            ns.iter().map(u8::to_string).collect::<Vec<_>>().join(", ")
        ),
        Trigger::FullyUnlocks => "whenever you fully unlock a Room".to_string(),
        Trigger::DealsCombatDamageToDefending(o) => {
            format!(
                "whenever {} deals combat damage to defending player",
                trigger_obj(o)
            )
        }
        Trigger::WinsFlip { .. } => "whenever you win a coin flip".to_string(),
        Trigger::DayNight => "whenever day becomes night or night becomes day".to_string(),
        Trigger::Sacrificed { obj, whose } => {
            format!("whenever {} {}", sacrifices_words(*whose), trigger_obj(obj))
        }
        Trigger::RollsNatural { result } => format!("when you roll natural {result}"),
        Trigger::RollsDice { whose } => match whose {
            Who::You => "whenever you roll dice".to_string(),
            _ => "whenever a player rolls dice".to_string(),
        },
        Trigger::GainsLife { whose } => match whose {
            Who::You => "whenever you gain life".to_string(),
            Who::Opponents => "whenever an opponent gains life".to_string(),
            Who::Any => "whenever a player gains life".to_string(),
        },
        Trigger::LosesLife { whose } => match whose {
            Who::You => "whenever you lose life".to_string(),
            Who::Opponents => "whenever an opponent loses life".to_string(),
            Who::Any => "whenever a player loses life".to_string(),
        },
        Trigger::GainsLifeFirst { .. } => "whenever you gain life first time each turn".to_string(),
        Trigger::LosesLifeFirst { .. } => "whenever you lose life first time each turn".to_string(),
        Trigger::SurveilsFirst { .. } => "whenever you surveil first time each turn".to_string(),
        Trigger::CastsSpell {
            whose,
            noncreature,
            instant_or_sorcery,
            or_copy,
        } => {
            let who = match whose {
                Who::You if *or_copy => "you cast or copy",
                Who::You => "you cast",
                Who::Opponents => "an opponent casts",
                Who::Any => "a player casts",
            };
            let what = if *noncreature {
                "a noncreature spell"
            } else if *instant_or_sorcery {
                "an instant or sorcery spell"
            } else {
                "a spell"
            };
            format!("whenever {who} {what}")
        }
        Trigger::BecomesTarget(o) => format!("when {} becomes targeted", trigger_obj(o)),
        Trigger::TargetedBy {
            obj,
            spells,
            whose,
            whenever,
            or_spell,
            spell,
        } => format!(
            "{} {}{} becomes targeted by {}{}{}",
            if *whenever { "whenever" } else { "when" },
            trigger_obj(obj),
            if *or_spell { " or spell" } else { "" },
            match whose {
                Who::Opponents => "opponent ",
                Who::You => "you ",
                Who::Any => "",
            },
            spell
                .as_ref()
                .map_or_else(String::new, |f| format!("{} ", filter(f))),
            if *spells {
                "spell"
            } else if *whose == Who::Any && spell.is_none() {
                "any"
            } else {
                ""
            }
        )
        .trim_end()
        .to_string(),
        Trigger::TargetedByOpponent => "whenever this becomes targeted by opponent".to_string(),
        Trigger::TargetedByYourAbility => {
            "whenever a player or permanent becomes targeted by your ability".to_string()
        }
        Trigger::TargetedFirstTime => {
            "whenever this becomes targeted first time each turn".to_string()
        }
        Trigger::TargetedByYouFirstTime => {
            "whenever this becomes targeted by you first time each turn".to_string()
        }
        Trigger::TurnedFaceUp(o) => format!("whenever {} is turned face up", trigger_obj(o)),
        Trigger::Exploits => "when this exploits a creature".to_string(),
        Trigger::HauntedDies => "when haunted dies".to_string(),
        Trigger::BecomesPlotted => "when this becomes plotted".to_string(),
        Trigger::Foretells => "whenever you foretell a card".to_string(),
        Trigger::DrawsNth {
            whose,
            n,
            in_a_turn,
            or_next,
        } => draws_nth(*whose, *n, *in_a_turn, *or_next),
        Trigger::BecomesTargetWhenever(o) => {
            format!("whenever {} becomes targeted", trigger_obj(o))
        }
        Trigger::BecomesTapped(o) => format!("whenever {} becomes tapped", trigger_obj(o)),
        Trigger::TappedForTeamwork(o) => {
            format!("whenever {} becomes tapped for teamwork", trigger_obj(o))
        }
        Trigger::BecomesAttachedTo(f) => {
            format!("whenever {} becomes attached to this", filter(f))
        }
        Trigger::AuraAttachedTo {
            aura,
            to,
            mv_at_most_aura,
        } => format!(
            "whenever {} becomes attached to {}{}",
            filter(aura),
            filter(to),
            if *mv_at_most_aura {
                " at most its mana value"
            } else {
                ""
            }
        ),
        Trigger::TappedForMana(o, form) => format!(
            "whenever {} is tapped for {}{}{}",
            trigger_obj(o),
            match form.made {
                None => "mana",
                Some(antikythera_core::mana::Mana::Chosen) => "chosen",
                Some(_) => "{C}",
            },
            if form.passive { " passive" } else { "" },
            if form.additional { " additional" } else { "" }
        ),
        Trigger::TapsForMana { what, whose } => format!(
            "whenever {} {} for mana",
            match whose {
                Who::You => "you tap",
                Who::Opponents => "an opponent taps",
                Who::Any => "a player taps",
            },
            trigger_obj(what)
        ),
        Trigger::BecomesUntapped(o) => format!("whenever {} becomes untapped", trigger_obj(o)),
        Trigger::CountersPut {
            obj,
            kind: CounterKind::Any,
        } => format!("whenever one or more counters put on {}", trigger_obj(obj)),
        Trigger::CountersPut { obj, kind } => format!(
            "whenever one or more {} counters put on {}",
            kind.name(),
            trigger_obj(obj)
        ),
        Trigger::CountersRemoved {
            obj,
            kind,
            one_or_more,
        } => {
            let kind = if *kind == CounterKind::Any {
                String::new()
            } else {
                format!("{} ", kind.name())
            };
            if *one_or_more {
                format!(
                    "whenever one or more {kind}counters removed from {}",
                    trigger_obj(obj)
                )
            } else {
                format!("whenever {kind}counter removed from {}", trigger_obj(obj))
            }
        }
        Trigger::LastCounterRemoved { kind } => {
            format!("when last {} counter removed from this", kind.name())
        }
        Trigger::NthCounterPut { kind, n } => {
            format!("whenever nth {n} {} counter put on this", kind.name())
        }
        Trigger::YouPutCounters { obj, kind, many } => format!(
            "whenever you put one or more {}counters on {}{}",
            kind.map_or(String::new(), |k| format!("{} ", k.name())),
            if *many { "one or more " } else { "" },
            trigger_obj(obj)
        ),
        Trigger::DealtDamage(o) => format!("whenever {} is dealt damage", trigger_obj(o)),
        Trigger::DealtDamageAtLeast(o, n) => {
            format!("whenever {} is dealt {n} or more damage", trigger_obj(o))
        }
        Trigger::DealsDamageAtLeast(o, n) => {
            format!("whenever {} deals {n} or more damage", trigger_obj(o))
        }
        Trigger::OpponentDealtAtLeast { this: true, n } => {
            format!("whenever this deals {n} or more damage to an opponent")
        }
        Trigger::OpponentDealtAtLeast { this: false, n } => {
            format!("whenever an opponent is dealt {n} or more damage by a single source")
        }
        Trigger::DiesUnderYourControl | Trigger::DiesToYourGraveyard => {
            this_turn_trigger(t).to_string()
        }
        Trigger::DealtCombatDamage(o) => {
            format!("whenever {} is dealt combat damage", trigger_obj(o))
        }
        Trigger::DealsDamageTo { obj, filter: f } => {
            format!(
                "whenever {} deals damage to {}",
                trigger_obj(obj),
                filter(f)
            )
        }
        Trigger::DealsDamage { obj, to, combat } => format!(
            "whenever {} deals {}damage{}",
            trigger_obj(obj),
            if *combat { "combat " } else { "" },
            match to {
                antikythera_core::card::DamageTo::Any => "",
                antikythera_core::card::DamageTo::Creature => " to creature",
                antikythera_core::card::DamageTo::Player => " to player",
                antikythera_core::card::DamageTo::Opponent => " to opponent",
                antikythera_core::card::DamageTo::ThatPlayer => " to that player",
                antikythera_core::card::DamageTo::Planeswalker => " to planeswalker",
            }
        ),
        // `whenever you cast your first Human creature spell each turn`.
        Trigger::CastsFiltered {
            whose,
            filter: f,
            from: antikythera_core::card::SpellFrom::FirstEachTurn,
        } => format!(
            "whenever {} first {} spell each turn",
            match whose {
                Who::You => "you cast your",
                Who::Opponents => "an opponent casts their",
                Who::Any => "a player casts their",
            },
            filter(f)
        ),
        // `whenever the fourth spell of a turn is cast`.
        Trigger::CastsFiltered {
            filter: f,
            from: antikythera_core::card::SpellFrom::NthOfTurn(n),
            ..
        } => format!(
            "whenever the {} {}spell of a turn is cast",
            crate::parse::spell_nth_name(*n),
            if *f == Filter::default() {
                String::new()
            } else {
                format!("{} ", filter(f))
            }
        ),
        // `whenever you cast a spell if second creature spell this turn`.
        Trigger::CastsFiltered {
            whose,
            filter: f,
            from: antikythera_core::card::SpellFrom::NthThisTurnIf(n),
        } => format!(
            "whenever {} a spell if {} {}spell this turn",
            if *whose == Who::You {
                "you cast"
            } else {
                "an opponent casts"
            },
            crate::parse::spell_nth_name(*n),
            if *f == Filter::default() {
                String::new()
            } else {
                format!("{} ", filter(f))
            }
        ),
        Trigger::CastsFiltered {
            whose,
            filter: f,
            from,
        } if *from != antikythera_core::card::SpellFrom::Anywhere => format!(
            "{}{}",
            trigger_text_one(
                &Trigger::CastsFiltered {
                    whose: *whose,
                    filter: f.clone(),
                    from: antikythera_core::card::SpellFrom::Anywhere,
                },
                next
            ),
            match from {
                antikythera_core::card::SpellFrom::Hand => " from your hand",
                antikythera_core::card::SpellFrom::ManaFromThis => " using mana from this",
                _ => "",
            }
        ),
        Trigger::CastsFiltered {
            whose, filter: f, ..
        } => {
            let mut g = f.clone();
            let t = g.targeting.take();
            // `spell with X cost`, `spell that has adventure`: after the noun.
            let x_cost = std::mem::take(&mut g.status.x_in_cost);
            let adventure = std::mem::take(&mut g.status.adventure);
            // `Equipment spell or spell that targets creature you control`.
            let alt = if g.or.as_ref().is_some_and(|a| a.targeting.is_some()) {
                g.alt_article = false;
                g.or.take()
            } else {
                None
            };
            let alt = alt.map_or(String::new(), |a| {
                format!(
                    " or spell{}",
                    a.targeting
                        .as_deref()
                        .map_or(String::new(), |t| targeting_suffix(t, filter))
                )
            });
            let base = filter(&g);
            // `casts with mana value equal to ... spell` (Chalice of the
            // Void): no noun, any spell, not "permanent".
            let base = match base.strip_prefix("permanent with ") {
                Some(rest)
                    if g.types.is_empty()
                        && g.not_types.is_empty()
                        && g.subtypes.is_empty()
                        && g.any_types.is_empty() =>
                {
                    format!("with {rest}")
                }
                _ => base,
            };
            let mut s = format!(
                "whenever {} {} spell",
                match whose {
                    Who::You => "you cast",
                    Who::Opponents => "an opponent casts",
                    Who::Any => "a player casts",
                },
                if base.is_empty() { "a" } else { &base }
            );
            if x_cost {
                s.push_str(" with X cost");
            }
            if adventure {
                s.push_str(" that has adventure");
            }
            if let Some(t) = t {
                s.push_str(&targeting_suffix(&t, filter));
            }
            s.push_str(&alt);
            s
        }
        Trigger::Cycles {
            this,
            another,
            or_discard,
        } => cycles_text(*this, *another, *or_discard),
        Trigger::CastThis { or_cycle: false } => "when you cast this".to_string(),
        Trigger::Sacrifices(f) => format!("whenever you sacrifice {}", filter(f)),
        Trigger::CastThis { or_cycle: true } => "when you cast or cycle this".to_string(),
        Trigger::CastsNth { whose, nth } => format!("whenever {}", spell_ordinal(*nth, *whose)),
        Trigger::Either(a, b) => format!("{} and {}", trigger_text(a, next), trigger_text(b, next)),
        Trigger::EitherOr(a, b) => format!("{} or {}", trigger_text(a, next), trigger_text(b, next)),
        Trigger::Or {
            first,
            second,
            whenever,
        } if !matches!(**first, Trigger::Enters(crate::ast::TriggerObj::This)) => {
            let a = trigger_text(first, next);
            let b = trigger_text(second, next);
            crate::render::or_shared(&a, &b, *whenever)
        }
        Trigger::Or { second, .. } if **second == Trigger::HauntedDies => {
            "when this enters or haunted dies".to_string()
        }
        Trigger::Or {
            second, whenever, ..
        } => {
            let b = trigger_text(second, next);
            let verb = b.split_once("this ").map_or(b.as_str(), |(_, v)| v);
            format!(
                "{} this enters or {verb}",
                if *whenever { "whenever" } else { "when" }
            )
        }
        Trigger::Draws {
            enchanted: true, ..
        } => "whenever enchanted opponent draws a card".to_string(),
        Trigger::Draws {
            whose,
            except_first,
            only_first,
            ..
        } => format!(
            "whenever {} a card{}{}",
            draws_words(*whose),
            if *except_first {
                " except first in draw step"
            } else {
                ""
            },
            if *only_first { " first in draw step" } else { "" }
        ),
        Trigger::DiscardsThis => "when you discard this".to_string(),
        Trigger::DiscardedByOpponent => {
            "when a spell or ability an opponent controls causes you to discard this".to_string()
        }
        Trigger::Discards { whose, filter: f } => format!(
            "whenever {} {}",
            discards_words(*whose),
            if *f == Filter::default() {
                "a card".to_string()
            } else {
                format!("{} card", filter(f))
            }
        ),
        Trigger::LeavesGraveyard(f) => format!(
            "whenever one or more {}cards leave your graveyard",
            if *f == Filter::default() {
                String::new()
            } else {
                format!("{} ", filter(f))
            }
        ),
        // "Whenever a card is put into your graveyard from anywhere"
        // (Energy Field): no filter is `a card`, not `permanent card`.
        Trigger::PutIntoGraveyard(f) if *f == Filter::default() => {
            "whenever a card is put into your graveyard from anywhere".to_string()
        }
        Trigger::PutIntoGraveyard(f) => format!(
            "whenever {} card is put into your graveyard from anywhere",
            card_filter_words(f)
        ),
        Trigger::EntersFromGraveyard(f) => {
            format!("whenever {} enters from your graveyard", filter(f))
        }
        Trigger::EntersFrom { obj, zone, yours } => format!(
            "whenever {} enters from {}",
            trigger_obj(obj),
            match (zone, yours) {
                (antikythera_core::state::Zone::Exile, _) => "exile",
                (antikythera_core::state::Zone::Hand, _) => "your hand",
                (_, true) => "your graveyard",
                _ => "graveyard",
            }
        ),
        Trigger::PutIntoGraveyardFromBattlefield(f) if f.status.not_own => {
            let mut f = f.clone();
            f.status.not_own = false;
            format!(
                "whenever {} is put into an opponent's graveyard from battlefield",
                filter(&f)
            )
        }
        Trigger::PutIntoGraveyardFromBattlefield(f) => format!(
            "whenever {} is put into your graveyard from battlefield",
            filter(f)
        ),
        Trigger::Expends(n) => format!("whenever you expend {n}"),
        Trigger::CollectsEvidence => "whenever you collect evidence".to_string(),
        Trigger::ManifestsDread => "whenever you manifest dread".to_string(),
        Trigger::GivesGift => "whenever you give a gift".to_string(),
        Trigger::Discovers => "whenever you discover".to_string(),
        Trigger::SolvesCase => "whenever you solve a Case".to_string(),
        Trigger::Forages => "whenever you forage".to_string(),
        Trigger::FacesDilemma => "whenever you face a dilemma".to_string(),
        Trigger::Searches { whose } => searches_words(*whose).to_string(),
        Trigger::PlaysLand {
            play_card: true, ..
        } => "whenever you play a card".to_string(),
        Trigger::PlaysLand {
            whose,
            from,
            or_cast,
            ..
        } => plays_land_words(*whose, *from, *or_cast),
        Trigger::PlayerDealtDamage { passive: true, .. } => {
            "whenever combat damage is dealt to you".to_string()
        }
        Trigger::PlayerDealtDamage {
            enchanted, combat, ..
        } => player_dealt_damage_words(*enchanted, *combat).to_string(),
        Trigger::CastsNotOwned { whose: Who::Any } => {
            "whenever a player casts a spell they don't own".to_string()
        }
        Trigger::CastsNotOwned { .. } => "whenever you cast a spell you don't own".to_string(),
        Trigger::UntapsDuringUntapStep => {
            "whenever you untap one or more permanents during your untap step".to_string()
        }
        Trigger::CreaturesDealCombatDamage(f) => format!(
            "whenever one or more {} deal combat damage to a player",
            filter(f)
        ),
        Trigger::CreaturesDealDamage(f) => {
            format!("whenever one or more {} deal damage to a player", filter(f))
        }
        Trigger::NoncombatDamageEqualToughness => {
            "whenever a source you control deals noncombat damage to a creature equal to toughness"
                .to_string()
        }
        Trigger::SingleTargetSpellDamage => "whenever instant or sorcery spell you control that targets only a single creature deals damage to that creature".to_string(),
        Trigger::OpponentsCreaturesExcessNoncombat => {
            "whenever one or more creature your opponents control are dealt excess noncombat damage"
                .to_string()
        }
        Trigger::OpponentsDealtCombatDamage { your_turn } => format!(
            "whenever one or more opponents are dealt combat damage{}",
            if *your_turn { " during your turn" } else { "" }
        ),
        Trigger::NoncombatDamageToOpponent { yours, batch } => match (yours, batch) {
            (true, _) => {
                "whenever a source you control deals noncombat damage to an opponent".to_string()
            }
            (false, false) => "whenever an opponent is dealt noncombat damage".to_string(),
            (false, true) => {
                "whenever one or more opponents are dealt noncombat damage".to_string()
            }
        },
        Trigger::OpponentDealtDamage => "whenever an opponent is dealt damage".to_string(),
        Trigger::CommitsCrime { your_turn } => format!(
            "whenever you commit a crime{}",
            if *your_turn { " during your turn" } else { "" }
        ),
        Trigger::YouTurnFaceUp => "whenever you turn a permanent face up".to_string(),
        Trigger::OpponentGainsControl => {
            "whenever an opponent gains control of a permanent from you".to_string()
        }
        Trigger::LosesControl(o) => format!("when you lose control of {}", trigger_obj(o)),
        Trigger::DiscardsBatch { whose } => {
            format!("whenever {} one or more cards", discards_words(*whose))
        }
        Trigger::SacrificesBatch(f) => format!("whenever you sacrifice one or more {}", filter(f)),
        Trigger::AttacksWithOthers {
            filter: f,
            another: true,
            ..
        } => format!("whenever you attack with this and another {}", filter(f)),
        Trigger::AttacksWithOthers { filter: f, min, .. } => {
            format!("whenever this and at least {min} other {} attack", filter(f))
        }
        Trigger::AttacksWithFilter {
            filter: f,
            player,
            min,
            planeswalkers,
        } => format!(
            "whenever you attack{} with {} {}",
            match (*player, *planeswalkers) {
                (true, true) => " a player or planeswalker",
                (true, false) => " a player",
                _ => "",
            },
            if *min > 1 {
                format!("{min} or more")
            } else {
                "one or more".to_string()
            },
            filter(f)
        ),
        Trigger::PlayersAttacked { whose, each } => {
            crate::format::players_attacked_words(*whose, *each).to_string()
        }
        Trigger::GainsOrLosesLife { your_turn } => format!(
            "whenever you gain or lose life{}",
            if *your_turn { " during your turn" } else { "" }
        ),
        Trigger::ScriesOrSurveils => "whenever you scry or surveil".to_string(),
        Trigger::Scries => "whenever you scry".to_string(),
        Trigger::Acts { action, whose } => acts_words(*action, *whose, false),
        Trigger::SourceDealsDamage {
            from,
            source,
            to,
            combat,
            one_of,
        } => {
            let subject = if *source {
                source_words(from, "this")
            } else {
                trigger_obj(&TriggerObj::Filter(from.clone()))
            };
            let to = if *one_of {
                "one of your opponents".to_string()
            } else {
                damage_victim_words(*to, "this")
            };
            format!(
                "whenever {subject} deals {}damage{}{to}",
                if *combat { "combat " } else { "" },
                if to.is_empty() { "" } else { " to " }
            )
        }
        Trigger::PermanentTransforms { what, into } => format!(
            "whenever {} transforms{}",
            trigger_obj(what),
            into.as_ref()
                .map(|f| format!(" into {}", filter(f)))
                .unwrap_or_default()
        ),
        Trigger::CountersSpell { whose } => format!(
            "whenever a spell or ability {}counters a spell",
            match whose {
                Who::You => "you control ",
                Who::Opponents => "an opponent controls ",
                Who::Any => "",
            }
        ),
        Trigger::YouTargeted { whose, spells } => format!(
            "whenever you become targeted by{}{}",
            if *whose == Who::Opponents {
                " opponent"
            } else {
                ""
            },
            if *spells { " spell" } else { "" }
        ),
        Trigger::YouOrYoursTargeted {
            whose,
            and_or,
            another,
        } => format!(
            "whenever you {}{} permanent you control becomes targeted by{}",
            if *and_or { "andor" } else { "or" },
            if *another { " another" } else { "" },
            if *whose == Who::Opponents {
                " opponent"
            } else {
                ""
            }
        ),
        Trigger::ThisToHandFromGraveyard => {
            "when this is put into your hand from your graveyard".to_string()
        }
        Trigger::ThisToGraveyardFrom { named, .. } => format!(
            "when this is put into your graveyard from your library{}",
            if *named { " named" } else { "" }
        ),
        Trigger::PutIntoGraveyardFrom {
            filter: f,
            whose,
            from,
        } => graveyard_from_words(f, *whose, *from, false, &card_words(f)),
        Trigger::ThisAttachment { attached: true } => {
            "whenever this becomes attached to creature".to_string()
        }
        Trigger::ThisAttachment { attached: false } => {
            "whenever this becomes unattached from permanent".to_string()
        }
        Trigger::AttacksYou { obj, planeswalkers } => format!(
            "whenever {} attacks you{}",
            trigger_obj(obj),
            if *planeswalkers {
                " or a planeswalker you control"
            } else {
                ""
            }
        ),
        Trigger::Explores(o, land) => format!(
            "whenever {} explores{}",
            trigger_obj(o),
            match land {
                Some(true) => " land card",
                Some(false) => " nonland card",
                None => "",
            }
        ),
        Trigger::Crews(o) => format!("whenever {} crews a Vehicle", trigger_obj(o)),
        Trigger::CrewsOrSaddles(o) => {
            format!(
                "whenever {} saddles a Mount or crews a Vehicle",
                trigger_obj(o)
            )
        }
        Trigger::BecomesSaddled(o) => format!(
            "whenever {} becomes saddled first time each turn",
            trigger_obj(o)
        ),
        Trigger::YouTap(f) => format!("whenever you tap {}", filter(f)),
        Trigger::ActivatesOf {
            whose,
            sub,
            loyalty,
            planeswalker,
        } => format!(
            "whenever {}",
            activates_of_words(*whose, sub, *loyalty, *planeswalker)
        ),
        Trigger::Activates { whose, kind } => {
            format!("whenever {}", activates_words(*whose, *kind))
        }
        Trigger::Transforms => "whenever this transforms".to_string(),
        Trigger::AttackTriggersAbility => {
            "whenever creature you control attacking triggers its ability".to_string()
        }
        Trigger::ChosenLeaves => "when the chosen creature leaves the battlefield".to_string(),
        Trigger::EntersBatch(f) if f.or.as_deref() == Some(&crate::ast::Filter::this()) => {
            let mut main = f.clone();
            main.or = None;
            format!("whenever this or one or more {} enter", filter(&main))
        }
        Trigger::EntersBatch(f) => format!("whenever one or more {} enter", filter(f)),
        Trigger::LeavesBatch { filter: f, dies } => format!(
            "whenever one or more {} {}",
            filter(f),
            if *dies {
                "die"
            } else {
                "leave the battlefield"
            }
        ),
    }
}

#[allow(clippy::too_many_lines)] // one branch per cost part
fn cost_text(c: &Cost) -> String {
    let default_order = [
        CostItem::Mana,
        CostItem::Tap,
        CostItem::Untap,
        CostItem::Sacrifice,
        CostItem::Discard,
        CostItem::Life,
        CostItem::ExileCards,
        CostItem::Blight,
        CostItem::Evidence,
        CostItem::Forage,
        CostItem::Process,
        CostItem::Mill,
        CostItem::SacAlso,
    ];
    let order: &[CostItem] = if c.order.is_empty() {
        &default_order
    } else {
        &c.order
    };
    let mut parts = Vec::new();
    for item in order {
        // `sacrifice Swamp plus Forest`.
        if *item == CostItem::Sacrifice && !c.sac_also.is_empty() && !c.sac_also_part {
            // The sacrifice part alone (no restrictions or other parts).
            let one = Cost {
                sacrifice: c.sacrifice.clone(),
                chosen: c.chosen,
                count: c.count,
                different_names: c.different_names,
                sacrifice_any: c.sacrifice_any,
                order: vec![CostItem::Sacrifice],
                ..Cost::default()
            };
            let mut s = cost_text(&one);
            for f in &c.sac_also {
                s.push_str(" plus ");
                s.push_str(&filter(f));
            }
            parts.push(s);
            continue;
        }
        match item {
            CostItem::ExileTop => parts.push(format!(
                "exile top {} card{} of library",
                c.exile_top,
                if c.exile_top == 1 { "" } else { "s" }
            )),
            CostItem::HandToTop => parts.push("put 1 card from hand on top of library".to_string()),
            CostItem::BottomThis => parts.push("put this on bottom of library".to_string()),
            CostItem::Mill => {
                if c.mill > 0 {
                    parts.push(format!(
                        "mill {} card{}",
                        c.mill,
                        if c.mill == 1 { "" } else { "s" }
                    ));
                }
            }
            CostItem::SacAlso => {
                if c.sac_also_part {
                    for f in &c.sac_also {
                        if *f == Filter::this() {
                            parts.push("sacrifice this".to_string());
                        } else {
                            parts.push(format!("sacrifice {}", filter(f)));
                        }
                    }
                }
            }
            CostItem::Mana => {
                let mana = c.mana.to_string();
                if c.waterbend {
                    parts.push(format!("waterbend {mana}"));
                } else if !mana.is_empty() {
                    parts.push(mana);
                }
            }
            CostItem::Untap => {
                if c.untap {
                    parts.push("{Q}".to_string());
                }
            }
            CostItem::Tap => {
                if c.tap {
                    parts.push("{T}".to_string());
                }
            }
            CostItem::Sacrifice => match &c.sacrifice {
                Some(SacCost::Filter(f)) if c.sacrifice_any == 5 => parts.push(format!(
                    "exile one or more {} with total mana value x",
                    filter(f)
                )),
                Some(SacCost::Filter(f)) if c.sacrifice_any > 0 => parts.push(format!(
                    "{}{} {} {}",
                    if c.sacrifice_any == 2 { "may " } else { "" },
                    if c.chosen == antikythera_core::card::ChosenCost::Tap {
                        "tap"
                    } else {
                        "sacrifice"
                    },
                    match c.sacrifice_any {
                        3 => "X",
                        4 => "one or more",
                        _ => "any number",
                    },
                    filter(f)
                )),
                Some(SacCost::This) => parts.push("sacrifice this".to_string()),
                Some(SacCost::Granter) => parts.push(
                    match c.chosen {
                        antikythera_core::card::ChosenCost::Tap => "tap granter",
                        antikythera_core::card::ChosenCost::Unattach => "unattach granter",
                        antikythera_core::card::ChosenCost::Exile => "exile granter",
                        _ => "sacrifice granter",
                    }
                    .to_string(),
                ),
                Some(SacCost::Filter(f)) => parts.push(format!(
                    "{} {}{}",
                    match c.chosen {
                        antikythera_core::card::ChosenCost::Sacrifice => "sacrifice",
                        antikythera_core::card::ChosenCost::Return => "return",
                        antikythera_core::card::ChosenCost::Tap => "tap",
                        antikythera_core::card::ChosenCost::Unattach => "unattach",
                        antikythera_core::card::ChosenCost::Untap => "untap",
                        antikythera_core::card::ChosenCost::Exile => "exile",
                    },
                    if c.count > 0 {
                        format!("{} ", c.count)
                    } else {
                        String::new()
                    },
                    if c.different_names {
                        format!("differently named {}", filter(f))
                    } else {
                        filter(f)
                    }
                )),
                None => {}
            },
            CostItem::RemoveCounters if c.remove_among.is_some() => {
                if let (Some((k, n)), Some(f)) = (c.remove_counters, &c.remove_among) {
                    if c.remove_from_one {
                        parts.push(format!("remove 1 counter from a {}", filter(f)));
                    } else if c.remove_one_or_more {
                        let what = counter(k, Num::X);
                        parts.push(format!(
                            "remove one or more {what} from among {}",
                            filter(f)
                        ));
                    } else if c.remove_x {
                        let what = counter(k, Num::X);
                        parts.push(format!("remove X {what} from among {}", filter(f)));
                    } else {
                        let what = counter(k, Num::N(n));
                        parts.push(format!("remove {n} {what} from among {}", filter(f)));
                    }
                }
            }
            CostItem::RemoveCounters => {
                if let Some((k, n)) = c.remove_counters {
                    let from = if c.remove_from_creature {
                        "creature you control"
                    } else {
                        "this"
                    };
                    if c.remove_all {
                        parts.push(format!("remove all {} from {from}", counter(k, Num::X)));
                    } else if c.remove_any {
                        parts.push(format!(
                            "remove any number {} from {from}",
                            counter(k, Num::X)
                        ));
                    } else if c.remove_one_or_more {
                        parts.push(format!(
                            "remove one or more {} from {from}",
                            counter(k, Num::X)
                        ));
                    } else if c.remove_x {
                        parts.push(format!("remove X {} from {from}", counter(k, Num::X)));
                    } else {
                        parts.push(format!("remove {n} {} from {from}", counter(k, Num::N(n))));
                    }
                }
            }
            CostItem::PutCounters => {
                if let Some((k, n)) = c.put_counters {
                    parts.push(format!("put {n} {} on this", counter(k, Num::N(n))));
                }
            }
            CostItem::Exile => {
                if c.bottom_self {
                    parts.push("put this from graveyard on bottom of library".to_string());
                } else if c.exile_self {
                    parts.push("exile this from graveyard".to_string());
                } else if c.exile_hand {
                    parts.push("exile this from hand".to_string());
                } else if c.exile_this {
                    parts.push("exile this".to_string());
                }
            }
            CostItem::ExileCards => {
                if let Some(g) = &c.exile_cards
                    && let Some(k) = g.pips
                {
                    let what = g.filter.as_ref().map_or(String::new(), |f| filter(f) + " ");
                    parts.push(format!(
                        "exile any number {what}cards from graveyard with {k} symbols"
                    ));
                } else if let Some(g) = &c.exile_cards {
                    let n = if g.x {
                        "X ".to_string()
                    } else if g.n > 1 {
                        format!("{} ", g.n)
                    } else {
                        String::new()
                    };
                    let what = g.filter.as_ref().map_or(String::new(), |f| filter(f) + " ");
                    let cards = if g.x || g.n > 1 { "cards" } else { "card" };
                    let top = if g.top { "top " } else { "" };
                    let this = if c.exile_this_joined { " and this" } else { "" };
                    let own = if c.exile_self_joined { "this and " } else { "" };
                    parts.push(format!(
                        "exile {own}{top}{n}{what}{cards} from graveyard{this}"
                    ));
                }
            }
            CostItem::FromGraveyard => parts.push("from graveyard".to_string()),
            CostItem::FromExile => parts.push("from exile".to_string()),
            CostItem::Discard if c.discard_exile => {
                let what = c
                    .discard_filter
                    .as_ref()
                    .map_or(String::new(), |f| filter(f) + " ");
                let n = if c.discard > 1 {
                    format!("{} ", c.discard)
                } else {
                    String::new()
                };
                let cards = if c.discard > 1 { "cards" } else { "card" };
                parts.push(format!("exile {n}{what}{cards} from hand"));
            }
            CostItem::Discard => {
                if c.discard_self {
                    parts.push("discard this".to_string());
                } else if c.discard_x {
                    let what = c
                        .discard_filter
                        .as_ref()
                        .map_or(String::new(), |f| filter(f) + " ");
                    parts.push(format!("discard X {what}cards"));
                } else if let Some(f) = &c.discard_filter {
                    // `discard legendary card with same name as legendary
                    // permanent you control`: the name after the noun.
                    let mut g = f.clone();
                    let like = g.name_like.take();
                    parts.push(format!(
                        "discard {} card{}",
                        filter(&g),
                        like.map_or_else(String::new, |l| format!(
                            " with same name as {}",
                            filter(&l)
                        ))
                    ));
                } else if c.discard > 0 {
                    parts.push(format!(
                        "discard {} {}{}",
                        c.discard,
                        if c.discard == 1 { "card" } else { "cards" },
                        if c.discard_random { " at random" } else { "" }
                    ));
                }
            }
            CostItem::Life => {
                if c.half_life {
                    parts.push("pay half life".to_string());
                } else if c.life_x {
                    parts.push("pay x life".to_string());
                } else if c.life > 0 {
                    parts.push(format!("pay {} life", c.life));
                }
            }
            CostItem::Exert => parts.push("exert this".to_string()),
            CostItem::Process => {
                if c.process > 0 {
                    parts.push(format!(
                        "put {} card{} an opponent owns from exile into graveyard",
                        c.process,
                        if c.process == 1 { "" } else { "s" }
                    ));
                }
            }
            CostItem::DiscardHand => parts.push("discard hand".to_string()),
            CostItem::RevealHand => parts.push("reveal hand".to_string()),
            CostItem::RevealChosen => parts.push("reveal chosen type".to_string()),
            CostItem::RevealThis => parts.push("reveal this".to_string()),
            CostItem::RevealThisCard => parts.push("reveal this card".to_string()),
            CostItem::Energy => parts.push(format!("pay {} energy", c.energy)),
            CostItem::Blight => {
                if c.blight > 0 && c.blight_put {
                    parts.push(format!(
                        "put {} -1/-1 counter{} on creature you control",
                        c.blight,
                        if c.blight == 1 { "" } else { "s" }
                    ));
                } else if c.blight_x {
                    parts.push("blight X".to_string());
                } else if c.blight > 0 {
                    parts.push(format!("blight {}", c.blight));
                }
            }
            CostItem::Behold => {
                if let Some(b) = &c.behold {
                    let mut s = String::new();
                    if b.optional {
                        s.push_str("may ");
                    }
                    if b.choose && b.warped {
                        let _ = write!(s, "choose or warped exiled {}", filter(&b.filter));
                        parts.push(s);
                        continue;
                    }
                    if b.choose {
                        let _ = write!(s, "choose or reveal {}", filter(&b.filter));
                        parts.push(s);
                        continue;
                    }
                    if b.reveal && b.x {
                        let _ = write!(s, "reveal X {} cards", filter(&b.filter));
                        parts.push(s);
                        continue;
                    }
                    if b.reveal {
                        let _ = write!(s, "reveal {} card", filter(&b.filter));
                        if b.in_hand {
                            s.push_str(" in hand");
                        }
                        parts.push(s);
                        continue;
                    }
                    s.push_str("behold ");
                    if b.exile {
                        s.push_str("and exile ");
                    }
                    if b.n != 1 {
                        let _ = write!(s, "{} ", b.n);
                    }
                    s.push_str(&filter(&b.filter));
                    parts.push(s);
                }
            }
            CostItem::Evidence => {
                if c.evidence == antikythera_core::card::EVIDENCE_TARGETS {
                    parts.push("collect evidence X targets".to_string());
                } else if c.evidence > 0 {
                    parts.push(format!("collect evidence {}", c.evidence));
                }
            }
            CostItem::Forage => {
                if c.forage {
                    parts.push("forage".to_string());
                }
            }
        }
    }
    if c.uncopyable {
        parts.push("uncopyable".to_string());
    }
    if c.x_not_zero {
        parts.push("x can't be 0".to_string());
    }
    if c.convoke {
        parts.push("convoke".to_string());
    }
    if c.restrict.is_empty() {
        if c.sorcery && c.loyalty.is_none() {
            push_sorcery(&mut parts);
        }
        if c.per_turn == 1 {
            parts.push("once".to_string());
        }
    }
    for r in &c.restrict {
        match r {
            Restrict::Sorcery => push_sorcery(&mut parts),
            Restrict::Once => parts.push("once".to_string()),
            Restrict::OnceEver => parts.push("once ever".to_string()),
            Restrict::Cond(i) => parts.push(match &c.conditions[*i] {
                StaticCond::DuringYourTurn => "during your turn".to_string(),
                d @ StaticCond::During(_) => static_cond(d),
                d => format!("if {}", static_cond(d)),
            }),
        }
    }
    if c.per_turn > 1 {
        parts.push(format!("{} times per turn", c.per_turn));
    }
    match c.activators {
        Some(Who::Any) => parts.push("any player".to_string()),
        Some(Who::Opponents) => parts.push("opponents only".to_string()),
        _ => {}
    }
    match c.reduce.as_deref() {
        Some((by, crate::ast::ReduceBy::Each(e))) => {
            parts.push(format!("reduced {by} each {}", count_expr_text(e)));
        }
        Some((by, crate::ast::ReduceBy::Where(e))) => {
            parts.push(format!("reduced {by} where {}", count_expr_text(e)));
        }
        Some((by, crate::ast::ReduceBy::Targets(fl))) => {
            parts.push(format!("reduced {by} if targets {}", filter(fl)));
        }
        Some((by, crate::ast::ReduceBy::If(StaticCond::DuringYourTurn))) => {
            parts.push(format!("reduced {by} during your turn"));
        }
        Some((by, crate::ast::ReduceBy::If(d))) => {
            parts.push(format!("reduced {by} if {}", static_cond(d)));
        }
        Some((by, crate::ast::ReduceBy::PerTarget(antikythera_core::card::PerTarget::Colors))) => {
            parts.push(format!("reduced {by} each color of target"));
        }
        Some((
            by,
            crate::ast::ReduceBy::PerTarget(antikythera_core::card::PerTarget::Counters(k)),
        )) => {
            parts.push(format!("reduced {by} each {} counter on target", k.name()));
        }
        None => {}
    }
    if parts.is_empty() {
        "none".to_string()
    } else {
        parts.join(", ")
    }
}

/// Writes the `sorcery` timing word of a cost. After a cost that ends in a
/// filter ("sacrifice 3 other creature") the parser would read `, sorcery`
/// as one more card type of that filter, so it goes after the last part
/// that doesn't ("{T}, sorcery, sacrifice 2 artifact token, exile ...",
/// Tawnos, Solemn Survivor).
fn push_sorcery(parts: &mut Vec<String>) {
    let after_filter = |l: &String| {
        [
            "sacrifice ",
            "discard ",
            "exile ",
            "tap ",
            "return ",
            "reveal ",
        ]
        .iter()
        .any(|w| l.starts_with(w))
            && !l.ends_with(" this")
    };
    let at = parts
        .iter()
        .rposition(|l| !after_filter(l))
        .map_or(0, |i| i + 1);
    parts.insert(at, "sorcery".to_string());
}

/// An ability granted by another, on one line.
fn nested(a: &Ability, groups: &[Filter]) -> String {
    let mut s = String::new();
    ability(&mut s, a, "", groups);
    s.trim().replace('\n', " ")
}

#[allow(clippy::too_many_lines)] // one arm per modification
fn modification(m: &Mod) -> String {
    match m {
        Mod::AddAbility(_) => unreachable!("formatted with its groups"),
        Mod::AddTypes(ts) => format!(
            "add type {}",
            ts.iter()
                .map(|t| format!("{t:?}").to_lowercase())
                .collect::<Vec<_>>()
                .join(" ")
        ),
        Mod::NotLegendary => "isnt legendary".to_string(),
        Mod::RemoveTypes(ts) => format!(
            "isnt {}",
            ts.iter()
                .map(|t| format!("{t:?}").to_lowercase())
                .collect::<Vec<_>>()
                .join(" ")
        ),
        Mod::SetTypes(ts) => format!(
            "set type {}",
            ts.iter()
                .map(|t| format!("{t:?}").to_lowercase())
                .collect::<Vec<_>>()
                .join(" ")
        ),
        Mod::AddLandType(c) => format!("add land {}", basic_land_name(*c)),
        Mod::SetLandType(c) => format!("set land {}", basic_land_name(*c)),
        Mod::SetLandTypes(cs) => format!(
            "set land {}",
            cs.iter()
                .map(|c| basic_land_name(*c))
                .collect::<Vec<_>>()
                .join(" ")
        ),
        Mod::ChosenLandType => "set land chosen".to_string(),
        Mod::AddChosenType { creature: false } => "add chosen type".to_string(),
        Mod::AddChosenType { creature: true } => "add chosen creature type".to_string(),
        Mod::AddSubtype(s) => format!("add subtype {s}"),
        Mod::SetName(n) => format!("named \"{n}\""),
        Mod::AddSupertype(s) => format!(
            "add supertype {}",
            match s {
                Supertype::Basic => "basic",
                Supertype::Legendary => "legendary",
                Supertype::Snow => "snow",
                Supertype::World => "world",
            }
        ),
        Mod::SetSubtype(s) => format!("set subtype {s}"),
        Mod::AddAllLandTypes => "add land all".to_string(),
        Mod::Control => "control".to_string(),
        Mod::AddColors(cs) => format!(
            "add color {}",
            cs.iter()
                .map(|c| color_name(*c))
                .collect::<Vec<_>>()
                .join(" ")
        ),
        Mod::SetColors(cs) if cs.is_empty() => "set colorless".to_string(),
        Mod::SetColors(cs) => format!(
            "set color {}",
            cs.iter()
                .map(|c| color_name(*c))
                .collect::<Vec<_>>()
                .join(" ")
        ),
        Mod::AddKeywords(ks) => format!("has {}", keywords(ks)),
        Mod::LosesKeywords(ks) => format!("loses {}", keywords(ks)),
        Mod::CantHaveKeywords(ks) => format!("cant have {}", keywords(ks)),
        Mod::RemoveAllAbilities => "loses all abilities".to_string(),
        Mod::RemoveAllButManaAbilities => "loses all abilities except mana abilities".to_string(),
        Mod::Goaded => "goaded".to_string(),
        Mod::OffBattlefieldToo => "same off battlefield".to_string(),
        Mod::AllCreatureTypes { every: true } => "add subtype every".to_string(),
        Mod::AllCreatureTypes { every: false } => "add subtype all".to_string(),
        Mod::NoCreatureTypes => "loses all creature types".to_string(),
        Mod::NoLandTypes => "loses all land types".to_string(),
        Mod::SetPt {
            power: PtValue::Fixed(p),
            toughness: PtValue::Fixed(t),
        } => format!("base {p}/{t}"),
        Mod::SetPt {
            power: PtValue::Unchanged,
            toughness: PtValue::Fixed(t),
        } => format!("base toughness {t}"),
        Mod::SetPt {
            power: PtValue::Fixed(p),
            toughness: PtValue::Unchanged,
        } => format!("base power {p}"),
        Mod::SetPt { .. } => "base mv".to_string(),
        Mod::ModifyPt { power, toughness } => format!("{power:+}/{toughness:+}"),
        Mod::ModifyPtAdditional { power, toughness } => {
            format!("additional {power:+}/{toughness:+}")
        }
        Mod::ModifyPtPer {
            power,
            toughness,
            count,
        } => format!("{power:+}/{toughness:+} {}", num(*count)),
        Mod::SwitchPt => "switch pt".to_string(),
        Mod::ChosenColor => "set color chosen".to_string(),
        Mod::ProtectionFromChosen => "has protection from chosen color".to_string(),
        Mod::ProtectionFromChosenQuality => "has protection from chosen quality".to_string(),
        Mod::ProtectionFromColorsYouControl => {
            "has protection from each color among permanent you control".to_string()
        }
        Mod::ActivatedOf {
            from,
            word,
            while_here,
            once,
            except_mana,
        } => {
            use crate::ast::GroupWord;
            let here = if *while_here {
                " as long as on battlefield"
            } else {
                ""
            };
            if matches!(from, crate::ast::CountExpr::LastChosen) {
                return "has all activated and triggered abilities of the last chosen card"
                    .to_string();
            }
            let word = match word {
                GroupWord::The if matches!(from, crate::ast::CountExpr::LibraryTop) => {
                    return format!("has all activated abilities{here} of that card");
                }
                GroupWord::The => {
                    return format!("has all activated abilities{here} of the exiled card");
                }
                GroupWord::Crafted => {
                    return format!(
                        "has each activated ability of exiled cards used to craft{}",
                        if *once { " once each turn" } else { "" }
                    );
                }
                GroupWord::Bare => "",
                GroupWord::All => "all ",
                GroupWord::Each => "each ",
            };
            format!(
                "has all activated abilities{here} of {word}{}{}",
                count_expr_text(from),
                if *except_mana {
                    " except mana abilities"
                } else {
                    ""
                }
            )
        }
        Mod::CdaColors(cs) => {
            if cs.len() == 5 {
                "cda color all".to_string()
            } else if cs.is_empty() {
                "cda color colorless".to_string()
            } else {
                format!(
                    "cda color {}",
                    cs.iter()
                        .map(|c| color_name(*c))
                        .collect::<Vec<_>>()
                        .join(" ")
                )
            }
        }
        Mod::BaseCount { count, each } => {
            format!(
                "base {} {}",
                if *each { "each" } else { "X" },
                cda_count(count)
            )
        }
        Mod::CdaPt {
            count,
            sets,
            plus_toughness,
            noun,
        } => {
            let c = cda_count(count);
            let what = match sets {
                antikythera_core::card::CdaSets::Both => "pt",
                antikythera_core::card::CdaSets::Power => "power",
                antikythera_core::card::CdaSets::Toughness => "toughness",
            };
            let what = if *noun {
                format!("noun {what}")
            } else {
                what.to_string()
            };
            if *plus_toughness == 0 {
                format!("cda {what} {c}")
            } else {
                format!("cda {what} {c} {plus_toughness:+}")
            }
        }
    }
}

/// Writes `head: body` on one line, or `head {` ... `}` if the effects
/// span paragraphs.
/// `mode`, or `mode "Smash the Chest"` for a named mode.
fn mode_head(m: &crate::ast::Mode) -> String {
    match &m.name {
        Some(n) => format!("mode \"{n}\""),
        None => "mode".to_string(),
    }
}

fn body(
    out: &mut String,
    indent: &str,
    head: &str,
    ss: &[Sentence],
    targets: &[Target],
    groups: &[Filter],
) {
    let mut f = Fmt {
        mentioned: vec![false; targets.len()],
        groups: groups.to_vec(),
    };
    let rows_of = |s: &Sentence| match s.effects.last() {
        Some(Effect::RollDie { rows, .. }) if !rows.is_empty() => Some(rows.clone()),
        _ => None,
    };
    if ss.iter().any(|s| s.para || rows_of(s).is_some()) {
        let _ = writeln!(out, "{indent}{head} {{");
        let mut line: Vec<String> = Vec::new();
        for s in ss {
            if s.para && !line.is_empty() {
                let _ = writeln!(out, "{indent}  {}", line.join("; "));
                line.clear();
            }
            line.push(f.sentence(s, targets));
            // A roll's results table: a `result` line per row (CR 706.3).
            if let Some(rows) = rows_of(s) {
                let _ = writeln!(out, "{indent}  {}", line.join("; "));
                line.clear();
                for row in &rows {
                    let range = match row.hi {
                        Some(hi) if hi == row.lo => format!("{hi}"),
                        Some(hi) => format!("{} to {hi}", row.lo),
                        None => format!("{} or more", row.lo),
                    };
                    let _ = writeln!(
                        out,
                        "{indent}  result {range}: {}",
                        f.line(&row.effects, targets)
                    );
                }
            }
        }
        if !line.is_empty() {
            let _ = writeln!(out, "{indent}  {}", line.join("; "));
        }
        let _ = writeln!(out, "{indent}}}");
    } else {
        let _ = writeln!(out, "{indent}{head}: {}", f.line(ss, targets));
    }
}

/// `top_play_body` of the parser: what follows `play from top [once]` or
/// `play from top this turn`, with a leading space.
fn top_play_body(lands: bool, spells: Option<&Filter>, more: &crate::ast::TopMore) -> String {
    use crate::ast::TopWording;
    let mut s = String::new();
    if more.look {
        s.push_str(" look");
    }
    match more.wording {
        TopWording::Cards => s.push_str(" cards"),
        TopWording::TopCard => s.push_str(" card"),
        TopWording::Split => {
            if lands && more.lands_filtered {
                s.push_str(" filtered");
            }
            if lands {
                s.push_str(" lands");
            }
            if let Some(f) = spells {
                if lands {
                    s.push_str(" and");
                }
                s.push_str(" spells");
                if *f != Filter::default() {
                    let _ = write!(s, " {}", filter(f));
                }
            }
        }
    }
    if more.flash {
        s.push_str(" as though flash");
    }
    if more.life {
        s.push_str(" pay life");
    }
    if more.counter {
        s.push_str(" counter");
    }
    if let Some(c) = &more.cond {
        let _ = write!(s, " as long as {}", static_cond(c));
    }
    s
}

/// The player a `PlayerHand` condition reads.
fn hand_player(w: antikythera_core::card::HandPlayer) -> &'static str {
    match w {
        antikythera_core::card::HandPlayer::That => "that player",
        antikythera_core::card::HandPlayer::Defending => "defending player",
        antikythera_core::card::HandPlayer::Opponent => "opponent",
        antikythera_core::card::HandPlayer::Anyone => "any player",
    }
}

#[allow(clippy::too_many_lines)] // one arm per condition
fn static_cond(c: &StaticCond) -> String {
    match c {
        StaticCond::TopCard(fl) => format!("top card is {}", filter(fl)),
        StaticCond::CountAtLeast(c, n) => format!("count {n} {}", count_expr_text(c)),
        StaticCond::CountBelow(c, n) => format!("count below {n} {}", count_expr_text(c)),
        StaticCond::CardsInGraveyard(n) => format!("{n} cards in your graveyard"),
        StaticCond::CardsInExile(n) => format!("{n} cards in exile"),
        StaticCond::YouHaveCardsInGraveyard(n) => {
            format!("you have {n} cards in your graveyard")
        }
        StaticCond::CardTypesInGraveyard(n) => format!("{n} card types in your graveyard"),
        StaticCond::YouControl {
            filter: fl,
            at_least: 1,
        } => format!("you control {}", filter(fl)),
        StaticCond::TeamControls(fl) => format!("team controls {}", filter(fl)),
        StaticCond::YouControl {
            filter: fl,
            at_least,
        } => format!("you control {at_least} {}", filter(fl)),
        StaticCond::YourTurn | StaticCond::DuringYourTurn => "your turn".to_string(),
        StaticCond::NotYourTurn => "not your turn".to_string(),
        StaticCond::NotTheirTurn => "not their turn".to_string(),
        StaticCond::TheyLostLife => "they lost life this turn".to_string(),
        StaticCond::WonClash => "you won".to_string(),
        StaticCond::ItAttachedTo(fl) => format!("it is attached to {}", filter(fl)),
        StaticCond::YouControlGreaterMv { filter: fl, target } => format!(
            "you control greater mana value than that target {} {}",
            target + 1,
            filter(fl)
        ),
        StaticCond::MostLife => "most life".to_string(),
        StaticCond::TargetMoreHand { .. } => {
            "target opponent more cards in hand than you".to_string()
        }
        StaticCond::TargetLife { life, cmp, .. } => format!(
            "target player life {}",
            match cmp {
                antikythera_core::card::Cmp::Exactly => format!("exactly {life}"),
                antikythera_core::card::Cmp::AtLeast => format!("{life} or more"),
                _ => format!("{life} or less"),
            }
        ),
        StaticCond::AttackerIs { filter: f, you } => {
            format!(
                "attacker {}{}",
                filter(f),
                if *you { " at you" } else { "" }
            )
        }
        StaticCond::CastDuringMain => "cast during main phase".to_string(),
        StaticCond::CastAsNth(n) => format!("cast as spell number {n}"),
        StaticCond::ControlledAsCast(f) => format!("controlled {} as cast", filter(f)),
        StaticCond::Attacking => "attacking".to_string(),
        StaticCond::Enchanted => "enchanted".to_string(),
        StaticCond::Equipped => "equipped".to_string(),
        StaticCond::Monstrous => "monstrous".to_string(),
        StaticCond::Renowned => "renowned".to_string(),
        StaticCond::Suspected(true) => "suspected".to_string(),
        StaticCond::Suspected(false) => "not suspected".to_string(),
        StaticCond::OpponentLifeAtMost(n) => format!("opponent life {n} or less"),
        StaticCond::UnspentMana(n) => format!("{n} unspent mana"),
        StaticCond::MoreLifeThanOpponent => "your life more than opponent".to_string(),
        StaticCond::BasicLandTypes(n) => format!("{n} basic land types"),
        StaticCond::YouDontControl(fl) => format!("you don't control {}", filter(fl)),
        StaticCond::AnyPlayerLifeAtMost(n) => format!("player life {n} or less"),
        StaticCond::OpponentPoison(1) => "opponent poisoned".to_string(),
        StaticCond::OpponentPoisonAtLeast(n) | StaticCond::OpponentPoison(n) => {
            format!("opponent poison {n} or more")
        }
        StaticCond::SourceCountersFewerThan { kind, n } => {
            format!("this has fewer than {n} {} counters", kind.name())
        }
        StaticCond::SourceCountersOneOrMore(kind) => {
            format!("this has one or more {} counters", kind.name())
        }
        StaticCond::SourceHasNoCounters(kind) => {
            format!("this has no {} counters on it", kind.name())
        }
        StaticCond::SourceCounterParity(even) => {
            format!("this has {} counters", if *even { "even" } else { "odd" })
        }
        StaticCond::SourceLacksCounter(kind) => {
            format!("this doesn't have {} counter", kind.name())
        }
        StaticCond::SourceCountersThere { kind, n, named } => format!(
            "there are {n} or more {} counters on this{}",
            kind.name(),
            if *named { " named" } else { "" }
        ),
        StaticCond::SourceCountersBound { kind, n, exact } => format!(
            "this has {} {n} {} counters",
            if *exact { "exactly" } else { "fewer than" },
            kind.name()
        ),
        StaticCond::SourceCounters {
            kind: CounterKind::Any,
            n: 1,
            at_least: true,
        } => "this has some counters".to_string(),
        StaticCond::SourceCounters {
            kind: CounterKind::Any,
            n,
            at_least: true,
        } => format!("this has {n} or more counters"),
        StaticCond::SourceCountersNamed { kind, n, at_least } => {
            if *at_least {
                format!("this has {n} or more {} counters named", kind.name())
            } else if *n > 0 {
                format!("this has {n} or fewer {} counters named", kind.name())
            } else {
                format!("this has no {} counters named", kind.name())
            }
        }
        StaticCond::SourceCounters { kind, n, at_least } => {
            if *at_least {
                format!("this has {n} or more {} counters", kind.name())
            } else if *n > 0 {
                format!("this has {n} or fewer {} counters", kind.name())
            } else {
                format!("this has no {} counters", kind.name())
            }
        }
        StaticCond::DefenderControls {
            filter: fl,
            at_least: 1,
        } => format!("defending player controls {}", filter(fl)),
        StaticCond::DefenderControls {
            filter: fl,
            at_least: 0,
        } => format!("defending player controls no {}", filter(fl)),
        StaticCond::DefenderControls {
            filter: fl,
            at_least,
        } => format!("defending player controls {at_least} {}", filter(fl)),
        StaticCond::YouControlNone(fl) => format!("you control no {}", filter(fl)),
        StaticCond::OpponentsControlNone(fl) => {
            format!("your opponents control no {}", filter(fl))
        }
        StaticCond::PlayerControlsNone(fl) => format!("a player controls no {}", filter(fl)),
        StaticCond::YouControlOneOrMore(fl) => format!("you control 1 or more {}", filter(fl)),
        StaticCond::YouControlAtMost { filter: fl, n } => {
            format!("you control at most {n} {}", filter(fl))
        }
        StaticCond::YouControlAtLeast { filter: fl, n } => {
            format!("you control at least {n} {}", filter(fl))
        }
        StaticCond::YouControlExactly { filter: fl, n } => {
            format!("you control exactly {n} {}", filter(fl))
        }
        StaticCond::PlayerDiscardedThisTurn => "player discarded this turn".to_string(),
        StaticCond::YouControlEach(fs) => format!(
            "you control {}",
            fs.iter().map(filter).collect::<Vec<_>>().join(" and ")
        ),
        StaticCond::OnBattlefield {
            filter: fl,
            at_least: 1,
        } if fl.who == Some(Who::Any) => {
            let mut f = fl.clone();
            f.who = None;
            format!("any player controls {}", filter(&f))
        }
        StaticCond::OnBattlefield {
            filter: fl,
            at_least,
        } if fl.who == Some(Who::Opponents) && fl.your_opponents => {
            let mut f = fl.clone();
            f.who = None;
            f.your_opponents = false;
            format!("your opponents control {at_least} {}", filter(&f))
        }
        StaticCond::OnBattlefield {
            filter: fl,
            at_least: 1,
        } => format!("on battlefield {}", filter(fl)),
        StaticCond::OnBattlefield {
            filter: fl,
            at_least,
        } => format!("on battlefield {at_least} {}", filter(fl)),
        StaticCond::DefenderPoisoned => "defending player poisoned".to_string(),
        StaticCond::OthersInCombat {
            filter: fl,
            also: true,
            block,
            ..
        } => format!(
            "{} also {}",
            filter(fl),
            if *block { "blocks" } else { "attacks" }
        ),
        StaticCond::OthersInCombat {
            at_least, block, ..
        } => format!(
            "at least {at_least} other creatures {}",
            if *block { "block" } else { "attack" }
        ),
        StaticCond::MoreCreaturesThanOpponent { attacking } => format!(
            "you control more creatures than {} player",
            if *attacking { "attacking" } else { "defending" }
        ),
        StaticCond::AttackedThisTurn => "attacked this turn".to_string(),
        StaticCond::UnlockedDoors(n) => format!("{n} unlocked doors"),
        StaticCond::UnlockedDoorNames(n) => format!("{n} unlocked door names"),
        StaticCond::AttackedWith(f) => format!("attacked with {} this turn", filter(f)),
        StaticCond::AttackedThisCombat(fs) => format!(
            "attacked this combat with {}",
            fs.iter().map(filter).collect::<Vec<_>>().join(" and ")
        ),
        StaticCond::EnteredWith {
            filter: f,
            had: false,
        } => {
            format!("entered {} this turn", filter(f))
        }
        StaticCond::EnteredWith {
            filter: f,
            had: true,
        } => {
            format!("had {} enter this turn", filter(f))
        }
        StaticCond::EnteredAtLeast {
            filter: f,
            n,
            had: false,
        } => {
            format!("entered {n} {} this turn", filter(f))
        }
        StaticCond::EnteredAtLeast {
            filter: f,
            n,
            had: true,
        } => {
            format!("had {n} {} enter this turn", filter(f))
        }
        StaticCond::AttackedBattleThisTurn => "attacked a battle this turn".to_string(),
        StaticCond::AttackedLastTurn => "attacked last turn".to_string(),
        StaticCond::CreatureDiedThisTurn => "creature died this turn".to_string(),
        StaticCond::OpponentDamagedThisTurn => "opponent damaged this turn".to_string(),
        StaticCond::OpponentDamageThisTurn(n) => format!("opponent was dealt {n} damage this turn"),
        StaticCond::YouDamageThisTurn(n) => format!("you were dealt {n} damage this turn"),
        StaticCond::PlayerCombatDamageThisTurn(n) => {
            format!("player was dealt {n} combat damage this turn")
        }
        StaticCond::EachHandEmpty => "no cards in any hand".to_string(),
        StaticCond::LibraryAtMost(n) => format!("library {n} or less"),
        StaticCond::OpponentLostLifeThisTurn => "opponent lost life this turn".to_string(),
        StaticCond::OpponentCastThisTurn => "opponent cast spell this turn".to_string(),
        StaticCond::FullParty => "full party".to_string(),
        StaticCond::SharedCreatureType(n) => {
            format!("you control {n} creatures that share creature type")
        }
        StaticCond::OnBattlefieldExactly { filter: f, n } => {
            format!("on battlefield exactly {n} {}", filter(f))
        }
        StaticCond::Was(f) => format!("this was {}", filter(f)),
        StaticCond::OpponentHasMoreBy { what, by } => match what {
            antikythera_core::card::MoreWhat::Creatures => {
                format!("opponent controls {by} more creatures")
            }
            antikythera_core::card::MoreWhat::Life => format!("opponent has {by} more life"),
            antikythera_core::card::MoreWhat::CardsInHand => {
                format!("opponent has {by} more cards in hand")
            }
        },
        StaticCond::MoreThanEach(w) => match w {
            antikythera_core::card::MoreWhat::Creatures => {
                "you control more creatures than each other player"
            }
            antikythera_core::card::MoreWhat::Life => "you have more life than each other player",
            antikythera_core::card::MoreWhat::CardsInHand => {
                "you have more cards in hand than each other player"
            }
        }
        .to_string(),
        StaticCond::OnlyInGraveyard(f) => {
            format!("this is only {} card in your graveyard", filter(f))
        }
        StaticCond::EnchantedOrEquipped => "enchanted or equipped".to_string(),
        StaticCond::YouDefending => "you're defending player".to_string(),
        StaticCond::TargetControllerPoison { n, at_least: 1 } => {
            format!("controller of target {} poisoned", n + 1)
        }
        StaticCond::TargetControllerPoison { n, at_least } => {
            format!("controller of target {} poison {at_least} or more", n + 1)
        }
        StaticCond::PlayedLandThisTurn => "played land this turn".to_string(),
        StaticCond::DamageDealtToItAtLeast(n) => format!("{n} damage dealt to it this turn"),
        StaticCond::RingBearer { this, not } => match (this, not) {
            (false, false) => "you control ring-bearer",
            (false, true) => "you don't control ring-bearer",
            (true, false) => "this is your ring-bearer",
            (true, true) => "this isn't your ring-bearer",
        }
        .to_string(),
        StaticCond::YouHaveLess(w) => match w {
            antikythera_core::card::MoreWhat::Life => "you have less life than opponent",
            antikythera_core::card::MoreWhat::Creatures => {
                "you control fewer creatures than opponent"
            }
            antikythera_core::card::MoreWhat::CardsInHand => {
                "you have fewer cards in hand than opponent"
            }
        }
        .to_string(),
        StaticCond::YourLibraryAtLeast(n) => format!("you have {n} cards in your library"),
        StaticCond::AnyGraveyardAtLeast { n, single: false } => format!("graveyard has {n} cards"),
        StaticCond::AnyGraveyardAtLeast { n, single: true } => {
            format!("{n} cards in single graveyard")
        }
        StaticCond::EachPlayerLifeAtMost(n) => format!("each player life {n} or less"),
        StaticCond::OpponentOwnsCardInExile => "opponent owns card in exile".to_string(),
        StaticCond::GraveyardFewerThan { filter: f, n } => {
            format!("fewer than {n} {} cards in your graveyard", filter(f))
        }
        StaticCond::OpponentDid { what, filter: f, n } => {
            use crate::ast::OppDid;
            let num = if *n == 1 {
                String::new()
            } else {
                format!("{n} ")
            };
            match (what, f) {
                (OppDid::HadEnter, Some(f)) => {
                    format!("opponent had {num}{} enter this turn", filter(f))
                }
                (OppDid::Cast, Some(f)) => format!("opponent cast {} spell this turn", filter(f)),
                (OppDid::GainedLife, _) => "opponent gained life this turn".to_string(),
                (OppDid::Searched, _) => "opponent searched library this turn".to_string(),
                (OppDid::Drew, _) => format!("opponent drew {n} cards this turn"),
                (OppDid::CardsToGraveyard, _) => {
                    format!("opponent had {num}cards put into graveyard this turn")
                }
                (OppDid::HadEnter | OppDid::Cast, None) => unreachable!("with a filter"),
            }
        }
        StaticCond::PermanentLeftThisTurn { controlled: false } => {
            "permanent left this turn".to_string()
        }
        StaticCond::PermanentLeftThisTurn { controlled: true } => {
            "permanent you controlled left this turn".to_string()
        }
        StaticCond::Escaped => unreachable!("only in `escapes with`"),
        StaticCond::Kicked => "kicked".to_string(),
        StaticCond::Bargained => "bargained".to_string(),
        StaticCond::Teamwork => "teamwork".to_string(),
        StaticCond::Beheld => "beheld".to_string(),
        StaticCond::EvidenceCollected => "evidence collected".to_string(),
        StaticCond::AdditionalCostPaid => "additional cost paid".to_string(),
        StaticCond::ManaSpent {
            kind,
            at_least,
            that,
        } => format!(
            "{}{}",
            if *that { "that spell " } else { "" },
            spent_cond(*kind, *at_least)
        ),
        StaticCond::ActivationSpent { kind, n, exactly } => {
            let c = spent_cond(*kind, *n);
            let rest = c.strip_prefix("spent ").unwrap_or(&c);
            if *exactly {
                format!("activation spent exactly {rest}")
            } else {
                format!("activation spent {rest}")
            }
        }
        StaticCond::Saddled => "saddled".to_string(),
        StaticCond::NotSaddled => "not saddled".to_string(),
        StaticCond::NoManaSpent => "no mana spent".to_string(),
        StaticCond::XIs { n, at_least } => {
            format!("x {n} or {}", if *at_least { "more" } else { "less" })
        }
        StaticCond::XIsGreater(n) => format!("x {n} or greater"),
        StaticCond::NotKicked => "not kicked".to_string(),
        StaticCond::ThatKicked => "that spell kicked".to_string(),
        StaticCond::Impending => "impending".to_string(),
        StaticCond::And(a, b) => format!("{} and {}", static_cond(a), static_cond(b)),
        StaticCond::CastBoth(both) => format!(
            "cast both {} spell and {} spell this turn",
            filter(&both.0),
            filter(&both.1)
        ),
        StaticCond::CreaturesDied {
            who: antikythera_core::card::TurnWho::You,
            n,
        } if *n > 1 => format!("{n} creatures died under your control this turn"),
        StaticCond::CreaturesDied {
            who: antikythera_core::card::TurnWho::You,
            ..
        } => "creature died under your control this turn".to_string(),
        StaticCond::CreaturesDied {
            who: antikythera_core::card::TurnWho::Opponent,
            ..
        } => "creature died under opponent's control this turn".to_string(),
        StaticCond::CreaturesDied { n, .. } => format!("{n} creatures died this turn"),
        StaticCond::OpponentMoreLands => "opponent controls more lands".to_string(),
        StaticCond::PlayerHand { who, n, at_most } => format!(
            "{} hand {n} or {}",
            hand_player(*who),
            if *at_most { "less" } else { "more" }
        ),
        StaticCond::PlayerMoreHand(w) => {
            format!("{} more cards in hand than you", hand_player(*w))
        }
        StaticCond::ThatCompared { what, you_more } => that_compared(*what, *you_more),
        StaticCond::ThatFewerLands => "they control fewer lands than you".to_string(),
        StaticCond::EachGreatestPowerYours => {
            "you control each creature on the battlefield with the greatest power".to_string()
        }
        StaticCond::TriggerHadYourAura => "an Aura you controlled was attached to it".to_string(),
        StaticCond::TargetControllerNoOtherCreatures => {
            "that opponent controls no other creatures".to_string()
        }
        StaticCond::ThatOpponentHand(n) => {
            format!("the player is your opponent and has {n} or more cards in hand")
        }
        StaticCond::EachBasicTypeAndColor => {
            "you control land of each basic land type and creature of each color".to_string()
        }
        StaticCond::LibraryEmpty => "library empty".to_string(),
        StaticCond::NoCardsInLibrary => "no cards in library".to_string(),
        StaticCond::OpponentHasMore(w) => match w {
            antikythera_core::card::MoreWhat::Creatures => "opponent controls more creatures",
            antikythera_core::card::MoreWhat::Life => "opponent has more life",
            antikythera_core::card::MoreWhat::CardsInHand => "opponent has more cards in hand",
        }
        .to_string(),
        StaticCond::Void => "void".to_string(),
        StaticCond::NotYourMainPhase => "not your main phase".to_string(),
        StaticCond::NotCastFromHand => "cast from anywhere other than hand".to_string(),
        StaticCond::WasntCastFromHand => "not cast from hand".to_string(),
        StaticCond::WasCast => "you cast it".to_string(),
        StaticCond::FirstSpellThisGame => "first spell this game".to_string(),
        StaticCond::DifferentlyNamedAtLeast(f, n) => {
            format!("you control {n} differently named {}", filter(f))
        }
        StaticCond::XWhereAtLeast(c, n) => {
            format!("x where {} {n} or more", count_expr_text(c))
        }
        StaticCond::XWhereAtLeastLibrary(c) => {
            format!("x where {} at least library", count_expr_text(c))
        }
        StaticCond::NoneCastWithMana => "none of them cast with mana".to_string(),
        StaticCond::CameFrom { zone, wording } => {
            let z = if *zone == antikythera_core::state::Zone::Exile {
                "exile"
            } else {
                "graveyard"
            };
            match wording {
                0 => format!("that creature entered from {z} or you cast it from {z}"),
                1 => format!("they entered or were cast from {z}"),
                3 => {
                    "it entered from your graveyard or you cast it from your graveyard".to_string()
                }
                _ => format!("one or more of them entered from {z} or was cast from {z}"),
            }
        }
        StaticCond::WasCastPassive => "it was cast".to_string(),
        StaticCond::PutAnyCounterThisTurn => "put any counter this turn".to_string(),
        StaticCond::AttackedWithAtLeast(f, n) => {
            format!("attacked with {n} {} this turn", filter(f))
        }
        StaticCond::TotalToughness(n) => format!("total toughness {n} or more"),
        StaticCond::WebSlung(p) => format!(
            "{}web slung",
            match p {
                1 => "he ",
                2 => "she ",
                3 => "they ",
                _ => "",
            }
        ),
        StaticCond::ProwlPaid => "prowl paid".to_string(),
        StaticCond::SpentBoth(a, b) => format!("spent {{{}}}{{{}}}", a.letter(), b.letter()),
        StaticCond::KickedWith(i) => format!(
            "kicked {}",
            match i {
                0 => "first",
                1 => "second",
                _ => "twice",
            }
        ),
        StaticCond::ThatNoneSpent { colored, that } => format!(
            "no {}mana spent {}",
            if *colored { "colored " } else { "" },
            if *that { "that spell" } else { "it" }
        ),
        StaticCond::AltPaid { kind, this } => {
            use antikythera_core::card::PaidCost;
            let w = match kind {
                PaidCost::Surge => "surge paid",
                PaidCost::Spectacle => "spectacle paid",
                PaidCost::Freerunning => "freerunning paid",
                PaidCost::Madness => "madness paid",
                PaidCost::Alternative => "alternative paid",
                PaidCost::Mana => "alt cost paid",
                PaidCost::Foretold => "foretold",
                PaidCost::Escaped => "escaped",
            };
            if *this {
                format!("this {w}")
            } else {
                w.to_string()
            }
        }
        StaticCond::MayhemPaid => "mayhem paid".to_string(),
        StaticCond::SneakPaidThisTurn(p) => format!(
            "{}sneak paid this turn",
            match p {
                1 => "his ",
                2 => "her ",
                3 => "this ",
                _ => "",
            }
        ),
        StaticCond::MoreVotes { word, ties, .. } => {
            format!(
                "more votes for {word}{}",
                if *ties { " or tied" } else { "" }
            )
        }
        StaticCond::SneakPaid(p) => format!(
            "{}sneak paid",
            match p {
                1 => "his ",
                2 => "her ",
                3 => "this ",
                _ => "",
            }
        ),
        StaticCond::LandEnteredThisTurn => "land entered this turn".to_string(),
        StaticCond::ArtifactEnteredThisTurn => "artifact entered this turn".to_string(),
        StaticCond::ThisOrArtifactEnteredThisTurn => {
            "this or another artifact entered this turn".to_string()
        }
        StaticCond::CardsDrawnThisTurn(n) => format!("drew {n} cards this turn"),
        StaticCond::ActivatedThisTurn(n) => format!("activated {n} times this turn"),
        StaticCond::HandExactly(n) => format!("hand exactly {n} your"),
        StaticCond::CardsInHand { n, at_most, your } => {
            let your = if *your { " your" } else { "" };
            format!(
                "hand {n} or {}{your}",
                if *at_most { "less" } else { "more" }
            )
        }
        StaticCond::HandFewerThan(n) => format!("hand fewer than {n}"),
        StaticCond::NoCardInHand(f) => format!("hand has no {} card", filter(f)),
        StaticCond::LifeVsStarting {
            at_least, wording, ..
        } => match wording {
            0 => "life above starting".to_string(),
            1 => "life at least starting".to_string(),
            2 => format!("life {at_least} above starting"),
            3 => format!("life {at_least} more than starting"),
            _ => "life below starting".to_string(),
        },
        StaticCond::YourLifeExactly(n) => format!("your life exactly {n}"),
        StaticCond::LifeAtMostHalfStarting => "life at most half starting".to_string(),
        StaticCond::YourLifeBelow(n) => format!("your life total less than {n}"),
        StaticCond::YourLife { n, at_least, total } => {
            format!(
                "your life {}{n} or {}",
                if *total { "total " } else { "" },
                if *at_least { "more" } else { "less" }
            )
        }
        StaticCond::GraveyardCards {
            filter: fl,
            at_least,
            wording,
        } => {
            use crate::ast::GraveyardWording as W;
            match wording {
                W::ThereAre => format!("{at_least} {} cards in your graveyard", filter(fl)),
                W::AreIn if *fl == Filter::default() => {
                    format!("{at_least} cards are in your graveyard")
                }
                W::AreIn => format!("{at_least} {} cards are in your graveyard", filter(fl)),
                W::YouHave => {
                    format!("you have {at_least} {} cards in your graveyard", filter(fl))
                }
                W::ThereIs => format!("there is {} card in your graveyard", filter(fl)),
                W::Theres => format!("there's {} card in your graveyard", filter(fl)),
                W::IsIn => format!("1 {} card is in your graveyard", filter(fl)),
            }
        }
        StaticCond::Or(a, b) => format!("either {} else {}", static_cond(a), static_cond(b)),
        StaticCond::Not(a) if **a == StaticCond::AttackedThisTurn => {
            "didn't attack this turn".to_string()
        }
        StaticCond::Not(a) if **a == StaticCond::LostLifeThisTurn { gained: false } => {
            "didn't lose life this turn".to_string()
        }
        StaticCond::Not(a)
            if **a
                == (StaticCond::Tally {
                    what: crate::ast::Tally::LoyaltyActivated,
                    n: 1,
                }) =>
        {
            "didn't activate loyalty this turn".to_string()
        }
        StaticCond::Not(a)
            if **a
                == (StaticCond::Tally {
                    what: crate::ast::Tally::PlayedFromExile,
                    n: 1,
                }) =>
        {
            "didn't play from exile this turn".to_string()
        }
        // Only an `otherwise` (`Ability::Static`) writes it.
        StaticCond::Not(a) => static_cond(a),
        StaticCond::ThatPlayer { cond, they } => format!(
            "for {} {}",
            if *they { "them" } else { "that player" },
            match &**cond {
                StaticCond::Not(a) => format!("didn't {}", static_cond(a)),
                c => static_cond(c),
            }
        ),
        StaticCond::FlashPay(n) => format!("pay {{{n}}} more"),
        StaticCond::FlashBehold => "behold cost".to_string(),
        StaticCond::OrIf(a, b) => format!("{} or if {}", static_cond(a), static_cond(b)),
        StaticCond::OpponentGraveyard(n) => format!("opponent graveyard {n} or more"),
        StaticCond::DefenderGraveyard(n) => format!("defending player graveyard {n} or more"),
        StaticCond::ManaValuesInGraveyard(n) => format!("{n} mana values in your graveyard"),
        StaticCond::OpponentControls {
            filter: fl,
            at_least: 1,
        } => format!("opponent controls {}", filter(fl)),
        StaticCond::OpponentControls {
            filter: fl,
            at_least,
        } => format!("opponent controls {at_least} {}", filter(fl)),
        StaticCond::Is(fl) => format!("this is {}", filter(fl)),
        StaticCond::IsNamed(fl) => format!("this named is {}", filter(fl)),
        StaticCond::StillOnBattlefield => "this still on battlefield".to_string(),
        StaticCond::EnteredUnderYourControl => "it entered under your control".to_string(),
        StaticCond::CardIs(fl) => format!("card is {}", filter(fl)),
        StaticCond::TriggerPowerGreater => "that creature power greater than this".to_string(),
        StaticCond::IsNoun(n, fl) => format!(
            "this {} is {}",
            crate::parse::SELF_NOUNS[usize::from(*n)],
            filter(fl)
        ),
        StaticCond::IsntToken => "this isnt token".to_string(),
        StaticCond::Isnt(fl) => format!("this isnt {}", filter(fl)),
        StaticCond::Modified => "modified".to_string(),
        StaticCond::AttackingAlone => "attacking alone".to_string(),
        StaticCond::AttackedOrBlocked => "attacked or blocked this combat".to_string(),
        StaticCond::AttackedTotalPower(n) => format!("attacked total power {n}"),
        StaticCond::Blocked => "blocked".to_string(),
        StaticCond::BeingBlocked => "being blocked".to_string(),
        StaticCond::AttachedIs(fl)
            if *fl
                == (Filter {
                    who: Some(Who::You),
                    ..Default::default()
                }) =>
        {
            "you control attached".to_string()
        }
        StaticCond::AttachedIs(fl) => format!("attached is {}", filter(fl)),
        StaticCond::DrawnThisTurn(n) => format!("drew {n} this turn"),
        StaticCond::DrawnMoreThan(n) => format!("drew more than {n} this turn"),
        StaticCond::CastThisTurn {
            filter: fl,
            at_least,
            other,
        } => {
            let mut s = "cast ".to_string();
            if *at_least != 1 {
                let _ = write!(s, "{at_least} ");
            }
            if *other {
                s.push_str("another ");
            }
            let mut fl = fl.clone();
            let named = fl.named_card.take();
            if fl != Filter::default() {
                s.push_str(&filter(&fl));
                s.push(' ');
            }
            s.push_str("spell ");
            if let Some(n) = named {
                let _ = write!(s, "named \"{n}\" ");
            }
            s.push_str("this turn");
            s
        }
        StaticCond::CastSelfNamedThisGame => "cast another spell named this this game".to_string(),
        StaticCond::CastFrom(z) => match z {
            antikythera_core::state::Zone::Hand => "cast from hand",
            antikythera_core::state::Zone::Graveyard => "cast from graveyard",
            _ => "cast from exile",
        }
        .to_string(),
        StaticCond::GainedLifeThisTurn { or_lost: false } => "gained life this turn".to_string(),
        StaticCond::GainedLifeThisTurn { or_lost: true } => {
            "gained or lost life this turn".to_string()
        }
        StaticCond::LostLifeThisTurn { gained: false } => "lost life this turn".to_string(),
        StaticCond::LostLifeThisTurn { gained: true } => {
            "gained and lost life this turn".to_string()
        }
        StaticCond::DescendedThisTurn => "descended this turn".to_string(),
        StaticCond::PlayedNotFromHandThisTurn => {
            "played or cast not from hand this turn".to_string()
        }
        StaticCond::Tally { what, n } => format!("{n} {}", what.words().join(" ")),
        StaticCond::ACardExiledThisTurn => "a card exiled this turn".to_string(),
        StaticCond::AllFourBent => "all four bent this turn".to_string(),
        StaticCond::SourceHistory { what, not } => {
            use antikythera_core::card::SourceHistory as H;
            let not = if *not { "not " } else { "" };
            match what {
                H::CountersPut { plus: true } => format!("this {not}plus counters put this turn"),
                H::CountersPut { plus: false } => format!("this {not}counters put this turn"),
                H::DealtDamage { combat: true } => format!("this {not}dealt combat damage"),
                H::DealtDamage { combat: false } => format!("this {not}dealt damage"),
                H::EnteredThisTurn => format!("this {not}entered this turn"),
                H::AttackedThisCombat => format!("this {not}attacked this combat"),
                H::DamagedOpponentThisTurn => {
                    format!("this {not}dealt damage to opponent this turn")
                }
                H::AttackedOrBlockedThisTurn => {
                    format!("this {not}attacked or blocked this turn")
                }
                H::AttackedThisTurn => format!("this {not}attacked this turn"),
            }
        }
        StaticCond::EarlyTurn => "early turn".to_string(),
        StaticCond::SourceExiled => "exiled".to_string(),
        StaticCond::SourceSuspended => "suspended".to_string(),
        StaticCond::SourceInGraveyard => "this in graveyard".to_string(),
        StaticCond::SourceOnBattlefield => "this on battlefield".to_string(),
        StaticCond::OpponentNoncombatLastTurn => {
            "opponent dealt noncombat damage last turn".to_string()
        }
        StaticCond::LostLifeLastTurn { opponent: false } => "lost life last turn".to_string(),
        StaticCond::CreatureEnteredLastTurn => "had another creature enter last turn".to_string(),
        StaticCond::LostLifeLastTurn { opponent: true } => {
            "opponent lost life last turn".to_string()
        }
        StaticCond::LifeLostAtLeast { who, n } => format!(
            "{}lost {n} life this turn",
            match who {
                antikythera_core::card::TurnWho::You => "",
                antikythera_core::card::TurnWho::Opponent
                | antikythera_core::card::TurnWho::Opponents => {
                    "opponent "
                }
                antikythera_core::card::TurnWho::Anyone => "player ",
            }
        ),
        StaticCond::SpellNumber(n) => format!("spell number {n} this turn"),
        StaticCond::SurveilledThisTurn => "surveilled this turn".to_string(),
        StaticCond::ScriedOrSurveilledThisTurn => "scried or surveilled this turn".to_string(),
        StaticCond::CreaturesEnteredThisTurn { n, opponent: false } => {
            format!("{n} creatures entered this turn")
        }
        StaticCond::CreaturesEnteredThisTurn { n, opponent: true } => {
            format!("opponent had {n} creatures enter this turn")
        }
        StaticCond::CounterPutThisTurn => "counter put this turn".to_string(),
        StaticCond::FaceDownEnteredThisTurn => "face-down creature entered this turn".to_string(),
        StaticCond::FaceDownPermanentEnteredThisTurn => {
            "face-down permanent entered this turn".to_string()
        }
        StaticCond::TurnedFaceUpThisTurn => "turned face up this turn".to_string(),
        StaticCond::CreatureEnteredThisTurn { other } => format!(
            "{}creature entered this turn",
            if *other { "another " } else { "" }
        ),
        StaticCond::NonlandEnteredThisTurn(n) => format!("{n} nonland entered this turn"),
        StaticCond::PutIntoGraveyardThisTurn(t) => {
            let names: Vec<&str> = t.iter().map(|c| crate::render::type_noun(*c)).collect();
            if names.is_empty() {
                "permanent to graveyard this turn".to_string()
            } else {
                format!("{} to graveyard this turn", names.join(" or "))
            }
        }
        StaticCond::PutIntoYourGraveyardThisTurn(t) => {
            let names: Vec<&str> = t.iter().map(|c| crate::render::type_noun(*c)).collect();
            format!(
                "{} to your graveyard from battlefield this turn",
                names.join(" or ")
            )
        }
        StaticCond::DiscardedThisTurn => "discarded this turn".to_string(),
        StaticCond::Night => "night".to_string(),
        StaticCond::LifeGainedThisTurn(n) => format!("gained {n} life this turn"),
        StaticCond::CrimeThisTurn => "committed crime this turn".to_string(),
        StaticCond::YourMainPhase => "your main phase".to_string(),
        StaticCond::YourCombatPhase => "your combat phase".to_string(),
        StaticCond::FirstCombatPhase => "first combat phase".to_string(),
        StaticCond::FirstEndStep => "first end step".to_string(),
        StaticCond::FirstUpkeep => "first upkeep".to_string(),
        StaticCond::NotBeingDeclaredAttacker => "not being declared attacker".to_string(),
        StaticCond::AttachedInCombatWith(f) => {
            format!("attached blocking or blocked by {}", filter(f))
        }
        StaticCond::SourceDamagedThatPlayer(n) => {
            format!("this dealt {n} or more damage to that player this turn")
        }
        StaticCond::HostCombatDamagedCreature { not } => format!(
            "equipped {}dealt combat damage to creature this turn",
            if *not { "not " } else { "" }
        ),
        StaticCond::PutCounterThisTurn => "put counter this turn".to_string(),
        StaticCond::NthResolution { n, again } => {
            format!("resolution {n}{}", if *again { " again" } else { "" })
        }
        StaticCond::OpponentNoncombatDamagedThisTurn { was } => format!(
            "opponent {}dealt noncombat damage this turn",
            if *was { "was " } else { "" }
        ),
        StaticCond::LeftGraveyardThisTurn => "card left your graveyard this turn".to_string(),
        StaticCond::SacrificedThisTurn(t) if t.is_empty() => {
            "sacrificed permanent this turn".to_string()
        }
        StaticCond::SacrificedThisTurn(t) => {
            let names: Vec<&str> = t.iter().map(|c| crate::render::type_noun(*c)).collect();
            format!("sacrificed {} this turn", names.join(" or "))
        }
        StaticCond::SacrificedWith { filter: f, n, have } => format!(
            "{}sacrificed {}{} this turn",
            if *have { "have " } else { "" },
            n.map_or_else(String::new, |n| format!("{n} ")),
            filter(f)
        ),
        StaticCond::CardToGraveyardThisTurn(t) => {
            let names: Vec<&str> = t.iter().map(|c| crate::render::type_noun(*c)).collect();
            format!("{} card to your graveyard this turn", names.join(" or "))
        }
        StaticCond::MoreCardsInHand => "more cards in hand than each opponent".to_string(),
        StaticCond::FewerCreaturesThanEach => {
            "you control fewer creatures than each opponent".to_string()
        }
        StaticCond::OwnCardInExile => "you own card in exile".to_string(),
        StaticCond::OwnInExile(f) => format!("you own {} card in exile", filter(f)),
        StaticCond::ExiledWith(n) => format!("{n} cards exiled with this"),
        StaticCond::ExiledWithAny => "cards exiled with this".to_string(),
        StaticCond::TypesExiledWith(n) => format!("{n} card types exiled with this"),
        StaticCond::ExiledWithSameKeyword => "exiled with this has same".to_string(),
        StaticCond::ExiledWithShareType => {
            "all cards exiled with this share a card type".to_string()
        }
        StaticCond::Monarch => "you are monarch".to_string(),
        StaticCond::CompletedDungeon => "completed dungeon".to_string(),
        StaticCond::CityBlessing => "city's blessing".to_string(),
        StaticCond::NoExtraTurnBegun => "not begun extra turn this game".to_string(),
        StaticCond::ExtraTurn => "extra turn".to_string(),
        StaticCond::EnduringStory => "enduring story".to_string(),
        StaticCond::NoEnduringStory => "no enduring story".to_string(),
        StaticCond::MaxSpeed => "max speed".to_string(),
        StaticCond::NoSpellsCastThisTurn { from_hand: false } => "not cast this turn".to_string(),
        StaticCond::DidntCastThisTurn => "didn't cast this turn".to_string(),
        StaticCond::NoSpellsCastThisTurn { from_hand: true } => {
            "not cast from hand this turn".to_string()
        }
        StaticCond::TotalPower(n) => format!("total power {n} or more"),
        StaticCond::DifferentPowers(n) => format!("{n} different powers"),
        StaticCond::During(t) => {
            use antikythera_core::card::TurnTime as T;
            match t {
                T::YourUpkeep => "during your upkeep",
                T::OpponentUpkeep => "during opponent upkeep",
                T::Combat => "during combat",
                T::BeforeAttackers => "before attackers",
                T::YourTurnBeforeAttackers => "during your turn before attackers",
                T::DeclareBlockers => "during declare blockers",
                T::EndOfCombat => "during end of combat",
                T::YourMain => "during your main phase",
                T::YourEnd => "during your end step",
                T::DeclareAttackers => "during declare attackers",
                T::BeforeBlockers => "during combat before blockers",
                T::AfterBlockers => "during combat after blockers",
                T::AttackedThisStep => "during declare attackers if attacked",
            }
            .to_string()
        }
    }
}

/// `{C} only to cast instant or sorcery spell`: a restricted mana
/// ability's mana and restriction (CR 106.6).
fn restricted_mana(ms: &[Mana], r: &crate::ast::ManaRestriction) -> String {
    let sym = ms
        .iter()
        .map(|m| match m {
            Mana::Colorless => "{C}".to_string(),
            Mana::Colored(c) => format!("{{{}}}", c.letter()),
            Mana::Any => "any".to_string(),
            Mana::Chosen => "chosen".to_string(),
        })
        .collect::<Vec<_>>()
        .join(" or ");
    format!("{sym} {}", restriction_text(r))
}

/// `only to cast instant or sorcery spell`, `only to cast artifact spells
/// or activate of artifact bare`: what restricted mana may be spent on.
fn restriction_text(r: &crate::ast::ManaRestriction) -> String {
    use antikythera_core::card::{SpendPlural, SpendWays, SpendWording};
    let w = r.ways;
    if w.has(SpendWays::ON_COSTS) {
        return "on costs with x".to_string();
    }
    let mut out = if r.spells.is_none() && !r.abilities && w.0 != 0 {
        // Only the other ways: `only to power-up abilities`.
        let ways = spend_way_words(w, r.plural != SpendPlural::One);
        let mut s = String::from("only to");
        for (i, way) in ways.iter().enumerate() {
            if i > 0 {
                s.push_str(" plus");
                if i == 1 && w.has(SpendWays::OR_TO) {
                    s.push_str(" to");
                }
            }
            s.push(' ');
            s.push_str(way);
        }
        s
    } else {
        let mut s = restriction_base_text(r);
        for (i, way) in spend_way_words(w, false).iter().enumerate() {
            s.push_str(" plus");
            if i == 0 && w.has(SpendWays::OR_TO) {
                s.push_str(" to");
            } else if i == 0 && r.wording == SpendWording::CastAnd && !r.abilities {
                s.push_str(" and");
            }
            s.push(' ');
            s.push_str(way);
        }
        s
    };
    if w.has(SpendWays::UNCOUNTERABLE) {
        out.push_str(" uncounterable");
    }
    out
}

/// The DSL words of a restriction's other ways (`SpendWays`), in printed
/// order; `plural` for the forms that set the plural wording.
fn spend_way_words(w: antikythera_core::card::SpendWays, plural: bool) -> Vec<String> {
    use antikythera_core::card::SpendWays;
    let mut out = Vec::new();
    let pl = |s: &str, p: &str| {
        if plural {
            format!("{s} {p}")
        } else {
            s.to_string()
        }
    };
    if w.has(SpendWays::POWER_UP) {
        out.push(pl("power-up", "abilities"));
    }
    if w.has(SpendWays::EQUIP) {
        out.push(pl("equip", "abilities"));
    }
    if w.has(SpendWays::CLASS_LEVEL) {
        out.push("class level".to_string());
    }
    if w.has(SpendWays::UNLOCK) {
        out.push(pl("unlock", "doors"));
    }
    if w.has(SpendWays::FACE_UP) {
        out.push(if w.has(SpendWays::FACE_UP_CREATURES) {
            "face up creatures".to_string()
        } else if w.has(SpendWays::FACE_UP_MORPH) {
            "face up morph".to_string()
        } else {
            pl("face up", "permanents")
        });
    }
    if w.has(SpendWays::COST_C) {
        out.push("cost with c".to_string());
    }
    out
}

/// `a b`, or `b` alone when `a` is empty (an empty filter before
/// `spells`).
fn join_words(a: &str, b: &str) -> String {
    if a.is_empty() {
        b.to_string()
    } else {
        format!("{a} {b}")
    }
}

/// A restriction's spells and abilities, before its other ways.
fn restriction_base_text(r: &crate::ast::ManaRestriction) -> String {
    use antikythera_core::card::{SpendPlural, SpendWays, SpendWording};
    let noun = if r.plural == SpendPlural::One {
        "spell"
    } else {
        "spells"
    };
    let mut quals = String::new();
    for (bit, words) in [
        (SpendWays::FROM_EXILE, " from exile"),
        (SpendWays::FROM_HAND, " from hand"),
        (SpendWays::FROM_GRAVEYARD, " from graveyard"),
        (SpendWays::NOT_FROM_HAND, " not from hand"),
        (SpendWays::FLASHBACK, " with flashback from graveyard"),
        (SpendWays::FACE_DOWN, " face down"),
    ] {
        if r.ways.has(bit) {
            quals.push_str(words);
        }
    }
    if let Some(x) = &r.x_spells {
        let _ = write!(quals, " or x {}", join_words(&filter(x), noun));
    }
    // Each side of an alternative whole: "Elemental spell or Chandra
    // planeswalker spell".
    let spells = r.spells.as_ref().map(|f| match &f.or {
        Some(alt) if f.alt_article => {
            let mut base = f.clone();
            base.or = None;
            base.alt_article = false;
            format!(
                "cast {} {noun}{quals} or {} {noun}",
                filter(&base),
                filter(alt)
            )
        }
        _ => format!("cast {}{quals}", join_words(&filter(f), noun)),
    });
    let joined = match r.plural {
        SpendPlural::And => " joined and",
        SpendPlural::AndOr => " joined andor",
        _ => "",
    };
    let spells = spells.map(|s| format!("{s}{joined}"));
    let of = r
        .ability_source
        .as_ref()
        .map(|f| format!(" of {}{}", filter(f), if r.bare { " bare" } else { "" }))
        .unwrap_or_default();
    let spells = spells.map(|s| {
        if r.foretell {
            format!("foretell or {s}")
        } else if r.disturb {
            format!("pay disturb or {s}")
        } else {
            s
        }
    });
    match (r.wording, spells) {
        (SpendWording::CantCast, Some(s)) => format!("not to {s}"),
        (SpendWording::ActivateFirst, Some(s)) => format!("only to activate{of} or {s}"),
        (SpendWording::CastFirstTo, Some(s)) if r.abilities => {
            format!("only to {s} or to activate{of}")
        }
        (SpendWording::CastAnd, Some(s)) if r.abilities => {
            format!("only to {s} and activate{of}")
        }
        (_, Some(s)) if r.abilities => format!("only to {s} or activate{of}"),
        (_, Some(s)) => format!("only to {s}"),
        (_, None) if r.plural != SpendPlural::One => format!("only to activate abilities{of}"),
        (_, None) => format!("only to activate{of}"),
    }
}

#[allow(clippy::too_many_lines)] // one arm per statement kind
fn ability(out: &mut String, ability: &Ability, indent: &str, groups: &[Filter]) {
    match ability {
        Ability::Keyword(k) => {
            let _ = writeln!(out, "{indent}keyword {}", keyword_name(*k));
        }
        Ability::Mana(m) => {
            let syms: Vec<String> = m
                .iter()
                .map(|m| match m {
                    Mana::Colorless => "{C}".to_string(),
                    Mana::Colored(c) => format!("{{{}}}", c.letter()),
                    Mana::Any => "any".to_string(),
                    Mana::Chosen => "chosen".to_string(),
                })
                .collect();
            let _ = writeln!(out, "{indent}mana {}", syms.join(" or "));
        }
        Ability::RestrictedMana { mana, restriction } => {
            let _ = writeln!(out, "{indent}mana {}", restricted_mana(mana, restriction));
        }
        Ability::SpendOnlyFrom { from, this_way } => {
            let _ = writeln!(
                out,
                "{indent}spend only mana from {}{}",
                filter(from),
                if *this_way { " this way" } else { "" }
            );
        }
        Ability::XManaColor(c) => {
            let _ = writeln!(
                out,
                "{indent}spend only {} mana on x",
                crate::render::color_name(*c)
            );
        }
        Ability::SacMana(m) => {
            let sym = match m {
                Mana::Colorless => "{C}".to_string(),
                Mana::Colored(c) => format!("{{{}}}", c.letter()),
                Mana::Any => "any".to_string(),
                Mana::Chosen => "chosen".to_string(),
            };
            let _ = writeln!(out, "{indent}mana {sym}, sacrifice this");
        }
        Ability::Enchant(t) => {
            let phrase = match t.base() {
                Target::Spec(s) => target_phrase(*s).replace("target ", ""),
                Target::CreatureOfSubtype(sub) => format!("{sub} creature"),
                Target::Filter(f)
                | Target::Spell(f)
                | Target::SpellOr(f)
                | Target::OrSpell(f)
                | Target::PermanentOrSuspended(f)
                | Target::PermanentOrGraveyard(f)
                | Target::GraveyardOrExile { grave: f, .. }
                | Target::GraveyardCard { filter: f, .. }
                | Target::ExileCard { filter: f, .. } => filter(f),
                Target::UpTo(_) | Target::Random(_) | Target::Many { .. } => unreachable!("base"),
            };
            let _ = writeln!(out, "{indent}enchant {phrase}");
        }
        Ability::Spell { targets, effects } => body(out, indent, "spell", effects, targets, groups),
        Ability::Mechanic(crate::ast::Mechanic::Cleave(c, spell)) => {
            if let Ability::Spell { targets, effects } = &**spell {
                body(
                    out,
                    indent,
                    &format!("cleave {c}"),
                    effects,
                    targets,
                    groups,
                );
            }
        }
        Ability::Exert(effects) if effects.is_empty() => {
            let _ = writeln!(out, "{indent}exert");
        }
        Ability::Exert(effects) => {
            let (targets, effects) = crate::ast::exert_parts(effects);
            body(out, indent, "exert", effects, targets, groups);
        }
        Ability::CumulativeUpkeepDo(effects) => {
            body(out, indent, "cumulative upkeep", effects, &[], groups);
        }
        Ability::EntersUnderOpponent => {
            let _ = writeln!(out, "{indent}enters under control of chosen opponent");
        }
        Ability::AsEntersDo { cond, effects } => {
            let head = match cond {
                Some(c) => format!("as this enters if {}", static_cond(c)),
                None => "as this enters".to_string(),
            };
            body(out, indent, &head, effects, &[], groups);
        }
        Ability::EquipOr {
            mana,
            other,
            targets,
        } => {
            let sub = crate::render::equip_subtype(targets)
                .map(|s| format!("{s} "))
                .unwrap_or_default();
            let _ = writeln!(out, "{indent}equip {sub}{mana} or {}", cost_text(other));
        }
        Ability::ActivatedOr {
            cost,
            other,
            targets,
            effects,
        } => {
            let mut line = String::new();
            self::ability(
                &mut line,
                &Ability::Activated {
                    cost: cost.clone(),
                    targets: targets.clone(),
                    effects: effects.clone(),
                    equip: false,
                    cycling: false,
                },
                indent,
                groups,
            );
            out.push_str(&line.replacen(": ", &format!(" or {}: ", cost_text(other)), 1));
        }
        Ability::Pawprint { limit, modes } => {
            let _ = writeln!(out, "{indent}pawprint {limit} {{");
            for (w, m) in modes {
                body(
                    out,
                    &format!("{indent}  "),
                    &format!("mode {w}"),
                    &m.effects,
                    &m.targets,
                    groups,
                );
            }
            let _ = writeln!(out, "{indent}}}");
        }
        Ability::Tiered(modes) => {
            let _ = writeln!(out, "{indent}tiered {{");
            for (c, m) in modes {
                body(
                    out,
                    &format!("{indent}  "),
                    &format!("mode \"{}\" {c}", m.name.as_deref().unwrap_or_default()),
                    &m.effects,
                    &m.targets,
                    groups,
                );
            }
            let _ = writeln!(out, "{indent}}}");
        }
        Ability::Spree(modes) => {
            let _ = writeln!(out, "{indent}spree {{");
            for (c, m) in modes {
                body(
                    out,
                    &format!("{indent}  "),
                    &format!("mode {c}"),
                    &m.effects,
                    &m.targets,
                    groups,
                );
            }
            let _ = writeln!(out, "{indent}}}");
        }
        Ability::Modal(modes)
        | Ability::ModalBoth(modes)
        | Ability::ModalTwo(modes)
        | Ability::ModalOf(_, modes)
        | Ability::ModalIf { modes, .. } => {
            let head = match ability {
                Ability::ModalBoth(_) => "choose one or both".to_string(),
                Ability::ModalTwo(_) => "choose two".to_string(),
                Ability::ModalOf(h, _) => mode_head_dsl(*h),
                Ability::ModalIf {
                    more,
                    any_number,
                    two,
                    may,
                    cond,
                    ..
                } => format!(
                    "choose one or {} if {}{}",
                    if *any_number {
                        "any number"
                    } else if *two {
                        "two"
                    } else if *more {
                        "more"
                    } else {
                        "both"
                    },
                    if *may { "may " } else { "" },
                    static_cond(cond)
                ),
                _ => "choose one".to_string(),
            };
            let _ = writeln!(out, "{indent}{head} {{");
            for m in modes {
                body(
                    out,
                    &format!("{indent}  "),
                    &mode_head(m),
                    &m.effects,
                    &m.targets,
                    groups,
                );
            }
            let _ = writeln!(out, "{indent}}}");
        }
        Ability::Activated {
            cost,
            targets,
            effects,
            equip,
            cycling,
        } => {
            if *equip {
                let sub = crate::render::equip_subtype(targets)
                    .map(|s| format!("{s} "))
                    .unwrap_or_default();
                if crate::render::equip_full_cost(cost) || cost.reduce.is_some() {
                    // Equip is a sorcery by its keyword (CR 702.6a).
                    let c = Cost {
                        sorcery: false,
                        ..cost.clone()
                    };
                    let _ = writeln!(out, "{indent}equip {sub}{}", cost_text(&c));
                    return;
                }
                let once = if cost.per_turn == 1 { ", once" } else { "" };
                let _ = writeln!(out, "{indent}equip {sub}{}{once}", cost.mana);
                return;
            }
            if *cycling {
                let word = match effects.first().and_then(|s| s.effects.first()) {
                    Some(Effect::Search { filter: f, .. }) => {
                        if let [sub] = f.subtypes.as_slice() {
                            format!("{}cycling", sub.to_lowercase())
                        } else if f.supertypes.contains(&Supertype::Basic) {
                            "basic landcycling".to_string()
                        } else if f
                            .types
                            .contains(&antikythera_core::card::CardType::Artifact)
                        {
                            "artifact landcycling".to_string()
                        } else {
                            "landcycling".to_string()
                        }
                    }
                    _ => "cycling".to_string(),
                };
                // `cycling pay 2 life`: a cost other than mana.
                if cost.mana.is_empty() && word == "cycling" {
                    let mut c = cost.clone();
                    c.discard_self = false;
                    let _ = writeln!(out, "{indent}cycling {}", cost_text(&c));
                    return;
                }
                let _ = writeln!(out, "{indent}{word} {}", cost.mana);
                return;
            }
            if let Some(n) = cost.loyalty {
                let mut head = if cost.loyalty_x {
                    "loyalty -X".to_string()
                } else {
                    format!("loyalty {n:+}")
                };
                // `loyalty 0, if <condition>:` (Jace, Reality Sculptor).
                for c in &cost.conditions {
                    let _ = write!(head, ", if {}", static_cond(c));
                }
                body(out, indent, &head, effects, targets, groups);
                return;
            }
            let word = match cost.keyword {
                Some(antikythera_core::card::ActivatedKeyword::Boast) => "boast",
                Some(antikythera_core::card::ActivatedKeyword::Exhaust) => "exhaust",
                Some(antikythera_core::card::ActivatedKeyword::PowerUp) => "power-up",
                // Only a `ninjutsu` line's compiled form has this.
                Some(antikythera_core::card::ActivatedKeyword::Ninjutsu) | None => "activated",
            };
            body(
                out,
                indent,
                &format!("{word} {}", cost_text(cost)),
                effects,
                targets,
                groups,
            );
        }
        Ability::Triggered {
            trigger,
            condition,
            targets,
            effects,
            from_graveyard,
            from_exile,
            limit,
        } => {
            let mut head = format!(
                "triggered {}{}{}",
                if *from_graveyard {
                    "from graveyard "
                } else if *from_exile {
                    "from exile "
                } else {
                    ""
                },
                match limit {
                    antikythera_core::card::TurnLimit::None => String::new(),
                    antikythera_core::card::TurnLimit::Triggers(1) => "once each turn ".to_string(),
                    antikythera_core::card::TurnLimit::Triggers(2) =>
                        "twice each turn ".to_string(),
                    antikythera_core::card::TurnLimit::Triggers(n) =>
                        format!("{n} times each turn "),
                    antikythera_core::card::TurnLimit::Do => "do once each turn ".to_string(),
                    antikythera_core::card::TurnLimit::Ever => "once ever ".to_string(),
                },
                trigger_text(trigger, false)
            );
            let condition = match condition {
                Some(crate::ast::TrigCond::While(StaticCond::DuringYourTurn)) => {
                    head.push_str(" during your turn");
                    None
                }
                Some(crate::ast::TrigCond::While(c)) => {
                    let _ = write!(head, " while {}", static_cond(c));
                    None
                }
                Some(crate::ast::TrigCond::Static(c)) => {
                    let _ = write!(head, " if {}", static_cond(c));
                    None
                }
                Some(crate::ast::TrigCond::Core(c)) => Some(c),
                Some(crate::ast::TrigCond::HadCounter { one_or_more }) => {
                    head.push_str(if *one_or_more {
                        " if it had one or more counters"
                    } else {
                        " if it had counter"
                    });
                    None
                }
                Some(crate::ast::TrigCond::Outstats) => {
                    head.push_str(" if its power or toughness greater than this");
                    None
                }
                Some(crate::ast::TrigCond::OutstatsThat) => {
                    head.push_str(" if that creature power or toughness greater than this");
                    None
                }
                Some(crate::ast::TrigCond::ItIs(i)) => {
                    match i {
                        crate::ast::ItIs::Filter(f)
                            if matches!(
                                f.same,
                                Some(
                                    crate::ast::SameRef::ExiledType(_)
                                        | crate::ast::SameRef::ExiledColor(_)
                                )
                            ) && **f
                                == (crate::ast::Filter {
                                    same: f.same,
                                    ..crate::ast::Filter::default()
                                }) =>
                        {
                            let rel = same_ref(f.same.expect("matched"));
                            let _ = write!(
                                head,
                                " if it {}",
                                rel.strip_prefix("that ").unwrap_or(&rel)
                            );
                        }
                        crate::ast::ItIs::Filter(f) => {
                            let _ = write!(head, " if it's {}", filter(f));
                        }
                        crate::ast::ItIs::Pt(p, t) => {
                            let _ = write!(head, " if that creature is {p}/{t}");
                        }
                        crate::ast::ItIs::EnteredThisTurn => {
                            head.push_str(" if that creature entered this turn");
                        }
                        crate::ast::ItIs::HasCounters(k) => {
                            let _ = write!(head, " if it has one or more {} counters", k.name());
                        }
                    }
                    None
                }
                Some(crate::ast::TrigCond::InGraveyard) => {
                    head.push_str(" while in graveyard");
                    None
                }
                Some(crate::ast::TrigCond::InGraveyardIf) => {
                    head.push_str(" if in graveyard");
                    None
                }
                Some(crate::ast::TrigCond::InExile) => {
                    head.push_str(" while exiled");
                    None
                }
                Some(crate::ast::TrigCond::ExileIf { suspended, it }) => {
                    head.push_str(if *suspended {
                        " if suspended"
                    } else {
                        " if exiled"
                    });
                    if *it {
                        head.push_str(" it");
                    }
                    None
                }
                Some(crate::ast::TrigCond::InGraveyardIfCreature) => {
                    head.push_str(" if this creature in graveyard");
                    None
                }
                Some(crate::ast::TrigCond::OrBattlefield) => {
                    head.push_str(" if in graveyard or on battlefield");
                    None
                }
                Some(crate::ast::TrigCond::OrBattlefieldOnly(c)) => {
                    let _ = write!(
                        head,
                        " only if on battlefield or in graveyard and {}",
                        static_cond(c)
                    );
                    None
                }
                Some(crate::ast::TrigCond::Underpaid) => {
                    head.push_str(" if it underpaid");
                    None
                }
                Some(crate::ast::TrigCond::DefenderMostLife) => {
                    head.push_str(" if defender most life");
                    None
                }
                Some(crate::ast::TrigCond::ItsStat {
                    stat,
                    cmp,
                    less_than,
                    n,
                    present,
                }) => {
                    let verb = if *present { "is" } else { "was" };
                    let _ = write!(head, " if its {} {verb} {}", its_stat_word(*stat), {
                        if *less_than {
                            format!("less than {}", n + 1)
                        } else if *cmp == antikythera_core::card::Cmp::AtLeast {
                            format!("{n} or greater")
                        } else {
                            format!("{n} or less")
                        }
                    });
                    None
                }
                None => None,
            };
            match condition {
                Some(
                    antikythera_core::card::Condition::Static(_)
                    | antikythera_core::card::Condition::While(_)
                    | antikythera_core::card::Condition::WhileSecond(_)
                    | antikythera_core::card::Condition::AlsoOnBattlefield(_),
                ) => unreachable!("an AST condition"),
                Some(antikythera_core::card::Condition::SourceUntapped) => {
                    head.push_str(" if this is untapped");
                }
                Some(antikythera_core::card::Condition::SourceTapped) => {
                    head.push_str(" if this is tapped");
                }
                Some(antikythera_core::card::Condition::NoCreatures) => {
                    head.push_str(" if no creatures are on the battlefield");
                }
                Some(antikythera_core::card::Condition::EchoDue) => head.push_str(" if echo due"),
                Some(antikythera_core::card::Condition::NotRenowned) => {
                    head.push_str(" if not renowned")
                }
                Some(antikythera_core::card::Condition::ChoseOtherRingBearer) => {
                    head.push_str(" if you chose another ringbearer");
                }
                Some(antikythera_core::card::Condition::WasBlocking(true)) => {
                    head.push_str(" if it was blocking");
                }
                Some(antikythera_core::card::Condition::WasBlocking(false)) => {
                    head.push_str(" if it wasn't blocking");
                }
                Some(antikythera_core::card::Condition::FirstTime { what, your_turn }) => {
                    if *your_turn {
                        head.push_str(" during your turn");
                    }
                    head.push_str(match what {
                        antikythera_core::card::ObjEvent::Tapped => {
                            " if first time tapped this turn"
                        }
                        antikythera_core::card::ObjEvent::CountersPut => {
                            " if first time counters this turn"
                        }
                        antikythera_core::card::ObjEvent::PlusOneCountersPut => {
                            " if first time +1/+1 counters this turn"
                        }
                        antikythera_core::card::ObjEvent::ChargeCountersPut => {
                            " if first time charge counters this turn"
                        }
                    });
                }
                Some(antikythera_core::card::Condition::NotPrepared) => {
                    head.push_str(" if this isn't prepared");
                }
                Some(antikythera_core::card::Condition::Harnessed) => {
                    head.push_str(" if harnessed")
                }
                Some(antikythera_core::card::Condition::Evolves) => head.push_str(" if evolves"),
                Some(antikythera_core::card::Condition::Increments) => {
                    head.push_str(" if increments")
                }
                Some(antikythera_core::card::Condition::SpentOverPower) => {
                    head.push_str(" if spent over power");
                }
                Some(antikythera_core::card::Condition::Trains) => head.push_str(" if trains"),
                Some(antikythera_core::card::Condition::Blitzed) => head.push_str(" if blitzed"),
                Some(antikythera_core::card::Condition::TributeNotPaid) => {
                    head.push_str(" if tribute not paid");
                }
                Some(antikythera_core::card::Condition::Dethrones) => {
                    head.push_str(" if dethrones")
                }
                Some(antikythera_core::card::Condition::AttackedOpponent) => {
                    head.push_str(" if attacked opponent");
                }
                Some(antikythera_core::card::Condition::Evoked) => head.push_str(" if evoked"),
                Some(antikythera_core::card::Condition::Kicked) => head.push_str(" if kicked"),
                Some(antikythera_core::card::Condition::NoSpellsLastTurn) => {
                    head.push_str(" if no spells were cast last turn");
                }
                Some(antikythera_core::card::Condition::TwoSpellsLastTurn) => {
                    head.push_str(" if a player cast two or more spells last turn");
                }
                Some(antikythera_core::card::Condition::HadNoCounters(
                    antikythera_core::card::CounterKind::Any,
                )) => {
                    head.push_str(" if it had no counters");
                }
                Some(antikythera_core::card::Condition::HadNoCounters(k)) => {
                    let _ = write!(head, " if it had no {}", counter(*k, Num::N(2)));
                }
                Some(antikythera_core::card::Condition::HadCounters(k)) => {
                    let _ = write!(head, " if it had {}", counter(*k, Num::N(1)));
                }
                Some(antikythera_core::card::Condition::TriggerHadCounters) => {
                    head.push_str(" if it had counters");
                }
                // Meld's is printed by the meld effect itself.
                Some(antikythera_core::card::Condition::MeldPair) | None => {}
            }
            body(out, indent, &head, effects, targets, groups);
        }
        Ability::Replacement(rep) => {
            let mut fmt = Fmt {
                mentioned: Vec::new(),
                groups: groups.to_vec(),
            };
            let head = match (&rep.event, &rep.outcome) {
                (Replaces::Enters, Outcome::EnterTapped)
                    if rep.wording == crate::ast::ThenWording::Joined =>
                {
                    "enters tapped and".to_string()
                }
                (Replaces::Enters, o) => {
                    let cond = rep
                        .cond
                        .as_ref()
                        .map(|c| format!(" if {}", static_cond(c)))
                        .unwrap_or_default();
                    format!("enters {}{cond}", outcome(o))
                }
                (event, Outcome::PlusToken { that_many, .. }) => format!(
                    "replace {}: plus {}{}\"{}\"",
                    fmt.replaces(event, &[]),
                    if rep.wording == crate::ast::ThenWording::AdditionalToken {
                        "additional "
                    } else {
                        ""
                    },
                    if *that_many { "that many " } else { "" },
                    rep.token.as_deref().unwrap_or_default()
                ),
                (event, Outcome::TokensInstead { .. }) => format!(
                    "replace {}: that many \"{}\"",
                    fmt.replaces(event, &[]),
                    rep.token.as_deref().unwrap_or_default()
                ),
                (event, o) => {
                    let cond = rep
                        .cond
                        .as_ref()
                        .map(|c| {
                            if rep.wording == crate::ast::ThenWording::CondFirst {
                                format!(" aslongas {}", static_cond(c))
                            } else {
                                format!(" while {}", static_cond(c))
                            }
                        })
                        .unwrap_or_default();
                    let named = match (event, o) {
                        (Replaces::PlusCounters { named: true, .. }, Outcome::Double) => " on it",
                        (Replaces::PlusCounters { named: true, .. }, Outcome::PlusOne) => {
                            " on that creature"
                        }
                        _ => "",
                    };
                    let o = match (event, o) {
                        (Replaces::Destroy { .. }, Outcome::DamageInstead) => {
                            "instead of destroy".to_string()
                        }
                        _ => outcome(o),
                    };
                    let may = if rep.may { "may " } else { "" };
                    format!(
                        "replace {}{cond}: {may}{o}{named}",
                        fmt.replaces(event, &[])
                    )
                }
            };
            if rep.then.is_empty() {
                let _ = writeln!(out, "{indent}{head}");
            } else {
                let head = match rep.wording {
                    crate::ast::ThenWording::Sentence
                    | crate::ast::ThenWording::CondFirst
                    | crate::ast::ThenWording::AdditionalToken => head,
                    crate::ast::ThenWording::Joined => format!("{head} and"),
                    crate::ast::ThenWording::JoinedCard => format!("{head} that card and"),
                    crate::ast::ThenWording::Card => format!("{head} that card"),
                    crate::ast::ThenWording::ForEachFirst => format!("{head} for each"),
                    crate::ast::ThenWording::When => format!("{head} when"),
                    crate::ast::ThenWording::IfPrevented => format!("{head} if"),
                };
                let _ = writeln!(out, "{indent}{head} {{");
                // A reflexive ability with targets of its own (Phyrexian
                // Vindicator): its sentences, the block declaring them.
                match rep.then.as_slice() {
                    [s] if rep.wording == crate::ast::ThenWording::When => {
                        match s.effects.as_slice() {
                            [
                                Effect::WhenYouDo {
                                    targets, effects, ..
                                },
                            ] => {
                                let outer = std::mem::replace(
                                    &mut fmt.mentioned,
                                    vec![false; targets.len()],
                                );
                                let _ = writeln!(out, "{indent}  {}", fmt.line(effects, targets));
                                fmt.mentioned = outer;
                            }
                            _ => {
                                let _ = writeln!(out, "{indent}  {}", fmt.line(&rep.then, &[]));
                            }
                        }
                    }
                    _ => {
                        let _ = writeln!(out, "{indent}  {}", fmt.line(&rep.then, &[]));
                    }
                }
                let _ = writeln!(out, "{indent}}}");
            }
        }
        Ability::Static {
            filter: fl,
            mods,
            condition,
            cond_first,
            cond_if,
            otherwise,
            instead,
        } => {
            let list = |mods: &[Mod]| {
                mods.iter()
                    .map(|m| match m {
                        Mod::AddAbility(a) => match granted_mechanic(a) {
                            Some(m) => format!("has {m}"),
                            None => format!("has ability {{ {} }}", nested(a, groups)),
                        },
                        other => modification(other),
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            if *instead && let Some(c) = condition {
                let _ = writeln!(
                    out,
                    "{indent}static {}: {} instead {} as long as {}",
                    static_subject(fl),
                    list(otherwise),
                    list(mods),
                    static_cond(c)
                );
                return;
            }
            let mut mods = list(mods);
            // "Otherwise, it gets -2/-2.": after the condition, whichever
            // way it is written.
            let tail = if otherwise.is_empty() {
                String::new()
            } else {
                format!(" otherwise {}", list(otherwise))
            };
            match condition {
                Some(StaticCond::DuringYourTurn) if !*cond_first => {
                    let _ = writeln!(
                        out,
                        "{indent}static {}: {mods} during your turn{tail}",
                        static_subject(fl)
                    );
                }
                Some(_) if *cond_first => mods.push_str(&tail),
                _ => {}
            }
            match condition {
                Some(StaticCond::DuringYourTurn) if !*cond_first => {}
                Some(StaticCond::DuringYourTurn) => {
                    let _ = writeln!(
                        out,
                        "{indent}static during your turn, {}: {mods}",
                        static_subject(fl)
                    );
                }
                Some(StaticCond::NotYourTurn) => {
                    let _ = writeln!(
                        out,
                        "{indent}static during turns other than yours, {}: {mods}",
                        static_subject(fl)
                    );
                }
                Some(StaticCond::And(a, b)) if *cond_first && **a == StaticCond::DuringYourTurn => {
                    let _ = writeln!(
                        out,
                        "{indent}static during your turn, as long as {}, {}: {mods}",
                        static_cond(b),
                        static_subject(fl)
                    );
                }
                Some(StaticCond::During(antikythera_core::card::TurnTime::YourEnd))
                    if *cond_first =>
                {
                    let _ = writeln!(
                        out,
                        "{indent}static during your end step, {}: {mods}",
                        static_subject(fl)
                    );
                }
                Some(c) if *cond_first => {
                    let _ = writeln!(
                        out,
                        "{indent}static as long as {}, {}: {mods}",
                        static_cond(c),
                        static_subject(fl)
                    );
                }
                Some(c) => {
                    let _ = writeln!(
                        out,
                        "{indent}static {}: {mods} {} {}{tail}",
                        static_subject(fl),
                        if *cond_if { "if" } else { "as long as" },
                        static_cond(c)
                    );
                }
                None => {
                    let _ = writeln!(out, "{indent}static {}: {mods}", static_subject(fl));
                }
            }
        }
        Ability::StationAbility { n, ability: inner } => {
            let mut tmp = String::new();
            self::ability(&mut tmp, inner, indent, groups);
            let _ = write!(out, "{indent}station {n}: {}", &tmp[indent.len()..]);
        }
        Ability::Labeled {
            label,
            ability: inner,
        } => {
            let mut tmp = String::new();
            self::ability(&mut tmp, inner, indent, groups);
            let _ = write!(out, "{indent}label \"{label}\" {}", &tmp[indent.len()..]);
        }
        Ability::DuringYourTurn(inner) => {
            let mut tmp = String::new();
            self::ability(&mut tmp, inner, indent, groups);
            let _ = write!(out, "{indent}during your turn {}", &tmp[indent.len()..]);
        }
        Ability::BlockRule(r) => {
            let text = match r {
                crate::ast::BlockRule::NotBy(f) => format!("can't be blocked by {}", filter(f)),
                crate::ast::BlockRule::OnlyBy(f) => {
                    format!("can't be blocked except by {}", filter(f))
                }
                crate::ast::BlockRule::AtMostOne => {
                    "can't be blocked by more than one creature".to_string()
                }
                crate::ast::BlockRule::NotByLesserPower => {
                    "can't be blocked by creature with lesser power".to_string()
                }
                crate::ast::BlockRule::NotByGreaterPower => {
                    "can't be blocked by creature with greater power".to_string()
                }
                crate::ast::BlockRule::NotByGreaterPowerWorded => {
                    "can't be blocked by creature with greater power worded".to_string()
                }
                crate::ast::BlockRule::BlocksOnly(f) => format!("can block only {}", filter(f)),
                crate::ast::BlockRule::CantBlock(f) => format!("can't block {}", filter(f)),
                crate::ast::BlockRule::NotByWorded(f) => format!("can't block this: {}", filter(f)),
                crate::ast::BlockRule::MinBlockers(n) => {
                    format!("can't be blocked except by {n} or more creatures")
                }
                crate::ast::BlockRule::BlocksShadow { had: true } => {
                    "can block shadow as though had shadow".to_string()
                }
                crate::ast::BlockRule::BlocksShadow { had: false } => {
                    "can block shadow as though didn't have shadow".to_string()
                }
                crate::ast::BlockRule::BlocksLandwalk => {
                    "can block landwalk as though didn't have".to_string()
                }
                crate::ast::BlockRule::BlocksAdditional(n) => {
                    format!("can block an additional {n} creatures each combat")
                }
                crate::ast::BlockRule::BlocksAsReach(f) => {
                    format!("can block {} as though had reach", filter(f))
                }
            };
            let _ = writeln!(out, "{indent}{text}");
        }
        Ability::EntersAsCopyIf(f, way, c) => {
            let _ = write!(out, "{indent}if {}, ", static_cond(c));
            self::ability(out, &Ability::EntersAsCopy(f.clone(), *way), "", groups);
        }
        Ability::EntersAsCopy(f, way) => {
            let _ = writeln!(
                out,
                "{indent}enters {}as copy of {}{}{}{}",
                if way.tapped { "tapped " } else { "" },
                filter(f),
                if way.graveyard {
                    " card in graveyard"
                } else {
                    ""
                },
                if way.exile_copied {
                    ", when you do exile that card"
                } else {
                    ""
                },
                if way.counters { ", with counters" } else { "" }
            );
            if let Some(k) = way.counter_if_yours {
                out.pop();
                let _ = writeln!(out, ", with {} counter if yours", k.name());
            }
            if way.until_eot {
                // `, until end of turn` (Cursed Mirror) closes the line.
                out.pop();
                out.push_str(", until end of turn\n");
            }
        }
        Ability::BecomesChoice {
            forms,
            in_addition,
            coin,
        } => {
            let forms: Vec<String> = forms
                .iter()
                .map(|f| {
                    let mut s = format!("{}/{}", f.power, f.toughness);
                    for t in &f.subtypes {
                        let _ = write!(s, " {t}");
                    }
                    for t in &f.types {
                        let _ = write!(s, " {}", format!("{t:?}").to_lowercase());
                    }
                    if !f.keywords.is_empty() {
                        let _ = write!(s, " with {}", keywords(&f.keywords));
                    }
                    s
                })
                .collect();
            let _ = writeln!(
                out,
                "{indent}as this enters {}{}{}",
                if *coin {
                    "flip coin becomes "
                } else {
                    "becomes choice "
                },
                forms.join(" or "),
                if *in_addition { " in addition" } else { "" }
            );
        }
        Ability::AsEntersChoose { kind, joined } => {
            let who = if *joined { "it" } else { "this" };
            let look = if matches!(
                kind,
                ChoiceKind::CardName { look: true, .. } | ChoiceKind::CardType { look: true, .. }
            ) {
                "look at opponent's hand then "
            } else {
                ""
            };
            let _ = writeln!(
                out,
                "{indent}as {who} enters {look}choose {}",
                choice_kind(kind, false)
            );
        }
        Ability::CostChange {
            filter: f,
            whose,
            generic,
            cond,
            per,
            first,
            flash,
            from,
            floor,
            off_turn,
            less_colors,
            colored_only,
            per_caster,
            and_abilities,
            target,
        } => {
            let head = match cond {
                Some(StaticCond::NotYourTurn) => "static during turns other than yours, ",
                Some(StaticCond::DuringYourTurn) => "static during your turn, ",
                // `static as long as this is tapped, spells creature you
                // cast cost {2} less` (Centaur Omenreader).
                Some(c) => &format!("static as long as {}, ", static_cond(c)),
                None => "",
            };
            if *floor > 0 {
                let _ = writeln!(out, "{indent}{head}spells cost at least {floor}");
                return;
            }
            // A conditional flash grant: `static as long as <cond>, spells
            // you cast have flash`.
            if *generic == 0 && *flash && !*first {
                let head = match cond {
                    Some(StaticCond::NotYourTurn) => {
                        "static during turns other than yours, ".into()
                    }
                    Some(StaticCond::DuringYourTurn) => "static during your turn, ".into(),
                    Some(c) => format!("static as long as {}, ", static_cond(c)),
                    None => String::new(),
                };
                let subject = if *f == Filter::default() {
                    String::new()
                } else {
                    format!(" {}", filter(f))
                };
                let _ = writeln!(
                    out,
                    "{indent}{head}spells{subject} you cast{} have flash",
                    spell_from(*from)
                );
                return;
            }
            let subject = if *f == Filter::default() {
                String::new()
            } else {
                format!(" {}", filter(f))
            };
            let whose = match whose {
                Who::You => " you cast",
                Who::Opponents => " your opponents cast",
                Who::Any => "",
            };
            let more = if *generic > 0 { "more" } else { "less" };
            let first = if *first { " first" } else { "" };
            let per = per.map_or_else(String::new, |n| {
                format!(" {}{}", num(n), if *per_caster { " by caster" } else { "" })
            });
            let flash = if *colored_only {
                " only colored"
            } else if *flash {
                " and flash"
            } else {
                ""
            };
            let from = spell_from(*from);
            let amount = colored_amount(generic.unsigned_abs(), *less_colors);
            // `that target this`, `for each target creature`.
            let (that, each) = match target {
                Some(t) if t.each => (
                    String::new(),
                    match &t.filter {
                        Some(g) => format!(" for each target {}", filter(g)),
                        None => " for each target".to_string(),
                    },
                ),
                Some(t) => (
                    if t.this {
                        " that target this".to_string()
                    } else {
                        format!(
                            " that target {}{}",
                            if t.you { "you or " } else { "" },
                            t.filter.as_ref().map_or_else(String::new, filter)
                        )
                    },
                    String::new(),
                ),
                None => (String::new(), String::new()),
            };
            let _ = writeln!(
                out,
                "{indent}{head}spells{first}{subject}{whose}{from}{that} cost {amount} {more}{per}{each}{flash}{}{}",
                if *off_turn {
                    " except controller turn"
                } else {
                    ""
                },
                if *and_abilities {
                    " and abilities unless mana"
                } else {
                    ""
                }
            );
        }
        Ability::SpellsHave {
            filter: f,
            from,
            whose,
            keywords: ks,
            storm,
            affinity,
            uncounterable,
            spend,
            control,
            conspire,
            casualty,
            ripple,
            replicate,
            first,
            joined,
            cards_own,
        } => {
            let subject = if *f == Filter::default() {
                String::new()
            } else {
                format!(" {}", filter(f))
            };
            if *cards_own {
                let _ = writeln!(out, "{indent}cards{subject} have flash");
                return;
            }
            if let Some((kind, can, abilities, only)) = spend {
                let from = spell_from(*from);
                let kind = if *kind == antikythera_core::card::SpendAs::AnyType {
                    "any type"
                } else {
                    "any color"
                };
                let can = if *can { " can" } else { "" };
                let abilities = if *only {
                    " abilities only"
                } else if *abilities {
                    " and abilities"
                } else {
                    ""
                };
                let _ = writeln!(
                    out,
                    "{indent}spells{subject} you cast{from} have spend {kind}{can}{abilities}"
                );
                return;
            }
            if *uncounterable {
                let whose = if *whose == Who::Any {
                    ""
                } else {
                    " you control"
                };
                let joined = if *joined { " joined" } else { "" };
                let _ = writeln!(
                    out,
                    "{indent}spells{subject}{whose} can't be countered{joined}"
                );
                return;
            }
            let from = spell_from(*from);
            let mut items: Vec<String> = ks.iter().map(|k| keywords(&[*k])).collect();
            if *storm {
                items.push("storm".to_string());
            }
            if let Some(a) = affinity {
                items.push(format!("affinity for {}", filter(a)));
            }
            if *conspire {
                items.push("conspire".to_string());
            }
            if *casualty > 0 {
                items.push(format!("casualty {casualty}"));
            }
            if *ripple > 0 {
                items.push(format!("ripple {ripple}"));
            }
            if *replicate {
                items.push("replicate".to_string());
            }
            let whose = if *control { "you control" } else { "you cast" };
            let joined = if *joined { " joined" } else { "" };
            let first = if *first { " first" } else { "" };
            let _ = writeln!(
                out,
                "{indent}spells{first}{subject} {whose}{from} have {}{joined}",
                items.join(" and ")
            );
        }
        Ability::SpellsAlt {
            filter: f,
            from,
            cost,
            once,
        } => {
            let subject = if *f == Filter::default() {
                String::new()
            } else {
                format!(" {}", filter(f))
            };
            let from = spell_from(*from);
            let once = if *once { " once" } else { "" };
            let mut text = cost_text(cost);
            if text.is_empty() {
                text = "{0}".to_string();
            }
            let _ = writeln!(
                out,
                "{indent}spells{subject} you cast{from} have{once} alternative cost {text}"
            );
        }
        Ability::CondCost {
            delta,
            colors,
            cond,
            as_long_as,
            first,
            also,
        } => {
            let _ = writeln!(
                out,
                "{indent}this spell costs {} {} {} {}",
                less_mana(delta.unsigned_abs(), colors),
                if *delta < 0 || !colors.is_empty() {
                    "less"
                } else {
                    "more"
                },
                if *as_long_as {
                    "as long as"
                } else if *first {
                    "first if"
                } else if *also {
                    "also if"
                } else {
                    "if"
                },
                static_cond(cond)
            );
        }
        Ability::TargetCost {
            delta,
            colors,
            filter: f,
            noun,
        } => {
            let _ = writeln!(
                out,
                "{indent}this spell costs {} {} if it targets {}{}",
                target_cost_mana(*delta, colors),
                if *delta < 0 { "less" } else { "more" },
                match noun {
                    crate::ast::TargetNoun::Permanent => "",
                    crate::ast::TargetNoun::Spell => "spell ",
                    crate::ast::TargetNoun::Card => "card ",
                },
                filter(f)
            );
        }
        Ability::SelfCost {
            per,
            times,
            colors,
            max,
        } => {
            let cap = if *max > 0 {
                format!(" max {{{max}}}")
            } else {
                String::new()
            };
            let _ = writeln!(
                out,
                "{indent}this spell costs {} less {}{cap}",
                less_mana(*per, colors),
                num(*times)
            );
        }
        Ability::Affinity(f) => {
            let _ = writeln!(out, "{indent}affinity for {}", filter(f));
        }
        Ability::Mechanic(m) => {
            let text = match m {
                crate::ast::Mechanic::Bushido(n) => format!("bushido {n}"),
                crate::ast::Mechanic::Soulshift(n) => format!("soulshift {n}"),
                crate::ast::Mechanic::Afflict(n) => format!("afflict {n}"),
                crate::ast::Mechanic::Firebending(n) => format!("firebending {}", num(*n)),
                crate::ast::Mechanic::BushidoX(n) => format!("bushido {}", num(*n)),
                crate::ast::Mechanic::BloodthirstX => "bloodthirst x".to_string(),
                crate::ast::Mechanic::ModularSunburst => "modular sunburst".to_string(),
                crate::ast::Mechanic::Poisonous(n) => format!("poisonous {n}"),
                crate::ast::Mechanic::Frenzy(n) => format!("frenzy {n}"),
                crate::ast::Mechanic::Absorb(n) => format!("absorb {n}"),
                crate::ast::Mechanic::Provoke => "provoke".to_string(),
                crate::ast::Mechanic::Fading(n) => format!("fading {n}"),
                crate::ast::Mechanic::LevelUp(c) => format!("level up {c}"),
                crate::ast::Mechanic::Recover(c) => format!("recover {c}"),
                crate::ast::Mechanic::Escalate(c) => format!("escalate {c}"),
                crate::ast::Mechanic::Prowl(c) => format!("prowl {c}"),
                crate::ast::Mechanic::Miracle(c) => format!("miracle {c}"),
                crate::ast::Mechanic::Emerge(c) => format!("emerge {c}"),
                crate::ast::Mechanic::Blitz(c) => format!("blitz {}", cost_text(c)),
                crate::ast::Mechanic::Prototype(c, p, t) => format!("prototype {c} {p}/{t}"),
                crate::ast::Mechanic::Annihilator(n) => format!("annihilator {n}"),
                crate::ast::Mechanic::Rampage(n) => format!("rampage {n}"),
                crate::ast::Mechanic::BattleCry => "battle cry".to_string(),
                crate::ast::Mechanic::ForMirrodin => "for mirrodin".to_string(),
                crate::ast::Mechanic::Training => "training".to_string(),
                crate::ast::Mechanic::Melee => "melee".to_string(),
                crate::ast::Mechanic::Dethrone => "dethrone".to_string(),
                crate::ast::Mechanic::Myriad => "myriad".to_string(),
                crate::ast::Mechanic::Toxic(n) => format!("toxic {n}"),
                crate::ast::Mechanic::Ward(c) => format!("ward {c}"),
                crate::ast::Mechanic::WardCost(c) => format!("ward {}", cost_text(c)),
                crate::ast::Mechanic::WardAlts(alts) => format!("ward {}", ward_alts(alts)),
                crate::ast::Mechanic::EchoCost(c) => format!("echo {}", cost_text(c)),
                crate::ast::Mechanic::MorphCost(c) => format!("morph {}", cost_text(c)),
                crate::ast::Mechanic::CumulativeUpkeepCost(c) => {
                    format!("cumulative upkeep {}", cost_text(c))
                }
                crate::ast::Mechanic::BuybackCost(c) => format!("buyback {}", cost_text(c)),
                crate::ast::Mechanic::KeywordCost(k, c) => {
                    format!("{} {}", k.word(), cost_text(c))
                }
                crate::ast::Mechanic::Echo(c) => format!("echo {c}"),
                crate::ast::Mechanic::Unearth(c) => format!("unearth {c}"),
                crate::ast::Mechanic::Buyback(c) => format!("buyback {c}"),
                crate::ast::Mechanic::Outlast(c) => format!("outlast {c}"),
                crate::ast::Mechanic::Crew(n) => format!("crew {n}"),
                crate::ast::Mechanic::CrewOnce(n) => format!("crew {n}, once"),
                crate::ast::Mechanic::Morph(c) => format!("morph {c}"),
                crate::ast::Mechanic::Evoke(c) => format!("evoke {c}"),
                crate::ast::Mechanic::Madness(c) => format!("madness {c}"),
                crate::ast::Mechanic::Mayhem(c) if c.is_empty() => "mayhem".to_string(),
                crate::ast::Mechanic::Mayhem(c) => format!("mayhem {c}"),
                crate::ast::Mechanic::Foretell(c) => format!("foretell {c}"),
                crate::ast::Mechanic::Plot(c) => format!("plot {c}"),
                crate::ast::Mechanic::Gift(k) => format!("gift {}", k.words()),
                crate::ast::Mechanic::Sneak(c) => format!("sneak {c}"),
                crate::ast::Mechanic::Harmonize(c) => format!("harmonize {c}"),
                crate::ast::Mechanic::WebSlinging(c) => format!("web slinging {c}"),
                crate::ast::Mechanic::Impending(n, c) => format!("impending {n} {c}"),
                crate::ast::Mechanic::Suspend(0, c) => format!("suspend X {c}"),
                crate::ast::Mechanic::Suspend(n, c) => format!("suspend {n} {c}"),
                crate::ast::Mechanic::Entwine(c) => format!("entwine {c}"),
                crate::ast::Mechanic::Modular(n) => format!("modular {n}"),
                crate::ast::Mechanic::Graft(n) => format!("graft {n}"),
                crate::ast::Mechanic::Sunburst => "sunburst".to_string(),
                crate::ast::Mechanic::Vanishing(0) => "vanishing".to_string(),
                crate::ast::Mechanic::Vanishing(n) => format!("vanishing {n}"),
                crate::ast::Mechanic::CumulativeUpkeep(c) => format!("cumulative upkeep {c}"),
                crate::ast::Mechanic::Escape(c, n, worded) => format!(
                    "escape {c} exile {n}{}",
                    if *worded { " worded" } else { "" }
                ),
                crate::ast::Mechanic::EscapesWith(n) => {
                    format!("escapes with {n} +1/+1 counters")
                }
                crate::ast::Mechanic::EscapesWithInstead(n) => {
                    format!("escapes with {n} +1/+1 counters instead")
                }
                crate::ast::Mechanic::CounterChoiceTwo([a, b, c]) => format!(
                    "enters with choice two of {} or {} or {}",
                    counter(*a, Num::N(1)),
                    counter(*b, Num::N(1)),
                    counter(*c, Num::N(1))
                ),
                crate::ast::Mechanic::CounterChoice([a, b], escapes) => format!(
                    "{} with choice {} or {}",
                    if *escapes { "escapes" } else { "enters" },
                    counter(*a, Num::N(1)),
                    counter(*b, Num::N(1))
                ),
                crate::ast::Mechanic::Bloodthirst(n) => format!("bloodthirst {n}"),
                crate::ast::Mechanic::KickedWith(n, more, ks) => {
                    let mut s = format!("kicked with {n} +1/+1 counters");
                    if let Some((m, k)) = more {
                        let _ = write!(s, " and {m} {}", counter(*k, Num::N(*m)));
                    }
                    if !ks.is_empty() {
                        let _ = write!(s, " and {}", keywords(ks));
                    }
                    s
                }
                crate::ast::Mechanic::Megamorph(c) => format!("megamorph {c}"),
                crate::ast::Mechanic::Disguise(c) => format!("disguise {c}"),
                crate::ast::Mechanic::DisguiseLess(c, n) => {
                    format!("disguise {c} less {}", num(*n))
                }
                crate::ast::Mechanic::Ninjutsu(c) => format!("ninjutsu {c}"),
                crate::ast::Mechanic::Reconfigure(c) => format!("reconfigure {c}"),
                crate::ast::Mechanic::Cleave(..) => unreachable!("a body of its own"),
                crate::ast::Mechanic::Scavenge(c) => format!("scavenge {c}"),
                crate::ast::Mechanic::Dash(c) => format!("dash {c}"),
                crate::ast::Mechanic::Warp(c) => format!("warp {c}"),
                crate::ast::Mechanic::WarpLife(c, n) => format!("warp {c}, pay {n} life"),
                crate::ast::Mechanic::WarpGraveyard => "warp from graveyard".to_string(),
                crate::ast::Mechanic::BlitzGraveyard => "blitz from graveyard".to_string(),
                crate::ast::Mechanic::Bestow(c) => format!("bestow {c}"),
                crate::ast::Mechanic::Mutate(c) => format!("mutate {c}"),
                crate::ast::Mechanic::MutateGraveyard => "mutate from graveyard".to_string(),
                crate::ast::Mechanic::Overload(c) => format!("overload {c}"),
                crate::ast::Mechanic::Splice(c) => format!("splice {c}"),
                crate::ast::Mechanic::SpliceInstantSorcery(c) => {
                    format!("splice onto instant or sorcery {c}")
                }
                crate::ast::Mechanic::SpliceCost(c) => format!("splice {}", cost_text(c)),
                crate::ast::Mechanic::Embalm(c) => format!("embalm {c}"),
                crate::ast::Mechanic::Encore(c) => format!("encore {c}"),
                crate::ast::Mechanic::Craft(m, c) => {
                    let mut s = String::from("craft with ");
                    if m.count != 1 || m.more {
                        let _ = write!(s, "{} ", m.count);
                    }
                    if m.more {
                        s.push_str("or more ");
                    }
                    let fs: Vec<String> = m.filters.iter().map(filter).collect();
                    for f in &fs {
                        s.push_str(f);
                        s.push(' ');
                    }
                    if fs.len() > 1 {
                        s = format!("craft with {} ", fs.join(" and "));
                    }
                    format!("{s}{c}")
                }
                crate::ast::Mechanic::Eternalize(c) => format!("eternalize {c}"),
                crate::ast::Mechanic::Backup(n) => format!("backup {n}"),
                crate::ast::Mechanic::Offspring(c) => format!("offspring {c}"),
                crate::ast::Mechanic::Strive(c) => format!("strive {c}"),
                crate::ast::Mechanic::StriveUnlabeled(c) => format!("strive {c} unlabeled"),
                crate::ast::Mechanic::Bargain => "bargain".to_string(),
                crate::ast::Mechanic::Conspire => "conspire".to_string(),
                crate::ast::Mechanic::Compleated => "compleated".to_string(),
                crate::ast::Mechanic::Casualty(n) => format!("casualty {n}"),
                crate::ast::Mechanic::Dredge(n) => format!("dredge {n}"),
                crate::ast::Mechanic::Storm => "storm".to_string(),
                crate::ast::Mechanic::Gravestorm => "gravestorm".to_string(),
                crate::ast::Mechanic::SoulshiftX(n) => format!("soulshift {}", num(*n)),
                crate::ast::Mechanic::Awaken(n, c) => format!("awaken {n} {c}"),
                crate::ast::Mechanic::Assist => "assist".to_string(),
                crate::ast::Mechanic::Enlist => "enlist".to_string(),
                crate::ast::Mechanic::Replicate(c) => format!("replicate {c}"),
                crate::ast::Mechanic::Multikicker(c) => format!("multikicker {c}"),
                crate::ast::Mechanic::Transmute(c) => format!("transmute {c}"),
                crate::ast::Mechanic::Soulbond => "soulbond".to_string(),
                crate::ast::Mechanic::Disturb(c) => format!("disturb {c}"),
                crate::ast::Mechanic::GraveyardExile => "exiled instead of graveyard".to_string(),
                crate::ast::Mechanic::Teamwork(n) => format!("teamwork {n}"),
                crate::ast::Mechanic::Ripple(n) => format!("ripple {n}"),
                crate::ast::Mechanic::Station => "station".to_string(),
                crate::ast::Mechanic::Saddle(n) => format!("saddle {n}"),
                crate::ast::Mechanic::Ascend => "ascend".to_string(),
                crate::ast::Mechanic::Storied => "storied".to_string(),
                crate::ast::Mechanic::StartYourEngines => "start your engines".to_string(),
                crate::ast::Mechanic::BecomesDay => "becomes day as this enters".to_string(),
                crate::ast::Mechanic::Daybound => "daybound".to_string(),
                crate::ast::Mechanic::Nightbound => "nightbound".to_string(),
                crate::ast::Mechanic::Fabricate(n) => format!("fabricate {n}"),
                crate::ast::Mechanic::Hideaway(n) => format!("hideaway {n}"),
                crate::ast::Mechanic::Evolve => "evolve".to_string(),
                crate::ast::Mechanic::Increment => "increment".to_string(),
                crate::ast::Mechanic::Renown(n) => format!("renown {n}"),
                crate::ast::Mechanic::Unleash => "unleash".to_string(),
                crate::ast::Mechanic::Afterlife(n) => format!("afterlife {n}"),
                crate::ast::Mechanic::Mobilize(n) => format!("mobilize {}", num(*n)),
                crate::ast::Mechanic::Extort => "extort".to_string(),
                crate::ast::Mechanic::Mentor => "mentor".to_string(),
                crate::ast::Mechanic::Riot => "riot".to_string(),
                crate::ast::Mechanic::Haunt => "haunt".to_string(),
                crate::ast::Mechanic::ReadAhead => "read ahead".to_string(),
                crate::ast::Mechanic::Champion(f) => format!("champion {}", filter(f)),
                crate::ast::Mechanic::Offering(f) => format!("offering {}", filter(f)),
                crate::ast::Mechanic::PartnerWith(name) => format!("partner with {name:?}"),
                crate::ast::Mechanic::Devour(None, n) => format!("devour {n}"),
                crate::ast::Mechanic::Devour(Some(k), n) => {
                    format!("devour {} {n}", format!("{k:?}").to_lowercase())
                }
                crate::ast::Mechanic::Amplify(n) => format!("amplify {n}"),
                crate::ast::Mechanic::ExileEnters(k, n) => format!(
                    "as this enters exile up to x {} card from your graveyard {n} counters each",
                    format!("{k:?}").to_lowercase()
                ),
                crate::ast::Mechanic::Tribute(n) => format!("tribute {n}"),
                crate::ast::Mechanic::LivingWeapon => "living weapon".to_string(),
                crate::ast::Mechanic::JobSelect => "job select".to_string(),
                crate::ast::Mechanic::Retrace => "retrace".to_string(),
                crate::ast::Mechanic::Ingest => "ingest".to_string(),
                crate::ast::Mechanic::Reinforce(n, c) => format!(
                    "reinforce {} {c}",
                    n.map_or_else(|| "X".to_string(), |n| n.to_string())
                ),
                crate::ast::Mechanic::JumpStart => "jump start".to_string(),
                crate::ast::Mechanic::BeamMeUp(c) => format!("beam me up {c}"),
                crate::ast::Mechanic::Surge(c) => format!("surge {c}"),
                crate::ast::Mechanic::Freerunning(c) => format!("freerunning {c}"),
                crate::ast::Mechanic::Spectacle(c) => format!("spectacle {c}"),
            };
            let _ = writeln!(out, "{indent}{text}");
        }
        Ability::EntersTappedUnless(c) => {
            let _ = writeln!(out, "{indent}enters tapped unless {}", static_cond(c));
        }
        Ability::EntersTappedUnlessReveal {
            filter: f,
            behold: true,
            ..
        } => {
            let _ = writeln!(out, "{indent}enters tapped unless behold {}", filter(f));
        }
        Ability::EntersTappedUnlessReveal { filter: f, or, .. } => {
            let _ = write!(
                out,
                "{indent}enters tapped unless reveal {} card",
                filter(f)
            );
            if let Some(c) = or {
                let _ = write!(out, " or {}", static_cond(c));
            }
            out.push('\n');
        }
        Ability::EntersTappedIfNotYourTurn => {
            let _ = writeln!(out, "{indent}enters tapped if not your turn");
        }
        Ability::EntersTappedIf(c) => {
            let _ = writeln!(out, "{indent}enters tapped if {}", static_cond(c));
        }
        Ability::EntersWithIf {
            n,
            kind,
            cond,
            first,
            more,
        } => {
            let mut what = format!(
                "{n} {} {}",
                kind.name(),
                if *n == 1 { "counter" } else { "counters" }
            );
            if let Some((m, k)) = more {
                let _ = write!(
                    what,
                    " and {m} {} {}",
                    k.name(),
                    if *m == 1 { "counter" } else { "counters" }
                );
            }
            if *first {
                let _ = writeln!(out, "{indent}if {}, enters with {what}", static_cond(cond));
            } else if let StaticCond::Not(inner) = cond {
                let _ = writeln!(
                    out,
                    "{indent}enters with {what} unless {}",
                    static_cond(inner)
                );
            } else {
                let _ = writeln!(out, "{indent}enters with {what} if {}", static_cond(cond));
            }
        }
        Ability::AttackUnless {
            cond,
            attack,
            block,
            negated,
        } => {
            let what = match (attack, block) {
                (true, true) => "attack or block",
                (true, false) => "attack",
                _ => "block",
            };
            let word = if *negated { "if" } else { "unless" };
            let _ = writeln!(out, "{indent}can't {what} {word} {}", static_cond(cond));
        }
        Ability::Companion(text) => {
            let _ = writeln!(out, "{indent}companion \"{text}\"");
        }
        Ability::DeckAnyNumber => {
            let _ = writeln!(out, "{indent}deck any number");
        }
        Ability::DeckUpTo(n) => {
            let _ = writeln!(out, "{indent}deck up to {n}");
        }
        Ability::KeepsDamage => {
            let _ = writeln!(out, "{indent}damage isn't removed during cleanup");
        }
        Ability::LevelBand { min, max, pt } => {
            let range = match max {
                Some(m) => format!("{min} to {m}"),
                None => format!("{min} or more"),
            };
            let _ = writeln!(out, "{indent}levels {range} pt {}/{}", pt.0, pt.1);
        }
        Ability::Uncounterable => {
            let _ = writeln!(out, "{indent}this spell can't be countered");
        }
        Ability::Uncopyable => {
            let _ = writeln!(out, "{indent}this spell can't be copied");
        }
        Ability::CastTargetTapped { creature } => {
            let _ = writeln!(
                out,
                "{indent}cast target tapped {}",
                if *creature { "creature" } else { "permanent" }
            );
        }
        Ability::XMaxPlayers => {
            let _ = writeln!(out, "{indent}x at most players");
        }
        Ability::AsTransforms(effects) => {
            body(out, indent, "as this transforms", effects, &[], groups);
        }
        Ability::UncounterableIf {
            cond,
            unpreventable,
        } => {
            let and = if *unpreventable {
                " and the damage can't be prevented"
            } else {
                ""
            };
            let _ = writeln!(
                out,
                "{indent}if {}, this spell can't be countered{and}",
                static_cond(cond)
            );
        }
        Ability::EquipDiscount { n, equipment } => {
            let word = if *equipment { "equipment" } else { "equip" };
            let _ = writeln!(
                out,
                "{indent}{word} abilities targeting this cost {{{n}}} less"
            );
        }
        Ability::AuraStays => {
            let _ = writeln!(out, "{indent}protection doesn't remove this");
        }
        Ability::TwoPlayer(l) => {
            let _ = writeln!(
                out,
                "{indent}{}",
                match l {
                    crate::ast::TwoPlayerLine::AsTransformsChooseOpponent => {
                        "as this transforms choose opponent"
                    }
                    crate::ast::TwoPlayerLine::ChosenPlayerLosesYouWin => {
                        "when chosen player loses you win"
                    }
                }
            );
        }
        Ability::StationLevel { n, keywords } => {
            let ks: Vec<&str> = keywords.iter().map(|k| k.name()).collect();
            let _ = writeln!(out, "{indent}station {n}: {}", ks.join(", "));
        }
        Ability::ClassLevel { level, cost } => {
            let _ = writeln!(out, "{indent}level {level} {cost}");
        }
        Ability::ToSolve(c) => {
            let _ = writeln!(out, "{indent}to solve {}", static_cond(c));
        }
        Ability::Solved(inner) => {
            let mut tmp = String::new();
            self::ability(&mut tmp, inner, indent, groups);
            let _ = write!(out, "{indent}solved {}", &tmp[indent.len()..]);
        }
        Ability::CrewsAs {
            saddles,
            toughness,
            plus,
        } => {
            let _ = writeln!(
                out,
                "{indent}{}crews {}",
                if *saddles { "saddles and " } else { "" },
                if *toughness {
                    "using toughness".to_string()
                } else {
                    format!("plus {plus}")
                }
            );
        }
        Ability::AsTurnedFaceUp { enters, kind, n } => {
            let _ = writeln!(
                out,
                "{indent}as {}turned face up put {} {}",
                if *enters { "enters or " } else { "" },
                num(*n),
                counter(*kind, *n)
            );
        }
        Ability::MayLook {
            top,
            face_down,
            opponents,
        } => {
            let _ = writeln!(
                out,
                "{indent}may look{}{}{}",
                if *top { " top" } else { "" },
                if *face_down { " face-down" } else { "" },
                if *opponents { " opponents" } else { "" }
            );
        }
        Ability::CardGrant {
            filter: f,
            zone,
            players,
            each,
            grant,
            cond,
        } => {
            let cond = match cond {
                None => String::new(),
                Some(StaticCond::DuringYourTurn) => "during your turn, ".to_string(),
                Some(StaticCond::NotYourTurn) => "during turns other than yours, ".to_string(),
                Some(StaticCond::During(antikythera_core::card::TurnTime::YourMain)) => {
                    "during your main phase, ".to_string()
                }
                Some(c) => format!("as long as {}, ", static_cond(c)),
            };
            let cards = match &f.or {
                Some(alt) if f.alt_card => {
                    let base = Filter {
                        or: None,
                        alt_card: false,
                        ..f.clone()
                    };
                    format!("{} card or {} card", filter(&base), filter(alt))
                }
                // "you may play cards from your graveyard": any card.
                _ if *f == Filter::default() => "card".to_string(),
                _ => format!("{} card", filter(f)),
            };
            let place = match (players, zone) {
                (true, antikythera_core::state::Zone::Hand) => "each player's hand",
                (true, _) => "each player's graveyard",
                (false, antikythera_core::state::Zone::Hand) => "your hand",
                (false, _) => "your graveyard",
            };
            let cost = |c: &Option<antikythera_core::mana::ManaCost>| match c {
                Some(c) => format!(" {c}"),
                None => String::new(),
            };
            let what = match grant {
                crate::ast::Granted::Flashback(c) => format!("flashback{}", cost(c)),
                crate::ast::Granted::Mayhem(c) => format!("mayhem{}", cost(c)),
                crate::ast::Granted::Warp(c) => format!("warp {c}"),
                crate::ast::Granted::Miracle(c) => format!("miracle {c}"),
                crate::ast::Granted::Retrace => "retrace".to_string(),
                crate::ast::Granted::Foretell => "foretell".to_string(),
                crate::ast::Granted::Sneak(c) => format!("sneak {c}"),
                crate::ast::Granted::Cast(r) => format!(
                    "{}{}",
                    if r.lands { "play" } else { "cast" },
                    grave_rider(r)
                ),
                crate::ast::Granted::JumpStart => "jump start".to_string(),
                crate::ast::Granted::BeamMeUp => "beam me up".to_string(),
                crate::ast::Granted::Ability(a) => {
                    let mut tmp = String::new();
                    self::ability(&mut tmp, a, "", groups);
                    tmp.trim_end().to_string()
                }
            };
            let _ = writeln!(
                out,
                "{indent}static {cond}{}{} in {place}: has {what}",
                if *each { "each " } else { "" },
                cards.trim_start()
            );
        }
        Ability::CastFree {
            spells,
            from_hand,
            max,
            limit,
        } => {
            use antikythera_core::card::FreeCastLimit;
            let mut s = format!("{indent}cast free");
            match limit {
                FreeCastLimit::Always => {}
                FreeCastLimit::OnceYourTurns => s.push_str(" once your turns"),
                FreeCastLimit::FirstEachPlayer => s.push_str(" first each player"),
            }
            if *from_hand {
                s.push_str(" from hand");
            }
            s.push_str(" spells");
            if *spells != Filter::default() {
                let _ = write!(s, " {}", filter(spells));
            }
            if let Some(m) = max {
                let _ = match m {
                    crate::ast::CountExpr::Permanents(f) => write!(s, " max count {}", filter(f)),
                    other => write!(s, " max {}", count_expr_text(other)),
                };
            }
            let _ = writeln!(out, "{s}");
        }
        Ability::PlayFromTop {
            lands,
            spells,
            once,
            more,
        } => {
            let mut s = format!("{indent}play from top");
            if *once {
                s.push_str(" once");
            }
            s.push_str(&top_play_body(*lands, spells.as_ref(), more));
            let _ = writeln!(out, "{s}");
        }
        Ability::PlayExiled {
            look: true,
            lands: false,
            spells: None,
            ..
        } => {
            let _ = writeln!(out, "{indent}may look exiled");
        }
        Ability::PlayExiled {
            lands,
            spells,
            your_turn,
            owned,
            look,
            more,
        } => {
            let mut s = format!("{indent}play exiled");
            if *look {
                s.push_str(" look");
            }
            if *your_turn {
                s.push_str(" your turn");
            }
            if *owned {
                s.push_str(" owned");
            }
            if more.not_owned {
                s.push_str(" not owned");
            }
            if let Some(k) = more.counter {
                let _ = write!(s, " with {} counter", k.name());
            }
            if more.once {
                s.push_str(" once");
            }
            if more.once_late {
                s.push_str(" late");
            }
            if more.free {
                s.push_str(" free");
            }
            if more.this_turn {
                s.push_str(" this turn");
            }
            if more.the_card {
                s.push_str(" the card");
            }
            if more.flash {
                s.push_str(" flash");
            }
            if more.any_type {
                s.push_str(" any type");
            }
            if more.any_color {
                s.push_str(" any color");
            }
            if more.finality {
                s.push_str(" finality");
            }
            if more.life {
                s.push_str(" pay life");
            }
            if more.remove > 0 {
                let _ = write!(s, " remove {}", more.remove);
            }
            if *lands {
                s.push_str(" lands");
            }
            if let Some(f) = spells {
                if *lands {
                    s.push_str(" and");
                }
                s.push_str(" spells");
                if *f != Filter::default() {
                    let _ = write!(s, " {}", filter(f));
                }
            }
            if let Some(c) = &more.condition {
                let _ = write!(s, " if {}", static_cond(c));
            }
            let _ = writeln!(out, "{s}");
        }
        Ability::TopRevealed {
            hands: true,
            opponents: true,
            ..
        } => {
            let _ = writeln!(out, "{indent}hands revealed opponents");
        }
        Ability::TopRevealed {
            hands: true,
            players: false,
            ..
        } => {
            let _ = writeln!(out, "{indent}hand revealed");
        }
        Ability::TopRevealed { hands: true, .. } => {
            let _ = writeln!(out, "{indent}hands revealed players");
        }
        Ability::TopRevealed { players, .. } => {
            let _ = writeln!(
                out,
                "{indent}top revealed{}",
                if *players { " players" } else { "" }
            );
        }
        Ability::ExtraVote { optional } => {
            let _ = writeln!(
                out,
                "{indent}extra vote{}",
                if *optional { " may" } else { "" }
            );
        }
        Ability::CombatTax {
            scope,
            generic,
            per,
            cond,
        } => {
            use antikythera_core::card::TaxScope;
            let (what, those) = match scope {
                TaxScope::AttackingYou {
                    planeswalkers: true,
                    ..
                } => ("attacking you or planeswalkers", ""),
                TaxScope::AttackingYou { those, .. } => {
                    ("attacking you", if *those { " those" } else { "" })
                }
                TaxScope::Enchanted {
                    attack: true,
                    block: true,
                } => ("enchanted attack or block", ""),
                TaxScope::Enchanted { attack: true, .. } => ("enchanted attack", ""),
                TaxScope::Enchanted { .. } => ("enchanted block", ""),
                TaxScope::EnchantedBlocked => ("enchanted blocked", ""),
                TaxScope::Blocking => ("blocking", ""),
                TaxScope::This {
                    attack: true,
                    block: true,
                } => ("this attack or block", ""),
                TaxScope::This { attack: true, .. } => ("this attack", ""),
                TaxScope::This { .. } => ("this block", ""),
            };
            let amount = match per {
                Some(n) => format!("{{X}} {}", num(*n)),
                None => format!("{{{generic}}}"),
            };
            let cond = cond
                .as_ref()
                .map_or_else(String::new, |c| format!(" as long as {}", static_cond(c)));
            let _ = writeln!(out, "{indent}tax {what} {amount}{those}{cond}");
        }
        Ability::PowerUpAgain => {
            let _ = writeln!(out, "{indent}power-up again");
        }
        Ability::YouCantSacrifice(f) => {
            let _ = writeln!(out, "{indent}you can't sacrifice {}", filter(f));
        }
        Ability::ExhaustAgain => {
            let _ = writeln!(out, "{indent}exhaust again");
        }
        Ability::CantBeSacrificed { token } => {
            let _ = writeln!(
                out,
                "{indent}cant be sacrificed{}",
                if *token { " token" } else { "" }
            );
        }
        Ability::HandSize { whose, delta, set } => {
            let who = match whose {
                Who::Opponents => " opponents",
                Who::Any => " players",
                Who::You => "",
            };
            let d = match delta {
                None => "none".to_string(),
                Some(n) if *set => n.to_string(),
                Some(n) => format!("{n:+}"),
            };
            let _ = writeln!(out, "{indent}hand size{who} {d}");
        }
        Ability::HexproofFrom(f) => {
            let _ = writeln!(out, "{indent}hexproof from {}", card_filter(f));
        }
        Ability::Untargetable {
            from,
            spells,
            abilities,
            opponents,
        } => {
            let _ = writeln!(
                out,
                "{indent}untargetable by {}",
                untargetable_words(from, *spells, *abilities, *opponents)
            );
        }
        Ability::OpeningHand => {
            let _ = writeln!(out, "{indent}opening hand");
        }
        Ability::PayLifeFor {
            filter: f,
            color,
            all,
        } => {
            let sym = format!("{{{}}}", color.letter());
            if *all {
                let _ = writeln!(out, "{indent}pay life for each {sym}");
            } else {
                let subject = if *f == Filter::default() {
                    String::new()
                } else {
                    format!(" {}", filter(f))
                };
                let _ = writeln!(out, "{indent}spells{subject} you cast pay life for {sym}");
            }
        }
        Ability::DashLess(n) => {
            let _ = writeln!(out, "{indent}dash costs {{{n}}} less");
        }
        Ability::PlotLess(n) => {
            let _ = writeln!(out, "{indent}plotting costs {{{n}}} less");
        }
        Ability::AttachOnly(f) => {
            let _ = writeln!(out, "{indent}attached only to {}", filter(f));
        }
        Ability::TargetedLife(n) => {
            let _ = writeln!(
                out,
                "{indent}spells your opponents cast that target this cost {n} life more"
            );
        }
        Ability::OpeningHandReveal {
            step,
            whose,
            after,
            effects,
        } => {
            let head = format!(
                "opening hand reveal {}first {}{}",
                if *whose == Who::You { "your " } else { "" },
                if *step == Step::Upkeep {
                    "upkeep"
                } else {
                    "main"
                },
                if *after { " after" } else { "" }
            );
            body(out, indent, &head, effects, &[], groups);
        }
        Ability::TriggerAgain {
            filter: f,
            entering,
            battlefield,
            cause,
            suppress,
            condition,
            emblems,
        } => {
            let when = entering.as_ref().map_or(String::new(), |e| {
                let verb = match cause {
                    antikythera_core::card::TriggerCause::Enters
                    | antikythera_core::card::TriggerCause::EntersOrDies
                    | antikythera_core::card::TriggerCause::YouGainLife => "enters",
                    antikythera_core::card::TriggerCause::Dies => "dies",
                    antikythera_core::card::TriggerCause::Attacks => "attacks",
                };
                let or_dies = if *cause == antikythera_core::card::TriggerCause::EntersOrDies {
                    " or dies"
                } else {
                    ""
                };
                format!(
                    " when {} {verb}{}{or_dies}{}",
                    filter(e),
                    if *battlefield { " the battlefield" } else { "" },
                    if *emblems { " and emblems you own" } else { "" }
                )
            });
            let when = if *cause == antikythera_core::card::TriggerCause::YouGainLife {
                " when you gain life".to_string()
            } else {
                when
            };
            let cond = condition
                .as_ref()
                .map_or(String::new(), |c| format!(" as long as {}", static_cond(c)));
            let _ = writeln!(
                out,
                "{indent}trigger {} {}{when}{cond}",
                if *suppress { "never" } else { "again" },
                filter(f)
            );
        }
        Ability::Unpreventable { from, combat } => {
            let _ = writeln!(
                out,
                "{indent}{}damage from {} can't be prevented",
                if *combat { "combat " } else { "" },
                from.as_ref().map_or_else(|| "this".to_string(), filter)
            );
        }
        Ability::UntapLimit {
            players,
            n,
            filter: f,
        } => {
            let who = if *players == antikythera_core::card::RulePlayers::Opponents {
                "opponents"
            } else {
                "players"
            };
            let _ = writeln!(out, "{indent}{who} can't untap more than {n} {}", filter(f));
        }
        Ability::ActivateRule {
            class,
            of,
            twice,
            your_turn,
            wording,
            cond,
        } => {
            use antikythera_core::card::{
                ACTIVATE_RULE_ANY_TURN, ACTIVATE_RULE_HER, ACTIVATE_RULE_THE, AbilityClass,
            };
            let mut s = format!("{indent}you may activate ");
            if wording & ACTIVATE_RULE_THE != 0 {
                s.push_str("the ");
            }
            if wording & ACTIVATE_RULE_HER != 0 {
                s.push_str("her ");
            }
            s.push_str(match class {
                AbilityClass::Equip => "equip abilities",
                AbilityClass::Keyword(_) => "boast abilities",
                _ => "loyalty abilities",
            });
            match of {
                Some(f) => {
                    let _ = write!(s, " of {}", filter(f));
                }
                None if *class == AbilityClass::Loyalty && wording & ACTIVATE_RULE_HER == 0 => {
                    s.push_str(" of this");
                }
                None => {}
            }
            if *twice {
                s.push_str(" twice each turn");
            } else {
                s.push_str(" any time instant");
                if wording & ACTIVATE_RULE_ANY_TURN != 0 {
                    s.push_str(" any turn");
                }
            }
            if *your_turn {
                s.push_str(" during your turn");
            }
            if let Some(c) = cond {
                let _ = write!(s, " as long as {}", static_cond(c));
            }
            let _ = writeln!(out, "{s}");
        }
        Ability::NoLegendRuleFor { filter: f } => {
            let _ = writeln!(out, "{indent}legend rule doesn't apply to {}", filter(f));
        }
        Ability::CantAttackYou {
            filter: f,
            block_only: true,
            ..
        } => {
            let _ = writeln!(out, "{indent}ban blocking yours {}", filter(f));
        }
        Ability::CantAttackYou {
            filter: f,
            planeswalkers,
            block_yours,
            ..
        } => {
            let _ = writeln!(
                out,
                "{indent}ban attacking you{}{} {}",
                if *planeswalkers {
                    " or planeswalkers"
                } else {
                    ""
                },
                if *block_yours {
                    " or blocking yours"
                } else {
                    ""
                },
                filter(f)
            );
        }
        Ability::CantBeCast(f) => {
            let _ = writeln!(out, "{indent}ban casting {}", filter(f));
        }
        Ability::CantEnterFrom { filter: f, zones } => {
            let _ = writeln!(
                out,
                "{indent}ban entering {} from {}",
                filter(f),
                lock_zones_words(*zones, "and")
            );
        }
        Ability::CantCastFrom { filter: f, zones } => {
            let what = if *f == Filter::default() {
                String::new()
            } else {
                format!("{} ", filter(f))
            };
            let _ = writeln!(
                out,
                "{indent}ban casting {what}from {}",
                lock_zones_words(*zones, "or")
            );
        }
        Ability::CastLimitOf {
            players,
            filter: f,
            additional: true,
        } if *players == antikythera_core::card::RulePlayers::Each => {
            let _ = writeln!(
                out,
                "{indent}each player who has cast {} spell this turn can't cast additional",
                filter(f)
            );
        }
        Ability::CastLimitOf {
            players, filter: f, ..
        } => {
            let _ = writeln!(
                out,
                "{indent}{} can't cast more than one {} spell each turn",
                rule_players_word(*players),
                filter(f)
            );
        }
        Ability::CantCastBy { players, filter: f } => {
            let what = if *f == Filter::default() {
                "spell".to_string()
            } else {
                format!("{} spell", filter(f))
            };
            let _ = writeln!(
                out,
                "{indent}{} can't cast {what}",
                cant_players_word(*players)
            );
        }
        Ability::ActivationCost {
            sources,
            by,
            more,
            min_one,
            class,
            activator,
            per,
            pay,
        } => {
            use antikythera_core::card::{AbilityClass, RulePlayers};
            if *pay {
                let _ = writeln!(
                    out,
                    "{indent}equip costs you pay cost {{{by}}} {}",
                    if *more { "more" } else { "less" }
                );
                return;
            }
            let head = match class {
                AbilityClass::All | AbilityClass::NonMana if activator.is_some() => "abilities",
                AbilityClass::All | AbilityClass::NonMana => "activated abilities",
                AbilityClass::Keyword(k) => match k {
                    antikythera_core::card::ActivatedKeyword::Boast => "boast abilities",
                    antikythera_core::card::ActivatedKeyword::Exhaust => "exhaust abilities",
                    antikythera_core::card::ActivatedKeyword::PowerUp => "power-up abilities",
                    antikythera_core::card::ActivatedKeyword::Ninjutsu => "ninjutsu abilities",
                },
                AbilityClass::Equip => "equip abilities",
                AbilityClass::Loyalty => "loyalty abilities",
            };
            let who = match activator {
                Some(RulePlayers::You) => " you activate",
                Some(_) => " your opponents activate",
                None => "",
            };
            let of = match sources {
                crate::ast::ActivationSources::Filter(f) => format!(" of {}", filter(f)),
                crate::ast::ActivationSources::Any => String::new(),
                crate::ast::ActivationSources::ChosenName => {
                    " of sources with chosen name".to_string()
                }
            };
            let _ = writeln!(
                out,
                "{indent}{head}{who}{of} cost {{{by}}} {}{}{}{}",
                if *more { "more" } else { "less" },
                per.map_or_else(String::new, |n| format!(" {}", num(n))),
                if *class == AbilityClass::NonMana {
                    " unless mana"
                } else {
                    ""
                },
                if *min_one { " min one" } else { "" }
            );
        }
        Ability::PlayerStatic { kind, cond } => {
            use antikythera_core::card::PlayerStaticKind as K;
            let head = match kind {
                K::ActivationCost { .. } => unreachable!("Ability::ActivationCost"),
                K::CantCast { .. } => unreachable!("Ability::CantBeCast"),
                K::CantCastBy { .. } => unreachable!("Ability::CantCastBy"),
                K::CastLimitOf { .. } => unreachable!("Ability::CastLimitOf"),
                K::CantEnterFrom { .. } => unreachable!("Ability::CantEnterFrom"),
                K::CantCastFrom { .. } => unreachable!("Ability::CantCastFrom"),
                K::CantPlayLands(ps) => format!("{} can't play lands", cant_players_word(*ps)),
                K::PlayFrom { players, hand: true } => {
                    format!("{} can't play from hand", cant_players_word(*players))
                }
                K::PlayFrom { players, hand: false } => {
                    format!("{} cast only from hand", cant_players_word(*players))
                }
                K::Hexproof => "you have hexproof".to_string(),
                K::Shroud => "you have shroud".to_string(),
                K::CantGetPoison => "you can't get poison counters".to_string(),
                K::ForetellCheaperAnyTurn => "foretelling cheaper any turn".to_string(),
                K::ProtectionFromOpponents => "you have protection from opponents".to_string(),
                K::EnchantedUntargetable(antikythera_core::card::TargetBan::Opponents) => {
                    "enchanted can't be targeted by opponents".to_string()
                }
                K::EnchantedUntargetable(antikythera_core::card::TargetBan::Spells) => {
                    "enchanted can't be targeted by spells".to_string()
                }
                K::EnchantedUntargetable(
                    antikythera_core::card::TargetBan::OpponentSpellsColored(_),
                ) => unreachable!("only `Effect::CantBeTargeted` bans by color"),
                K::Flagbearer => "flagbearer rule".to_string(),
                K::ActivateAsHaste => "activate as though haste".to_string(),
                K::FirstEquipFree { your_turns: false } => "first equip free".to_string(),
                K::FirstEquipFree { your_turns: true } => {
                    "first equip free during your turns".to_string()
                }
                K::CyclingFree => "cycling free".to_string(),
                K::LandsFromGraveyard => "you may play lands from your graveyard".to_string(),
                K::TopHasPlot => "top card has plot".to_string(),
                K::PlotFromTop => "may plot from top".to_string(),
                K::KeepRedMana => "you don't lose unspent red mana".to_string(),
                K::KeepGreenMana => "you don't lose unspent green mana".to_string(),
                K::PlayersKeepMana => "players don't lose unspent mana".to_string(),
                K::LostManaBecomesRed => "lost mana becomes red".to_string(),
                K::LostManaBecomesColorless => "lost mana becomes colorless".to_string(),
                K::DiceAdvantage => "dice advantage".to_string(),
                K::PayLifeExiles => "paid life exiles from library".to_string(),
                K::UnlockCost { by } => format!("unlock costs you pay cost {{{by}}} less"),
                K::ChosenName(ban) => match ban {
                    antikythera_core::card::NameBan::Cast => "spells with chosen name can't be cast",
                    antikythera_core::card::NameBan::CastOpponents => {
                        "your opponents can't cast spells with chosen name"
                    }
                    antikythera_core::card::NameBan::ActivateNonMana => {
                        "activated abilities of sources with chosen name can't be activated unless mana"
                    }
                    antikythera_core::card::NameBan::Activate => {
                        "activated abilities of sources with chosen name can't be activated"
                    }
                }
                .to_string(),
                K::ExiledName { players, any } => format!(
                    "spells with same name as {} can't be cast{}",
                    if *any { "card exiled with this" } else { "exiled card" },
                    if *players == antikythera_core::card::RulePlayers::Opponents {
                        " by opponents"
                    } else {
                        ""
                    }
                ),
                K::CantLose => "you can't lose the game".to_string(),
                K::CantWin => "you can't win the game".to_string(),
                K::ExileInsteadOfLosing => {
                    "lose game instead exile this and life starting".to_string()
                }
                K::NoOpponentSacrifice => "opponents can't make you sacrifice".to_string(),
                K::LifeCantChange => "your life total can't change".to_string(),
                K::DamageAsInfect => "damage to you as infect".to_string(),
                K::LifeFloor { n, .. } => format!("life floor {n}"),
                K::Silence {
                    players: antikythera_core::card::RulePlayers::Opponents,
                    during: antikythera_core::card::SilenceWhen::YourTurn,
                    activate: antikythera_core::card::ActivateBan::None,
                } => "opponents can't cast spells during your turn".to_string(),
                K::Silence {
                    players: antikythera_core::card::RulePlayers::Each,
                    during: antikythera_core::card::SilenceWhen::NotOwnTurn,
                    activate: antikythera_core::card::ActivateBan::None,
                } => "players can cast spells only during their own turns".to_string(),
                K::Silence {
                    players: antikythera_core::card::RulePlayers::Opponents,
                    during: antikythera_core::card::SilenceWhen::NotSorcery,
                    activate: antikythera_core::card::ActivateBan::None,
                } => "opponents can cast spells only as sorcery".to_string(),
                K::Silence {
                    during: antikythera_core::card::SilenceWhen::Attacking,
                    ..
                } => "defending player can't cast spells while attacking".to_string(),
                K::NoZeroLifeLoss => "you don't lose for zero life".to_string(),
                K::PlayersCantGetCounters => "players can't get counters".to_string(),
                K::OnlyManaLoyalty(_) => {
                    "enchanted player can't activate unless mana or loyalty".to_string()
                }
                K::LoyaltyCostAdd { n } => {
                    format!("loyalty abilities you activate cost additional +{n}")
                }
                K::KeepZeroLoyalty => "planeswalkers you control stay at zero loyalty".to_string(),
                K::OneAttackerOnThis => "one attacker each combat on this".to_string(),
                K::OneAttackerPerPlaneswalker => {
                    "planeswalkers you control one attacker each combat".to_string()
                }
                K::TappedCanBlock => "tapped creatures you control can block".to_string(),
                K::OneCombatant { block } => format!(
                    "no more than one creature can {} each combat",
                    if *block { "block" } else { "attack" }
                ),
                K::ExposeOpponentsCreatures => "creatures your opponents control exposed".to_string(),
                K::ExposeToYou { permanents: false } => {
                    "creatures your opponents control exposed to you".to_string()
                }
                K::ExposeToYou { permanents: true } => {
                    "your opponents and permanents your opponents control exposed to you"
                        .to_string()
                }
                K::HandSizeCount { opponents, n } => format!(
                    "hand size{} {}",
                    if *opponents { " opponents" } else { "" },
                    num(*n)
                ),
                K::Rule(antikythera_core::card::RuleKind::NoLifeGain) => {
                    "players can't gain life".to_string()
                }
                K::Rule(antikythera_core::card::RuleKind::DamageCantBePrevented) => {
                    "damage can't be prevented".to_string()
                }
                K::Rule(antikythera_core::card::RuleKind::CombatDamageCantBePrevented) => {
                    "combat damage can't be prevented".to_string()
                }
                K::Rule(antikythera_core::card::RuleKind::NothingCountered) => {
                    "spells and abilities can't be countered".to_string()
                }
                K::Rule(antikythera_core::card::RuleKind::GraveyardUntargetable) => {
                    "graveyard cards can't be targeted".to_string()
                }
                K::Rule(antikythera_core::card::RuleKind::NoDraw) => "players can't draw cards".to_string(),
                K::Rule(antikythera_core::card::RuleKind::NoSearch) => {
                    "players can't search libraries".to_string()
                }
                K::Rule(antikythera_core::card::RuleKind::NoPlayFromHand) => {
                    "players can't play cards from hand".to_string()
                }
                K::Rule(antikythera_core::card::RuleKind::NoPhaseIn) => {
                    "permanents can't phase in".to_string()
                }
                K::Rule(antikythera_core::card::RuleKind::NoDrawOrLifeGain) => {
                    "players can't draw cards or gain life".to_string()
                }
                K::CastLimit(ps) => format!(
                    "{} can't cast more than one spell each turn",
                    rule_players_word(*ps)
                ),
                K::DrawLimit(ps) => format!(
                    "{} can't draw more than one card each turn",
                    rule_players_word(*ps)
                ),
                K::SkipStep { players, step } => {
                    let step = if *step == antikythera_core::turn::Step::Upkeep {
                        "upkeep"
                    } else {
                        "draw"
                    };
                    let head = if *players == antikythera_core::card::RulePlayers::You {
                        format!("skip your {step} step")
                    } else {
                        format!("players skip their {step} steps")
                    };
                    let tail = cond
                        .as_ref()
                        .map(|c| format!(" if {}", static_cond(c)))
                        .unwrap_or_default();
                    let _ = writeln!(out, "{indent}{head}{tail}");
                    return;
                }
                K::CantGainLife(ps) => format!("{} can't gain life", rule_players_word(*ps)),
                K::NoLegendRule { yours: false } => "legend rule doesn't apply".to_string(),
                K::NoLegendRule { yours: true } => {
                    "legend rule doesn't apply to permanents you control".to_string()
                }
                K::FaceUpBan(antikythera_core::card::FaceUpBan::Enchanted) => {
                    "enchanted can't be turned face up".to_string()
                }
                K::FaceUpBan(antikythera_core::card::FaceUpBan::OpponentsYourTurn) => {
                    "opponents permanents can't be turned face up during your turn".to_string()
                }
                K::CantAttackYou { .. } => unreachable!("Ability::CantAttackYou"),
                K::NoLegendRuleFor { .. } => unreachable!("Ability::NoLegendRuleFor"),
                K::ActivateRule { .. } => unreachable!("Ability::ActivateRule"),
                K::UntapLimit { .. } => unreachable!("Ability::UntapLimit"),
                K::Unpreventable { .. } => unreachable!("Ability::Unpreventable"),
                K::Silence {
                    players,
                    during,
                    activate,
                } => format!(
                    "during {} {} can't cast spells{}",
                    match during {
                        antikythera_core::card::SilenceWhen::Combat => "combat",
                        // `NotOwnTurn` and `NotSorcery` are written apart
                        // above; other combinations can't be written.
                        antikythera_core::card::SilenceWhen::YourTurn
                        | antikythera_core::card::SilenceWhen::NotOwnTurn
                        | antikythera_core::card::SilenceWhen::NotSorcery
                        | antikythera_core::card::SilenceWhen::Attacking => "your turn",
                    },
                    match players {
                        antikythera_core::card::RulePlayers::Opponents => "opponents",
                        _ => "players",
                    },
                    match activate {
                        antikythera_core::card::ActivateBan::None => "",
                        antikythera_core::card::ActivateBan::NonMana => " or activate nonmana abilities",
                        antikythera_core::card::ActivateBan::ArtifactsCreaturesEnchantments => {
                            " or activate abilities of artifacts creatures enchantments"
                        }
                    }
                ),
                K::ExtraLands { n, each_player } => format!(
                    "additional land{}{}",
                    if *n == 1 {
                        String::new()
                    } else {
                        format!(" {n}")
                    },
                    if *each_player { " each player" } else { "" }
                ),
            };
            let word = if matches!(kind, K::LifeFloor { if_cond: true, .. }) {
                "if"
            } else {
                "as long as"
            };
            let tail = cond
                .as_ref()
                .map(|c| format!(" {word} {}", static_cond(c)))
                .unwrap_or_default();
            let _ = writeln!(out, "{indent}{head}{tail}");
        }
        Ability::Landwalk(f) => {
            let _ = writeln!(out, "{indent}landwalk {}", filter(f));
        }
        Ability::Protection(f) => {
            if *f == Filter::default() {
                let _ = writeln!(out, "{indent}protection from everything");
            } else if *f
                == (Filter {
                    who: Some(Who::Opponents),
                    ..Filter::default()
                })
            {
                let _ = writeln!(out, "{indent}protection from opponents");
            } else {
                let _ = writeln!(out, "{indent}protection from {}", filter(f));
            }
        }
    }
}

/// `color of choice except blue`, `creature type of choice`, `land type
/// of choice`, `Plains or Island` (`of choice` only with `of_choice`).
fn choice_kind(k: &ChoiceKind, of_choice: bool) -> String {
    let of = if of_choice { " of choice" } else { "" };
    match k {
        ChoiceKind::Colors => format!("colors{of}"),
        ChoiceKind::Color { except } => match except {
            Some(c) => format!("color{of} except {}", format!("{c:?}").to_lowercase()),
            None => format!("color{of}"),
        },
        ChoiceKind::CreatureType { except } => match except {
            Some(t) => format!("creature type{of} except {t}"),
            None => format!("creature type{of}"),
        },
        ChoiceKind::LandType(lands) if lands.len() == 5 || !of_choice => format!("land type{of}"),
        ChoiceKind::LandType(lands) => lands
            .iter()
            .map(|c| crate::render::basic_land_name(*c))
            .collect::<Vec<_>>()
            .join(" or "),
        ChoiceKind::Named(names) => names
            .iter()
            .map(|n| format!("\"{n}\""))
            .collect::<Vec<_>>()
            .join(" or "),
        ChoiceKind::CardName {
            nonland: false,
            look: false,
        } => "card name".to_string(),
        ChoiceKind::CardName {
            nonland: true,
            look: false,
        } => "nonland card name".to_string(),
        ChoiceKind::CardName {
            nonland,
            look: true,
        } => {
            format!("{}card name", if *nonland { "nonland " } else { "" })
        }
        ChoiceKind::CardNameOf(antikythera_core::card::NameKind::Creature) => {
            "creature card name".to_string()
        }
        ChoiceKind::CardNameOf(antikythera_core::card::NameKind::Land) => {
            "land card name".to_string()
        }
        ChoiceKind::CardNameOf(antikythera_core::card::NameKind::NotBasicLand) => {
            "card name except basic land".to_string()
        }
        ChoiceKind::CardNameOf(antikythera_core::card::NameKind::Artifact) => {
            "artifact card name".to_string()
        }
        ChoiceKind::CardNameOf(antikythera_core::card::NameKind::NonartifactNonland) => {
            "nonartifact nonland card name".to_string()
        }
        ChoiceKind::CardNameOf(antikythera_core::card::NameKind::NoncreatureNonland) => {
            "noncreature nonland card name".to_string()
        }
        ChoiceKind::CardNameOf(antikythera_core::card::NameKind::OpponentsRevealedNonland) => {
            "nonland card name from opponents hands".to_string()
        }
        ChoiceKind::CardNameOf(antikythera_core::card::NameKind::NonbasicLand) => {
            "nonbasic land card name".to_string()
        }
        ChoiceKind::Parity => "odd or even".to_string(),
        ChoiceKind::Number {
            min: 0,
            max: u8::MAX,
        } => "number".to_string(),
        ChoiceKind::Number { min, max } => format!("number between {min} and {max}"),
        ChoiceKind::CreatureTypeIn(types) => format!("creature type among {}", types.join(", ")),
        ChoiceKind::CardType { only, .. }
            if only[..] == crate::ast::NONCREATURE_NONLAND_TYPES[..] =>
        {
            "card type except creature or land".to_string()
        }
        ChoiceKind::CardType { only, .. } if only[..] == crate::ast::PERMANENT_TYPES[..] => {
            "permanent type".to_string()
        }
        ChoiceKind::CardType { only, .. } if !only.is_empty() => format!(
            "card type {}",
            only.iter()
                .map(|t| crate::render::type_noun(*t))
                .collect::<Vec<_>>()
                .join(" or ")
        ),
        ChoiceKind::CardType { except, .. } => match except {
            Some(t) => format!("card type except {}", crate::render::type_noun(*t)),
            None => "card type".to_string(),
        },
        ChoiceKind::Player { opponent: true } => "opponent".to_string(),
        ChoiceKind::Player { opponent: false } => "player".to_string(),
        ChoiceKind::OtherCreatureYouControl => "other creature you control".to_string(),
        ChoiceKind::CreatureYouControlAttach => "creature you control attach".to_string(),
    }
}

/// A delayed trigger about its recipient that ends with the turn (CR
/// 603.7c), as written and printed: "when that creature dies this turn".
/// A delayed "this turn" trigger on the object it is about ("When that
/// creature dies this turn"), rather than one that triggers on any event
/// of its kind until the turn ends ("Whenever a creature blocks this
/// turn").
pub(crate) fn about_that_creature(t: &Trigger) -> bool {
    matches!(
        t,
        Trigger::Dies(TriggerObj::This)
            | Trigger::Leaves(TriggerObj::This)
            | Trigger::DiesUnderYourControl
            | Trigger::DiesToYourGraveyard
            | Trigger::LosesControl(TriggerObj::This)
    )
}

pub(crate) fn this_turn_trigger(t: &Trigger) -> &'static str {
    match t {
        Trigger::Leaves(_) => "when that creature leaves the battlefield this turn",
        Trigger::DiesUnderYourControl => "when that creature dies under your control this turn",
        Trigger::DiesToYourGraveyard => "when that creature is put into your graveyard this turn",
        Trigger::LosesControl(_) => "when you lose control of that creature this turn",
        _ => "when that creature dies this turn",
    }
}

/// `spent {B}`, `spent {R}{R}`, `spent 3 red`, `spent treasure`.
fn spent_cond(kind: antikythera_core::card::SpentKind, at_least: u8) -> String {
    use antikythera_core::card::SpentKind;
    match kind {
        SpentKind::Color(c) if at_least <= 2 => {
            format!(
                "spent {}",
                format!("{{{}}}", c.letter()).repeat(at_least as usize)
            )
        }
        SpentKind::Color(c) => format!("spent {at_least} {}", crate::render::color_name(c)),
        SpentKind::Treasure => "spent treasure".to_string(),
        SpentKind::Total => format!("spent {at_least} mana"),
        SpentKind::Snow => format!("spent {}", "{S}".repeat(at_least as usize)),
        SpentKind::Colorless => format!("spent {}", "{C}".repeat(at_least as usize)),
        SpentKind::SameColor => format!("spent {at_least} same"),
        SpentKind::Creature => format!("spent {at_least} from creature"),
        SpentKind::SnowOfItsColors => "spent 1 snow of its colors".to_string(),
        SpentKind::Colors => format!("spent {at_least} colors"),
    }
}

/// A keyword ability with a parameter granted bare: `ward {2}`, `toxic 1`.
pub(crate) fn granted_mechanic(a: &Ability) -> Option<String> {
    match a {
        Ability::Mechanic(crate::ast::Mechanic::Ward(c)) => Some(format!("ward {c}")),
        Ability::Mechanic(crate::ast::Mechanic::WardCost(c)) => {
            Some(format!("ward {}", cost_text(c)))
        }
        Ability::Mechanic(crate::ast::Mechanic::WardAlts(alts)) => {
            Some(format!("ward {}", ward_alts(alts)))
        }
        Ability::Mechanic(crate::ast::Mechanic::Toxic(n)) => Some(format!("toxic {n}")),
        Ability::Mechanic(crate::ast::Mechanic::Firebending(Num::N(n))) => {
            Some(format!("firebending {n}"))
        }
        Ability::Mechanic(crate::ast::Mechanic::Poisonous(n)) => Some(format!("poisonous {n}")),
        Ability::Mechanic(crate::ast::Mechanic::Frenzy(n)) => Some(format!("frenzy {n}")),
        Ability::Mechanic(crate::ast::Mechanic::Absorb(n)) => Some(format!("absorb {n}")),
        Ability::Mechanic(crate::ast::Mechanic::Afflict(n)) => Some(format!("afflict {n}")),
        Ability::Mechanic(crate::ast::Mechanic::Annihilator(n)) => Some(format!("annihilator {n}")),
        Ability::Mechanic(crate::ast::Mechanic::Provoke) => Some("provoke".to_string()),
        Ability::Mechanic(crate::ast::Mechanic::Mentor) => Some("mentor".to_string()),
        Ability::Mechanic(crate::ast::Mechanic::Afterlife(n)) => Some(format!("afterlife {n}")),
        Ability::Mechanic(crate::ast::Mechanic::Outlast(c)) => Some(format!("outlast {c}")),
        Ability::Protection(f) if *f == Filter::default() => {
            Some("protection from everything".to_string())
        }
        Ability::Protection(f)
            if *f
                == (Filter {
                    who: Some(Who::Opponents),
                    ..Filter::default()
                }) =>
        {
            Some("protection from opponents".to_string())
        }
        Ability::Protection(f) => Some(format!("protection from {}", filter(f))),
        Ability::Landwalk(f) => Some(format!("landwalk {}", filter(f))),
        Ability::HexproofFrom(f) => Some(format!("hexproof from {}", card_filter(f))),
        _ => None,
    }
}

/// The stat of `StatusQuals::stat_span` as the filter names it ("power",
/// "toughness", "mana value").
pub(crate) fn stat_span_word(stat: antikythera_core::card::Stat) -> &'static str {
    match stat {
        antikythera_core::card::Stat::Power => "power",
        antikythera_core::card::Stat::Toughness => "toughness",
        antikythera_core::card::Stat::ManaValue => "mana value",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::parse;

    #[test]
    fn format_is_a_fixed_point() {
        let src = "card \"Siege-Gang Commander\" {\n  cost {3}{R}{R}\n  type Creature — Goblin\n  pt 2/2\n  triggered whenever this enters: create 3 \"Goblin\"\n  activated {1}{R}, sacrifice Goblin you control: deal 2 damage to any target\n}\n";
        let cards = parse(src).unwrap();
        let text = format(&cards[0]);
        assert_eq!(text, src);
        assert_eq!(parse(&text).unwrap(), cards);
    }

    #[test]
    fn target_spec_round_trips() {
        for (ws, spec) in crate::parse::TARGETS {
            let _ = ws;
            let cards = parse(&format!(
                "card \"X\" {{\n  type Instant\n  spell: destroy {}\n}}\n",
                target_phrase(*spec)
            ))
            .unwrap();
            let Ability::Spell { targets, .. } = &cards[0].abilities[0] else {
                panic!()
            };
            assert_eq!(targets, &[Target::Spec(*spec)], "{}", target_phrase(*spec));
        }
    }
}

/// Whom a player-level "can't" binds, as the DSL writes it.
pub fn rule_players_word(ps: antikythera_core::card::RulePlayers) -> &'static str {
    match ps {
        antikythera_core::card::RulePlayers::Each => "each player",
        antikythera_core::card::RulePlayers::You => "you",
        antikythera_core::card::RulePlayers::Opponents => "opponents",
        antikythera_core::card::RulePlayers::Enchanted => "enchanted player",
        antikythera_core::card::RulePlayers::AttackedYou => "opponents who attacked you",
    }
}

/// What a player can't do: "play lands", "cast creature spells".
pub fn player_rule_words(kind: antikythera_core::card::PlayerRuleKind) -> &'static str {
    match kind {
        antikythera_core::card::PlayerRuleKind::CantPlayLands => "play lands",
        antikythera_core::card::PlayerRuleKind::CantCastCreatureSpells => "cast creature spells",
        antikythera_core::card::PlayerRuleKind::CantGainLife
        | antikythera_core::card::PlayerRuleKind::CantGainLifeForGame => "gain life",
        antikythera_core::card::PlayerRuleKind::LifeFloorOne => "have life floor",
        antikythera_core::card::PlayerRuleKind::CantLose => "lose the game",
        antikythera_core::card::PlayerRuleKind::LifeCantChange => "change life",
        antikythera_core::card::PlayerRuleKind::CantCastSpells => "cast spells",
        // Worded apart (`ignore legend rule this turn`).
        antikythera_core::card::PlayerRuleKind::NoLegendRule => "ignore the legend rule",
    }
}

/// `them`, `those creatures`, `those permanents` (`Recipient::Those`).
pub(crate) fn those_word(t: crate::ast::Those) -> &'static str {
    match t {
        crate::ast::Those::Them => "them",
        crate::ast::Those::Spells => "those spells",
        crate::ast::Those::Exiled => "exiled them",
        crate::ast::Those::ExiledAll => "all exiled this way",
        crate::ast::Those::Creatures => "those creatures",
        crate::ast::Those::Permanents => "those permanents",
        crate::ast::Those::Controlled => "controlled this way",
    }
}

/// `choose one or more`, `choose up to 2`, `choose one unchosen [this
/// turn]`.
fn mode_head_dsl(head: crate::ast::ModeHead) -> String {
    match head {
        crate::ast::ModeHead::OneOrMore => "choose one or more".to_string(),
        crate::ast::ModeHead::AnyNumber => "choose any number".to_string(),
        crate::ast::ModeHead::OneOrBoth => "choose one or both".to_string(),
        crate::ast::ModeHead::UpTo(n) => format!("choose up to {n}"),
        crate::ast::ModeHead::Unchosen {
            this_turn,
            stop,
            lose,
        } => format!(
            "choose one unchosen{}{}{}",
            if this_turn { " this turn" } else { "" },
            if lose > 0 {
                format!(" and you lose {lose} life")
            } else {
                String::new()
            },
            if stop { " stop" } else { "" }
        ),
        crate::ast::ModeHead::UpToNum(n) => format!("choose up to {}", num(n)),
        crate::ast::ModeHead::ReturnTargets(n) => format!("choose up to {n} return targets"),
        crate::ast::ModeHead::Repeat { n, up_to } => {
            format!("choose {}{n} repeat", if up_to { "up to " } else { "" })
        }
    }
}

/// An activated ability keyword as a word: `power-up`, `exhaust`.
pub fn activated_keyword_word(k: antikythera_core::card::ActivatedKeyword) -> &'static str {
    match k {
        antikythera_core::card::ActivatedKeyword::Boast => "boast",
        antikythera_core::card::ActivatedKeyword::Exhaust => "exhaust",
        antikythera_core::card::ActivatedKeyword::PowerUp => "power-up",
        antikythera_core::card::ActivatedKeyword::Ninjutsu => "ninjutsu",
    }
}

/// A search's destination after `to`.
fn search_to(to: antikythera_core::card::SearchTo) -> &'static str {
    use antikythera_core::card::SearchTo;
    match to {
        SearchTo::Hand => "hand",
        SearchTo::Battlefield { tapped: true } => "battlefield tapped",
        SearchTo::Battlefield { tapped: false } => "battlefield",
        SearchTo::TopOfLibrary => "top",
        SearchTo::BattlefieldAndHand => "battlefield tapped and hand",
        SearchTo::Graveyard => "graveyard",
        SearchTo::Exile => "exile",
        SearchTo::ExileFaceDown => "exile face down",
        SearchTo::HandOrGraveyard => "hand or graveyard",
        SearchTo::HandOrBattlefield => "hand or battlefield",
        SearchTo::HandAndGraveyard => "hand and graveyard",
    }
}

/// `SpellFrom`'s words after `you cast`.
fn spell_from(from: antikythera_core::card::SpellFrom) -> &'static str {
    use antikythera_core::card::SpellFrom;
    match from {
        SpellFrom::Anywhere
        | SpellFrom::FirstEachTurn
        | SpellFrom::NthOfTurn(_)
        | SpellFrom::NthThisTurnIf(_) => "",
        SpellFrom::Hand => " from hand",
        SpellFrom::Graveyard => " from graveyard",
        SpellFrom::Exile => " from exile",
        SpellFrom::NotHand => " from other than hand",
        SpellFrom::GraveyardOrExile => " from graveyards or exile",
        SpellFrom::ManaFromThis => " using mana from this",
    }
}

/// The word `TrigCond::ItsStat` writes and prints for its stat.
pub(crate) fn its_stat_word(s: crate::ast::ItStat) -> &'static str {
    match s {
        crate::ast::ItStat::Power => "power",
        crate::ast::ItStat::Toughness => "toughness",
        crate::ast::ItStat::ManaValue => "mana value",
    }
}

/// A graveyard permission's rider after `cast` (`Granted::Cast`,
/// `Effect::GraveCastTurn`): ` by pay 3 life brief finality`.
fn grave_rider(r: &antikythera_core::card::GraveRider) -> String {
    let mut s = String::new();
    if r.forage {
        s.push_str(" by forage");
    } else if r.life > 0 {
        let _ = write!(s, " by pay {} life", r.life);
    }
    if r.brief {
        s.push_str(" brief");
    }
    if r.finality {
        s.push_str(" finality");
    }
    if r.once {
        s.push_str(" once");
    }
    if r.outside {
        s.push_str(" outside");
    }
    if r.exile {
        s.push_str(" exile instead");
    }
    if r.each_type {
        s.push_str(" each type");
    }
    s
}

/// "{1}{U}": a target cost change's generic amount and colored symbols.
pub fn target_cost_mana(delta: i32, colors: &[antikythera_core::mana::Color]) -> String {
    let mut s = String::new();
    if delta != 0 || colors.is_empty() {
        let _ = write!(s, "{{{}}}", delta.unsigned_abs());
    }
    for c in colors {
        let _ = write!(s, "{{{}}}", c.letter());
    }
    s
}

/// A cost reduction's mana: `{2}{U}`, `{G}` (no `{0}` before colored
/// symbols), `{3}`.
pub(crate) fn less_mana(generic: u32, colors: &[antikythera_core::mana::Color]) -> String {
    let mut out = if generic > 0 || colors.is_empty() {
        format!("{{{generic}}}")
    } else {
        String::new()
    };
    for c in colors {
        out.push('{');
        out.push(c.letter());
        out.push('}');
    }
    out
}

/// `with mana value X plus 1`: the amount past X, if any.
fn x_plus(n: u8) -> String {
    if n == 0 {
        String::new()
    } else {
        format!(" plus {n}")
    }
}

/// The count of a `cda pt` or `base X` modification (`Parser::cda_count`).
fn cda_count(count: &crate::ast::CountExpr) -> String {
    use crate::ast::CountExpr;
    match count {
        CountExpr::Permanents(f) if f.who.is_none() => {
            format!("count {} on battlefield", filter(f))
        }
        CountExpr::Permanents(f) => format!("count {}", filter(f)),
        CountExpr::Life => "your life".to_string(),
        other => count_expr_text(other),
    }
}

/// The filter of `those targets you don't control` (Lost in the Maze),
/// rather than `those targets that are <filter>`.
fn those_you_dont_control(f: &Filter) -> bool {
    *f == Filter {
        who: Some(Who::Opponents),
        dont_control: true,
        ..Filter::default()
    }
}

/// `return half up <filter> to hand chosen` (Split the Party): the
/// rounding of a bounce's half count.
fn half_bounce(act: antikythera_core::card::ChooseAct, count: Num) -> Option<bool> {
    let Num::Count(i) = count else {
        return None;
    };
    if act != antikythera_core::card::ChooseAct::Bounce {
        return None;
    }
    COUNTS.with(|c| {
        c.borrow().get(usize::from(i)).and_then(|c| match &c.expr {
            crate::ast::CountExpr::Divided { by: 2, up, .. }
                if c.style == crate::ast::CountStyle::Half =>
            {
                Some(*up)
            }
            _ => None,
        })
    })
}

/// The DSL words of `StaticCond::ThatCompared`, which are its Oracle words
/// too.
pub(crate) fn that_compared(what: antikythera_core::card::MoreWhat, you_more: bool) -> String {
    use antikythera_core::card::MoreWhat;
    match (what, you_more) {
        (MoreWhat::Creatures, true) => "you control more creatures than that spell's controller",
        (MoreWhat::Life, false) => {
            "that player or that planeswalker's controller has more life than you"
        }
        _ => unreachable!("no wording for {what:?} compared that way"),
    }
    .to_string()
}
