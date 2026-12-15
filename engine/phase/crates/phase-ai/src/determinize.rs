//! Determinized opponent sampling for the AI planning path.
//!
//! The engine's authoritative `GameState` carries every player's *real* hidden
//! zones (hand + library). If the AI search reads them during simulation it is
//! cheating with perfect information. This module produces an
//! **AI-simulation-only** clone in which every opponent's genuinely-unknown
//! hidden-zone cards are resampled to a plausible assignment consistent with
//! public information + the sanctioned `deck_knowledge` model + engine reveal
//! sets. The untouched beam/rollout search then runs on the sampled state, and
//! the ensemble wrapper (`search::score_candidates_with_session`) averages
//! across K samples.
//!
//! CR 400.2 (hand and library are hidden zones), CR 401.2 (library order is
//! unknown), CR 401.3 / CR 402.1 (library and hand SIZE are public — preserved
//! exactly), CR 701.20a (revealed cards are known to all players — pinned),
//! CR 701.20e (a looked-at card is known only to the looking player).
//!
//! # Why the AI's own zones are never resampled
//!
//! Determinization leaves the AI player's OWN hand/library — and all public
//! zones — **byte-identical**. This is what makes own-hidden-zone candidate
//! enumeration safe: candidate generators that read the AI's own hidden cards by
//! identity (e.g. `card_name_choice_candidates`, `candidates.rs:4053`, or any
//! cast-from-hand enumeration) see exactly the real cards, so the K sampled
//! worlds share an identical AI-legal-action set. Only cards the AI cannot
//! legitimately know are swapped, which is precisely the set no AI candidate can
//! reference by identity (see the pin-invariant in `search.rs`). A shared
//! library is the exception: it is resampled whole for the opponent, so
//! `card_name_choice_candidates` keys it by the registered pool, never by live
//! identities.
//!
//! # Identity-swap caveat (residual fields not rewritten by the primitive)
//!
//! `apply_card_face_to_object` (the engine's in-place face-application
//! primitive) overwrites the castability-relevant characteristics —
//! `name`, `power`/`toughness`/`loyalty`/`defense` (+ `base_*` mirrors),
//! `card_types`, `mana_cost`, `keywords`, `abilities`/`triggers`/`replacements`/
//! `static_definitions` (+ `base_*`), `color`, `printed_ref`/`base_printed_ref`,
//! `casting_restrictions`, `casting_options`, `modal`, `additional_cost`,
//! `strive_cost`, `cleave_variant`, `spellbook`, and (conditionally)
//! `class_level`/`intensity`/`case_state`/`room_unlocks`/`attraction_lights`. It
//! also sets `base_characteristics_initialized = true`. It does NOT rewrite the
//! following residual fields, each verified inert in the v1 score path:
//!
//! | Residual field | Why inert in the v1 score path |
//! |---|---|
//! | `card_id` | The score path performs zero `card_id`-keyed `CardDatabase` lookups; cast actions read the object's (overwritten) characteristics self-consistently, so a stale id never resolves the object back to its real identity. A `debug_assert` below documents this invariant. |
//! | `back_face` | Needs a `CardDatabase` rehydrate not threaded into scoring; front-face cost/abilities are correct, alternate-face casting stays inert (P6-followup-B). |
//! | `perpetual_mods` / `intensity` | Persist across hidden zones by explicit engine design (`game_object.rs`); zeroing them would fight that invariant. Rare (digital-only Alchemy), not read by hidden-zone candidate gen/eval in v1. |
//! | `counters` / `stickers` | Not carried by hidden-zone cards in normal play; candidate gen/eval read them only for battlefield permanents. |
//! | `casting_permissions` | Governs whether a specific object may be cast; no AI candidate references a resampled unknown card by identity (pin-invariant), so a stale permission cannot enable an illegal cheat candidate. |
//!
//! # Shipping status (2026-07-18)
//!
//! All difficulty tier presets ship `determinization_samples = 0`
//! (perfect-information search) as a deliberate strength decision while players
//! win ~80% of games vs the AI. This module remains the config-reachable
//! sampling primitive for experiments and measurement runs — reached by setting
//! `SearchConfig::determinization_samples > 0` directly — and is exercised by the
//! `search.rs` ensemble tests, which set K manually.

use std::collections::HashSet;

use rand::seq::SliceRandom;
use rand_chacha::ChaCha20Rng;

use engine::game::derived::sync_continuous_reveals;
use engine::game::players::opponents;
use engine::game::printed_cards::apply_card_face_to_object;
use engine::types::game_state::GameState;
use engine::types::identifiers::ObjectId;
use engine::types::player::PlayerId;
use engine::types::zones::Zone;

use crate::deck_knowledge;

/// Produce an AI-simulation-only clone of `state` in which every opponent's
/// genuinely-unknown hidden-zone cards are resampled. The AI player's own zones,
/// all public zones, and all revealed/known cards are left byte-identical.
///
/// CR 400.2 / CR 401.2 / CR 701.20a — see the module docs.
pub fn determinize_opponents(
    state: &GameState,
    ai_player: PlayerId,
    rng: &mut ChaCha20Rng,
) -> GameState {
    determinize_opponents_with_belief(state, ai_player, rng, None)
}

/// [`determinize_opponents`] with the opponents' hands drawn from a hand-reading
/// belief (fork, `crate::hand_reading`) instead of uniformly. Which unknown
/// cards sit in the hand is weighted by the belief; the rest of the pool is
/// shuffled into the library slots as before.
pub fn determinize_opponents_with_belief(
    state: &GameState,
    ai_player: PlayerId,
    rng: &mut ChaCha20Rng,
    belief: Option<&crate::hand_reading::Belief>,
) -> GameState {
    let mut sim = state.clone();

    // CR 400.2 / CR 701.20a: `revealed_cards` is a DERIVED field that
    // `apply_action` clears at each action boundary; only a derive pass
    // repopulates continuous "play with X revealed" statics. The score-path
    // state is not guaranteed to have been derived, so re-sync here (engine owns
    // the visibility rule) BEFORE pinning — otherwise a statically-revealed
    // opponent card could be wrongly resampled. We deliberately avoid the full
    // `derive_display_state` (it runs an expensive board-global mana sweep, wrong
    // layer + K x cost); the dedicated sync is cheap and sufficient.
    sync_continuous_reveals(&mut sim);

    // CR 400.2 / CR 701.20a / CR 701.20e: the set of ids `ai_player` legitimately
    // knows is opponent-independent (global reveal sets + AI's own private
    // looks), so compute it once.
    let mut known = pinned_known_ids(&sim, ai_player);
    // Fork (hand reading): a library card the AI's own projection shows (a top
    // card seen with Mishra's Bauble, or one a static lets it look at or play)
    // is known too, so it keeps its identity and its place.
    // The engine's library visibility is the authority on library cards: one
    // it calls hidden (an old reveal since shuffled away from its place) is
    // unknown here too, identity and position.
    if belief.is_some() {
        let hidden = engine::game::visibility::library_ids_hidden_from(&sim, ai_player);
        known.retain(|id| !hidden.contains(id));
        known.extend(
            sim.players
                .iter()
                .flat_map(|p| p.library.iter().copied())
                .filter(|id| !hidden.contains(id)),
        );
    }

    // Fork (hand reading): CR 401.2, the AI does not know the order of its own
    // library either, except for cards it has seen there (scry, look at the
    // top). Unknown positions are permuted among themselves; known cards keep
    // their places. Upstream's uniform sampler leaves the real order.
    if belief.is_some() {
        shuffle_unknown_library_positions(&mut sim, ai_player, &known, rng);
    }

    for opponent in opponents(&sim, ai_player) {
        // Ordered unknown slots (hand slots then library slots, in zone order).
        let mut slots = unknown_slots(&sim, opponent, &known);
        // Fork (hand reading): CR 708.2, face-down cards the AI hasn't seen
        // (in exile, or face-down permanents) are unknown too; they draw from
        // the same pool after the library.
        if belief.is_some() {
            slots.extend(face_down_slots(&sim, opponent, &known));
        }
        // Candidate faces from the opponent's decklist (decklist order).
        // Fork: under a belief the list is the one the AI may assume (the
        // registered game-1 list, or a closed-decklist hypothesis), never the
        // opponent's current post-sideboard list, and every unknown slot is
        // overwritten even when the assumed list runs short.
        let mut pool = match belief {
            None => deck_knowledge::unknown_hidden_pool(&sim, opponent, &known),
            Some(belief) => {
                let (pool, assumed) = belief_pool(&sim, opponent, &known, belief, slots.len(), rng);
                assume_decklist(&mut sim, opponent, assumed);
                pool
            }
        };
        if pool.is_empty() || slots.is_empty() {
            // No decklist / nothing unknown for this opponent: keep real state.
            continue;
        }

        // CR 401.2: which unknown card sits in the hand vs. the library is itself
        // unknown, so hand and library slots draw from ONE shuffled pool.
        // Fork: with a belief, the hand slots (which `unknown_slots` lists
        // first, oldest first) are drawn from it, and the rest shuffled.
        if let Some(belief) = belief {
            let hand_slots = slots
                .iter()
                .take_while(|id| {
                    sim.objects
                        .get(id)
                        .is_some_and(|obj| obj.zone == Zone::Hand)
                })
                .count();
            // CR 701.20a: hand cards the AI has seen revealed stay as they are.
            let known_in_hand = sim.players[opponent.0 as usize]
                .hand
                .len()
                .saturating_sub(hand_slots);
            let mut hand = belief.sample_hand(opponent, &mut pool, hand_slots, known_in_hand, rng);
            // CR 401.5: the first library slot is the top card when the AI
            // doesn't know the top; evidence about it weights that slot.
            let top_is_unknown = slots
                .get(hand_slots)
                .is_some_and(|id| sim.library_of(opponent).front() == Some(id));
            let top = if top_is_unknown {
                belief.sample_top(opponent, &mut pool, rng)
            } else {
                None
            };
            pool.shuffle(rng);
            hand.extend(top);
            hand.append(&mut pool);
            pool = hand;
        } else {
            pool.shuffle(rng);
        }
        let db = sim.card_db.clone();
        for (slot, face) in slots.iter().zip(pool.iter()) {
            if let Some(obj) = sim.objects.get_mut(slot) {
                // Fork (hand reading): a face-down card keeps its face-down
                // characteristics; its hidden identity is what is replaced.
                if obj.face_down {
                    replace_face_down_identity(obj, face, db.as_deref());
                    continue;
                }
                debug_assert!(
                    obj.zone == Zone::Hand || obj.zone == Zone::Library,
                    "determinizer only overwrites hidden-zone objects"
                );
                // The stale `card_id` (see module docs) is never resolved back to
                // the real card by the score path — cast actions read these
                // overwritten characteristics self-consistently.
                apply_card_face_to_object(obj, face);
                // CR 712.1 + CR 712.12: the sampled card's own other face (an
                // MDFC's land back, a transform back), never the real card's.
                // Without a card database the sampled card has none.
                obj.back_face = db
                    .as_deref()
                    .and_then(|db| engine::game::printed_cards::back_face_for_card_face(db, face));
            }
        }
        // `slots.len()` may exceed `pool.len()` only on decklist inconsistency
        // (e.g. copies/tokens counted elsewhere); `zip` truncates and the
        // trailing slots keep their real identity — a rare, bounded residual.
    }

    sim
}

/// The ids `ai_player` legitimately knows the identity of (fork: shared with
/// `crate::hand_reading`).
pub(crate) fn known_ids_for(state: &GameState, ai_player: PlayerId) -> HashSet<ObjectId> {
    pinned_known_ids(state, ai_player)
}

/// The list the AI assumes an opponent is on in one sampled world.
enum AssumedList {
    /// Open decklists: the registered match main deck and sideboard
    /// (CR 100.4), never this game's post-sideboard 60.
    Open {
        main: std::sync::Arc<Vec<engine::game::deck_loading::DeckEntry>>,
        sideboard: std::sync::Arc<Vec<engine::game::deck_loading::DeckEntry>>,
    },
    /// Closed decklists: a candidate list; the sideboard is unknown.
    Closed(std::sync::Arc<Vec<engine::game::deck_loading::DeckEntry>>),
}

/// Fork (hand reading): the faces for `opponent`'s unknown slots under a
/// belief, padded with blank faces to `slots` so no slot keeps its real card,
/// and the list they came from.
fn belief_pool(
    state: &GameState,
    opponent: PlayerId,
    known: &HashSet<ObjectId>,
    belief: &crate::hand_reading::Belief,
    slots: usize,
    rng: &mut ChaCha20Rng,
) -> (Vec<engine::types::card::CardFace>, Option<AssumedList>) {
    let assumed = match belief.sample_decklist(opponent, rng) {
        Some(list) => Some(AssumedList::Closed(std::sync::Arc::new(list.main.clone()))),
        // The registered list (CR 100.4a). A game that never registered one
        // has had no sideboarding, so its current list is the only one.
        None => state.deck_pool_of(opponent).map(|pool| {
            if pool.match_main().is_empty() {
                AssumedList::Open {
                    main: std::sync::Arc::clone(&pool.current_main),
                    sideboard: std::sync::Arc::clone(&pool.current_sideboard),
                }
            } else {
                AssumedList::Open {
                    main: std::sync::Arc::clone(pool.match_main()),
                    sideboard: std::sync::Arc::clone(pool.match_sideboard()),
                }
            }
        }),
    };
    let mut pool = match &assumed {
        Some(AssumedList::Closed(main) | AssumedList::Open { main, .. }) => {
            deck_knowledge::unknown_hidden_pool_from(state, opponent, known, main)
        }
        None => Vec::new(),
    };
    while pool.len() < slots {
        pool.push(engine::types::card::CardFace {
            name: "Unknown card".to_string(),
            ..Default::default()
        });
    }
    (pool, assumed)
}

/// Fork (hand reading): make `opponent`'s deck pool in the sampled world the
/// list the AI assumes, so every analysis of the world (deck profile,
/// archetype, remaining-deck counts) reads that list and never the real
/// post-sideboard one (CR 100.4).
fn assume_decklist(sim: &mut GameState, opponent: PlayerId, assumed: Option<AssumedList>) {
    let Some(assumed) = assumed else {
        return;
    };
    let Some(pool) = sim.deck_pools.iter_mut().find(|p| p.player == opponent) else {
        return;
    };
    let (main, sideboard) = match assumed {
        AssumedList::Open { main, sideboard } => (main, sideboard),
        AssumedList::Closed(main) => (main, std::sync::Arc::new(Vec::new())),
    };
    pool.current_main = std::sync::Arc::clone(&main);
    pool.registered_main = std::sync::Arc::clone(&main);
    pool.match_registered_main = main;
    pool.current_sideboard = std::sync::Arc::clone(&sideboard);
    pool.registered_sideboard = std::sync::Arc::clone(&sideboard);
    pool.match_registered_sideboard = sideboard;
}

/// Fork (hand reading): CR 708.2 + CR 406.3, `opponent`'s face-down cards
/// whose identity `known` doesn't hold (exiled face down, face-down
/// permanents), in a stable order.
fn face_down_slots(
    state: &GameState,
    opponent: PlayerId,
    known: &HashSet<ObjectId>,
) -> Vec<ObjectId> {
    let mut ids: Vec<ObjectId> = state
        .battlefield
        .iter()
        .chain(state.exile.iter())
        .copied()
        .filter(|id| {
            !known.contains(id)
                && state.objects.get(id).is_some_and(|obj| {
                    obj.face_down && obj.owner == opponent && obj.is_represented_by_a_card()
                })
        })
        .collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

/// Give a face-down card the sampled identity: the face it would turn up as
/// (`back_face`, CR 708.8) when it has one, else the object's own
/// characteristics (a card exiled face down). It stays face down.
fn replace_face_down_identity(
    obj: &mut engine::game::game_object::GameObject,
    face: &engine::types::card::CardFace,
    db: Option<&engine::database::card_db::CardDatabase>,
) {
    match obj.back_face.as_mut() {
        Some(back) => engine::game::printed_cards::apply_card_face_to_back_face(back, face),
        None => {
            apply_card_face_to_object(obj, face);
            obj.back_face =
                db.and_then(|db| engine::game::printed_cards::back_face_for_card_face(db, face));
            obj.face_down = true;
        }
    }
}

/// Permute the ids at `player`'s library positions not in `known`.
fn shuffle_unknown_library_positions(
    state: &mut GameState,
    player: PlayerId,
    known: &HashSet<ObjectId>,
    rng: &mut ChaCha20Rng,
) {
    let library = state.library_of(player);
    let positions: Vec<usize> = (0..library.len())
        .filter(|&i| !known.contains(&library[i]))
        .collect();
    let mut ids: Vec<ObjectId> = positions.iter().map(|&i| library[i]).collect();
    // Sorted first so the result depends on which cards are unknown, never on
    // their real order.
    ids.sort_unstable();
    ids.shuffle(rng);
    // allow-raw-zone: AI-simulation-only clone; reorders hidden positions without a zone change (CR 401.2).
    let library = state.library_of_mut(player);
    for (position, id) in positions.into_iter().zip(ids) {
        library[position] = id;
    }
}

/// CR 400.2 / CR 701.20a / CR 701.20e: the set of object ids whose identity
/// `ai_player` legitimately knows. Read from engine-derived reveal state (after
/// `sync_continuous_reveals`). Membership-only — never iterated for output order
/// (the #4878 determinism discipline).
fn pinned_known_ids(state: &GameState, ai_player: PlayerId) -> HashSet<ObjectId> {
    let mut ids: HashSet<ObjectId> = HashSet::new();
    // Continuous + momentary reveals (post-sync).
    ids.extend(state.revealed_cards.iter().copied());
    // One-shot reveals, never cleared.
    ids.extend(state.public_revealed_cards.iter().copied());
    // CR 701.20e: a looked-at card is known only to the looking player.
    if state.private_look_player == Some(ai_player) {
        ids.extend(state.private_look_ids.iter().copied());
    }
    ids.extend(
        state
            .objects
            .keys()
            .copied()
            .filter(|&id| state.viewer_knows_card_identity(ai_player, id)),
    );
    ids
}

/// Ordered unknown hidden-zone slots for `opponent`: its `hand` (in order) then
/// its library (in order), skipping cards `ai_player` legitimately knows
/// (`known`) and tokens. Hand cards not owned by `opponent` are skipped too (a
/// borrowed card's identity is already public). Both zones are ordered
/// `im::Vector`s, so the slot order is deterministic (#4878 discipline).
fn unknown_slots(
    state: &GameState,
    opponent: PlayerId,
    known: &HashSet<ObjectId>,
) -> Vec<ObjectId> {
    let hand = state.players[opponent.0 as usize]
        .hand
        .iter()
        .copied()
        .filter(|id| {
            !known.contains(id)
                && state
                    .objects
                    .get(id)
                    .is_some_and(|obj| !obj.is_token && obj.owner == opponent)
        });
    // CR 400.2 + CR 401.2: a library's contents are hidden whoever owns each card, so a
    // shared pile is selected by storage, not by owner.
    let library =
        state.library_of(opponent).iter().copied().filter(|id| {
            !known.contains(id) && state.objects.get(id).is_some_and(|obj| !obj.is_token)
        });
    hand.chain(library).collect()
}

/// SplitMix64 finalizer — mixes the per-sample index into the ensemble seed so
/// samples `0..K` draw distinct assignments from the same base seed. Standard
/// constants (Steele et al.).
pub fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = x;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::game::zones::create_object;
    use engine::types::ability::StaticDefinition;
    use engine::types::card::CardFace;
    use engine::types::counter::CounterType;
    use engine::types::game_state::PlayerDeckPool;
    use engine::types::identifiers::CardId;
    use engine::types::mana::ManaCost;
    use engine::types::statics::{ProhibitionScope, StaticMode};
    use rand::SeedableRng;
    use std::sync::Arc;

    use engine::game::deck_loading::DeckEntry;
    use engine::game::effects::resolve_ability_chain;
    use engine::types::ability::{
        CardSelectionMode, DigSource, Effect, QuantityExpr, ResolvedAbility, TargetFilter,
        TargetRef,
    };

    fn face(name: &str) -> CardFace {
        CardFace {
            name: name.to_string(),
            mana_cost: ManaCost::zero(),
            ..Default::default()
        }
    }

    fn deck_entry(name: &str, count: u32) -> DeckEntry {
        DeckEntry {
            card: face(name),
            count,
        }
    }

    fn set_deck(state: &mut GameState, player: PlayerId, entries: Vec<DeckEntry>) {
        state.deck_pools.push(PlayerDeckPool {
            player,
            current_main: Arc::new(entries),
            ..Default::default()
        });
    }

    fn add(state: &mut GameState, owner: PlayerId, name: &str, zone: Zone) -> ObjectId {
        create_object(
            state,
            CardId(state.next_object_id),
            owner,
            name.to_string(),
            zone,
        )
    }

    fn name_of(state: &GameState, id: ObjectId) -> String {
        state.objects[&id].name.clone()
    }

    #[test]
    fn pending_library_arrangement_pins_only_the_choosers_remembered_cards() {
        let chooser = PlayerId(0);
        let holder = PlayerId(1);
        let bystander = PlayerId(2);
        let mut scenario = engine::game::scenario::GameScenario::new_n_player(3, 42);
        scenario.at_phase(engine::types::phase::Phase::PreCombatMain);
        scenario.with_library_top(holder, &["Looked At", "Also Looked At"]);
        let source = scenario.add_planeswalker_from_oracle(
            chooser, "Inzerva, Master of Insights", "Inzerva", 4,
            "[−2]: Look at the top two cards of each other player's library, then put any number of them on the bottom of that library and the rest on top in any order. Scry 2.",
        ).id();
        let mut runner = scenario.build();
        runner.activate(source, 0).resolve();
        set_deck(
            runner.state_mut(),
            holder,
            vec![deck_entry("Looked At", 1), deck_entry("Also Looked At", 1)],
        );
        let engine::types::game_state::WaitingFor::LibraryTopArrangement { sets, .. } =
            &runner.state().waiting_for
        else {
            panic!("Inzerva must reach an arrangement prompt");
        };
        let cards = &sets[0].cards;
        assert!(!cards.is_empty());
        let known_to_chooser = pinned_known_ids(runner.state(), chooser);
        let known_to_bystander = pinned_known_ids(runner.state(), bystander);
        assert!(cards.iter().all(|id| known_to_chooser.contains(id)));
        assert!(cards.iter().all(|id| !known_to_bystander.contains(id)));
        let chooser_view = determinize_opponents(runner.state(), chooser, &mut rng(7));
        assert!(cards
            .iter()
            .all(|&id| name_of(&chooser_view, id) == name_of(runner.state(), id)));
        assert!(
            (0..16).any(|seed| {
                let other_view = determinize_opponents(runner.state(), bystander, &mut rng(seed));
                cards
                    .iter()
                    .any(|&id| name_of(&other_view, id) != name_of(runner.state(), id))
            }),
            "the bystander must be able to resample an unknown card"
        );
    }

    /// Fork (hand reading) fairness: two states that differ only in what the
    /// AI cannot see (the opponent's hand cards, both libraries' order) yield
    /// the same sampled world.
    #[test]
    fn belief_world_ignores_hidden_identities_and_orders() {
        let build = |hand: [&str; 2], reverse: bool| {
            let mut state = GameState::new_two_player(42);
            set_deck(
                &mut state,
                PlayerId(1),
                vec![
                    deck_entry("Alpha", 1),
                    deck_entry("Beta", 1),
                    deck_entry("Gamma", 1),
                    deck_entry("Delta", 1),
                    deck_entry("Omega", 2),
                ],
            );
            add(&mut state, PlayerId(1), hand[0], Zone::Hand);
            add(&mut state, PlayerId(1), hand[1], Zone::Hand);
            add(&mut state, PlayerId(1), "Omega", Zone::Library);
            add(&mut state, PlayerId(1), "Omega", Zone::Library);
            for name in ["Mine1", "Mine2", "Mine3", "Mine4"] {
                add(&mut state, PlayerId(0), name, Zone::Library);
            }
            if reverse {
                for player in state.players.iter_mut() {
                    player.library = player.library.iter().rev().copied().collect();
                }
            }
            state
        };
        let a = build(["Alpha", "Beta"], false);
        let b = build(["Gamma", "Omega"], true);
        let belief = crate::hand_reading::Belief::default();
        let world = |state: &GameState| {
            determinize_opponents_with_belief(state, PlayerId(0), &mut rng(11), Some(&belief))
        };
        let (wa, wb) = (world(&a), world(&b));
        let names = |w: &GameState, p: usize| -> Vec<String> {
            w.players[p]
                .hand
                .iter()
                .chain(w.players[p].library.iter())
                .map(|&id| name_of(w, id))
                .collect()
        };
        assert_eq!(names(&wa, 1), names(&wb, 1));
        assert_eq!(names(&wa, 0), names(&wb, 0));
        // The AI's own library really was reordered somewhere across seeds.
        assert!((0..16).any(|seed| {
            let w =
                determinize_opponents_with_belief(&a, PlayerId(0), &mut rng(seed), Some(&belief));
            names(&w, 0) != names(&a, 0)
        }));
    }

    #[test]
    fn hand_read_sees_only_what_the_observer_may_see() {
        let build = |hand: [&str; 2]| {
            let mut state = GameState::new_two_player(42);
            set_deck(
                &mut state,
                PlayerId(1),
                vec![
                    deck_entry("Alpha", 1),
                    deck_entry("Beta", 1),
                    deck_entry("Gamma", 1),
                    deck_entry("Omega", 1),
                ],
            );
            add(&mut state, PlayerId(1), hand[0], Zone::Hand);
            add(&mut state, PlayerId(1), hand[1], Zone::Hand);
            for name in ["Alpha", "Beta", "Gamma", "Omega"] {
                if !hand.contains(&name) {
                    add(&mut state, PlayerId(1), name, Zone::Library);
                }
            }
            state
        };
        let reading =
            crate::hand_reading::HandReading::new(crate::hand_reading::HandReading::STANDARD);
        let log = crate::hand_reading::ObservationLog::default();
        let read = |state: &GameState| {
            crate::hand_reading::read_hand(&log, state, PlayerId(0), PlayerId(1), &reading, 400, 7)
        };
        let (a, b) = (
            read(&build(["Alpha", "Beta"])),
            read(&build(["Gamma", "Omega"])),
        );
        assert_eq!(a, b);
        assert_eq!(a.hand_size, 2);
        // Two of four cards: each is in hand about half the time.
        let total: f64 = a.cards.iter().map(|c| c.chance).sum();
        assert!((total - 2.0).abs() < 1e-9, "{total}");
        assert!(
            a.cards.iter().all(|c| (0.35..0.65).contains(&c.chance)),
            "{a:?}"
        );
    }

    #[test]
    fn read_history_records_end_of_turn_once_and_reveals() {
        use crate::hand_reading::{HandReading, ObservationLog, ReadHistory, ReadReason};
        use engine::types::phase::Phase;
        let mut state = GameState::new_two_player(9);
        set_deck(
            &mut state,
            PlayerId(1),
            vec![deck_entry("Alpha", 2), deck_entry("Beta", 2)],
        );
        let first = add(&mut state, PlayerId(1), "Alpha", Zone::Hand);
        add(&mut state, PlayerId(1), "Beta", Zone::Hand);
        add(&mut state, PlayerId(1), "Alpha", Zone::Library);
        add(&mut state, PlayerId(1), "Beta", Zone::Library);
        state.turn_number = 2;
        state.active_player = PlayerId(1);
        state.phase = Phase::End;
        let reading = HandReading::new(HandReading::STANDARD);
        let log = ObservationLog::default();
        let mut history = ReadHistory::default();
        history.update(&log, &state, PlayerId(0), &reading, 16, 1);
        history.update(&log, &state, PlayerId(0), &reading, 16, 1);
        assert_eq!(history.records().len(), 1);
        assert_eq!(history.records()[0].reason, ReadReason::EndOfTurn);
        assert_eq!(history.records()[0].opponent, 1);

        // CR 701.20a: a revealed hand card is a new checkpoint, read as certain.
        state.revealed_cards.insert(first);
        history.update(&log, &state, PlayerId(0), &reading, 16, 1);
        assert_eq!(history.records().len(), 2);
        let reveal = &history.records()[1];
        assert_eq!(reveal.reason, ReadReason::Reveal);
        assert!(reveal
            .read
            .cards
            .iter()
            .any(|c| c.name == "Alpha" && c.chance == 1.0));
    }

    fn rng(seed: u64) -> ChaCha20Rng {
        ChaCha20Rng::seed_from_u64(seed)
    }

    /// A1: public + AI-own zones preserved; at least one opponent hidden card
    /// actually changed (guards against a vacuous "nothing moved" pass).
    #[test]
    fn preserves_public_and_own_zones() {
        let mut state = GameState::new_two_player(42);
        set_deck(
            &mut state,
            PlayerId(1),
            vec![
                deck_entry("Alpha", 1),
                deck_entry("Beta", 1),
                deck_entry("Gamma", 1),
                deck_entry("Delta", 1),
            ],
        );
        let opp_public = add(&mut state, PlayerId(1), "PublicCreature", Zone::Battlefield);
        let opp_h1 = add(&mut state, PlayerId(1), "HiddenA", Zone::Hand);
        let opp_h2 = add(&mut state, PlayerId(1), "HiddenB", Zone::Hand);
        let opp_lib = add(&mut state, PlayerId(1), "HiddenC", Zone::Library);
        let my_hand = add(&mut state, PlayerId(0), "MyCard", Zone::Hand);
        let my_lib = add(&mut state, PlayerId(0), "MyLib", Zone::Library);

        let sim = determinize_opponents(&state, PlayerId(0), &mut rng(1));

        // Public + own zones byte-identical (by identity name).
        assert_eq!(name_of(&sim, opp_public), "PublicCreature");
        assert_eq!(name_of(&sim, my_hand), "MyCard");
        assert_eq!(name_of(&sim, my_lib), "MyLib");
        // Reach-guard: at least one opponent hidden card was resampled.
        let changed = [opp_h1, opp_h2, opp_lib]
            .iter()
            .filter(|&&id| {
                !matches!(
                    name_of(&sim, id).as_str(),
                    "HiddenA" | "HiddenB" | "HiddenC"
                )
            })
            .count();
        assert!(
            changed >= 1,
            "expected >=1 opponent hidden card to be resampled"
        );
        // Every resampled identity is drawn from the decklist.
        for &id in &[opp_h1, opp_h2, opp_lib] {
            let n = name_of(&sim, id);
            assert!(
                ["Alpha", "Beta", "Gamma", "Delta"].contains(&n.as_str()),
                "resampled name {n} not from decklist"
            );
        }
    }

    /// A2 (CR 401.3 / CR 402.1): hidden-zone SIZES preserved; empty hand/library
    /// is a no-op, not a panic.
    #[test]
    fn preserves_hidden_zone_sizes() {
        let mut state = GameState::new_two_player(42);
        set_deck(&mut state, PlayerId(1), vec![deck_entry("Alpha", 3)]);
        add(&mut state, PlayerId(1), "HiddenA", Zone::Hand);
        add(&mut state, PlayerId(1), "HiddenB", Zone::Library);

        let hand_len = state.players[1].hand.len();
        let lib_len = state.players[1].library.len();
        let sim = determinize_opponents(&state, PlayerId(0), &mut rng(2));
        assert_eq!(sim.players[1].hand.len(), hand_len);
        assert_eq!(sim.players[1].library.len(), lib_len);

        // Opponent with empty hidden zones: no panic, no change.
        let mut empty = GameState::new_two_player(42);
        set_deck(&mut empty, PlayerId(1), vec![deck_entry("Alpha", 1)]);
        let sim2 = determinize_opponents(&empty, PlayerId(0), &mut rng(3));
        assert_eq!(sim2.players[1].hand.len(), 0);
        assert_eq!(sim2.players[1].library.len(), 0);
    }

    /// A3 (CR 400.2 / CR 701.20a / CR 701.20e): revealed / one-shot-revealed
    /// cards are pinned; a peeked card is pinned only for the looking player.
    #[test]
    fn pins_revealed_cards() {
        let mut state = GameState::new_two_player(42);
        set_deck(
            &mut state,
            PlayerId(1),
            vec![deck_entry("Alpha", 1), deck_entry("Beta", 1)],
        );
        let pinned = add(&mut state, PlayerId(1), "RevealedCard", Zone::Hand);
        let free = add(&mut state, PlayerId(1), "HiddenCard", Zone::Hand);
        state.public_revealed_cards.insert(pinned);

        let sim = determinize_opponents(&state, PlayerId(0), &mut rng(4));
        assert_eq!(
            name_of(&sim, pinned),
            "RevealedCard",
            "revealed card must be pinned"
        );
        assert_ne!(
            name_of(&sim, free),
            "HiddenCard",
            "unrevealed card must resample"
        );

        // CR 701.20e: private look pins ONLY for the looking player.
        let mut peeked = state.clone();
        peeked.public_revealed_cards.clear();
        peeked.private_look_ids = vec![pinned];
        // Looker == AI -> pinned.
        peeked.private_look_player = Some(PlayerId(0));
        let sim_ai = determinize_opponents(&peeked, PlayerId(0), &mut rng(5));
        assert_eq!(name_of(&sim_ai, pinned), "RevealedCard");
        // Looker == opponent -> AI does NOT know it, so it resamples.
        peeked.private_look_player = Some(PlayerId(1));
        let sim_opp = determinize_opponents(&peeked, PlayerId(0), &mut rng(5));
        assert_ne!(name_of(&sim_opp, pinned), "RevealedCard");
    }

    /// Durable look knowledge pins the observed opponent card, while another
    /// hidden card still resamples. A subsequent library shuffle clears the
    /// durable fact, so the prior peek no longer pins that library card.
    #[test]
    fn pins_durable_knowledge_and_expires_library_peeks_after_shuffle() {
        let mut state = GameState::new_two_player(42);
        set_deck(
            &mut state,
            PlayerId(1),
            vec![
                deck_entry("Known Hand", 1),
                deck_entry("Known Library", 1),
                deck_entry("Sampled", 3),
            ],
        );
        let source = add(&mut state, PlayerId(0), "Observer", Zone::Battlefield);
        let known_hand = add(&mut state, PlayerId(1), "Known Hand", Zone::Hand);
        let known_library = add(&mut state, PlayerId(1), "Known Library", Zone::Library);

        let private_hand_look = ResolvedAbility::new(
            Effect::RevealHand {
                target: TargetFilter::Player,
                card_filter: TargetFilter::None,
                count: None,
                selection: CardSelectionMode::Chosen,
                choice_optional: false,
                reveal: false,
                cardinality: engine::types::ability::ObjectSelectionCardinality::SINGLE,
            },
            vec![TargetRef::Player(PlayerId(1))],
            source,
            PlayerId(0),
        );
        resolve_ability_chain(&mut state, &private_hand_look, &mut vec![], 0)
            .expect("private hand look resolves");

        let private_library_look = ResolvedAbility::new(
            Effect::Dig {
                player: TargetFilter::Player,
                count: QuantityExpr::Fixed { value: 1 },
                destination: None,
                keep_count: Some(0),
                keep_count_expr: None,
                up_to: false,
                filter: TargetFilter::Any,
                rest_destination: None,
                rest_remainder: engine::types::ability::DigRestRemainder::Route,
                rest_split_top_count: None,
                rest_order: engine::types::ability::DigRestOrder::Preserve,
                reveal: false,
                reveal_kept_only: false,
                enter_tapped: false,
                enters_attacking: false,
                source: DigSource::Library,
                enter_with_counters: vec![],
                second_keep: None,
                constraint: None,
            },
            vec![TargetRef::Player(PlayerId(1))],
            source,
            PlayerId(0),
        );
        resolve_ability_chain(&mut state, &private_library_look, &mut vec![], 0)
            .expect("private library look resolves");
        state.private_look_ids.clear();
        state.private_look_player = None;
        let unknown_hand = add(&mut state, PlayerId(1), "Unknown Hand", Zone::Hand);

        let known = pinned_known_ids(&state, PlayerId(0));
        assert!(known.contains(&known_hand));
        assert!(known.contains(&known_library));
        let sim = determinize_opponents(&state, PlayerId(0), &mut rng(11));
        assert_eq!(name_of(&sim, known_hand), "Known Hand");
        assert_eq!(
            name_of(&sim, unknown_hand),
            "Sampled",
            "an unobserved hand card must still resample"
        );

        let shuffle = ResolvedAbility::new(
            Effect::Shuffle {
                target: TargetFilter::Player,
            },
            vec![TargetRef::Player(PlayerId(1))],
            source,
            PlayerId(0),
        );
        resolve_ability_chain(&mut state, &shuffle, &mut vec![], 0).expect("shuffle resolves");

        assert!(
            !pinned_known_ids(&state, PlayerId(0)).contains(&known_library),
            "a library reorder must expire the AI's durable peek knowledge"
        );
    }

    /// A3b (CR 400.2 / CR 701.20a) — the F4 fix is load-bearing. A continuous
    /// reveal static on a NON-DERIVED input state must still pin the revealed
    /// card: the determinizer calls the engine-owned `sync_continuous_reveals`
    /// itself. If that call were removed, `RevealedByStatic` would be an unknown
    /// slot and get resampled -> the `assert_eq` below fails.
    #[test]
    fn pins_continuous_reveal_static_on_non_derived_state() {
        let mut state = GameState::new_two_player(42);
        set_deck(
            &mut state,
            PlayerId(1),
            vec![deck_entry("Alpha", 1), deck_entry("Beta", 1)],
        );
        // Opponent controls "play with your hand revealed" (RevealHand{Controller}).
        let revealer = add(&mut state, PlayerId(1), "Revealer", Zone::Battlefield);
        state
            .objects
            .get_mut(&revealer)
            .unwrap()
            .static_definitions
            .push(StaticDefinition::new(StaticMode::RevealHand {
                who: ProhibitionScope::Controller,
            }));
        let revealed = add(&mut state, PlayerId(1), "RevealedByStatic", Zone::Hand);
        let unrevealed = add(&mut state, PlayerId(1), "HiddenInLibrary", Zone::Library);
        // Deliberately DO NOT call derive_display_state — `revealed_cards` is empty.
        assert!(state.revealed_cards.is_empty());

        let sim = determinize_opponents(&state, PlayerId(0), &mut rng(6));
        assert_eq!(
            name_of(&sim, revealed),
            "RevealedByStatic",
            "continuous-reveal-static card must be pinned via sync_continuous_reveals (F4)"
        );
        assert_ne!(
            name_of(&sim, unrevealed),
            "HiddenInLibrary",
            "a non-revealed hidden card must still resample (proves resampling ran)"
        );
    }

    /// A4 (conservation): every resampled identity is a decklist card; a token in
    /// a hidden zone is left untouched (no deck identity).
    #[test]
    fn samples_only_from_decklist_and_skips_tokens() {
        let mut state = GameState::new_two_player(42);
        set_deck(
            &mut state,
            PlayerId(1),
            vec![deck_entry("Alpha", 2), deck_entry("Beta", 2)],
        );
        let real = add(&mut state, PlayerId(1), "HiddenReal", Zone::Hand);
        let token = add(&mut state, PlayerId(1), "Goblin", Zone::Hand);
        state.objects.get_mut(&token).unwrap().is_token = true;

        let sim = determinize_opponents(&state, PlayerId(0), &mut rng(7));
        let n = name_of(&sim, real);
        assert!(
            ["Alpha", "Beta"].contains(&n.as_str()),
            "resampled from decklist"
        );
        assert_eq!(name_of(&sim, token), "Goblin", "token left untouched");
    }

    /// A5: seeding is deterministic (same seed -> same sample) and
    /// position-varying (different seeds -> generally different samples).
    #[test]
    fn seed_deterministic() {
        let mut state = GameState::new_two_player(42);
        set_deck(
            &mut state,
            PlayerId(1),
            vec![
                deck_entry("Alpha", 1),
                deck_entry("Beta", 1),
                deck_entry("Gamma", 1),
                deck_entry("Delta", 1),
            ],
        );
        for i in 0..4 {
            add(&mut state, PlayerId(1), &format!("Hidden{i}"), Zone::Hand);
        }
        let a = determinize_opponents(&state, PlayerId(0), &mut rng(99));
        let b = determinize_opponents(&state, PlayerId(0), &mut rng(99));
        let ids: Vec<_> = state.players[1].hand.iter().copied().collect();
        for id in ids {
            assert_eq!(name_of(&a, id), name_of(&b, id), "same seed -> same sample");
        }
    }

    /// A6: an opponent with no `deck_pools` entry is a no-op; a pool smaller than
    /// the unknown-slot set leaves trailing slots at their real identity.
    #[test]
    fn empty_pool_and_undersized_pool() {
        // No deck pool at all.
        let mut no_pool = GameState::new_two_player(42);
        let h = add(&mut no_pool, PlayerId(1), "HiddenA", Zone::Hand);
        let sim = determinize_opponents(&no_pool, PlayerId(0), &mut rng(8));
        assert_eq!(name_of(&sim, h), "HiddenA", "no decklist -> unchanged");

        // Pool smaller than slots.
        let mut small = GameState::new_two_player(42);
        set_deck(&mut small, PlayerId(1), vec![deck_entry("Alpha", 1)]);
        let s1 = add(&mut small, PlayerId(1), "HiddenA", Zone::Hand);
        let s2 = add(&mut small, PlayerId(1), "HiddenB", Zone::Hand);
        let sim2 = determinize_opponents(&small, PlayerId(0), &mut rng(9));
        // Exactly one slot resampled; the other keeps its real identity.
        let resampled = [s1, s2]
            .iter()
            .filter(|&&id| name_of(&sim2, id) == "Alpha")
            .count();
        assert_eq!(
            resampled, 1,
            "undersized pool resamples exactly pool.len() slots"
        );
    }

    /// A7 (F2): a stale residual field the primitive does not rewrite (a marked
    /// counter) is left as-is after a resample — documents the deliberate
    /// non-reset — while the card's identity fields DID change (resample ran).
    #[test]
    fn residual_fields_are_not_reset() {
        let mut state = GameState::new_two_player(42);
        set_deck(&mut state, PlayerId(1), vec![deck_entry("Alpha", 1)]);
        let hidden = add(&mut state, PlayerId(1), "HiddenA", Zone::Hand);
        let charge = CounterType::Generic("charge".to_string());
        state
            .objects
            .get_mut(&hidden)
            .unwrap()
            .counters
            .insert(charge.clone(), 3);

        let sim = determinize_opponents(&state, PlayerId(0), &mut rng(10));
        // Identity fields changed (resample ran).
        assert_eq!(name_of(&sim, hidden), "Alpha");
        // Residual counter deliberately preserved (not reset by the primitive).
        assert_eq!(
            sim.objects[&hidden].counters.get(&charge),
            Some(&3),
            "determinizer must not defensively reset residual counters (F2)"
        );
    }

    /// Under the shared pile the opponent's hidden library is the whole pile
    /// whoever owns each card; the hand filter keeps its owner test.
    #[test]
    fn unknown_slots_select_the_shared_pile_by_storage() {
        use engine::types::format::FormatConfig;

        for opponent in [PlayerId(1), PlayerId(0)] {
            let mut state = GameState::new(FormatConfig::dandan(), 2, 1);
            let mine = add(&mut state, opponent, "Island", Zone::Library);
            let theirs = add(
                &mut state,
                PlayerId(1 - opponent.0),
                "Brainstorm",
                Zone::Library,
            );
            let token = add(&mut state, opponent, "Token", Zone::Library);
            state.objects.get_mut(&token).unwrap().is_token = true;
            let known_card = add(&mut state, opponent, "Opt", Zone::Library);
            let hand = add(&mut state, opponent, "Predict", Zone::Hand);
            let borrowed = add(
                &mut state,
                PlayerId(1 - opponent.0),
                "Memory Lapse",
                Zone::Hand,
            );
            let lender = &mut state.players[usize::from(1 - opponent.0)].hand;
            lender.retain(|id| *id != borrowed);
            state.players[opponent.0 as usize].hand.push_back(borrowed);
            let known = HashSet::from([known_card]);

            assert_eq!(
                unknown_slots(&state, opponent, &known),
                vec![hand, mine, theirs],
                "{opponent:?}: hand then the whole pile, minus tokens and known cards"
            );
            assert!(
                state.players[opponent.0 as usize].hand.contains(&borrowed),
                "reach: the borrowed card sits in the opponent's hand"
            );
        }
    }

    #[test]
    fn unknown_slots_in_a_per_seat_format_stay_per_seat() {
        let mut state = GameState::new_two_player(1);
        let mine = add(&mut state, PlayerId(1), "Island", Zone::Library);
        add(&mut state, PlayerId(0), "Brainstorm", Zone::Library);
        assert_eq!(
            unknown_slots(&state, PlayerId(1), &HashSet::new()),
            vec![mine]
        );
    }

    // Fork (hand reading, review round three): each test below builds two
    // real states that differ only in what the AI may not see, and checks the
    // AI's world cannot tell them apart.

    fn opponent_hidden_names(w: &GameState) -> Vec<String> {
        w.players[1]
            .hand
            .iter()
            .chain(w.players[1].library.iter())
            .chain(w.exile.iter())
            .map(|&id| name_of(w, id))
            .collect()
    }

    fn world_for(state: &GameState, seed: u64) -> GameState {
        let belief = crate::hand_reading::Belief::default();
        determinize_opponents_with_belief(state, PlayerId(0), &mut rng(seed), Some(&belief))
    }

    #[test]
    fn hand_read_world_assumes_the_registered_list_not_the_post_board_one() {
        let registered = vec![deck_entry("Alpha", 2), deck_entry("Beta", 2)];
        let build = |current: Vec<DeckEntry>, hand: [&str; 2], library: [&str; 2]| {
            let mut state = GameState::new_two_player(42);
            state.deck_pools.push(PlayerDeckPool {
                player: PlayerId(1),
                current_main: Arc::new(current),
                registered_main: Arc::new(registered.clone()),
                ..Default::default()
            });
            for name in hand {
                add(&mut state, PlayerId(1), name, Zone::Hand);
            }
            for name in library {
                add(&mut state, PlayerId(1), name, Zone::Library);
            }
            state
        };
        // Game 2: the opponent boarded two Sides in for two Betas.
        let pre = build(registered.clone(), ["Alpha", "Beta"], ["Alpha", "Beta"]);
        let post = build(
            vec![deck_entry("Alpha", 2), deck_entry("Side", 2)],
            ["Side", "Alpha"],
            ["Side", "Alpha"],
        );
        for seed in 0..8 {
            let (a, b) = (world_for(&pre, seed), world_for(&post, seed));
            assert_eq!(opponent_hidden_names(&a), opponent_hidden_names(&b));
            assert!(!opponent_hidden_names(&b).iter().any(|n| n == "Side"));
            let names = |w: &GameState| -> Vec<String> {
                w.deck_pools[0]
                    .current_main
                    .iter()
                    .map(|e| format!("{} x{}", e.card.name, e.count))
                    .collect()
            };
            assert_eq!(names(&a), names(&b));
            // The session's view of the opponent comes from the world.
            let real = crate::session::AiSession::arc_from_game(&post);
            let view = real.for_world(&b, PlayerId(0));
            let fresh = crate::session::AiSession::from_game(&a);
            assert_eq!(
                format!("{:?}", view.deck_profile.get(&PlayerId(1))),
                format!("{:?}", fresh.deck_profile.get(&PlayerId(1)))
            );
            assert_eq!(
                format!("{:?}", view.features.get(&PlayerId(1))),
                format!("{:?}", fresh.features.get(&PlayerId(1)))
            );
        }
    }

    #[test]
    fn hand_read_world_drops_real_back_faces_and_legal_actions_match() {
        use engine::game::game_object::BackFaceData;
        use engine::types::card_type::CoreType;
        use engine::types::game_state::WaitingFor;
        use engine::types::phase::Phase;
        let build = |mdfc: bool| {
            let mut state = GameState::new_two_player(42);
            set_deck(
                &mut state,
                PlayerId(1),
                vec![deck_entry("Alpha", 1), deck_entry("Beta", 2)],
            );
            let id = add(&mut state, PlayerId(1), "Alpha", Zone::Hand);
            if mdfc {
                // A modal double-faced card whose back face is a land.
                let mut back = BackFaceData {
                    name: "Secret Land".to_string(),
                    ..Default::default()
                };
                back.card_types.core_types.push(CoreType::Land);
                state.objects.get_mut(&id).unwrap().back_face = Some(back);
            }
            add(&mut state, PlayerId(1), "Beta", Zone::Hand);
            add(&mut state, PlayerId(1), "Beta", Zone::Library);
            state.active_player = PlayerId(1);
            state.priority_player = PlayerId(1);
            state.phase = Phase::PreCombatMain;
            state.turn_number = 2;
            state.waiting_for = WaitingFor::Priority {
                player: PlayerId(1),
            };
            state
        };
        let strip = |actions: Vec<engine::types::actions::GameAction>| -> Vec<String> {
            let mut out: Vec<String> = actions
                .iter()
                .map(|a| {
                    format!("{a:?}")
                        .chars()
                        .filter(|c| !c.is_ascii_digit())
                        .collect()
                })
                .collect();
            out.sort();
            out
        };
        let (plain, mdfc) = (build(false), build(true));
        for seed in 0..8 {
            let (a, b) = (world_for(&plain, seed), world_for(&mdfc, seed));
            for id in b.players[1].hand.iter().chain(b.players[1].library.iter()) {
                assert!(b.objects[id].back_face.is_none(), "real back face kept");
            }
            assert_eq!(
                strip(engine::ai_support::legal_actions(&a)),
                strip(engine::ai_support::legal_actions(&b))
            );
        }
    }

    #[test]
    fn hand_read_does_not_subtract_face_down_exile_by_identity() {
        let build = |exiled: &str, held: &str| {
            let mut state = GameState::new_two_player(42);
            set_deck(
                &mut state,
                PlayerId(1),
                vec![deck_entry("Alpha", 1), deck_entry("Beta", 1)],
            );
            add(&mut state, PlayerId(1), held, Zone::Hand);
            let id = add(&mut state, PlayerId(1), exiled, Zone::Exile);
            state.objects.get_mut(&id).unwrap().face_down = true;
            state
        };
        let reading =
            crate::hand_reading::HandReading::new(crate::hand_reading::HandReading::STANDARD);
        let log = crate::hand_reading::ObservationLog::default();
        let read = |state: &GameState| {
            crate::hand_reading::read_hand(&log, state, PlayerId(0), PlayerId(1), &reading, 400, 3)
        };
        let (a, b) = (read(&build("Alpha", "Beta")), read(&build("Beta", "Alpha")));
        assert_eq!(a, b);
        assert!(
            a.cards.iter().all(|c| (0.35..0.65).contains(&c.chance)),
            "{a:?}"
        );
        for seed in 0..8 {
            assert_eq!(
                opponent_hidden_names(&world_for(&build("Alpha", "Beta"), seed)),
                opponent_hidden_names(&world_for(&build("Beta", "Alpha"), seed))
            );
        }
    }

    #[test]
    fn hand_read_world_forgets_a_reveal_shuffled_back_into_the_library() {
        let build = |order: [&str; 3]| {
            let mut state = GameState::new_two_player(42);
            set_deck(
                &mut state,
                PlayerId(1),
                vec![
                    deck_entry("Alpha", 1),
                    deck_entry("Beta", 1),
                    deck_entry("Gamma", 1),
                ],
            );
            let mut alpha = None;
            for name in order {
                let id = add(&mut state, PlayerId(1), name, Zone::Library);
                if name == "Alpha" {
                    alpha = Some(id);
                }
            }
            // Alpha was revealed once, then its library was shuffled.
            state.public_revealed_cards.insert(alpha.unwrap());
            state
        };
        let (a, b) = (
            build(["Alpha", "Beta", "Gamma"]),
            build(["Gamma", "Beta", "Alpha"]),
        );
        for seed in 0..8 {
            assert_eq!(
                opponent_hidden_names(&world_for(&a, seed)),
                opponent_hidden_names(&world_for(&b, seed))
            );
        }
    }
}
