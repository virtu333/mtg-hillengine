# Phase card support for the meta decks

Phase (vendored at `engine/phase/`, v0.145.0) is the engine for team play. This
note started with the cards in the 16 meta decks of Dec 13
(`harness/decks/meta-2026-12-13/`, 230 nonbasic cards). Since Dec 14 the
per-card report follows the 17 decks the workspace seeds
(`workspace/seed/standard-meta.json`, 246 nonbasic cards); see "Seeded decks"
below.

Per-card status: `harness/card-trust/phase-standard.tsv`, with what it was built
from in `phase-standard.json`
(rebuild: `python3 -I harness/card-trust/build_phase.py PHASE_DIR`;
staleness check: `python3 -I harness/card-trust/build_phase.py --check`).

## Result

At v0.145.0, 13 of the 230 cards were not fully supported. After four rounds
of fixes (PR #12, #19, Q, then the Dec 14 rounds), all 13 are fixed or cleared,
and all 16 decks are fully supported. Standard as a whole went from 5,019 to
5,048 of 5,473 names supported (one of them from the Modern round), and no card lost support.

| Card | Copies | Was | Now |
|---|---|---|---|
| The Theorist, Jace Beleren | 13 | flagged | false alarm, test added |
| Spyglass Siren | 4 | flagged | false alarm, test added |
| Nowhere to Run | 1 | flagged | false alarm, test added |
| Sunspine Lynx | 7 | "Damage can't be prevented" only lasted the turn it resolved | fixed |
| The Ooze | 2 | Mutagens counted the Ooze's counters, not the creature that left | fixed |
| Pyrrhic Strike | 3 SB | "choose both instead" still allowed one mode; modes were asked before blight; blight was offered even when both modes couldn't be chosen | fixed |
| Captain Marvel, Earth's Protector | 2 | power-up reduction ignored colored mana in her cost | fixed |
| Case of the Uneaten Feast | 4 | graveyard creatures couldn't be cast after sacrificing the Case | fixed |
| Petrified Hamlet | 8 | any card name can be chosen, not only land names | fixed (Dec 14) |
| Seasoned Cryomancer | 3 | the stun part after discarding wasn't parsed | fixed (follow-up) |
| Uldaros Theorix | 2 | "one card of each card type" became one card, and the copy cast wasn't parsed | fixed (follow-up) |
| Arachne, Psionic Weaver | 1 SB | flagged ("look at" read as a reveal) | false alarm, test added (Dec 14) |
| Q, Stacking the Deck | 1 | the granted copy-and-cast ability wasn't parsed or usable | fixed (Q PR) |

"Flagged" means Phase's census file (`crates/phase-ast/data/confirmed-misparses.toml`,
a model-made list, not human review) marked the card, and a runtime test showed
it plays correctly. We removed those rows.

Both earlier gaps are closed; see "Last gaps and St. Louis lists" below.

## Engine changes

Each change is built for the rule, not the card, so other cards gain too.

- **Damage can't be prevented as a static** (CR 615.12): new
  `StaticMode::DamageCantBePrevented { damage }`, read by the prevention check.
  Also fixes Leyline of Punishment, Questing Beast, Frenzied Baloth, Excruciator,
  Malignus and Everlasting Torment, and that line on Kevin and Spider-Punk. Instants that say it
  ("damage can't be prevented this turn") still parse as effects.
- **"For each counter on it" after a creature leaves** (The Ooze): the count
  reads the creature that left, not the trigger's source.
- **"Choose one. If …, choose both instead."** (CR 700.2): the widened count is
  now a minimum as well as a maximum, and a printed optional additional cost
  (blight) is asked before the modes. Affects about ten cards
  (Atlantis Attacks, Hulk Smash!, Prophetic Titan, Widow's Bite, …).
- **Power-up reduction** (CR 702.193b, 118.7b-d): applied from the keyword in the
  engine with the full mana cost, so colored mana reduces colored mana. Fixes
  the power-up class (Aerial Doombot, Jack of Hearts, Volcanic Villain, …).
- **Grants to cards in a graveyard** (CR 611.2c): a resolved "cards in your
  graveyard gain 'You may cast/play this card from your graveyard'" now lets
  those cards be cast or played. Also fixes Kethis, the Hidden Hand.
- **"if you cast him/her"** reads like "if you cast it".

Tests: `crates/engine/tests/integration/team_meta_triage.rs` and
`team_meta_the_theorist_bounce.rs` (14 tests). Five upstream tests that pinned
the old behavior were updated (Questing Beast snapshots, the Kethis and Case
tests in `resolved_restriction_ability_removal.rs` and
`swallow_optional_you_may.rs`).

Checks run: phase-parser unit tests (13,985 pass), engine integration shards
(about 24,400 pass). The engine's own unit-test binary needs more than 15 GB of
RAM to link and was not run here.

## Follow-up: Cryomancer, Uldaros, Pyrrhic Strike

- **"When you discard one or more nonland cards this way, tap up to that many
  target creatures ..."** (Seasoned Cryomancer, CR 603.12): the reflexive clause
  keeps its own target, and "that many" counts only the cards matching the
  gate (the nonland discards), not every discard.
- **"Up to one target card of each card type"** (Uldaros Theorix, CR 115.1,
  601.2c): new target-set rule `TargetSelectionConstraint::OnePerCardType`. The
  chosen cards must be assignable to distinct card types (a card with two types
  covers either). Up to one per card type, so the count is no longer capped at
  one.
- **"You may cast any number of spells with total mana value N or less from
  among the copies"** (Uldaros, CR 707.12, 608.2d): `CastCopyOfCard` takes an
  optional whole-set `constraint`, used by the choice of which copies to cast.
  Permanent copies resolve as tokens.
- **Optional cost that forces "choose both"** (Pyrrhic Strike, CR 601.2b-c,
  700.2): the blight isn't offered when paying it would leave no legal mode
  selection (for example, no artifact or enchantment to destroy). Found by the
  outside review.

Grime Gorger ("exile up to one card of each card type from defending player's
graveyard", not in Standard) also gets the one-per-type rule, but its count is
still one card; widening the untargeted form is left for later.

## Q, Stacking the Deck

Q's exiled card gains "Exile a card from your hand: Create a copy of this card.
You may cast the copy. Activate only during your turn and only if this card is
exiled." Three engine pieces were added:

- **The grant lasts** (CR 611.2a): Phase ends grants with no stated duration at
  end of turn (its known task #129). A grant of activated abilities that only
  work in exile is now permanent; it ends when the card leaves exile (CR 400.7).
- **Abilities granted to a card in exile can be activated** (CR 113.6b): read
  from the live effect that names the card, offered from exile, only if the
  ability says it works there.
- **Paid copy cast** (CR 707.12, 601.2f): "Create a copy of this card. You may
  cast the copy." becomes `CastCopyOfCard { cost: SelfManaCost }`. The copy is
  made in exile and offered as a cast that pays its mana cost; a copy not cast
  ceases to exist (CR 704.5e). Phase's other copy casts are still free.

Two coverage checks (the "activate only during" and "you may" detectors) now
look inside granted abilities, so Q is counted as supported.

## Seeded decks (Dec 14)

The workspace seeds 17 decks (`workspace/seed/standard-meta.json`), not the 16
Dec 13 lists the report was built from. 34 of their 246 nonbasic names had no
row, 11 of them in our six decks. All 34 were checked:

- Phase reported 32 as supported. We read the parses of the 11 team cards and
  wrote game tests for the riskiest. Head of the Hunt plays correctly.
  **Malcolm, Alluring Scoundrel was broken**: at four chorus counters the
  "you may cast the discarded card" offer appeared but cast nothing, because
  "the discarded card" had no referent. Fixed in the parser (it now names the
  card the discard moved, like "that card"); tests in `team_meta_triage.rs`.
- Phase's census flagged 2, both gauntlet sideboard cards: Enduring Innocence
  (comes back as a noncreature enchantment) and Storm, Windrider (flyers can't
  attack you or block your creatures). Game tests show both work, so the census
  rows were removed.

The report now reads the manifest, so a new or changed seeded deck can't be
missed silently. `phase-standard.json` records the manifest id, a digest of the
seeded deck files, the Phase version and a digest of the card data. `--check`
(run by the "Card report check" workflow on changes to `workspace/seed/` or
`harness/card-trust/`) fails when the deck digest no longer matches or a seeded
card has no row.

Statuses in the report: `supported` (Phase says so, we haven't tested it),
`checked` (Phase says so and our game test agrees), `fixed`, `false-alarm`,
`gap`. The `team` column marks cards in our six decks.

Result at that point: 15 of the 17 seeded decks were fully supported, including
all six of ours. The one gap left was Petrified Hamlet. Standard as a whole was
at 5,035 of 5,473 names supported.

## Last gaps and St. Louis lists (Dec 14)

All 17 seeded decks are now fully supported. Standard is at 5,046 of 5,473
names, and no card lost support.

- **Petrified Hamlet** (CR 201.4a): "choose a land card name" now accepts only
  the name of a land card. `ChoiceType::CardName` carries an optional
  `characteristic` filter read from the choice phrase; the engine rejects other
  names, the AI only offers matching names, and the naming prompt says what
  kind of name it takes. The same filter now applies to the other "choose a
  nonland card name" / "name a creature card" cards (Meddling Mage, Phyrexian
  Revoker, Cabal Therapy, Memoricide, Slaughter Games, Kaya the Inexorable,
  Tamiyo, about 25 in all).
- **Arachne**: the census flag was stale; a game test shows she looks at the
  hand privately and chooses a noncreature type.

To find cards likely to show up in St. Louis, we pulled every MTGGoldfish
Standard event from Nov 20 to Dec 14 (40 events): all control and four-color
lists plus each event's top 8, 657 lists and 742 nonbasic names. The cards that
didn't work and showed up in more than a handful of lists:

| Card | Lists | Problem | Now |
|---|---|---|---|
| Petrified Hamlet | 117 | any card name accepted | fixed (above) |
| Hydro-Man, Fluid Felon | 13 | stayed a creature while "a land" until your next turn | fixed |
| North Wind Avatar | 12 | the wish ("put a card you own from outside the game into your hand") wasn't parsed | fixed |
| Garruk, Veiled Butcher | 9 | −3 drew a card per discarded card (2) instead of one per opponent who didn't discard two nonland cards | fixed |
| Syr Vondam, Sunstar Exemplar | 6 | grew when a creature card was exiled from a graveyard | fixed |
| Cut Propulsion | 5 | dealt no damage ("twice that much instead" replaced the base damage) | fixed |
| Bringer of the Last Gift, Magebane Lizard, Deep-Cavern Bat | 11-14 | flagged | false alarms, tests added |

Engine and parser changes behind these, each built for the rule:

- "Becomes a land" without "in addition to its other types" sets the card
  types to Land (CR 205.1a), like the existing artifact case.
- "Put a card you own from outside the game into your hand" is a wish, like
  "reveal" and "play" forms (also fixes Death Wish, Mastermind's Acquisition).
- "For each opponent who didn't discard two nonland cards this way" is a
  per-opponent gate that counts what that opponent's discard moved; the
  one-card form (Kroxa) is unchanged.
- A "dies or is put into exile" trigger's exile half means exile from the
  battlefield (CR 700.4, 603.6c). Also fixes Athreos, Shroud-Veiled,
  Kaya's Ghostform and Kaya the Inexorable's ghostform ability.
- "If that creature has flying, it deals twice that much damage instead" now
  replaces the damage of the instruction a target announcement introduces,
  instead of dropping it.

## Oblivious Bookworm and Ral Zarek (Dec 14)

Standard is now at 5,048 of 5,473 names. Card data changed for one card
(Oblivious Bookworm) and no card lost support.

- **Oblivious Bookworm** (14 St. Louis lists): "you may draw a card. If you do,
  discard a card unless a permanent entered the battlefield face down under
  your control this turn or you turned a permanent face up this turn" used to
  draw and never discard. The per-turn player-action ledger gains two entries:
  `PlayerActionKind::PermanentEnteredFaceDown` (CR 708.3), recorded when a
  face-down object enters the battlefield (manifest, cloak, morph, disguise),
  and `PlayerActionKind::TurnedFaceUp` (CR 702.37e, 701.40b), recorded both for
  the special action and for effects that turn a permanent face up. The parser
  reads both phrases as conditions. Tests in `team_meta_triage.rs`: plain turn
  discards; after a manifest it keeps the card; after turning a manifested
  creature face up it keeps the card.
- **Ral Zarek, Guest Lecturer** (6 lists): his −7 already played correctly
  (flip five coins, skip one turn per heads). Only the coverage check's
  dynamic-quantity detector flagged "where X is the number of coins that came up
  heads"; it now accepts that exact shape when the ability flips coins and skips
  turns. Game test checks one skipped turn per heads.

Everything else that doesn't fully work appears in three lists or fewer.

## Outside review fixes (Dec 14)

An outside reviewer tested Phase against 1,211 Standard lists from 40 events
(Nov 20 to Dec 13) and filed reproduced failures. This round fixes the first
group; the rest are listed below.

- **Great Hall of the Biblioplex, Starting Town** (in 9 of the 17 seeded decks):
  during a manual payment, undoing the "{T}, Pay 1 life: Add one mana of any
  color" activation was refused, so a player who backed out of a cast they
  couldn't finish kept the land tapped, the life paid and the mana floating.
  The undo now gives back the tap, the mana and the life together (CR 733.1,
  119.4). It is offered only when nothing triggered on the life payment
  (Vilis, Broker of Blood, for example), since an undo can't take back a
  trigger. Keeping the activation and cancelling still leaves it paid. New
  state: `GameState::mana_tap_life_paid` and the journaled
  `ResolvedPlayerEdit::RefundLifePayment` (protocol change recorded). Tests:
  `team_mana_undo_life.rs`, and `m23c` in `team_matchup_dimir_control.rs` is
  no longer ignored.
- **Hit It!, Fetch Quest, Free the Fae, Speak Secrets**: "put a <type> card
  from among them" without "you may" let the player take nothing. It is now a
  required pick when a card qualifies, automatic when exactly one does, and asks
  nothing when none does (CR 608.2c, 609.3). "You may put" (Dredger's Insight,
  Temporal Anomaly) is unchanged. The same parse fix reaches Adéwalé, Bind to
  Life, Catch-up Mechanic, Cavalier of Thorns, Gyruda, Inscribed Tablet,
  Patient Naturalist, Ripples of Undeath and Tracker's Instincts. Tests:
  `team_mandatory_picks.rs` and parser tests.
- **Weight Room** (also Experimental Lab, Slimy Aquarium): "manifest dread,
  then put three +1/+1 counters on that creature" put the counters on the Room.
  "That creature" after a player-subject trigger that just made a creature is
  that creature (CR 608.2c). Tests: `team_weight_room.rs` and parser tests.

- **Extrapolate the Impossible**: the reveal was unimplemented, so the spell
  did nothing. The caster now reveals exactly two sideboard cards with
  different names (CR 201.2, 400.11a), an opponent picks one of them, and only
  that card comes into the caster's hand; the other stays in the sideboard
  (CR 608.2d). With fewer than two names available nothing happens.
  `SearchOutsideGame` gained `distinct_names` and `opponent_chooses_one`;
  `WaitingFor::OutsideGameChoice` gained `distinct_names` and `pick_step`, and
  the opponent's pick is public. The client modal shows "Reveal From
  Sideboard" / "Choose the Card They Get" (new keys in all 9 locales). An
  exact-count outside-game reveal now keeps its "you may" as a yes/no gate.
  Tests: `team_extrapolate.rs` and parser tests.
- **Dominion Saboteur**: the line failed to parse, so it was a vanilla 3/3. The
  copy now drops legendary and enters with the same number and kinds of
  counters as the copied permanent (CR 707.9b, 122.6, 614.1c), via a new copy
  exception `ContinuousModification::AddCopiedCountersOnEnter` that is expanded
  from the chosen copy source at entry. Tests: `team_dominion_saboteur.rs` and
  a parser test.

- **Dr. Leonard "Bones" McCoy** (mode two): the export scheduled the end step
  first and only then started watching for the death, and "it" in a mode
  bound to McCoy. Now the death watcher comes first and names the mode's
  chosen creature; when it dies, the return to the battlefield under its
  owner's control with a +1/+1 counter is scheduled for the next end step and
  takes the card that died (CR 603.7c, 400.7). The watcher no longer
  snapshots the battlefield creature, which made it fizzle once the creature
  died. The coverage check also stopped reading a "• Choose up to one …"
  mode as a new modal header. Tests: `team_p2_cards.rs` (own creature,
  opponent's creature returns to its owner, no death, another creature dying)
  and parser tests.
- **Dragonhawk, Fate's Tempest**: the end-step damage was always 2. It is now
  2 for each card of that exile batch still in exile (CR 406.3, 603.7c); the
  delayed trigger binds the batch when it is created, so a later exile can't
  be counted. Tests: 0, 2 and 4 damage in `team_p2_cards.rs`.
- **Captain Jean-Luc Picard**: the searched Spacecraft now enters with seven
  charge counters (CR 122.1, 614.1c). The same fix gives Neoform its extra
  +1/+1 counter. Test in `team_p2_cards.rs`.
- **Overlord of the Hauntwoods**: the token name swallowed "that is every
  basic land type"; Everywhere now has Plains, Island, Swamp, Mountain and
  Forest (CR 305.6). Test in `team_p2_cards.rs`.
- **Sunken Citadel**: "spend this mana only to activate abilities of land
  sources" lost its qualifier and paid any ability. It now pays only abilities
  of lands (CR 106.6). Same fix for Eumidian Lifeseed, Shang-Chi, Soldevi
  Machinist and Steelswarm Operator (creature or artifact sources).
- **Oscorp Industries**: bare Mayhem was dropped. It is now a play permission
  (CR 702.187c): discarded this turn, the land can be played from the
  graveyard with the normal land drop and timing, entering tapped and costing
  2 life; it can't be played if it was milled or discarded on an earlier turn.
  Tests in `team_p2_cards.rs`.

- **Foggy Swamp Visions**: no cast was offered, because X lives only in the
  "waterbend {X}" additional cost and targets needed it first. X is now
  announced before targets (CR 601.2b), capped by your mana plus the artifacts
  and creatures you could tap for the waterbend part. Each exiled card is
  copied once (it used to copy the whole batch once per card), and at your
  next end step you sacrifice the tokens you still control, not one card of
  the exile batch. The same cleanup fix applies to Redoubled Stormsinger.
  Tests in `team_p2_batch2.rs`.
- **Open Communications**: Beam me up {2}{U} was dropped. It is read as a
  graveyard cast for {2}{U} plus returning a creature you control, exiled
  whenever it would leave the stack: Phase's flashback route with that
  composite cost, so the keyword shows as Flashback on the card. The return is
  part of the cost, so a countered spell still leaves the creature in hand,
  and with no creature it can't be cast. Tests in `team_p2_batch2.rs`.
- **Timeline Culler**: "Warp—{B}, Pay 2 life." and "cast this card from your
  graveyard using its warp ability" were dropped. Warp now takes a compound
  cost (`WarpCost`, like Blitz), and a "using its warp ability" permission
  allows only the warp cast from the graveyard (CR 702.185a, 118.9b). Warp
  stays hand-only otherwise: a permission that leaves the method open
  (Muldrotha, Lurrus) casts a graveyard warp card for its printed cost only
  (outside review, Dec 15). `KeywordKind::casts_only_from_hand` lists the
  hand-only methods (warp, fuse); the check for open permissions reads it.
  An audit of the other alternative costs found no other leak: blitz and
  bestow work from any zone by the rules, and dash, evoke, impending, sneak
  and web-slinging are only offered from the hand today (a known gap, since
  the rules allow them under Muldrotha). Hand and
  graveyard warps both pay {B} and 2 life; paying your last 2 life is allowed
  and loses the game (CR 119.4). The card is exiled at the next end step and
  may be cast from exile on a later turn. The card-data shape of every Warp
  keyword changed (tagged Mana/NonMana); the client and loader accept both.
  Tests in `team_p2_batch2.rs`.

Every item from the review is now fixed.

## Modern review: back faces (Dec 15)

- **Card report**: `build_phase.py` looked up only the named face. Transform,
  MDFC and adventure faces are separate card-data records that share
  `scryfall_oracle_id`, so a card's faces are now its oracle-id group. Before
  the fixes below, that showed exactly two hidden gaps across the 14 Modern
  and 17 Standard lists: Ral, Monsoon Mage and Tamiyo, Inquisitive Student.
- **Tamiyo, Seasoned Scholar** [−3]: "If it's a green card, add one mana of
  any color" added the mana with no check. The anaphoric color gate now takes
  "a green card" (CR 105.2, 608.2c), so the mana comes only for a green card.
- **Ral, Leyline Prodigy** [+1]: "Until your next turn, instant and sorcery
  spells you cast cost {1} less to cast" was unimplemented. It now grants the
  printed-static reduction until your next turn (CR 611.2a), like Urza's
  "this turn" form. As with those, the grant sits on Ral, so it ends early if
  Ral leaves the battlefield (a known gap shared with Urza and Rowan).
- Card data regenerated: only these two cards changed support (both gained).

## Damping Sphere (Dec 15)

"If a land is tapped for two or more mana, it produces {C} instead of any
other type and amount." (CR 106.12b, 614.1a). Phase adds mana one unit at a
time, so a replacement can't see the amount. The change:

- New `ReplacementCondition::ProducedManaAtLeast` and
  `ManaModification::ReplaceWithOne`, parsed from the Oracle line.
- `replacement::whole_mana_production_replacement` reads a `{T}` mana
  ability's whole production and turns it into one {C} before the units are
  deposited (`mana_payment::produce_whole_mana_production`, used by mana
  abilities and both mana-effect paths). The Sphere is then marked applied on
  the deposited unit (CR 614.5), so Mana Reflection or Nyxbloom Ancient still
  double or triple the one {C} and the Sphere doesn't apply again.
- Automatic payment and castability use the same check
  (`mana_sources::damped_tap_production`): auto-tap rows, live output
  projection, capacity (`largest_sizing_resolution`) and mana profiles see Tron
  lands, bounce lands, Lotus Field, filter lands and Nykthos as one {C}.
- Tests: `damping_sphere_land_mana.rs` (13), including the outside review's
  cases (mana doublers, Lotus Field, filter land, City of Brass with Tron).
- Known gaps: the Sphere always applies before other mana replacements, where
  CR 616.1 lets the land's controller choose the order (Contamination gives {B}
  here, {C} if the player picked the other order). CR 106.7 "could produce"
  checks (Reflecting Pool, Exotic Orchard) still see a bounce land's colors.
- Card data regenerated: only Damping Sphere changed (gained). Also refreshed
  `workspace/seed/card-gaps.json`, which still listed Tamiyo and Ral.

## Wish (Dec 15)

"You may play a card you own from outside the game this turn." The ruling says
the card is chosen when you play it, not when Wish resolves (Ruby Storm: Wish,
Manamorphose, then pick), so resolving Wish now only grants a one-use
permission for the turn (`GameState::outside_game_play_permissions`).

- At priority the player gets a "Play from Sideboard" button
  (`GameAction::PlayFromOutsideGame`). It opens the sideboard; the picked card
  goes to hand and must be played with the player's next action (cast, or
  played as a land with the land drop). Mana abilities don't count as that
  action, and neither do preferences such as reordering the hand. Anything
  else, including a teammate's action or an auto-pass, puts the card back
  outside the game and leaves the permission unused. So does the card leaving
  hand without being played (a mana ability's discard cost). A cancelled cast
  keeps the pick. Picking nothing changes nothing.
- The permission keeps the effect's card filter, so a "cast an instant card
  you own from outside the game this turn" wording offers only instants.
- The permission ends at cleanup (CR 514.2); a pick still in hand leaves the
  game first, before the hand-size check.
- Only sideboard cards are offered (not a revealed companion).
- The opponent's view doesn't carry the permission.
- Wish is told apart by its parsed "this turn" duration (only Wish and
  Playtest Wish carry one on this effect). Burning Wish and the other "put it
  into your hand" wishes still choose at resolution.
- The pick is played from outside the game, not from the hand
  (`GameObject::created_outside_game`, set when it is picked; it ends when the
  card goes anywhere other than the stack or battlefield). So Drannith
  Magistrate stops casting it (a land can still be played), hand-only rules
  don't apply (no fuse, no warp, no Omniscience-style "cast from your hand"
  free casts, no rebound), and "cast from your hand" triggers and checks
  don't see it. Memory Vessel's "can't play cards from their hand" doesn't
  stop it.
- Cards brought in from outside the game (Wish, Burning Wish, booster packs)
  now get their other half from the game's card database: before this, Wear //
  Tear from a sideboard came in as Wear alone. A fuse card picked with Wish
  offers each half alone.
- The table shows "Play from Sideboard" beside the usual controls for the rest
  of the turn, so a picked-up card keeps Cast and Put back.
- Under a custom format with the pre-M10 Wish scope (the search also reaches
  exile), Wish still chooses at resolution: the play-time pick offers the
  sideboard only.
- Tests: `wish_play_this_turn.rs` (20: Drannith, Wear // Tear halves and no
  fuse, rebound, cast origin), `wish_outside_game_scope.rs` (opens the pick
  under the modern scope), table E2E `e2e-team/wish.spec.ts`.
- Known gaps: in Two-Headed Giant, a teammate who is not the window's holder
  can't start a pick from the priority preflight, and after a pick priority
  goes to the picker. Bots may pick a card they can't cast yet; it goes back
  when they pass. A land played with Wish is recorded as played from the hand
  ("played a land from anywhere other than your hand" misses it). A fuse card
  cast from a graveyard still offers only its left half (unchanged upstream
  behavior).
- Removed its `confirmed-misparses.toml` row.

## Surgical Extraction, Sanctum Prelate, The Wandering Minstrel (Dec 15)

- "other than a basic land card" now excludes basic lands (CR 205.4c), both
  after the zone clause (Surgical Extraction, Extirpate) and before it
  (Kotose). Snow basics are excluded too. "a basic land card name" is left to
  the name-choice parser. Not covered yet: Haunting Echoes ("other than basic
  land cards") and the hand-reveal choice of Lobotomy and Double Cross.
- Sanctum Prelate: "Noncreature spells with mana value equal to the chosen
  number can't be cast" now reads the chosen number. A mana-value clause the
  parser can't fully read is refused instead of banning every noncreature
  spell.
- The Wandering Minstrel: "Lands you control enter untapped" already parsed;
  its stale census row was removed and tests added.
- Tests: `surgical_extraction_basic_land.rs` (2),
  `wandering_minstrel_lands_enter_untapped.rs` (4),
  `sanctum_prelate_chosen_number.rs` (3), parser unit tests.
- Card data regenerated: Surgical Extraction, Extirpate, Sanctum Prelate and
  The Wandering Minstrel gained; Kotose's target changed; nothing lost.

## Atraxa, Planar Genesis (Dec 15)

- Atraxa, Grand Unifier already worked upstream (one pick per card type from
  the ten revealed cards, an artifact creature covers one of its types, the
  rest go to the bottom); its census row was stale. Behavior tests added:
  `atraxa_grand_unifier_picks.rs` (4).
- Planar Genesis: "If you don't, put a card from among them into your hand"
  is now the Dig's second keep with `only_if_first_declined`. It is offered
  only when the player chose no land (CR 118.12: the check is the choice, so
  a Dryad Arbor exiled by Containment Priest still counts as "did"). Other
  gated second keeps still parse as unimplemented. Tests:
  `planar_genesis_if_you_dont.rs` (4); the old fence tests were updated.
- Protocol change records added under `engine/phase/protocol/changes/` for the
  new serialized fields of Damping Sphere, Wish and Planar Genesis.
- Card data regenerated: Atraxa and Planar Genesis gained, nothing lost.

## Modern cards on rules changed for Standard (Dec 15)

Per the bring-up rule, Modern gauntlet cards that run through rules we changed
for Standard and had no test now have behavior tests in
`modern_rule_touchpoints.rs` (7): Pinnacle Emissary (warp exile and later cast
permission), Teferi, Hero of Dominaria (+1 delayed end-step untap of two
lands), Voice of Victory (mobilize tokens sacrificed at end step; opponents
can't cast on your turn), Moonshadow (one -1/-1 counter removed per event),
The Filigree Sylex (exactly ten oil counters from among permanents) and
Monumental Henge (historic keep, rest to the bottom). All pass with no engine
change.

## Surgical Extraction and Extirpate in play (Dec 16)

- Surgical Extraction with zero cards chosen skipped "Then that player
  shuffles": the chosen cards replace the search's targets, so with none
  chosen the owner shuffle had no player. The first owner shuffle after a
  search now keeps the card targeted before the search. Deadly Cover-Up uses
  the same shape and is fixed the same way.
- Behavior tests in `surgical_extraction_extirpate.rs` (7): chosen copies
  exiled from graveyard, hand and library and the owner (not the caster)
  shuffles; zero picks still shuffles; {B/P} paid with 2 life; a target gone
  before resolution means no search and no shuffle; Extirpate exiles every
  copy, the owner shuffles, and split second stops responses; Crumble to Dust
  (controller-axis wording) shuffles with zero picks.
- Not modeled: the Two-Headed Giant shared life total for Phyrexian payment
  (we only play 1v1).

## Keeping up with upstream

Phase releases about every two days. These changes live in the vendored copy;
when we update Phase, reapply them from this branch's commit
(`git diff` on `engine/phase/`) and rerun the tests above. Each change is written
to Phase's own standards so it could be offered upstream.

## How to check coverage

```
cd PHASE_DIR && ./scripts/gen-card-data.sh        # ~25 min, release build
python3 -I harness/phase/coverage.py PHASE_DIR harness/data/standard-names-2026-12-01.txt TRK workspace/seed/decks/*.txt
python3 -I harness/card-trust/build_phase.py PHASE_DIR
python3 -I harness/card-trust/build_phase.py --check
python3 -I harness/card-trust/build_gaps.py PHASE_DIR   # workspace/seed/card-gaps.json; no CI check, so rerun after card fixes
```

A new serialized field or enum variant in game state or card data also needs a
record in `engine/phase/protocol/changes/<uuid4>.json` (surfaces `full`, `wire`).
