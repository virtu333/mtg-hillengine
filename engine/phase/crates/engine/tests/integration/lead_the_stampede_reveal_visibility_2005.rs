//! Issue #2005 — Lead the Stampede: "When opponent resolves Lead the Stampede
//! and selects cards, I can't see the cards, but they have to be revealed."
//!
//! Lead the Stampede parses to a dig whose reveal covers only the chosen cards
//! (`Effect::Dig { reveal: true, reveal_kept_only: true, .. }`): "Look at the
//! top five cards of your library. You may reveal any number of creature cards
//! from among them and put the revealed cards into your hand. ...".
//!
//! CR 701.20e: looking at the five shows them to the caster only. CR 701.20a +
//! CR 701.20b: the creature cards the caster reveals are public. So during the
//! `DigChoice` every looked-at card stays hidden from the opponent, and the
//! chosen creatures are revealed (a `CardsRevealed` event naming exactly them)
//! when the choice is submitted, which is what the opponent needs to see.

use engine::game::ability_utils::build_resolved_from_def;
use engine::game::effects::resolve_ability_chain;
use engine::game::engine::apply;
use engine::game::visibility::filter_state_for_viewer;
use engine::game::zones::create_object;
use engine::parser::oracle_effect::parse_effect_chain;
use engine::types::ability::{AbilityKind, Effect};
use engine::types::actions::GameAction;
use engine::types::card_type::CoreType;
use engine::types::events::GameEvent;
use engine::types::game_state::{GameState, WaitingFor};
use engine::types::identifiers::{CardId, ObjectId};
use engine::types::player::PlayerId;
use engine::types::zones::Zone;

const LEAD_ORACLE: &str = "Look at the top five cards of your library. You may reveal \
    any number of creature cards from among them and put the revealed cards into your \
    hand. Put the rest on the bottom of your library in any order.";

fn library_creature(state: &mut GameState, card_id: u64, owner: PlayerId, name: &str) -> ObjectId {
    let oid = create_object(
        state,
        CardId(card_id),
        owner,
        name.to_string(),
        Zone::Library,
    );
    let obj = state.objects.get_mut(&oid).expect("just created");
    obj.card_types.core_types.push(CoreType::Creature);
    obj.base_card_types = obj.card_types.clone();
    oid
}

#[test]
fn lead_the_stampede_reveals_only_the_chosen_creatures() {
    let def = parse_effect_chain(LEAD_ORACLE, AbilityKind::Spell);
    assert!(
        matches!(
            def.effect.as_ref(),
            Effect::Dig {
                reveal: true,
                reveal_kept_only: true,
                ..
            }
        ),
        "Lead the Stampede must parse to a dig that reveals only the kept cards: {:?}",
        def.effect
    );

    let mut state = GameState::new_two_player(2005);

    // Six creature cards in the caster's library: the top five are looked at;
    // the sixth sits below the look window.
    let lib: Vec<ObjectId> = (0..6)
        .map(|i| library_creature(&mut state, 100 + i, PlayerId(0), &format!("Beast {i}")))
        .collect();

    let source = create_object(
        &mut state,
        CardId(1),
        PlayerId(0),
        "Lead the Stampede".to_string(),
        Zone::Stack,
    );
    let ability = build_resolved_from_def(&def, source, PlayerId(0));
    let mut events = Vec::new();
    resolve_ability_chain(&mut state, &ability, &mut events, 0)
        .expect("Lead the Stampede resolves");

    let WaitingFor::DigChoice {
        cards, reveal_kept, ..
    } = state.waiting_for.clone()
    else {
        panic!(
            "the dig must surface a DigChoice, got {:?}",
            state.waiting_for
        );
    };
    assert!(reveal_kept, "the prompt carries the reveal-on-keep rule");
    assert_eq!(cards.len(), 5);

    // CR 701.20e: the five are only looked at. Nothing is public yet.
    let opp_view = filter_state_for_viewer(&state, PlayerId(1));
    for id in &lib {
        assert!(
            !state.revealed_cards.contains(id),
            "a looked-at card must not be marked revealed"
        );
        assert_eq!(
            opp_view.objects[id].name, "Hidden Card",
            "the opponent must not see a looked-at card during the choice"
        );
    }

    // CR 701.20a: the caster reveals two creatures and puts them into hand.
    let kept = vec![cards[0], cards[3]];
    let result = apply(
        &mut state,
        PlayerId(0),
        GameAction::SelectCards {
            cards: kept.clone(),
        },
    )
    .expect("keep two creatures");
    let reveals: Vec<Vec<ObjectId>> = result
        .events
        .iter()
        .filter_map(|event| match event {
            GameEvent::CardsRevealed { card_ids, .. } => Some(card_ids.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        reveals,
        vec![kept.clone()],
        "exactly the chosen creatures are revealed"
    );

    // CR 701.20b: the revealed creatures are known to the opponent in hand;
    // the rest of the look stays hidden.
    let opp_view = filter_state_for_viewer(&state, PlayerId(1));
    for id in &kept {
        assert_eq!(state.objects[id].zone, Zone::Hand);
        assert_eq!(opp_view.objects[id].name, state.objects[id].name);
    }
    for id in cards.iter().filter(|id| !kept.contains(id)) {
        assert_eq!(opp_view.objects[id].name, "Hidden Card");
    }
}
