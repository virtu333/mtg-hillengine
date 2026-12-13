# Antikythera: Design Document

Status: draft v0.3, 2026-10-30 (v0.1 2026-10-24, v0.2 2026-10-29)
Target: Linux x86-64. Rust 2024 edition, MSRV 1.88.

## 1. Purpose

A Magic: The Gathering rules engine whose two non-negotiable properties are
**rules fidelity** (behaviour matches the Comprehensive Rules, not a
simplification of them) and **speed** (thousands of complete games per
second per core with cheap agents). It exists so that AI systems can play
Magic:

- LLM agents, through tool use over the Model Context Protocol (MCP).
- RL agents, through an in-process Python environment (PettingZoo AEC API)
  and a state representation suitable for search (MCTS, IS-MCTS, PIMC).

Humans need to be able to watch what those agents did. A web-based game
review tool (§9.4) that lists recorded games and plays them back visually
is part of the deliverable, because it is how rules bugs and agent
behaviour get inspected.

The intended public face of the project is a benchmark site in the style
of chessbench.org (§9.5): leaderboards of LLMs playing Magic on this
engine, with replays of their games. It is a consumer of the engine, the
MCP server, and the review tool, not part of the engine itself.

Everything else is secondary: no play GUI, no card images.

Since 2026-11-24 the scope also covers what surrounds a game: format
legality, matches, tournaments, limited play, and deck building by
agents (§9.6, M8). These are consumers of the engine, in crates of
their own; `antikythera-core` only grows what a game itself needs from them (a
sideboard a card can reach).

### Non-goals (for now)

- Multiplayer formats beyond two players. The design must not preclude
  Commander, but v1 is 1v1.
- Un-sets, silver-border, Alchemy digital-only mechanics, Conspiracy,
  Planechase, Vanguard, Archenemy.
- Complete card coverage. Coverage grows behind a verification gate (§6).
- A competitive AI. We ship baseline agents (random, greedy, flat MC) for
  testing and as opponents; strong agents are a consumer of the engine.

## 2. Landscape (what the research found)

Facts here were verified on 2026-10-24; full source list in §12.

**Mature Java engines.**
- *Forge* (GPL-3.0): ~33,800 card scripts in a text `Field:Value` DSL with
  206 effect API types; a CR 613 layer enum with 7a/7b/7c sublayers; a
  headless `sim` CLI but no step/observe API; a small test suite (roughly
  800 TestNG tests, mostly AI tests, with CR-section tests only for 103
  and 104).
- *XMage* (MIT): ~32,600 one-class-per-card Java implementations; a `Layer`
  enum plus a `SubLayer` enum; a headless server with a test mode; about
  7,200 JUnit tests, 1,900 of which are scripted `CardTestPlayerBase`
  scenarios (set up board, script actions, run to a phase, assert).

**Rust engines, all 2026 and all alpha.** `phase` (34k cards parsed from
MTGJSON, thousands unimplemented), `arcana` (claims 20k cards, documents
its RL results as negative), `rustmage` (RL-focused, 4 sets complete,
Standard only), `MTG-Ichor` (the only one documenting CR 613 status
precisely: complete except layers 1b and 3), `cantrip-rs` (cube-focused,
ledger state). None is both broad and verified-correct. `MTG-Ichor` and
`rustmage` are worth reading before we commit to internal representations.

**Oracle-text parsing.** The strongest prior art is Argentum Assay
(Kotlin): a *bidirectional* grammar where correctness is
`print(parse(text)) == text`, gated over ~34,900 cards. Wizards' own Arena
pipeline is a Python parser that converts English card text into CLIPS
rules and handles "80% or so" of new cards automatically. We adopt the
round-trip idea (§6.3).

**LLM play today.** mage-bench runs LLMs against XMage over MCP; its
creator reports ~$1+ per game and that LLMs do not yet beat basic
decision-tree AIs. It is bottlenecked on the JVM bridge. There is no
reproducible, published full-MTG LLM or RL benchmark. That is the gap.

**Why build rather than wrap.** Forge and XMage were built around a GUI
and a mutable, GUI-driven game loop. Neither exposes clone/step semantics,
neither is fast enough for RL-scale simulation, and Forge's GPL licence
would govern anything linked to it. We treat both as references and as
sources of test cases, not as dependencies.

## 3. Design principles

1. **The Comprehensive Rules are the spec.** Every rules-bearing function
   cites the CR section it implements. A disagreement between the engine
   and Forge or XMage is settled by the CR text, not by majority vote.
2. **The engine never calls out.** It is a resumable step function:
   run until a decision is needed, return the decision and its complete
   legal option set, wait. Chance (shuffles, coin flips) is a decision
   made by a distinguished chance player, so a game is fully determined
   by its action history. This is the OpenSpiel model.
3. **Characteristics are derived, never stored.** Power, toughness,
   types, colours, abilities and controller are computed from printed
   values plus the set of active continuous effects via the CR 613
   layer algorithm, with caching.
4. **Everything is an event.** Replacement and prevention effects
   intercept events before they happen; triggered abilities observe them
   after; the event log is the replay, the LLM-facing game log, and the
   debugging trace.
5. **State is a flat, clonable value.** No reference graphs, no `Rc`.
   `clone()` is the search primitive.
6. **Coverage is gated by verification.** A card is "supported" only when
   its DSL implementation round-trips to its Oracle text and passes its
   scenario tests. Unsupported cards are rejected at deck-load time.

## 4. Architecture

### 4.1 Crate layout (Cargo workspace)

```
antikythera/
  crates/
    antikythera-core/      rules engine: state, events, layers, turn structure, decisions
    antikythera-dsl/       card DSL: lexer, parser, AST, pretty-printer (round-trip)
    antikythera-cards/     card database: Scryfall/MTGJSON ingest, DSL corpus, loader
    antikythera-formats/   deck lists, format legality, deck validation (§9.6)
    antikythera-agents/    baseline agents: random, greedy, flat MC, IS-MCTS
    antikythera-sim/       batch simulation, fuzzing harness, benchmarks
    antikythera-scenario/  scenario test DSL and runner
    antikythera-py/        PyO3 bindings, PettingZoo AEC env
    antikythera-mcp/       rmcp server (stdio and streamable HTTP)
    antikythera-review/    game record store and web playback server (§9.4)
    antikythera-cli/       human/debug CLI
  data/
    sources.lock   pinned Scryfall and MTGJSON snapshot (committed)
    formats/       format legality table from the snapshot (committed)
    scryfall/      fetched bulk data (gitignored)
    mtgjson/       fetched enumerations (gitignored)
    cr/            Comprehensive Rules txt (pinned version)
    cards/         DSL card files, one per Oracle name, by first letter
    scenarios/     scenario tests
```

M0 scaffolds `antikythera-core`, `antikythera-dsl`, `antikythera-cards`, `antikythera-scenario`,
`antikythera-agents`, `antikythera-sim`, and `antikythera-cli`. `antikythera-py`, `antikythera-mcp`, and
`antikythera-review` are added in M4 when they have something to bind to.

`antikythera-core` has no async runtime, no I/O, no card-text knowledge. It
depends only on `antikythera-dsl`'s AST types (effects, costs, conditions). Card
text lives entirely in `antikythera-cards` as data.

### 4.2 Game state

```rust
pub struct GameState {
    version: u64,                 // bumped on every mutation; cache key
    rng: ChaCha8 state,           // seeded; only consulted at chance nodes
    players: [PlayerState; N],
    objects: SlotMap<ObjId, GameObject>,   // every card, token, copy, ability-on-stack, emblem
    zones: Zones,                 // per-zone ordered SmallVec<ObjId>; library/graveyard order matters
    stack: SmallVec<[ObjId; 8]>,
    effects: Vec<ContinuousEffect>,        // active continuous effects with layer+timestamp
    delayed_triggers: Vec<DelayedTrigger>,
    turn: TurnState,              // active player, phase/step (CR 500), priority holder, passes
    combat: Option<CombatState>,  // attackers, blockers, damage assignment order
    pending: Pending,             // what the engine is waiting on (decision, triggers to order, SBA loop)
    lki: LkiStore,                // last-known information for objects that left zones (CR 113.7a, 608.2h)
    timestamp_counter: u64,
    log: EventLog,                // append-only; optionally truncated for speed
}
```

Decisions taken:

- **Arena with generational keys** (`slotmap`). Object identity is an
  `ObjId`; an object that changes zones becomes a *new object* with a new
  id (CR 400.7), and the old id is retained in `lki` so effects that need
  last-known information can find it.
- **Full clone, not undo.** State is a handful of `Vec`s of small structs;
  cloning is a memcpy-scale operation. We measure this early (§8). If
  clone cost dominates we can move specific large structures to
  `Arc::make_mut` copy-on-write without changing the API. Undo stacks are
  not worth the complexity given SBA cascades and layer recomputation.
- **Deterministic RNG at chance nodes only.** Shuffling, coin flips and
  random choices are exposed as `Step::Chance { outcomes }`. Agents, test
  harnesses and determinizers may override the outcome. A default
  `Engine::step_auto` samples from the seeded RNG so simple callers never
  see chance nodes.

### 4.3 Game objects and characteristics

```rust
pub struct GameObject {
    printed: CardRef,             // index into the card database (immutable)
    kind: ObjKind,                // Card | Token | Copy | SpellCopy | AbilityOnStack | Emblem
    owner: PlayerId,
    zone: Zone,
    // mutable per-object facts that are inputs to layers, not outputs:
    counters: Counters,
    damage: u32,
    tapped: bool, flipped: bool, face_down: bool, phased_out: bool,
    attached_to: Option<ObjId>,
    controller_base: PlayerId,
    timestamp: u64,
    chosen: ChosenValues,         // X, chosen colour, chosen creature type, modes, etc.
}
```

Current characteristics are produced by
`fn characteristics(&self, id: ObjId) -> &Characteristics`, which computes
on a cache miss (keyed by `state.version`) using the CR 613 algorithm:

1. Start from the printed characteristics (or the copiable values when a
   copy effect applies: layer 1, CR 707).
2. For each layer 1 through 7 (with 7a–7d sublayers), collect the active
   effects for that layer, order them by timestamp, then apply the CR
   613.8 dependency rule: an effect that would change what another effect
   applies to, or does, is applied after it. Dependency is computed per
   layer, per recomputation, with a cycle fallback to timestamp order
   (CR 613.8c).
3. Characteristic-defining abilities (CDAs) apply in layer 7a and are
   evaluated against the state as it exists after layer 6.

Because every effect-bearing decision in the engine goes through this one
function, Humility plus Opalescence and other textbook layer puzzles are
handled by construction. We will encode the CR's own worked examples and
the well-known judge puzzles as tests on day one of the layer work.

Caching: a per-state `HashMap<ObjId, (version, Characteristics)>`. A
batch recompute of all battlefield objects is done once per
`version` change in practice, since SBA checks touch everything.

Since M2 slice 5 the cache is keyed on a second counter, `cversion`,
bumped only by changes that can alter derived characteristics (the
battlefield's membership, counters, stored continuous effects,
attachments, control, copy effects, and graveyards, which feed
Tarmogoyf's defining ability); damage, life, tapping, mana, and draws
leave it alone, so a trigger-heavy board no longer recomputes every
object on every event. The discipline this needs (every such change
goes through `cbump`) is checked in debug builds: a sample of cache
hits is recomputed from scratch and compared, and the corpus and the
debug fuzz runs exercise it. It caught one miss on the first run (Aura
attachment on resolution).

Copy effects (layer 1, CR 707) are not stored as effects at all. A
`GameObject` carries `def`, the definition whose copiable values it has,
alongside `card`, the physical card; they differ only while a copy
effect applies, and the layers start from `def`. Everything that reads
the object's name, abilities, or precomputed flags reads `def`, so a
Clone copying Siege-Gang Commander triggers, counts as a trigger source,
and meets the legend rule as the card it copies, with no special cases;
leaving the battlefield it is its card again (CR 400.7, 707.?). "Except"
clauses (CR 707.9b) are a third field naming the definition whose
`copy_except` (subtypes, keywords, abilities) joins the copiable values,
so a Clone copying a Phantasmal Image inherits the Illusion type and the
sacrifice trigger. "Enters as a copy of" is chosen as the spell resolves,
set on the stack object, and carried through the zone change, so the
copied card's own "enters with" effects apply (CR 614.12). Characteristic-
defining abilities (CR 604.3) are static abilities whose parts are
`CdaPt` (layer 7a, evaluated against the working characteristics after
layer 6, so Urborg's Swamps count for Nightmare) or `CdaColors` (layer 5);
they take timestamp 0 within their layer (CR 613.2), which is also why
Transguild Courier stays all colors under Humility.

Planeswalkers (CR 306, M2 slice 6) are permanents like any other: their
loyalty is a counter kind (`CounterKind::Loyalty`) put on them as they
enter (CR 306.5b, in `move_object_now`), removed by damage (CR 120.3c, in
`deal_damage_now`, which marks damage only on creatures), and checked by
the state-based action of CR 704.5i. A loyalty ability is an activated
ability whose `Cost::loyalty` is nonzero: sorcery speed, one per
planeswalker per turn (`GameState::loyalty_activated`, cleared at turn
start), payable only with enough loyalty for a −N cost (CR 606.5).
Emblems (CR 114) are objects of `ObjKind::Emblem` in the command zone,
listed in `GameState::emblems`; the layer pass takes them as sources of
static abilities but never as affected objects. X (CR 107.3) is chosen as
part of casting and kept on the spell object (`GameObject::x`); effect
amounts are `Num`, a constant or X, and the entering-with-counters
replacement reads X from the spell as it enters (Endless One).

### 4.4 Continuous effects

```rust
pub struct ContinuousEffect {
    source: ObjId,
    layer: Layer,                 // L1Copy, L2Control, L3Text, L4Type, L5Color, L6Ability, L7a..L7d
    timestamp: u64,
    duration: Duration,           // UntilEndOfTurn, WhileOnBattlefield(src), UntilEvent(..), Permanent
    affected: AffectedSet,        // Static(SmallVec<ObjId>) for "locked in" sets (CR 611.2c), or Predicate(Filter)
    modification: Modification,   // SetPT, ModifyPT, AddAbility, RemoveAbilities, AddType, SetColor, ChangeController, ...
    condition: Option<Condition>,
}
```

Effects from resolving spells lock their affected set at resolution
(CR 611.2c); static abilities use a predicate re-evaluated at each
recomputation (CR 611.3). Both are first-class so the distinction is in
the data, not in special cases.

Control (layer 2) is the one layer not derived into `Characteristics`:
the rest of the engine reads `GameObject::controller` directly, so
`sync_control` (M2 slice 4) writes layer 2 into that field from the owner
plus every control-changing effect in timestamp order. It runs when such
an effect is created, when "until end of turn" effects end, and before
each state-based-action check, and is gated to nothing by counts of
control sources and effects on boards without any. A permanent whose
controller changes leaves combat (CR 506.4) and loses "controlled since
the turn began" (CR 302.6).

Delayed triggered abilities (CR 603.7, M2 slice 5) are a list on the
state of (controller, `StackAbility`): the ability is a triggered ability
registered in the pool (not printed on any card) and the object it is
about travels as the ability's triggering object. The ability carries
the definition of its source, so it still has a name once Flickerwisp
has died or Otherworldly Journey is in the graveyard. Each fires once at
its step and is removed; its effects refer to the object through
`Recipient::SameObject`, which finds it only if it has not changed zones
since (CR 400.7), so a token copy that died before the end step is not
sacrificed twice.

### 4.5 Event pipeline

```rust
pub enum Event {
    MoveZone { obj, from, to, cause },
    DealDamage { source, target, amount, combat: bool },
    Tap(ObjId), Untap(ObjId),
    DrawCard { player, n },
    GainLife { player, n }, LoseLife { player, n },
    AddCounters { obj, kind, n },
    Cast { spell }, Resolve { obj }, Counter { obj },
    BeginStep(Step), EndStep(Step),
    Attack { attacker, target }, Block { blocker, attacker },
    // ...
}
```

Applying an event is a three-stage pipeline:

1. **Replacement and prevention** (CR 614, 615). Collect applicable
   replacement effects; if more than one, the affected player (or the
   controller of the affected object) chooses which to apply first
   (CR 616.1) as a `Decision`. Each replacement effect applies at most
   once per event (CR 614.5). Self-replacement effects apply first
   (CR 614.15). The result is zero or more replacement events, which
   re-enter stage 1.
2. **Apply.** Mutate state, bump `version`, append to log.
3. **Trigger detection** (CR 603). Every triggered ability whose trigger
   condition matches the applied event is marked as triggered, using
   "look back in time" semantics for leaves-the-battlefield triggers
   (CR 603.10), which read from `lki`.

Triggered abilities are put on the stack the next time a player would
receive priority, after SBAs (CR 117.5, 603.3). When one player controls
several, they choose the order (CR 603.3b) as a `Decision`.

**Status 2026-11-15 (M2 slice 3):** all three stages are implemented.
Stage 1 lives in `antikythera-core/src/engine/replace.rs`: an event that can be
replaced (damage, life gain, a draw, a zone change, counters) is a
`Proposed` value that goes through `GameState::propose`, which collects
every applicable replacement or prevention effect, applies them one at a
time (each at most once per event, CR 614.5), and performs what is left.
Effects come from the static abilities of battlefield permanents
(`AbilityDef::Replacement`, read from current characteristics so Humility
removes Phantom Tiger's shield), from the entering permanent's own
"enters with" abilities (CR 614.1c; the CR 614.12 look-ahead through
continuous effects is not modelled), and from effects stored by resolved
spells (`GameState::replacements`: Fog's turn-long prevention, damage
shields with a remaining amount per CR 615.7). When one event becomes
several (draw two instead of one) each happens in turn with its own
replacement check (CR 614.11a), so effects that become applicable only
after another applied get their chance (CR 616.2). "Can't" effects
(Skullcrack: players can't gain life, damage can't be prevented) are
stored rules, not replacement effects (CR 614.17); unpreventable damage
still runs prevention effects for their side effects without reducing a
shield (CR 615.12). When two or more effects apply to one event the
affected player (or the affected object's controller) chooses which
applies first (CR 616.1) through `DecisionKind::ChooseReplacement`. That
choice arises in the middle of applying an event, where the state machine
cannot pause; rather than restructure every effect into a resumable queue,
the engine records the question, lets the first option stand, and
`Engine::advance` rolls the state back to a snapshot taken before the
action and replays the action with the answer. The snapshot (a
`GameState` clone, about 3 µs) is taken only when two or more replacement
sources exist, so ordinary boards pay nothing; the replay is deterministic
because the RNG is part of the state. Since M2 slice 5 the same mechanism
serves "you may" clauses and "enters as a copy of" (CR 707), gated by a
precomputed per-ability "asks a question" flag on whatever is on the
stack; several questions in one action (a Clone copying a legend, then
the legend rule) are answered in sequence by the recorded answers. Modes,
by contrast, are chosen as the spell is cast (CR 601.2b) through an
ordinary `Flow::ChoosingMode` state before targets, since there the
engine can pause.

Stage 3: `GameState::emit` is the single chokepoint: every event runs
`detect_triggers` before it is logged, so detection works with logging
off. A card's triggered abilities are
`AbilityDef::Triggered { trigger: TriggerSpec, condition, targets,
effects }`; `TriggerSpec` names the event kind and what it watches (`This`
or an `ObjFilter`). Detection reads abilities from *current*
characteristics, so Humility stops triggers. Leaves-the-battlefield
triggers look back (CR 603.10): the object that left is read from `lki`,
and during a batch of simultaneous zone changes (the SBA loop) the whole
battlefield is snapshotted into `GameState::lookback` first, so Blood
Artist sees a creature that dies alongside it. Triggered abilities wait in
`pending_triggers`; `Flow::Priority` puts them on the stack in APNAP order
before anyone receives priority, with `Flow::OrderTriggers` /
`DecisionKind::OrderTriggers` when a player has several (each choice puts
one on the stack; the first chosen resolves last). An ability on the stack
is a `GameObject` of `ObjKind::Ability` carrying a `StackAbility` (ability
id, source id, triggering object and player); its targets are chosen
through the same `Flow::Casting` path as a spell's (CR 603.3d; an ability
with no legal target is removed instead), and it resolves through
`resolve_ability`, which re-checks intervening "if" clauses (CR 603.4) and
target legality. Effects name who they act on with `Recipient` (`Target(n)`,
`You`, `EachOpponent`, `Source`, `TriggeringObject`, `TriggeringPlayer`,
`DefendingPlayer`); `Recipient::Source` follows `LastKnown::moved_to`, so
Rancor's trigger finds the graveyard object it became (CR 400.7). Keywords
that are triggered abilities (prowess) are registered once in the pool and
looked up by keyword during detection. Trigger-free boards pay nothing: a
count of battlefield objects with printed triggers gates detection, and
event kinds are matched against printed abilities before characteristics
are computed.

Destruction is an event of the pipeline since slice 6 (`Proposed::Destroy`),
so regeneration (CR 701.15) is a stored replacement effect that applies to
it once: remove all damage, tap, remove from combat, and the shield is
spent. "Can't be regenerated" destruction carries a flag the shield does not
match. Damage redirection (Pariah) is a replacement that returns a new
damage event with the attached creature as target, which other effects may
then replace in turn (CR 616.2). The CR 614.12 look-ahead is real: to decide
which "enters" replacement effects of a permanent apply, `candidates` asks
the layer pass for the characteristics the permanent would have on the
battlefield under the effects now in play, its own static abilities
included (`layers::compute_entering`), so a Phantom Tiger under Humility
enters without counters and a Guildgate under Blood Moon enters untapped.

### 4.6 State-based actions and the priority loop

```
loop {
  loop {
    let sbas = check_sba(&state);          // CR 704.5 a..z, all simultaneously
    if sbas.is_empty() { break }
    apply_all(sbas);
  }
  put_triggered_abilities_on_stack();       // may yield ordering Decisions
  if any triggered { continue }             // CR 117.5: repeat SBA check
  break
}
give_priority(player)
```

Priority, passing, stack resolution (CR 608) and turn structure
(CR 500–514) are a straightforward state machine inside `TurnState`.
Special actions (playing a land, turning a face-down creature face up,
etc., CR 116) are enumerated alongside spells and abilities when a player
has priority.

### 4.7 The decision interface

This is the only interface agents see.

```rust
pub enum Step {
    Decision(Decision),
    Chance { player: ChancePlayer, outcomes: Vec<(ChoiceId, f64)> },
    Terminal(GameResult),
}

pub struct Decision {
    pub player: PlayerId,
    pub kind: DecisionKind,
    pub options: Vec<Option>,          // exhaustive and all legal
    pub context: DecisionContext,       // what prompted it (source object, event)
}

pub enum DecisionKind {
    Mulligan, PriorityAction, ChooseTargets, ChooseModes, ChooseX,
    PayCost, DistributeMana, OrderTriggers, ChooseReplacement,
    DeclareAttackers, DeclareBlockers, OrderBlockers, AssignDamage,
    Discard, ChooseObjects, ChoosePlayer, ChooseColor, ChooseNumber,
    ChooseCardName, Scry, Surveil, Explore, ...
}

impl Engine {
    pub fn start(cfg: GameConfig, decks: [Deck; N], seed: u64) -> (Engine, Step);
    pub fn step(&mut self, choice: ChoiceId) -> Step;
    pub fn state(&self) -> &GameState;
    pub fn view(&self, player: PlayerId) -> PlayerView;   // hidden info redacted
    pub fn clone(&self) -> Engine;
}
```

Rules for the option list:

- It is **exhaustive**: every legal choice appears, nothing illegal does.
  This is what makes action masking exact for RL and what stops LLMs from
  hallucinating illegal plays.
- **Casting is one decision, costs are later decisions.** `PriorityAction`
  options are "cast X", "activate Y", "play land Z", "special action",
  "pass". Choosing one leads into the CR 601.2 sub-steps (modes, targets,
  X, additional costs, payment) as further decisions. Each of those is
  small. This keeps the branching factor sane and matches how the rules
  describe casting.
- **Mana payment is canonicalized.** The engine computes whether the cost
  is payable (CR 601.2h) before offering "cast X". If exactly one
  payment is possible up to symmetry (e.g. which of three identical
  Mountains to tap), the engine auto-pays. Otherwise a `PayCost` decision
  offers distinct payment plans, not individual tap actions. Agents can
  opt into fine-grained payment for the rare cases where it matters
  (e.g. which land to leave untapped).
- Declaring attackers and blockers are **set decisions**: the options are
  the legal sets, pruned by requirement/restriction rules (CR 508.1d,
  509.1c), not one creature at a time. For large boards we fall back to
  incremental declaration with a "done" option; the engine still
  guarantees that "done" is only offered when the partial declaration is
  legal.
- `PlayerView` carries everything the player is entitled to know
  (CR 400.2, 401.2): own hand, revealed cards, public zones, the stack,
  known information about face-down and library-top cards, and the full
  event log filtered for hidden information.

Casting a spell can involve several decisions in order (CR 601.2):
`Flow::ChoosingMode`, then `Flow::ChoosingX` (the options are the values of
X the player can pay for), then targets, then the choices an additional
cost needs, a permanent to sacrifice or a card to discard
(`DecisionKind::ChooseSacrifice`, `ChooseDiscardCost`), before everything
is paid at once in `finish_cast`. Activated abilities carry those cost
choices on the `Choice::Activate` option itself, one option per way to
pay. When the defending player controls a planeswalker, declaring attackers
is followed by one `ChooseAttackTarget` decision per attacker (CR 508.1a).

### 4.8 Hidden information and search support

- `Engine::view(player)` produces the information set; `PlayerView` has a
  canonical string and tensor encoding for search algorithms that hash
  information sets.
- `Engine::determinize(player, rng)` resamples all information hidden
  from `player` consistently with that player's knowledge (opponent's
  hand drawn from their unknown library; library order reshuffled except
  known positions). This is OpenSpiel's `ResampleFromInfostate`, and it
  is what IS-MCTS and PIMC need (Cowling, Ward & Powley 2012).
- Serialization: `postcard` for compact binary snapshots and replay
  buffers, `serde_json` for the MCP and debugging surfaces. `bincode` is
  unmaintained as of its 3.0.0 tombstone release and is not used.
- **Game records.** Because a game is fully determined by its
  configuration, decks, seed, and action history, a `GameRecord` is just
  those four things plus metadata (agents, result, duration, tags,
  engine and card-corpus versions). It is the unit of storage for the
  review tool (§9.4), for RL replay, and for regression tests: a record
  can be re-simulated to produce every intermediate state. Records are
  small (a few KB) and written by `antikythera-sim`, the Python env, and the MCP
  server whenever recording is enabled. The optional full event log is
  stored alongside only when the caller asks for it, since it can be
  regenerated.

### 4.9 Lessons taken from MTG-Ichor and rustmage (read 2026-10-30)

Before locking M1's representation we read the two most relevant alpha
Rust engines. They sit at opposite ends of one axis: MTG-Ichor is
callback-driven and rules-complete-first (the engine *calls* a decision
provider), rustmage is a synchronous `legal_actions()` / `apply(action)`
state machine tuned for two million decisions per second. What we took:

- **Step function, with every in-flight decision on the state.** Ichor's
  callback design left only about a third of its prompts forkable and
  "pausing at a decision" is its largest pending redesign. Our `Flow`
  enum holds partial casts, declarations, and damage assignment, so a
  clone at any decision resumes. Keep it that way: no decision site may
  hold outcome-affecting state outside `GameState`.
- **Never-reused object identity.** Both engines mint a new identity per
  zone change (CR 400.7). We use `slotmap` generational keys, so a stale
  id can never alias a live object; the mover writes last-known
  information, consumers never do.
- **Plain cloned state, no undo journal, no per-action checkpoint.**
  rustmage's full-state checkpoint plus `catch_unwind` on every action
  costs it 27–32% of throughput and forces `panic=unwind`. We validate
  before mutating. Copy-on-write (`Arc::make_mut`) is reserved for the
  object arena and libraries if clone cost ever matters; at 2.8 µs it
  does not yet.
- **Board-wide layer passes, one coarse cache epoch.** Ichor computes
  characteristics one board-wide pass per layer so later applications
  in a layer see earlier ones, and caches with a single `layer_epoch`
  audited in debug builds. rustmage's hand-ordered stat code cannot grow
  a CR 613.8 dependency algorithm. M2 follows Ichor.
- **One mutation chokepoint.** Ichor's proposed-action → replacement
  pipeline → performed-event design is what let replacement effects,
  triggers and the log plug in later; rustmage's per-family events forced
  a panic-unwind hack for zone replacements. M2 introduces the chokepoint
  before any replacement effect exists.
- **SBA/trigger loop at every priority point**, including after each
  resolution and the cleanup 514.3a probe, looping while triggers were
  placed. rustmage defers the re-check to the next action, which is
  subtly late. M1 already runs SBAs at every priority entry.
- **Combat declarations: incremental with completion-preserving
  filters** is rustmage's answer to open question 2 and avoids handing an
  agent a 2^n option list. M1 enumerates full sets up to 1,024 options
  and falls back to incremental above that; M4's action encoding decides
  which becomes the default.
- **Hidden information and chance are nobody's solved problem.** Neither
  engine has determinization; Ichor calls its missing visibility model a
  v1 blocker. M1 therefore ships `visible_to` and `observe(viewer)` from
  the start. Shuffles are still sampled from the in-state RNG; exposing
  chance nodes or a branch-reseed hook is an M2 item so search does not
  replay the same future draws.
- **Measured floors in CI.** Ichor enforces decisions-per-core-second
  and clone-cost bounds in CI with a counting allocator. We add the same
  once the numbers below have a few weeks of history.

## 5. Card database and ingest

- **Primary corpus:** Scryfall `oracle_cards` bulk file (gzipped JSONL,
  ~25 MB compressed, ~39k Oracle objects of which ~34k are real cards).
  One object per `oracle_id`; we key everything by `oracle_id`. Required:
  `User-Agent` header; `data.scryfall.io` has no rate limit. Rulings come
  from the `rulings` bulk file (~5 MB), keyed by `oracle_id`.
- **Scryfall is a development-time dependency only.** `aky-cards ingest`
  is an explicit command that downloads the bulk files into a gitignored
  `data/scryfall/` directory and writes a committed lockfile
  (`data/sources.lock`: per file, the bulk `updated_at`, download URI,
  SHA-256 and size; MTGJSON build version likewise). CI
  fetches the exact snapshot named in the lockfile. `cargo build` never
  touches the network. The DSL card files (§6) carry the printed
  characteristics the engine needs, plus the `oracle_id` they were
  authored against, so the engine builds and runs offline. The snapshot
  is needed only to author new cards, to run the round-trip and rulings
  gates, and to regenerate the rulings text served by the MCP
  `card_info` tool, which is emitted as a generated file during the gate
  run. Refresh cadence: on demand and per set release, in line with
  Scryfall's guidance that weekly fetches suffice.
- **Enumerations:** MTGJSON (MIT) `Keywords.json` (keyword abilities,
  keyword actions, ability words), `CardTypes.json` (sub/supertypes per
  type), `EnumValues.json`. Scryfall gives only a `type_line` string;
  MTGJSON gives pre-split types.
- **Comprehensive Rules:** the WotC txt, pinned by effective date
  (currently 2026-09-25), vendored in `data/cr/`. The Academy Ruins API
  provides the same text as JSON keyed by rule number, which we use to
  generate the test index of CR examples (§7.2).
- **Multi-face cards.** Scryfall `layout` drives how a card is loaded:
  `split`, `flip`, `transform`, `modal_dfc`, `adventure`, `meld`,
  `prototype`, `leveler`, `class`, `saga`, `case`, `mutate`, `prepare`.
  Each face is a `CardFace`; the engine's object model has a
  `current_face` and layer 1 copy rules know about copiable values of
  each face (CR 707.8, 712).
- **Format pools** (Oracle-unique, 2026-10-24): Standard 5,164; Pauper
  10,881; Pioneer 15,086; Modern 22,718; Vintage 32,028.

## 6. Card implementation strategy

### 6.1 Why a DSL

Hand-writing 32k cards in Rust is infeasible and, more importantly,
unreviewable. A declarative DSL that compiles to an AST interpreted by
`antikythera-core` gives us: a corpus that LLMs can write and humans can review;
a round-trip check against Oracle text; and a fixed, testable set of
effect primitives (Forge gets by with 206 effect API types; we expect a
similar order of magnitude).

**Provenance.** The DSL is our own design. It borrows the one-file-per-
card, closed-primitive-set approach that Forge proved scales to the full
card pool, and the round-trip-to-Oracle-text correctness criterion from
Argentum Assay. It does not borrow syntax, vocabulary, or scripts from
Forge, which is GPL-3.0 and would govern any derived work. Rejected
alternatives: adopting Forge's format outright (licence); relicensing the
project as GPL-3.0 to permit that (would also govern the Python bindings
and anything linking them); designing an isomorphic re-encoding of
Forge's ability vocabulary with our own syntax (defensible as interface
re-implementation, but it blurs the licence boundary with every card
translated rather than authored, for modest gain). The cost of this
decision is that we re-answer "how do I express this card" questions
Forge has already answered; the authoring pipeline (§6.4) and the
Pauper-first ordering are meant to keep that cost bounded.

### 6.2 Shape of the DSL

Text, one file per Oracle name under `cards/`, machine-written and
human-readable. Decided 2026-11-17 (M3 slice 1) after porting the 138-card
M2 pool: one statement per line inside a `card "Name" { }` block, header
lines for the printed characteristics, then one line per ability whose
effects are a controlled English of verb phrases. Full syntax in
`crates/antikythera-dsl/SYNTAX.md`. Real cards from the corpus:

```
card "Lightning Bolt" {
  oracle_id 4457ed35-7c10-48c8-9776-456485fdf070
  cost {R}
  type Instant
  spell: deal 3 damage to any target
}

card "Humility" {
  oracle_id ed7bdb3e-5c51-4547-9266-76a791e0b2b0
  cost {2}{W}{W}
  type Enchantment
  static creature: loses all abilities, base 1/1
}

card "Siege-Gang Commander" {
  oracle_id ddc7f59a-bbb1-4ba1-82c8-6813fd191940
  cost {3}{R}{R}
  type Creature — Goblin
  pt 2/2
  triggered when this enters: create 3 "Goblin"
  activated {1}{R}, sacrifice Goblin: deal 2 damage to any target
}

card "Elspeth, Knight-Errant" {
  oracle_id eab0d8b9-c66f-402f-b259-f46f15cefd78
  cost {2}{W}{W}
  type Legendary Planeswalker — Elspeth
  loyalty 4
  loyalty +1: create 1 "Soldier"
  loyalty +1: target creature gets +3/+3 and gains flying
  loyalty -8: emblem "Elspeth, Knight-Errant emblem"
}
```

The file carries no English: the printer renders the statements to Oracle
text ("When this creature enters, create three 1/1 red Goblin creature
tokens." / "{1}{R}, Sacrifice a Goblin: This creature deals 2 damage to
any target."), and that rendering is what the engine shows players and
what the gate compares. Sentence structure is part of the statement
(`;` separates sentences, `and` joins clauses, a block line starts a
paragraph, a delayed trigger is written trigger-first or effect-first),
so the printer can reproduce Oracle's wording exactly instead of
approximating it.

Pipeline (`antikythera-dsl`): a hand-written line-oriented lexer and recursive-
descent parser (the same style as the scenario runner; `logos`/`chumsky`
were not needed and would have added two dependencies for a grammar this
small) produce a syntax tree (`ast.rs`) that mirrors `antikythera_core::card`
but keeps names where the engine interns ids and keeps the author's
sentence structure. `compile.rs` turns it into `CardDef`s in a
`CardPool` (tokens and emblems first, so `create "Goblin"` resolves);
`render.rs` prints Oracle text; `format.rs` prints canonical DSL text
(`parse(format(x)) == x`, tested over the corpus); `decompile.rs` goes
from a `CardDef` back to the tree, which is how the M2 pool was ported
(it round-tripped 138 of 138 definitions on the first run) and is a
standing check that the language can express everything the engine
holds. `build.rs` embeds `cards/` so `antikythera_dsl::builtin_pool()` needs no
files at run time; a pool builds in about 1 ms (release). Keywords stay keywords
(the engine implements CR 702 directly); multi-face cards are not yet
in the grammar (M5).

### 6.3 The verification gate

A card is *supported* when all of the following hold:

1. **Round trip.** `render(parse(dsl))` normalizes to the card's Oracle
   text (modulo reminder text, which Scryfall includes in parentheses).
   This is Argentum Assay's correctness criterion. Exact-match is the
   goal; a curated allowlist handles Oracle text that is deliberately
   non-templated.
2. **Scenario tests.** At least one scenario test exercising each ability
   on the card, auto-generated by the authoring pipeline and reviewed.
3. **Rulings coverage.** Each official ruling that describes a concrete
   interaction has a corresponding scenario test, or an explicit
   "not testable in isolation" tag.
4. **Fuzz survival.** The card has participated in N random-agent games
   without panics or invariant violations.

Deck loading rejects unsupported cards unless `allow_unsupported` is set,
in which case the engine warns and the game is tagged as non-authoritative.

Status 2026-11-17: gate 1 is implemented (`aky-cards gate [--diff]
[names]`, and a test that runs when the Scryfall snapshot is present).
The comparison normalizes both sides: reminder text in parentheses is
dropped and a keyword-only line is split one keyword per line (Oracle
prints "Flying, vigilance" on one card and "Flying\nDeathtouch" on
another). The first run over the ported M2 pool matched 111 of 131 and
exposed four cards the engine had been implementing as something other
than their Oracle text (Healing Salve is modal, Dromoka's Gift is
"Bolster 4", Benalish Cavalry has flanking, Mishra's Factory has a third
ability) and a dozen smaller divergences in costs, type lines, and
wording ("Human Wizard Sorcerer", Regenerate costs {1}{G}, Ravenous
Bloodseeker is 1/3); after fixes 131 of 131 match and one card carries an
`oracle_mismatch` tag (Leyline of the Void's opening-hand ability, not
implemented). Gate 4 (fuzz participation) is served by random decks
drawn from the whole pool (`aky sim --deck1 random:<seed>`,
`scripts/fuzz-random.sh`), so every card in the corpus gets played.
Gate 2 is measured, not enforced: `aky-cards coverage --scenarios`
reports which corpus cards no scenario names (2026-11-17, after slice 3:
145 of 2,717; 1,841 cards with abilities have none, nearly all
template-authored commons whose abilities are the same few primitives
the hand-written cards' and `scenarios/m3/primitives.scn` exercise). Gate 3 (rulings) is not started. The
corpus therefore has two support levels: the 131 hand-written cards are
*verified* (gates 1, 2, 4); the template-authored cards are *supported*
(gates 1 and 4). Deck loading does not yet distinguish them.

### 6.4 Authoring pipeline

Status 2026-11-17 (M3 slice 2): the part of the pipeline that needs no
model is in. `aky-cards author --format <f> [--write]` reads the Scryfall
snapshot and, for every card of a normal layout legal in the format,
builds a card file from a fixed set of sentence templates (the inverse of
the printer's: "~ deals N damage to <target>", "Target creature gets
+N/+N until end of turn", "Enchanted creature gets ...", "{T}: Add ...",
"This land enters tapped.", "When this creature enters, ...", "<cost>:
<effects>", and so on), skipping any card with a keyword the engine does
not implement, a sentence no template matches, a quoted ability, or a
hybrid/Phyrexian mana symbol. Every candidate is parsed, rendered, and
compared to its Oracle text before it is accepted, so the written files
pass gate 1 by construction (the first run over Pauper found 54 that did
not, all printer wording: "-3/-0", "Untap it", cost order, a keyword
printed after "enters tapped"; fixed by making those part of the DSL).
The report's skip reasons, by count, are the backlog: Scry, Cycling,
Surveil, Kicker, Flashback, "Counter target spell", "Add one mana of any
color", "can't block", "Activate only once each turn". Hand-written files
are never overwritten. Result: 2,090 Pauper cards authored in one run,
every one matching its Oracle text; the corpus went from 138 definitions
to 2,229 (Pauper coverage 20%, Modern 8%). Fuzzing draws random two-color
decks from the whole pool (`aky sim --deck1 random:<seed>`), which is how
these cards get played.

Slice 3 (2026-11-17) worked the top of that backlog into the engine and
the templates: counterspells (`TargetSpec::Spell`, `Effect::Counter`,
"unless its controller pays" as a mid-resolution decision for the
spell's controller), scry and surveil (a decision over which of the top
cards go down; the rest keep their order, a simplification of CR
701.18), cycling (an activated ability from the hand whose cost discards
its source), discard effects, fight, "activate only once each turn",
any-color mana in the payment planner, the combat restrictions "can't
attack", "can't block", "attacks each combat if able", and "can't be
blocked" (kept with the keywords so effects can grant them), and targets
given by any filter (`TargetSpec::Filtered` over filters the pool
interns: "target nonblack creature", "target creature an opponent
controls"). That authored 563 more Pauper cards. It also exposed a bug in
slice 2's output: a spell with two paragraphs ("Scry 1.\nDraw a card.")
had been written as two `spell` statements, of which the engine ran only
the first; the compiler now rejects that, the author writes one `spell`
block, and the 68 affected files were regenerated.

Slice 5 (2026-11-17) built the model-driven part: `antikythera-cards
model-author [--model claude-opus-5-5] [--attempts 3] [--write]
<names...>` (`llm.rs`). For each card it assembles a prompt pack (the
two syntax references as a cached system prompt; the card's Oracle text,
rulings from the snapshot, the header lines pre-filled from Scryfall,
the six corpus cards whose Oracle text shares the most words, and the
common cards scenarios may use), asks the model for a card block and
two to four scenarios, and runs the same gate the templates face: parse,
compile into a copy of the pool, render back to Oracle text and compare,
parse and run the scenarios. Any failure goes back to the model as the
next turn, up to the attempt limit; `oracle_mismatch` is forbidden and
the model may answer `unsupported: <reason>` instead, which is the
signal for the next engine primitive. Only an accepted card is written
(`cards/`, with its scenarios under `scenarios/llm/`), so model-authored
cards are *verified* in the §6.3 sense from the start. `--prompt-only`
prints the pack without calling the API. First live run (2026-11-17,
five Pauper cards the templates had skipped, `claude-opus-5-5`): one
accepted on the first attempt (Sorin's Thirst, whose third scenario
tests its ruling that an illegal target means no life gain, which is
gate 3 in practice); four declared unsupported with exact reasons that
are the engine backlog: "that card" after an immediate return from
exile (Justiciar's Portal), "target attacking creature" (Second
Thoughts), base power and toughness until end of turn (Water Wings), a
color-restricted discard cost (Krovikan Sorcerer). One attempt was
rejected for a parse error and the model answered correctly on the
second. 7,315 input tokens uncached, 44,425 from cache, 3,907 out.

Slice 6 (2026-11-17) did what that run asked for and then ran the model
author at scale. Engine and DSL: kicker (CR 702.33: `kicker {R}`, a
`ChoosingKicker` flow step after modes and before X, offered only when
the kicker is payable on top of the cost; `if kicked, ...` in a spell
and `if kicked` as a trigger condition, the permanent keeping its
spell's kicked flag per 702.33c), flashback (CR 702.34: `flashback
{4}{R}` or `flashback {1}{U}, pay 3 life`; a graveyard card is offered
as `Choice::Cast` like a hand card, pays the flashback cost, and is
exiled wherever it would leave the stack, with a per-player count so
priority enumeration skips graveyards that hold none), the five landwalk
keywords (CR 702.14, checked in block legality behind one bitmask test),
`target attacking creature` and `target blocking creature`, "has base
power and toughness N/N until end of turn" with the `until end of turn,`
sentence prefix Oracle uses for it, and filtered discard costs ("Discard
a creature card"). The scenario runner learned `cast ... kicked` and
`cast ... from graveyard`. The templates follow (Kicker and Flashback
lines, "if it was kicked", "If this spell was kicked", landwalk,
filtered discards), which authored 170 more cards (123 Pauper). Of the
first run's four unsupported cards, three are now in (Second Thoughts,
Water Wings, Vampire Hounds for the discard cost); Krovikan Sorcerer
also needs "discard one of them".

`model-author` gained batch mode: `--list <file>` of names, `--jobs N`
workers over one pass of the snapshot for records and rulings, a
`--report` file of one line per card, retries with backoff on 429 and
5xx, and cards already in the corpus skipped. First batch (2026-11-17,
`claude-opus-5-5`, six workers): the 240 Pauper cards with the shortest
Oracle text among those the templates skip for an unrecognized sentence,
after filtering out text that names things the engine plainly lacks
(library search, tokens, Treasure, extra turns, ...). 67 accepted (28%),
each with two to four passing scenarios; 172 unsupported; 1 rejected
after three attempts (Ajani's Mantra). 93 cards took a second attempt
and 19 a third. 517,532 input tokens uncached, 3,339,938 from cache,
262,418 out. The unsupported reasons, clustered: 89 want a group
recipient the DSL lacks ("tap all artifacts", "destroy all enchantments",
"white creatures you control get +2/+2"), 12 a conditional static ("as
long as", "during your turn", "can't block black creatures"), 10 "up to
N targets", 4 triggers on being dealt damage or blocked, 4 "its
controller" for a targeted spell, 2 one-shot color changes, and the rest
assorted (an imperative "Mill N cards", legendary short names, the
Ring). The group recipient is the next primitive; it alone would have
raised this batch's acceptance to about 65%.

Slice 7 (2026-11-17) added it: `Recipient::Group` over the pool's
interned filters (`each artifact`, `each blue creature`, `each creature
without flying`, `each white creature you control`), printed as Oracle
does ("Tap all artifacts", "deals 1 damage to each creature without
flying", "White creatures you control get +2/+2"), with `without
<keyword>` in filters, the imperative "Mill N cards", and `all` on a
static ability's filter for the old Sliver wording ("All Sliver
creatures get +1/+1"). The templates follow ("all artifacts", plural
subjects, Mill, the Sliver statics): 138 more cards. Seven hand-written
cards and scenarios (`scenarios/m3/groups.scn`) cover each form. Second
model-author batch (249 cards: the 89 batch-1 cards whose reason named a
group, plus the next 160 shortest candidates): 45 accepted (one of them
a Scryfall token record, Assembly-Worker, dropped afterwards; the model
author now checks the header fields and skips token records), 182
unsupported, 2 rejected; 466,675 input tokens uncached, 3,075,316 from
cache, 217,814 out. The retries disappointed (6 of 89): the regex that
picked them had caught "All Sliver creatures" statics (31, now fixed
after the batch) and "attacking creatures" filters (31), neither of
which the group recipient covers. The fresh cards accepted at 24%. The
reasons now cluster as: filters and statics over attacking or blocking
creatures (31, needs combat state in `ObjFilter::matches`), conditional
statics and evasion restrictions ("as long as", "can't be blocked by
Walls", 19), triggers and designations outside the engine (monarch, the
initiative, 16), "can't attack/block alone" and "must be blocked" (6),
"multicolored" (6), "up to N" targets (4), and a long tail. Attacking
and blocking filters are the next primitive.

The plan as first written: `aky-cards author <oracle_id>` runs: fetch Oracle text and rulings;
retrieve the DSL for the k most similar already-supported cards
(embedding search over Oracle text); prompt an LLM for the DSL and
scenario tests; compile; run the gate; iterate up to M times on compiler
or test failures; emit a PR-ready file plus a report. Humans review the
diff. Coverage expands in order of format demand: Pauper first (10,881
cards, few complex mechanics), then a Standard snapshot, then Modern.

## 7. Testing

Fidelity is a testing problem. The test corpus is the asset; the engine
is what passes it.

### 7.1 Scenario DSL

Modelled on XMage's `CardTestPlayerBase` pattern, which has 1,900 files
of precedent. Implemented in `antikythera-scenario` (pulled forward from M3 on
2026-11-14 so that M1 rules claims rest on more than fuzzing; full syntax
in `crates/antikythera-scenario/SYNTAX.md`):

```
scenario "deathtouch kills regardless of toughness" {
  battlefield A: "Serra Angel"
  battlefield B: "Typhoid Rats"
  start turn 2 B
  turn 2 B: attack "Typhoid Rats"
  turn 2 A: block "Typhoid Rats" with "Serra Angel"
  run_to turn 2 postcombat_main
  assert life A 20
  assert graveyard A contains "Serra Angel"
  assert graveyard B contains "Typhoid Rats"
}
```

The runner starts the engine from a prepared position
(`Engine::from_setup`: objects placed directly in zones, no mulligans) and
drives the ordinary decision interface. A scripted action that is not
among the legal options fails the scenario, so the corpus checks legality
as well as effects; `illegal turn 1 B: block ...` asserts the opposite.
Unscripted decisions keep, pass, declare nothing, or take the first option.
Spells can be scripted `in response to "X"`; sorcery-speed actions wait
for an empty stack. The corpus lives in `scenarios/` and runs under
`cargo test -p antikythera-scenario`; `aky scenario --verbose` prints the event
log of a failing scenario.

Status 2026-11-17 (M3 slice 4): the XMage converter is in
(`aky-cards convert-xmage [--out scenarios/xmage]`, source `xmage.rs` in
`antikythera-cards`). It reads a sparse checkout of XMage's test directory pinned
in `data/sources.lock`, extracts each `@Test` method of a
`CardTestPlayerBase` subclass, and maps the scripting API onto the
scenario DSL: `addCard` to setup lines (library cards on top of thirty
Plains, since XMage's test players draw from a real deck and ours from
Plains), `castSpell`/`activateAbility`/`attack`/`block`/`playLand` to
scripted actions (an `activateAbility` text prefix is matched against the
rendered texts of the player's permanents' abilities), `waitStackResolved`
to the new `wait` action, `setStopAt` to `run_to`, and the `assert*`
family to assertions; XMage's implicit targeting became `targeting auto`.
Each converted test is run; failures are written with a `skip` line
naming the failure, for adjudication. The result is sobering: of 6,802
tests, 28 convert and 27 pass. 5,895 name a card outside the corpus
(XMage's tests are overwhelmingly per-card tests of complex cards; the
2,565 distinct missing cards are each named by a handful of tests) and
836 use custom harness code. Authoring every format's template-coverable
cards (958 more, corpus 3,675) unblocked four tests. The 1,000-scenario
acceptance target therefore waits on coverage, not on the converter: it
needs the model-driven authoring of §6.4 and the engine primitives it will
ask for. The converter's missing-card histogram is the ordering for that
work.

### 7.2 Test sources, in priority order

1. **CR worked examples.** The CR contains ~1,200 `NNN.N` rules, many
   with "Example:" text. Every example in sections 1–7 becomes a scenario
   or an explicit "untestable" tag. Tracked as a coverage percentage.
2. **Card rulings.** Scryfall's `rulings` file: each concrete ruling for a
   supported card becomes a scenario (§6.3).
3. **Ported XMage scenarios.** XMage is MIT. We port its scenario tests
   mechanically (a converter from `CardTestPlayerBase` Java to our
   scenario DSL) for cards we support, with attribution. Where our engine
   disagrees with a ported test, we adjudicate against the CR and record
   the verdict in the test file. Forge is GPL-3.0; we do not copy its
   scripts or tests.
4. **Layer puzzles.** A hand-written suite of the canonical CR 613
   interactions: Humility + Opalescence, Blood Moon + Urborg, Conspiracy
   + Xenograft, copy of a modified permanent, Painter's Servant with
   dependency, CDA interactions, text-changing effects, timestamp vs
   dependency ordering.
5. **Property tests** (`proptest`): object conservation across zone
   changes; SBA loop reaches a fixpoint; stack never contains an object
   not in `objects`; `clone()` then replay produces an identical state;
   `view(player)` never leaks hidden information (checked by
   determinizing twice and diffing the view).
6. **Fuzzing** (`cargo-fuzz`): random agents on random decks from the
   supported pool, checking for panics, infinite loops (CR 726 draws), and
   invariant violations. Runs continuously in CI.
7. **Differential testing against XMage** via its test mode, periodically,
   as a source of candidate bugs rather than as a gate.
8. **Snapshot tests** (`insta`) of serialized states and event logs for
   regression on a fixed set of seeded games.

## 8. Performance

### 8.1 Targets (to be validated in milestone 1)

| Metric | Target |
|---|---|
| Random-agent games/s/core, 60-card mono-red vs mono-green | ≥ 2,000 |
| `GameState::clone()` on a 20-permanent board | ≤ 5 µs |
| Characteristics recompute, 20 permanents, 10 effects | ≤ 20 µs |
| Decision enumeration at priority, typical board | ≤ 10 µs |
| Python `step()` round trip (no detach) | ≤ 20 µs |

Targets are per core on the current dev box (16 cores). If milestone 1
measurements miss by more than 3x, we revisit state layout before adding
features.

**M1 baseline (2026-10-30, release build, random agents, 60-card
mono-colored decks, logging off):**

| Metric | Measured |
|---|---|
| Games/s, one thread (mono-red vs mono-green, 2,000 games) | 2,620 |
| Games/s, 16 threads (SMT) | 11,800 |
| Mean decisions per game | ~490 |
| Decisions/s, one thread | ~1.3 M |
| `GameState::clone()` after 200 decisions | 2.8 µs |
| 10,000 games across five deck pairs | 0 panics, 0 unfinished |

The games/s target is met before any optimization; characteristics are
recomputed on every query with no cache, so the first real cost will
appear when M2 adds continuous effects at scale.

**M2 slice 1 (2026-11-14, release build, random agents, one thread,
rustc 1.100).** Baseline for the same binary before the layer system was
2,965 games/s on mono-red vs mono-red.

| Matchup | games/s/core | Note |
|---|---|---|
| mono-red vs mono-red (no effects) | 2,830 | fast path: printed characteristics |
| mono-green vs mono-green (counters) | 1,950 | counters force the layer pass |
| mono-white vs mono-black (anthems, auras) | 850 | |
| layers vs mono-green | 1,130 | |
| layers vs layers (Humility, Opalescence, Blood Moon...) | 770 | O(n²) dependency checks per layer |
| `GameState::clone`, 200 decisions in | 3.1 µs | was 2.0 µs; counters and attachment fields |

**M2 slice 2 (2026-11-15, release build, random agents, one thread, 3,000
games, seed 11).** Same binary measured against the slice 1 commit on the
same morning: mono-red vs mono-red 2,842 → 2,758 (−3%), layers vs layers
767 → 740, mono-white vs mono-black 845 → 832.

| Matchup | games/s/core | Note |
|---|---|---|
| mono-red vs mono-red (no effects, no triggers) | 2,758 | detection gated off by the trigger-source count |
| mono-green vs mono-green (counters) | 1,899 | |
| mono-white vs mono-black (anthems, auras) | 832 | |
| layers vs layers | 740 | |
| triggers vs mono-red | 802 | |
| triggers vs triggers (every trigger card at once) | 351 | 691 decisions/game; counters and Rancor force a layer pass per event |
| `GameState::clone`, 200 decisions in | 3.0 µs | |

**M2 slice 3 (2026-11-15, release build, random agents, one thread pinned
with `taskset`, best of five runs of 2,000 games, seed 11).** The machine
was shared with an unrelated eight-core job, hence best-of-five rather
than one run. Same method on the slice 2 binary: mono-red vs mono-red
2,679.

| Matchup | games/s/core | Note |
|---|---|---|
| mono-red vs mono-red (no effects) | 2,579 | −3.7% against slice 2 |
| mono-green vs mono-green (counters) | 1,820 | |
| mono-white vs mono-black (anthems, auras) | 806 | |
| layers vs layers | 723 | |
| triggers vs triggers | 349 | |
| replacement vs mono-red | 852 | |
| replacement vs replacement (every replacement card at once) | 487 | 518 decisions/game; snapshots on most steps |

**M2 slice 4 (2026-11-15, same method as slice 3, measured against the
slice 3 binary built the same evening).** Enumerating activated abilities
at every priority decision first cost 4–6% on effect-free boards (the
stub build without it ran faster than slice 3); gating the enumeration
and the mana-source ordering behind a maintained count of permanents
with activated abilities brought the cost back to noise.

| Matchup | games/s/core | slice 3 binary | Note |
|---|---|---|---|
| mono-red vs mono-red (no effects) | 2,595 | 2,606 | −0.4% |
| mono-green vs mono-green (counters) | 1,840 | 1,853 | |
| mono-white vs mono-black (anthems, auras) | 808 | | |
| layers vs layers | 736 | | |
| triggers vs triggers | 344 | 348 | |
| replacement vs replacement | 487 | 495 | |
| activated vs mono-red | 933 | | |
| activated vs activated (every slice 4 card at once) | 267 | | 1,023 decisions/game; tokens, Equipment, Pestilence |

The effect-free cost was chased with stub builds: removing the pipeline
gate entirely, or the engine's snapshot bookkeeping, each recovered under
1%, so most of the 3.7% is code layout (the crate grew by 700 lines under
thin LTO with one codegen unit) rather than work done. One real cost was
found and fixed on the way: an inline `Option<GameState>` snapshot field
made `Option::take` copy 1.5 KB on every step; it is boxed.

The trigger-heavy board is slow for the known reason: each event that a
trigger could see asks for current characteristics, and with counters or
statics on the board that is a full layer pass per event. Pre-filtering
watchers by event kind (a `Tapped` event never wakes an enters trigger)
took that matchup from 266 to 351 games/s; incremental recomputation of
characteristics is still the real fix. Two cheaper lessons: a per-event
scan of the battlefield for "does anything here have a trigger" cost 13%
on trigger-free boards and was replaced by a maintained count, and boxing
the new `GameObject::ability` field to shrink the struct made no
measurable difference, so it stays inline. Variation between builds from
code layout alone was about ±3% on this benchmark, which bounds what
single-run comparisons can show.

**M2 slice 5 (2026-11-16, same method, measured against the slice 4
binary built the same evening).** The characteristics cache is now keyed
on `cversion`, bumped only by changes that can alter derived
characteristics, instead of on `version`, which every tap and mana
payment bumped; that is the "incremental recomputation" the slice 4 note
asked for, in its cheapest form, and it roughly doubles throughput on
every board with statics, counters, or triggers. The effect-free board
first lost 14%: `characteristics()` had started returning
`base_characteristics(obj)`, which merges a copy's `except` abilities into
the printed values, and although the merge never ran on these boards its
presence (growable vectors, a drop path) kept the common case from being
the plain 72-byte copy it was before. Stub builds found it (bypassing the
call recovered 13 of the 14 points; fat LTO changed nothing, so it was not
layout), and the fix was structural: the cached `Printed` result is only
derived when no battlefield object has an `except`, so that arm copies the
printed values directly, and the merge lives in a `#[cold]` function. The
lesson from slice 1 holds in a sharper form: a hot accessor must not even
*contain* a slow path.

| Matchup | games/s/core | slice 4 binary | Note |
|---|---|---|---|
| mono-red vs mono-red (no effects) | 2,605 | 2,625 | −0.8%, within run-to-run noise |
| mono-green vs mono-green (counters) | 2,232 | 1,838 | +21% |
| mono-white vs mono-black (anthems, auras) | 1,216 | 812 | +50% |
| layers vs layers | 1,328 | 729 | +82% |
| triggers vs triggers | 604 | 340 | +78% |
| replacement vs replacement | 560 | 482 | +16% |
| activated vs mono-red | 1,281 | 933 | +37% |
| activated vs activated | 424 | 262 | +62% |
| copy vs mono-red | 1,437 | | |
| copy vs copy (every slice 5 card at once) | 891 | | 609 decisions/game |

**Perf pass after slice 5 (2026-11-16, same method, measured against the
slice 5 binary).** The first profile ever taken of the engine (`perf` was
enabled on the machine that evening) showed the state-based check at 44%
of an effect-free game: it ran after every action and walked every object
in the game, library cards included, collecting their keys into a vector
first. Two changes: it now walks the battlefield plus a list of tokens
that have left it (`stray_tokens`, filled by `move_object_now`), and it is
skipped unless `sba_dirty` is set, which `cbump`, damage, life changes,
and a draw from an empty library do and tapping and mana do not. In debug
builds a skipped check still runs and asserts it would have done nothing,
the same discipline as the characteristics cache. The effect-heavy
profiles then showed `SipHash` at 12–21% (the derived-characteristics map
and the layer pass's index are keyed by `ObjId`) and `CardDef::may_watch`
at 12% on triggers (a walk over abilities per watcher per event). Maps
keyed by `ObjId` now use a one-multiply hasher (`ids::IdMap`), and each
definition carries a bitmask of the event kinds its triggers can fire on,
so "could this care about this event" is one `&`. Throughput roughly
doubled everywhere:

| Matchup | games/s/core | slice 5 binary | Note |
|---|---|---|---|
| mono-red vs mono-red (no effects) | 5,119 | 2,600 | +97% |
| mono-green vs mono-green (counters) | 4,784 | 2,229 | +115% |
| mono-white vs mono-black (anthems, auras) | 2,813 | 1,217 | +131% |
| layers vs layers | 2,732 | 1,327 | +106% |
| triggers vs triggers | 1,166 | 603 | +93% |
| replacement vs replacement | 703 | 560 | +26% |
| activated vs mono-red | 2,522 | 1,274 | +98% |
| activated vs activated | 745 | 423 | +76% |
| copy vs mono-red | 2,723 | 1,432 | +90% |
| copy vs copy | 1,560 | 891 | +75% |

Fuzz after the pass: 72,000 release games across the deck pairs and
400 debug-assert games, 0 panics. What the profiles show now: the
effect-free game is spread thin (`run` 12%, `mana_sources` 12%,
`characteristics` 11%, malloc/free about 14%, mostly the per-decision
option and target vectors); the trigger and layer boards spend 18–21% in
`compute_battlefield`, the full layer pass that still runs once per
`cversion` change; and the replacement board spends 63% cloning the state
for the mid-decision snapshot, because the gate (§4.5) fires on every
action once two replacement sources are in play, whether or not the action
can cause a replaceable event. That snapshot is the next perf target: a
finer gate (does this action lead to an event the effects in play
replace?) or a cheaper snapshot (copy on write for the object arena).

**M2 slice 6 (2026-11-16, same method, measured against the perf-pass
binary built the same evening).** The slice's rules cost 2–4% on most
boards and nothing on the replacement board. The first build cost 5%: the
new `x` field pushed `GameObject` from 120 to 128 bytes, which the size
test allows but every object copy and battlefield scan paid for; X now
lives in a small list on the state keyed by the spell on the stack, and the
object is 120 bytes again. The rest is diffuse: a differential profile
(same games, absolute sample counts) shows no function grown by more than
1% of the total, small increases in `run`, `apply_choice`, `emit`, and
malloc against decreases in `mana_sources` and `characteristics`, which is
inlining and layout shifting under a crate that grew by 2,500 lines. The
size test now prints `Flow` and `Event` too (56 and 40 bytes).

| Matchup | games/s/core | perf-pass binary | Note |
|---|---|---|---|
| mono-red vs mono-red (no effects) | 4,894 | 5,079 | −3.6% |
| mono-green vs mono-green (counters) | 4,619 | 4,800 | −3.8% |
| layers vs layers | 2,684 | 2,742 | −2.1% |
| triggers vs triggers | 1,169 | 1,179 | −0.8% |
| replacement vs replacement | 719 | 709 | +1.4% |
| activated vs activated | 740 | 756 | −2.1% |
| copy vs copy | 1,494 | 1,561 | −4.3% |
| slice6 vs mono-red | 2,408 | | |
| slice6 vs slice6 (every slice 6 card at once) | 590 | | 801 decisions/game, 36 turns |

The first version of `characteristics()` returned a struct holding two
`SmallVec`s and cost 42% of throughput even on effect-free boards; making
`Characteristics` `Copy` (fixed-capacity lists) recovered all but 5%. The
lesson generalises: anything the engine returns per rules query must be
plain data. The slow path recomputes every battlefield object on each
state version; incremental recomputation and memoised dependency checks
are the obvious next steps once the effect model stops changing.


**M3 slice 1 (2026-11-17, same method, measured against the slice 6
binary).** The pool now comes from the DSL (`antikythera_dsl::builtin_pool`,
1.1 ms to build, once per process), card definitions are the same
structures as before, and no engine hot path changed except one new
`TargetSpec` arm, so throughput is unchanged where the cards are
unchanged: mono-red 4,892→4,898 games/s/core, copy deck 1,481→1,495.
The slice 6 deck went from 582 to 854 because its cards changed under
the gate (Regenerate costs {1}{G}, Ravenous Bloodseeker is 1/3, Mishra's
Factory has its pump): games are shorter (mean 31 turns and 673
decisions, from 37 and 823) and the per-decision rate is about 20%
higher, which the changed card mix explains well enough not to
profile. Fuzz: 36,000 release games over 15 matchups, 0 panics.


**M3 slice 2 (2026-11-17, same method, measured against the slice 1
binary).** The pool grew from 138 to 2,229 definitions and the agents
gained the free-activation guard; the stress decks are unchanged, so
throughput should be too, and is: mono-red 4,907→4,891 games/s/core,
copy deck 1,493→1,483, slice6 857→836. The guard's first version
allocated a `Vec` of allowed options per decision and cost 5% on the
effect-free deck (the random agent is part of the measured loop); it
now takes an allocation-free path when no activation is on offer. A new
baseline: two random decks drawn from the whole pool (`random:208` vs
`random:258`, 2,000 games) run at 945 games/s/core with 840 decisions
per game. Fuzz: 15,000 random-deck games (half with greedy agents) and
36,000 stress-deck games, 0 panics, 0 unfinished.


**M3 slice 3 (2026-11-17, same method, measured against the slice 2
binary).** New per-step checks (a blocker's "can't block", an attacker's
"attacks each combat if able", hand cards' cycling abilities, spells as
targets) cost 1–2% on every stress deck, inside the ±3% build-to-build
band: mono-red 4,821→4,716 then 4,818→4,764 on a repeat, copy
1,475→1,445, triggers 1,144→1,129, slice6 837→818. Random decks over the
2,717-card pool run at 1,195 games/s/core (737 decisions per game; the
slice 2 figure of 945 was over a 2,229-card pool, so the decks differ).
Fuzz: 15,000 random-deck games (half greedy) and 36,000 stress-deck
games, 0 panics, 0 unfinished; the random-deck run first caught the
greedy agent panicking on a mid-resolution discard whose options named
a card drawn by the same resolution, absent from the state the decision
is shown against (§4.9's self-describing-options rule), fixed by giving
`Choice::Discard` the card's definition.

**M3 slice 6 (2026-11-17, same method, measured against the slice 5
binary, which has slice 3's engine).** The first build carried the
kicked and flashback flags as two bools on `GameObject`, which grew it
from 120 to 128 bytes, and every stress deck lost 4–5% (mono-red
4,763→4,535, copy 1,440→1,389, slice6 831→792, triggers 1,136→1,116);
the profiles showed no new hot function, only `characteristics` and the
allocator up a point each, which is what a fatter object looks like.
Packing the mode and both flags into one byte (`CastInfo`) put the size
back to 120 and the numbers inside the band: mono-red 4,763→4,661
(−2.1%), copy 1,467→1,444, slice6 831→821. The per-step additions
(kicker check only for cards with one, graveyard scan only while a
flashback card is there, landwalk behind one bitmask test) cost nothing
measurable. The random-deck figure is not comparable across pools (the
decks differ), so it is not reported here. Fuzz: 36,000 stress-deck and
10,000 random-deck games, 0 panics, 0 unfinished.

**M3 slice 7 (2026-11-17, same method, measured against the slice 6
binary).** Group recipients add nothing to the hot path (a `Group`
recipient is matched only when such an effect resolves): mono-red
4,525→4,577, copy 1,388→1,399, slice6 813→812. Fuzz: 36,000 stress-deck
and 10,000 random-deck games over the 4,124-card pool, 0 panics, 0
unfinished.

### 8.2 Techniques

- Enums over trait objects in hot paths; `SmallVec` for zones and option
  lists; no heap allocation in `step()` on the common path (measured with
  an allocation-counting test).
- `version`-keyed caches for characteristics and legal-action
  enumeration.
- Event log is optional and bounded; RL rollouts run with logging off.
- `rayon` for batch simulation; in Python, `py.detach()` around rollouts
  so the GIL is released and free-threaded 3.14t+ builds scale.
- `criterion` benchmarks in CI with regression thresholds.

## 9. Interfaces

### 9.1 Python (`antikythera-py`)

PyO3 0.30 + maturin 1.15; wheels `abi3-py310` plus `cp314t` and `abi3t`
for free-threaded Python; Python 3.10–3.15.

Two layers:

1. **Thin engine binding.** `Engine`, `Step`, `Decision`, `PlayerView`
   exposed directly, plus `clone`, `determinize`, `serialize`, and a
   `simulate_batch(decks, n, agent, seed)` that runs on rayon with the
   GIL released. This is what MCTS/IS-MCTS implementations use.
2. **PettingZoo AEC environment.** AEC, not Parallel: PettingZoo's own
   docs warn that modelling sequential games with the simultaneous API
   causes bugs. Observation is `Dict({"observation": ..., "action_mask":
   ...})`, the PettingZoo Classic convention.

**Action space.** A fixed `Discrete(MAX_OPTIONS)` whose index selects an
entry in the current `Decision.options` list, masked to the live count.
The observation includes a per-option feature block (option kind, source
card id, target ids, cost summary) so a policy can score options by
content rather than by position. This avoids the deck-specific
fixed-action-table approach (the arXiv 2605.06066 benchmark used 478
hand-defined actions) and generalizes across decks and card pools.

**Observation.** Default encoding: per-zone card lists (card id,
characteristics, counters, tapped, summoning sick) padded to fixed
sizes; stack contents; life, mana pool, turn/phase, priority; the last K
events. Card identity is an integer id into the supported-card table;
embedding is the model's job. A `raw_view()` escape hatch returns the
`PlayerView` as a Python object for custom encoders.

**Chance.** The env resolves chance nodes internally with the seeded RNG
by default. A flag exposes them as decisions for the chance agent, which
OpenSpiel-style algorithms want.

Status 2026-11-17 (M4 slice 1): `crates/antikythera-py` is in, built with
maturin into the repo's `.venv` (`uv venv`; see the crate README). The
thin layer: `Engine(deck_a, deck_b, seed)` over deck names or card
lists, `step`, `options` (described), `observation(player)`,
`option_features(max)`, `action_mask(max)`, `describe(player)` (the
dense text with `#n` labels the MCP server will use too),
`view_json`, `clone`, `determinize(player, seed)` (new in `antikythera-core`:
the opponent's hand is redrawn from hand and library together and
libraries are shuffled, identities kept), `record_json` and
`from_record_json`, `Agent(name)` for the built-in agents, and
`simulate_batch` on rayon with the GIL released (19,300 games/s and
9.4M decisions/s over 16 cores on the effect-free decks). The encoders
live in Rust (`encode.rs`): an observation of 1,890 floats (global
scalars, decision kind, 10 hand slots, 24 battlefield slots, 6 stack
slots, 46 features per card: pool id, mana value, types, P/T, tapped,
sick, damage, combat, controller, colors, keywords) and 37 features per
option (kind, source and target card ids, target player, a count, a
cost). `MtgEnv` is the AEC environment, `Discrete(max_options)` with
the mask; it passes PettingZoo's `api_test`. `opponent="greedy"` plays
seat 1 internally for single-agent training. Throughput with a masked
random policy: 40,000 steps/s in one process and 132,000 steps/s on
16 processes, against the M4 target of 10,000. Option lists longer than
`max_options` (128) are rare (none in 20,000 random-deck decisions;
the engine falls back to incremental declaration for large attack and
block sets) and are counted in `env.overflow`. The chance flag is not
implemented: the engine's only chance node is the opening shuffle.

### 9.2 MCP server (`antikythera-mcp`)

Built on `rmcp` 3.7 (spec 2026-07-28, which is stateless: no session
handshake, so every tool call carries an explicit `game_id` handle minted
by the server). Transports: stdio for local Claude Code / Agent SDK use,
streamable HTTP for hosted benchmarks.

Tools (JSON schemas derived with `schemars`):

| Tool | Purpose |
|---|---|
| `new_game(deck_a, deck_b, seed, opponent)` | Start a game; `opponent` may be a built-in agent or another MCP seat |
| `get_state(game_id, player)` | `PlayerView` as compact text plus structured JSON |
| `get_decision(game_id)` | Current decision, with numbered, described options |
| `act(game_id, option)` | Apply a choice; returns the next decision or the events that occurred and the next decision |
| `get_log(game_id, since)` | Event log since a cursor, filtered to the player's knowledge |
| `card_info(name_or_id)` | Oracle text, rulings, current characteristics if on battlefield |
| `legal_summary(game_id)` | Short natural-language summary of what the player can do |

Text rendering matters for LLM play quality and cost. The default
`get_state` text is a dense board description with stable object labels
(e.g. `A3: Grizzly Bears 2/2, tapped`) that the LLM can reference in
`act`. The server accepts option indices, object labels, or a short
natural-language form that it resolves against the legal option list
and rejects if ambiguous.

Status 2026-11-17 (M4 slice 2): `crates/antikythera-mcp` is in, on rmcp 3.11
(spec 2026-07-28), serving stdio by default and streamable HTTP with
`--http <addr>` (axum, endpoint `/mcp`). Games live in a table keyed by
a server-minted `game_id`; the caller takes one seat and a built-in
agent (`greedy` by default, or `random`) plays the other between the
caller's decisions, or `opponent: "none"` gives the caller both seats.
Tools: `new_game`, `get_state` (the §9.2 dense text with `#n` labels,
plus the view as JSON in `structuredContent`), `get_decision`
(numbered options, every one legal; also structured), `act` (a number,
the exact option text, or a phrase that picks exactly one option, such
as a `#n` label, a card name, or "pass"; replies with the events the
seat saw and the next decision), `get_log` (events since a cursor,
with hidden information withheld: an opponent's draw is "a card"),
`card_info`, `legal_summary` (options grouped by kind), `get_record`
(the §4.8 record, for the review tool), `end_game`, `list_games`. The
server sends instructions at initialize telling the model the protocol:
new_game, then act with the numbers from the decision it is handed. An
in-process rmcp client plays a whole game through the tools in the
crate's test; a raw JSON-RPC exchange over the stdio binary is the
smoke test. `.mcp.json` at the repo root registers the server for
Claude Code as `cargo run -q --release -p antikythera-mcp`, so the M4
acceptance game can be played from a fresh Claude Code session in the
repo. Rulings are not served (the snapshot lives in `antikythera-cards`'s data
directory, outside the engine); `card_info` gives Oracle text.

### 9.3 CLI (`antikythera-cli`)

Play as a human against a baseline agent, replay a game from its action
history, step through a scenario, and dump state. Primarily a debugging
tool.

### 9.4 Game review (`antikythera-review`)

A web application for humans to find and watch recorded games. It is how
we inspect what an RL policy learned, read an LLM's reasoning next to the
board it was looking at, and diagnose a rules bug reported as "game X,
turn 7".

**Store.** A directory of `GameRecord` files (§4.8) plus a SQLite index
over their metadata: timestamp, format, deck names, agent names and
versions, result, turn count, tags, and any free-text notes. `antikythera-review
import <dir>` indexes records produced by the other crates; `antikythera-sim` can
also write straight into the store.

**Server.** A Rust binary (axum) serving a JSON API and static assets.
Endpoints: list and filter games; fetch a game's metadata; fetch the
sequence of step snapshots for a game. Snapshots are produced by
re-simulating the record with `antikythera-core`, which is deterministic, so
nothing but the record is persisted. Each snapshot is the full public
state plus, for the review view, both players' hidden information (a
reviewer is allowed to see everything; the single-seat view this section
first planned was removed on 2026-12-03, see the status below). Snapshots
for a game are cached in memory after first request.

**Playback UI.** A single-page app served by the same binary:

- Game list with filters (format, decks, agents, result, date, tags) and
  search by game id or note text.
- Board view per step: both players' life, mana pool, battlefield grouped
  by controller with tapped/counters/attachments shown, hands, graveyards,
  exile, libraries (count and known top cards), the stack with targets
  drawn as arrows, and the current phase and priority holder.
- A timeline: step forward and back, jump to a turn or phase, jump to the
  next decision by a chosen player, scrub.
- The event log alongside, synchronized with the timeline, with the
  decision taken at each step and the full legal option list that was
  available, so a reviewer can see what the agent could have done.
- An agent-commentary panel: for LLM games, the model's reasoning text
  for each decision, recorded by the MCP server; for RL games, the
  policy's option scores if the trainer attached them.
- Card rendering is text-only (name, cost, type line, Oracle text,
  current characteristics), per the no-images policy in §10.

**Technology.** Backend is Rust so it shares `antikythera-core` types directly.
Frontend is TypeScript with SolidJS (decided 2026-10-30), built with Vite
to static files that the Rust binary serves; the built assets are
checked in so the server has no Node dependency at run time. Solid's
fine-grained reactivity suits a playback view where a timeline scrub
changes one step's worth of board state at a time. The server runs
locally during development and can be deployed as a service later for
sharing games.

Status 2026-11-17 (M4 slice 3): `crates/antikythera-review` is in. The store
is a directory of record files with `index.sqlite` beside them
(rusqlite, bundled): `aky-review import <dir>` indexes `*.json`, and
`serve` indexes its own directory on start, so dropping records in is
enough. `aky sim --record-dir` and `aky-mcp --record-dir` write records
there as games finish (the repo's `.mcp.json` passes `data/games`, so
games Claude Code plays appear in the UI). Snapshots come from
re-simulation (`snapshots(pool, record, redact)`): one per recorded
action plus the final state, each with the decision taken (kind, every
legal option, the chosen index), the events since the previous step
(the shared `antikythera_core::event_text` renderer, which the MCP server uses
too), both players' hands unless `?redact=<seat>`, and the §9.2 text.
A game's snapshots are built on first request and cached. Endpoints:
`/api/games?q=`, `/api/games/{id}`, `/api/games/{id}/steps`. The v1
page (`static/index.html`, served from the binary) has the game list
with a filter, the board per step (both players, battlefield with
tapped, attacking, blocking, and summoning-sick marks, lands
summarized, hands, graveyards, exile, the stack with targets), a
timeline with step, next-decision-by-seat, and next-turn controls and
arrow keys, the decision panel with the chosen option highlighted, and
the events. Deviation from the technology paragraph above: v1 is one
static HTML file with plain JavaScript, no build step, so the binary
has no Node dependency at all; SolidJS and Vite are deferred until the
commentary panel and richer filters need component state. Checked in a
browser (Playwright) against six `aky sim` records.

Status 2026-11-29: the page was rewritten for inspecting real games.
`aky-review show [record file | directory | game id]` serves it and
opens a browser, in the manner of `playwright show-report`: no target
lists the store, a file opens that game directly, and a file or
directory outside the store is indexed in memory so nothing is written
beside it. The index is brought up to date on every list request
(`Store::refresh`, by file modification time), so a game recorded while
the server runs appears without a restart. Re-simulation now returns a
`Replay`: a `kind` (only `game` so far; the page picks its timeline and
board by kind, which is where a draft view goes when drafts have a
record), a table of every card the game names (cost, type line,
power/toughness, Oracle text, other faces), and the steps, whose objects
carry their `#n` label, current power and toughness, counters, keywords,
attachment, targets, and a type line when it differs from the printed
one. The endpoint is `/api/games/{id}/replay`. The page shows each card
as text with its cost, a detail panel with the Oracle text and a
Scryfall link, a timeline of every decision (passes and forced choices
hidden by default), step, action, and turn movement on the arrow and
page keys, the whole turn's events with the current step marked, a
model's recorded reasoning and token counts beside its decision, and
marks for what is new in a zone since the step before. The address
carries the game and step (`#g=<id>&s=<n>`).

Status 2026-12-03: tests, and no redaction. The router is in the library
(`antikythera_review::server::router`) so `tests/review` calls the API without a
socket; the tests cover the replay, the store, and the API over three
sim games, and `replay-shape.txt` lists the replay's field paths, which
the page reads by name. The `redact` option is gone from `replay`, the
`/replay` endpoint, and the page: its test showed a seat's view still
listing every option the other seat had, and a reviewer has no use for a
one-seat view. A replay always holds both hands.

**Milestones.** The `GameRecord` format and deterministic re-simulation
land in M1, since that is when determinism exists and when the CLI
replay needs it. `antikythera-review` v1 (store, list, playback with event log)
is part of M4 alongside the Python and MCP surfaces, because those are
what produce games worth reviewing. The agent-commentary panel follows
once the MCP server records reasoning.

### 9.5 Public benchmark site (`antikythera-bench`, working name)

Intent recorded 2026-11-17; not yet scheduled (see M7 in §11). A public
website modelled on chessbench.org and chessbench.ai: a leaderboard of
language models ranked by how well they play Magic on this engine, with
every rated game available as a replay. It fills the gap named in §2:
there is no reproducible, published full-MTG LLM benchmark.

**Tracks.**

- *Rated games.* Models play a fixed gauntlet of decks against a ladder
  of built-in agents (random, greedy, IS-MCTS once it exists) and against
  each other. Decks are built only from scenario-tested cards. Games are
  played in mirrored pairs (same seed, decks and seats swapped) to reduce
  the variance that shuffling and hidden information add. Ratings are Elo
  within the benchmark pool only; the built-in agents are the fixed
  anchors, since Magic has no equivalent of Stockfish to calibrate
  against.
- *Puzzles.* Positions written in the scenario DSL (§7.1) with an
  engine-verified solution, e.g. "win this turn". Cheap, low-variance,
  and scored exactly; the natural first track to ship.

**Harness.** A model sees its `PlayerView` as text and the numbered
legal options for the current decision (§4.7), through `antikythera-mcp` (§9.2)
or a thinner loop over the same rendering. A response that does not
resolve to a legal option is rejected, counted, and retried, as
chessbench.org does with illegal moves. An auto-pass policy (when
priority is passed without asking the model) is fixed by the benchmark
and applied identically to every model, because priority passes dominate
the decision count and so the cost. Each decision's reasoning text,
token counts, cost, and latency are stored with the `GameRecord`.

**Leaderboard.** Per model and thinking level: Elo with an interval,
win/loss rate, invalid-response rate, puzzle score, cost per game,
output tokens per game, and time per decision. Every result names the
engine and card-corpus versions it was played on. A rules fix that
could change outcomes bumps the version; affected games are flagged and
replayed rather than silently kept.

**Replays.** The review tool (§9.4) deployed read-only, with the
agent-commentary panel showing the model's reasoning beside the board.
This resolves open question 10 in favour of a deployed service once the
site exists.

**Repository boundary** (decided 2026-12-04). The benchmark lives in its
own repository, `mtgbench` (mtgbench.ai), which depends on the engine
crates by git revision; the engine never depends on it. The engine keeps
what any user of a rules engine wants: rules, cards, decks, scenarios
and puzzle files (`antikythera_scenario::PUZZLE_FILES`), the text rendering of
state, events, and options, `GameRecord` and replay, the built-in
agents, the review tool, and the seat driver (`antikythera_agents::seat`): a
`Controller` is a seat that can fail and can leave a `DecisionNote`, and
`seat::play` is the one loop over two seats, resumable after a seat's
error because the engine and the notes stay with the caller. `mtgbench`
owns what makes it a benchmark: provider clients and keys, the prompt
and answer protocol, the auto-pass and retry policy, matchmaking,
checkpoints, results, ratings, prices, and the site. Model-against-model
games are built there, on the seat driver. The `antikythera-bench` crate and
BENCHMARK.md stay here until `mtgbench` has taken them over, then go.

**Constraints.** The whole site is free and needs no login (§10).
Running costs may be subsidized by donations or sponsors but nothing is
gated on them. Text-only cards, no images. Human play against bots is
out of scope (decided 2026-11-17): model-backed opponents are too
expensive to offer, and a hosted place to play Magic carries more
licensing exposure than a benchmark does (§10).

### 9.6 Formats, matches, and events

**Deck validation (`antikythera-formats`, built 2026-11-24).** A deck list is a
main deck and a sideboard by card name (`Deck::parse` reads the text
form Magic Online, Arena, and deck sites export). Validation answers two
questions and keeps them apart:

- *Is the deck legal in the format?* `check_constructed` applies deck
  size (60 or more), sideboard size (15 or fewer), the format's card
  pool and ban list, and the copy limit over main deck and sideboard
  together: four, one for a restricted card, any number for basic lands
  and "a deck can have any number of cards named", seven and nine for
  Seven Dwarves and Nazgûl. `check_limited` applies the 40-card minimum
  and checks the deck against the cards the player opened or drafted,
  with the five basic lands free.
- *Can the engine play it?* `check_implemented` lists the cards with no
  definition in the pool; `resolve` turns a deck into `CardRef`s.

Every check returns all its problems, each worded with the card and the
numbers, because the consumer that matters is an agent in a
submit-and-fix loop.

Card legality is a table, `data/formats/legality.tsv`, generated from
the Scryfall snapshot by `aky-cards legality` and committed (about 1 MB:
a name, a status letter per format, a copy limit), so validation needs
no snapshot at run time. Formats: Standard, Pioneer, Modern, Legacy,
Vintage, Pauper, Historic, Timeless. A table describes one date, the
snapshot's. An event of another date needs another table: Scryfall
gives only current legality, so a past Standard has to be built from
set lists and that date's ban list, which waits for the printing-level
data limited play needs anyway. `aky deck-check <file> --format <f>` is
the command-line front.

Not built yet: a companion's deck-building condition (it belongs with
declaring a companion, in the match layer).

**Still to build, in order** (M8):

1. *Matches.* Best-of-N between two decks with sideboards: sideboarding
   between games as a decision, play/draw choice by the loser, a draw
   result, and a turn or decision cap that ends a game that would not
   end. `antikythera-core` gains the sideboard as cards outside the game that
   wishes, companion, and learn can reach.
2. *Tournaments.* An event is a sequence of stages (Swiss rounds, a cut,
   single elimination), each with its own format, so a Pro Tour (draft
   and constructed rounds, a day-two cut, a seeded top 8) is data, not
   code. Pairings, byes, drops, tiebreakers (match points, opponents'
   match-win %, game-win %, opponents' game-win %). Seeded, and the
   state is saved after every match so a run with model players can
   stop and resume.
3. *Deck building.* An agent is given a format and submits a deck until
   it validates: a card-search tool over the playable pool and the
   checks above as the reply.
4. *Sealed*, then 5. *booster draft.* Both need per-set printings,
   rarities, and pack contents (MTGJSON set files; today's snapshot is
   one record per Oracle card), and every card of a set implemented. A
   cube of implemented cards needs neither and can come first. Draft
   also needs a pick interface for agents, apart from the in-game
   `Agent::choose`.

## 10. Data, licensing, and attribution

- **Our code:** MIT (decided 2026-10-29), with an explicit statement in
  `LICENSE` and `README.md` that card names, Oracle text, rulings, and
  the Comprehensive Rules are property of Wizards of the Coast and are
  not covered by the code licence. This is the practice of arcana,
  Majik, MageZero and others.
- **Fan Content Policy** notice, verbatim, in README and the MCP server's
  `server/discover` metadata: "[Title] is unofficial Fan Content
  permitted under the Fan Content Policy. Not approved/endorsed by
  Wizards. Portions of the materials used are property of Wizards of the
  Coast. ©Wizards of the Coast LLC."
- **No card images, set symbols, mana symbols as trademarks, or WotC
  logos** are distributed. Historical enforcement (Cockatrice 2013, Card
  Conjurer 2022, proxy sites 2023) has targeted images, art, and
  trademarks; Forge and XMage have shipped Oracle text for over a decade
  without challenge.
- **Scryfall terms:** the project must stay free with no paywall or
  registration gate; must add value beyond repackaging; must not be used
  "to create new games" (we implement Magic, not a new game); must set
  `User-Agent`. Scryfall and MTGJSON data are fetched on demand by
  `aky-cards ingest` into a gitignored directory pinned by a committed
  lockfile (§5); they are not vendored, which keeps the repository small
  and mirrors Cockatrice's post-2013 posture. The DSL corpus (our own
  work product) is vendored and is what the engine actually ships.
- **MTGJSON** data is MIT. **XMage** tests are MIT and may be ported with
  attribution. **Forge** is GPL-3.0 and is read for understanding only.
- The IP status of Oracle text itself is unaddressed by any source we
  found; we treat it as WotC copyright used under the Fan Content Policy.
- **Benchmark site (§9.5).** The Fan Content Policy requires content to
  be free: no payment, subscription, or registration to access it.
  Donations (the FAQ names Patreon), ad revenue, and clearly labelled
  sponsors are allowed so long as they do not restrict access, so no
  patron-only results or replays. Read 2026-11-17, the policy's FAQ also
  appears to exclude "game mechanics" from what it licenses and its
  rules say not to use Wizards' IP "in other games". If so, the engine
  and anything playable built on it rest on general IP law and on the
  tolerance Forge and XMage have had, not on the policy, and the notice
  above overstates our footing. To be verified against the full policy
  text before the site launches (open question 13).

## 11. Roadmap

Each milestone has an acceptance test. Nothing is "done" without it.

**M0: Skeleton and data (1–2 weeks)**
- Workspace, CI, `aky-cards ingest` (Scryfall + MTGJSON), CR vendored,
  Academy Ruins example extraction.
- Accept: `cargo test` green; `aky-cards stats` prints pool sizes
  matching Scryfall within 1%.

**M1: Core loop with vanilla cards (4–6 weeks; started 2026-10-30)**

Status 2026-11-14: scenario runner (§7.1) added with a 72-scenario corpus
covering combat keywords, the stack, timing, lands and mana, cleanup, and
game end; all pass. Authoring the corpus found no engine bugs; it found
three mis-authored tests (Murder is an instant; an instant scripted after
a response fires in response). `engine.rs` split into `engine/{mod,
objects, casting, sba, combat}.rs`. Greedy one-ply agent added
(`antikythera-agents`; beats random 95% of games with the stronger deck, 72% with
the weaker). `aky play` gives terminal play against a baseline agent.
Remaining for M1: chance nodes (deferred to M2, where the first random
effects appear).

Status 2026-10-30: first cut complete and green. Zones, turn structure,
priority, stack, casting with targets and canonical mana payment, combat
(attack and block declaration as sets with incremental fallback,
first/double strike, trample divisions, menace, flying/reach, deathtouch,
lifelink, vigilance, haste, defender, indestructible, hexproof), SBAs,
London mulligan, decision interface, event log, `GameRecord` with replay,
`observe(viewer)`, random agent, parallel batch simulation, 28-card M1
pool with five 60-card decks. Not yet: `antikythera-cli replay` prints the log but
there is no human play mode; no scenario DSL (M3), so rules tests beyond
invariants are thin; no chance nodes; the engine source is one large
file and wants splitting.
- Zones, turn structure (CR 500–514), priority (CR 117), stack and
  resolution (CR 608), casting steps (CR 601), mana and payment
  canonicalization, combat (CR 506–511) including damage assignment
  order, SBA loop (CR 704), mulligans (CR 103.5), decision interface,
  chance nodes, seeded determinism, event log, `GameRecord` format with
  re-simulation (`antikythera-cli replay`).
- Cards: basic lands, vanilla and French-vanilla creatures with evergreen
  evasion keywords, burn, simple pump, simple removal.
- Agents: random, greedy.
- Accept: 10k random-agent games with zero panics; CR 500–514 and 704
  examples pass; performance targets measured and recorded.

**M2: Continuous effects and the event pipeline (6–8 weeks; started 2026-11-14)**

Status 2026-11-16, perf pass after slice 5, done the evening `perf` became
usable on the development machine. The first profile put the state-based
check at 44% of an effect-free game (a walk over every object after every
action); it now walks the battlefield and a list of stray tokens and is
skipped unless something it checks has changed, with a debug-build check
that a skipped pass would have done nothing. Object-keyed maps use a cheap
hasher and trigger watching is a per-definition bitmask of event kinds.
Throughput roughly doubled on every board (§8): 5,119 games/s/core
effect-free, 2,732 on the layers deck, 1,166 on triggers, 1,560 on the
copy deck. Next perf target: the full-state clone the mid-decision
snapshot takes on replacement-heavy boards (63% of that profile).

Status 2026-11-16, slice 6 (X and non-mana costs, regeneration, damage
redirection, the CR 614.12 look-ahead, planeswalkers, emblems) done. X
(CR 107.3) is a casting decision (`Flow::ChoosingX`, options the player can
pay for) kept on the spell object; effect amounts are `Num::{N, X}`, and
Endless One's "enters with X counters" reads X from the spell as it
enters. `Cost` gained life, discard, and loyalty parts, and `CardDef` an
`additional` cost (CR 601.2h) whose sacrifice or discard is chosen after
targets and paid with the mana in `finish_cast`; activated abilities list
one `Choice::Activate` per way to pay (sacrifice × discard). Destruction
goes through the event pipeline (`Proposed::Destroy`), so regeneration
(CR 701.15) is a stored replacement used once that removes damage, taps,
and leaves combat, and "can't be regenerated" is a flag the shield does
not match; Pariah redirects damage by returning a new damage event, open
to further replacement (CR 616.2). The CR 614.12 look-ahead runs the layer
pass with the entering permanent included (`layers::compute_entering`), so
Phantom Tiger under Humility enters without counters and a Guildgate
under Blood Moon enters untapped. Planeswalkers (CR 306) have loyalty as a
counter kind put on them as they enter, removed by damage (CR 120.3c), and
checked by CR 704.5i; loyalty abilities are activated abilities with a
`loyalty` cost, sorcery speed and once per planeswalker per turn (CR
606.3), needing enough loyalty for −N (CR 606.5); "any target" and
"player or planeswalker" include them (CR 115.4); when the defender
controls one, each attacker chooses what it attacks (CR 508.1a,
`Flow::AttackTargets`), and an attacker whose planeswalker left deals no
combat damage. Emblems (CR 114) are command-zone objects the layer pass
takes as static sources and never as affected objects. Twenty definitions
join the pool (Blaze, Mind Spring, Endless One, Bone Splinters, Tormenting
Voice, Ravenous Bloodseeker, Souldrinker, Vampire Hexmage, Drudge
Skeletons, Regenerate, Wrath of God, Pariah, Ajani Goldmane, Jace Beleren,
Elspeth Knight-Errant, Garruk Wildspeaker, Hero's Downfall, Beast and
Avatar tokens, Elspeth's emblem), bringing it to 138. The scenario DSL
gained `cast ... x N`, `sacrificing`/`discarding` on casts and
activations, `attack ... at`, `activate ... ability N`, and `loyalty`
counters. Fifty-nine scenarios in `costs.scn`, `regen.scn`,
`lookahead.scn`, and `planeswalkers.scn` cover Bone Splinters' sacrifice
triggering Blood Artist before the spell resolves, paying exactly all your
life, a regenerated attacker leaving combat, Wrath ignoring a shield,
redirected damage then prevented, the Blood Moon Guildgate example,
Elspeth dying to her own ultimate while the emblem lives on, and a
planeswalker's attacker dealing no damage once it is gone. Authoring found
no rules bugs; fuzzing with the debug cache check found one: Ajani's
Avatar, whose power is its controller's life, went stale because life
changes do not bump `cversion` (fixed with a counted `LIFE_CDA` flag so
they do while such a CDA is in play). Fuzz: 51,000 release games on the slice 6 deck against itself, mono-red,
copy, replacement, and activated, with random and greedy agents, and 1,500
debug-assert games, 0 panics; records with attack-target choices replay
identically. Perf (§8): 2–4% on most boards, diffuse, after the one real
cost (an 8-byte growth of `GameObject`) was found by the size test and
removed. Not yet: battles,
X in activated-ability costs, "target player discards" (a decision for
another player mid-resolution), triggered abilities on emblems, and
distinct-target enforcement for multi-target spells (CR 115.3).

Status 2026-11-16, slice 5 (copy effects, characteristic-defining
abilities, delayed triggers, modal spells, "you may") done. Copy effects
(CR 707) are not effects: `GameObject::def` is the definition whose
copiable values the object has, next to `card`, the physical card, and an
optional `except` definition whose `copy_except` (subtypes, keywords,
abilities) joins the copiable values (CR 707.9b) so a Clone copying a
Phantasmal Image is an Illusion that sacrifices itself when targeted.
Everything that reads a name, abilities, or hot-path flags reads `def`,
so a copy triggers, counts toward the per-kind source counts, and meets
the legend rule as what it copies; `move_object_now` keeps `(def,
except)` only when the object enters the battlefield and resets them
otherwise. "Enters as a copy" is chosen through the mid-event mechanism
before the permanent is put onto the battlefield; token copies and
"becomes a copy" (Cryptoplasm) adjust the source counts in place. CDAs
(CR 604.3) are static abilities with timestamp 0 in their layer (CR
613.2): `CdaPt` in layer 7a counts against the working characteristics
after layer 6 (Urborg's Swamps count for Nightmare), `CdaColors` in layer
5 (Transguild Courier stays all colors under Humility); tokens in
graveyards are not cards for Tarmogoyf and Lhurgoyf. Delayed triggered
abilities (CR 603.7) are a list on the state carrying their source's
definition, fired once from `detect_triggers` at the step they name, with
`Recipient::SameObject` meaning the object only while it is the same one
(CR 400.7) and `CreatedObject` the new object an exile or return made.
Modal spells (CR 700.2) choose a mode in a casting state before targets
(CR 601.2b); `GameObject::mode` selects the mode's targets and effects.
"You may" is `Effect::YouMay`, asked mid-resolution; the snapshot gate
judges abilities by themselves (`CardPool::ability_asks`), since a copy's
exception can ask when its definition cannot, and also snapshots when a
spell or ability about to resolve could put a permanent with its own
"enters with" replacement onto the battlefield while another replacement
effect is in play (Otherworldly Journey returning Phantom Tiger under
Hardened Scales). Derived characteristics are cached on `cversion`, a
counter bumped only by changes that can alter them (§4.3), with a
sampled from-scratch comparison in debug builds. Fourteen cards join the
pool (Clone, Phantasmal Image, Cryptoplasm, Kiki-Jiki, Mirror Breaker,
Tarmogoyf, Lhurgoyf, Nightmare, Transguild Courier, Flickerwisp,
Otherworldly Journey, Abrade, Boros Charm, Grixis Charm, Gravedigger),
bringing it to 118. The scenario DSL gained `cast ... mode N`,
`accept`/`decline`, `copy`, and `oldest`/`newest` object references with
a graveyard fallback. The 66-scenario suite in `scenarios/m2/copy.scn`
covers a Clone copying a Phantasmal Image and inheriting its exceptions,
Lightning Bolt saving a Tarmogoyf by landing in the graveyard, Kiki-Jiki
tokens that died before the end step, Flickerwisp returning a token that
is gone, Nightmare dying when its last Swamp leaves, modes with no legal
targets, and Boros Charm's indestructible mode in response to Murder.
Authoring found one rules bug (the mid-choice gate judged a copy's
trigger by the copied card) and the debug cache check found a missed
bump (Aura attachment) and a count that changed without one (a token
leaving a graveyard). Fuzzing the new deck found two more: the
state-based loop never ended once an indestructible creature had lethal
damage (CR 702.12b; Boros Charm made it reachable), and the gate above
did not anticipate a delayed trigger returning a permanent: Phantom
Tiger's own entering replacement meeting Hardened Scales, and a flickered
Kiki-Jiki meeting the one cast in the meantime. Fuzz: 32,000 release games on the new deck against itself, mono-red,
activated, triggers, and replacement, with random and greedy agents, and
400 debug-assert games with the sampled cache check, 0 panics; records
with copy choices replay identically. Perf (§8): the characteristics cache
keyed on `cversion` lifts every board with effects by 16–82%, and the
effect-free board is within noise of slice 4 after a 14% regression from
a slow path inside the hot accessor was found and removed. Not yet (at
the time): planeswalkers, emblems, costs other than mana/{T}/sacrifice, X
costs, the CR 614.12 look-ahead, regeneration, and damage redirection,
all done in slice 6.

Status 2026-11-15, slice 4 (activated abilities, tokens, Equipment,
control changes, the legend rule) done. Activated abilities (CR 602) are
`AbilityDef::Activated` with a `Cost` of mana, {T}, and an optional
sacrifice ("sacrifice ~" or "sacrifice a Goblin", the latter offered once
per permanent that could be sacrificed, so the option list stays
exhaustive); they are announced like spells, choose targets through the
same `Flow::Casting`, then pay costs (source tapped first so it is not
also tapped for mana, sacrifices last) and resolve through the same path
as triggered abilities. A creature's {T} abilities and mana abilities
respect summoning sickness (CR 302.6). Tokens (CR 111) are definitions
flagged `token`, created in the command zone and put onto the battlefield
through the pipeline so "enters" effects and triggers see them; the
existing SBA removes them from other zones. Equipment (CR 301.5) reuses
the attachment machinery of Auras with equip as a sorcery-speed activated
ability and CR 704.5n unattaching instead of 704.5m's graveyard. Control
(layer 2) is written into `GameObject::controller` by `sync_control`
(§4.4) from "until end of turn" effects (Act of Treason) and static
abilities (Control Magic), with Glorious Anthem following the stolen
creature. The legend rule (CR 704.5j) is a state-based action that asks
its question through the mid-event mechanism of slice 3; its options carry
the card and the permanent's rank by age because the state shown is the
one before the action. Twenty-two cards and four token definitions join
the pool (Prodigal Sorcerer, Llanowar Elves, Mogg Fanatic, Bottle Gnomes,
Shivan Dragon, Rod of Ruin, Pestilence, Royal Assassin, Icy Manipulator,
Seal of Fire, Mishra's Factory, Bonesplitter, Loxodon Warhammer, Raise
the Alarm, Dragon Fodder, Siege-Gang Commander, Bitterblossom, Young
Pyromancer, Disenchant, Act of Treason, Control Magic, Isamaru, Hound of
Konda), bringing it to 104. The scenario DSL gained `activate` (with
`sacrificing` and `targeting`) and `keep oldest|newest`. The 56-scenario
suite in `scenarios/m2/activated.scn` covers Mogg Fanatic dying to its
own cost before Blood Artist's trigger, an ability resolving after its
source is Shocked away, Pestilence's intervening "if" at the end step, a
Mishra's Factory animated under Humility being 2/2 (and 1/1 when Humility
comes later), Equipment surviving its creature, tokens vanishing from the
graveyard but still seen by dies triggers, a stolen legend meeting the
legend rule from both choices, and Disenchant on Control Magic giving the
creature back. Authoring found no bugs in the slice's rules code; it
found that the canonical payment plan tapped Mishra's Factory to pay for
its own animation (plain lands are now tapped first), that the
legend-rule choice named objects that did not exist in the rolled-back
state (fixed by making the choice self-describing), and a latent greedy-
agent crash on attackers that had left the battlefield (CR 506.4 removal
from combat is now done by the engine too). Fuzz: 11,000 release games
on the new deck with random and greedy agents and 500 debug-assert games,
0 panics; records with legend-rule decisions replay identically. Not yet
(at the time): copy effects, CDAs, delayed triggers, "you may" and modal
choices, and the characteristics cache keyed on its own counter, all done
in slice 5; planeswalkers, emblems, costs other than mana/{T}/sacrifice,
X costs, and the CR 614.12 look-ahead remain.

Status 2026-11-15, slice 3 (replacement and prevention effects) done:
`antikythera-core/src/engine/replace.rs` implements CR 614–616 as stage 1 of the
pipeline described in §4.5: damage, life gain, draws, zone changes, and
counters are proposed, modified by every applicable effect once each, and
performed, with the affected player choosing the order when several apply
(a new `ChooseReplacement` decision, served by rolling the action back to
a snapshot and replaying it with the answer). Also in this slice: "can't"
effects (no life gain, damage can't be prevented), "enters tapped" and
"enters with counters", damage shields, and winning the game as an
effect. Seventeen cards join the pool (Fog, Holy Day, Safe Passage,
Mending Hands, Bandage, Skullcrack, Furnace of Rath, Gratuitous Violence,
Phantom Tiger, Sulfuric Vortex, Rhox Faithmender, Laboratory Maniac,
Thought Reflection, Rest in Peace, Leyline of the Void, Hardened Scales,
Azorius Guildgate), bringing it to 78. The scenario DSL gained `apply
"Source"` for the CR 616.1 choice and `with N +1/+1` in setup. The
47-scenario suite in `scenarios/m2/replacement.scn` covers shields used
up across several damage events, Phantom Tiger losing a counter to
unpreventable Skullcrack damage, two Furnaces quadrupling, the shield-
before-or-after-doubling choice from both sides, Thought Reflection
feeding Laboratory Maniac, Rest in Peace stopping dies triggers and
Rancor's return, and Hardened Scales on counters a creature enters with.
Authoring found one engine bug (both halves of "draw two instead" were
checked for replacement before either happened, against CR 614.11a; fixed)
and two mis-authored tests. Fuzz: 14,000 games with the replacement deck
(random and greedy agents), 0 panics; records of games with mid-event
decisions replay identically. Not yet: the CR 614.12 look-ahead for
"enters" effects under Humility, redirection and regeneration, CR 615.7's
choice of which simultaneous damage a shield prevents, activated
abilities, delayed triggers, copy effects, CDAs, control-changing
effects, tokens, planeswalkers, emblems, the legend rule (slice 4, see
above).

Status 2026-11-15, slice 2 (triggered abilities and the event pipeline)
done: `antikythera-core/src/engine/triggers.rs` implements CR 603 as described in
§4.5: detection from every emitted event, look-back for leaves-the-
battlefield triggers including simultaneous deaths, APNAP placement with
an ordering decision, targets chosen on placement with CR 603.3d removal,
intervening "if" clauses, and ability objects on the stack that resolve
like spells. Seventeen trigger cards join the pool (Elvish Visionary, Wall
of Omens, Soul Warden, Flametongue Kavu, Ajani's Pridemate, Blood Artist,
Zulaport Cutthroat, Festering Goblin, Perilous Myr, Rancor, Phyrexian
Arena, Juzám Djinn, Howling Mine, Benalish Cavalry, Hellrider, Markov
Blademaster, Monastery Swiftspear), prowess is the first keyword
implemented as a triggered ability, and `Recipient` replaces positional
targets in `Effect` so abilities can act on "you", "each opponent", their
source, or the triggering object or player. The scenario DSL gained
`trigger "Source" [targeting ...]` for ordering and targeting triggers and
`assert stack top`. The 41-scenario suite in `scenarios/m2/triggers.scn`
covers Soul Warden + Pridemate chains, Flametongue Kavu forced to target
itself, Blood Artist seeing a simultaneous death, Rancor returning after
SBA 704.5m, Howling Mine's intervening if, prowess stack order against a
response, and APNAP ordering. Authoring found two mis-authored tests
(Boggart Brute has menace; a response resolves before a prowess trigger)
and no engine bugs. Fuzz: 9,000 trigger-deck games, 0 panics. Not yet:
replacement and prevention effects (stage 1 of §4.5), activated abilities,
delayed triggers, copy effects, CDAs, control-changing effects, tokens,
planeswalkers, emblems, the legend rule (slice 3).

Status 2026-11-14, slice 1 (layers) done: `antikythera-core/src/layers.rs`
implements CR 613 over all battlefield objects at once: effects apply in
timestamp order within a layer, with CR 613.8 dependency ordering (an
effect whose affected set would change, or whose ability would be removed,
applies after the effect that would do that; cycles fall back to
timestamps), CR 613.6 persistence (an effect that has started applying
keeps applying in later layers even if its ability is removed), and CR
305.7 for "is a Mountain" effects. Static abilities are derived from the
battlefield each computation (CR 611.3); spell effects are stored with
locked-in affected sets (CR 611.2c). Characteristics are cached per state
version and are a `Copy` type (fixed-capacity subtype and ability lists)
because the engine queries them dozens of times per decision. Also in
this slice: Auras (enchant targeting, attachment, CR 303.4f, CR 704.5m),
+1/+1 and -1/-1 counters (layer 7c, CR 704.5q), color indicators, land
subtypes as the source of intrinsic mana abilities (CR 305.6), and
sixteen cards for the puzzle suite (Humility, Opalescence, Blood Moon,
Urborg, Darksteel Citadel, Dryad Arbor, Glorious Anthem, Crusade,
Muraganda Petroglyphs, Levitation, Holy/Unholy Strength, Dead Weight,
Flight, Dromoka's Gift). The 37-scenario suite in `scenarios/m2/`
includes Humility+Opalescence in both timestamp orders and Blood Moon
beating Urborg in both orders. Not yet: triggered abilities and the event
pipeline (slice 2), replacement and prevention effects, copy effects,
CDAs, control-changing effects, tokens, planeswalkers, emblems, the
legend rule (slice 3). Performance: effect-free boards cost 5% against
M1; boards with static abilities run at 770–1,130 games/s (see §8), to be
optimized with incremental recomputation once slice 2 settles the shape.
- CR 613 layers with dependency, CDAs, copy effects (CR 707), LKI,
  replacement and prevention (CR 614–616), triggered abilities including
  ordering and "look back" (CR 603), delayed triggers, auras and
  equipment, counters, planeswalkers, tokens, emblems.
- Accept: layer puzzle suite passes; CR 603, 608, 611–616, 700–707
  examples pass; fuzz clean.

**M3: DSL, authoring pipeline, scenario DSL (6–8 weeks; started 2026-11-17)**

Status 2026-11-17, slice 1 (the card DSL) done: `antikythera-dsl` parses,
compiles, prints Oracle text for, and formats card files; the 138
definitions of the M2 pool (131 cards, 6 tokens, 1 emblem) moved from
2,150 lines of Rust in `antikythera-core` to one file each under `cards/`, and
`antikythera_dsl::builtin_pool()` replaced `m1_pool()` everywhere (the engine
crate keeps a six-card pool for its own unit tests). The round-trip gate
(§6.3) is in `antikythera-cards`; it immediately found four cards whose
implementation did not match their Oracle text, which were replaced by
cards the engine does implement faithfully (Reckless Pangolin and Giant
Badger for Benalish Cavalry, Dragonscale Boon for Dromoka's Gift) or
corrected (Healing Salve is modal; Mishra's Factory gained its pump
ability and the engine a subtype-restricted creature target). Syntax
decided (§6.2, open question 4). Scenario corpus: 378 pass, with the
counter and life-gain numbers of a dozen scenarios updated for the
corrected cards. Not yet: gates 2–4, `aky-cards author`, the XMage
converter, any Pauper coverage beyond the M2 pool.
Status 2026-11-17, slice 2 (template authoring and fuzz participation)
done: `aky-cards author --format pauper --write` authored 2,090 Pauper
cards from the Scryfall snapshot through sentence templates, each
verified against its Oracle text before being written (§6.4); the corpus
is 2,229 definitions in `cards/<letter>/` (20.1% of Pauper, 8.1% of
Modern), and the gate matches 2,221 of 2,221 cards with one declared
exception. Random two-color decks drawn from the whole pool
(`aky sim --deck1 random:<seed>`, `aky deck random:<seed>`) are the fuzz
input; the first run found two things. A legendary land (Urborg) played
onto a battlefield holding its namesake hit the legend rule with no
snapshot: the mid-decision gate only looked at the stack, and a land play
has none; it now looks at the action too (a legendary land or one with
an "enters" replacement when a namesake or replacement source is out).
And Hyalopterous Lemure's "{0}: ..." let the random agent's stack of
activations random-walk for thousands of steps, each adding an
until-end-of-turn effect, so one game could run for minutes: not a rules
bug, a baseline-agent policy, fixed with an `ActivationGuard` in
`antikythera-agents` that stops repeating a free ability after four uses a turn.
`aky-cards coverage --scenarios` measures gate 2 (§6.3). The fuzz and
A/B scripts moved into `scripts/`. Fuzz: 15,000 random-deck games (half
greedy) and 36,000 stress-deck games, 0 panics, 0 unfinished. The
acceptance target of 500 Pauper cards through the gate is met for gate 1
and gate 4; the XMage converter and model-driven authoring remain.

Status 2026-11-17, M4 slice 4 (acceptance) done, which closes M4:
(1) `scripts/ppo_selfplay.py` is a masked-PPO self-play trainer on the
PettingZoo env (one policy for both seats, option-scoring network over
the per-option feature rows, one worker per core each stepping several
games in lockstep with batched inference, PPO update on the main
process, win rate against the greedy agent after each iteration). On
mono-red vs mono-green it trains without environment errors; rollout
collection including the policy's forward passes runs at 10,000
steps/s on 16 workers with eight games each (8,500 with four), which
meets the ≥10k figure, while the CPU-side PPO update (9–10 s per
32,768 samples, the option encoder over 64 slots) holds the end-to-end
rate to about 2,100 steps/s; a GPU or a smaller option budget is the
lever, and four short iterations show no learning yet (win rate
0.06–0.12 against greedy, the random-policy level), which is expected
and not the criterion. (2) A headless Claude Code session (`claude -p
--model haiku --mcp-config .mcp.json`) played a complete game through
the MCP server: new_game then 181 `act` calls, winning as mono-red on
turn 17 against the greedy agent, inside a $6 spend cap. The first
attempt timed out because `.mcp.json` launched the server through
`cargo run`, whose up-to-date check took 37 s against the client's 30 s
connect timeout; it now names `target/release/aky-mcp` (build it
first). (3) The server wrote the game's record to `data/games`, and
`aky-review serve` lists it (`mcp-…-g1`, source `antikythera-mcp`) and replays
its 361 actions into 362 snapshots, stepped through in the browser.
`.venv` carries torch (CPU) for the trainer; it is not a dependency of
the package.

Status 2026-11-17, M4 slice 3 (review) done: `antikythera-review` with the
record store and SQLite index, re-simulated step snapshots with the
decision and options at each step, the JSON API, and the single-file
playback page (§9.4); `aky sim --record-dir` and `aky-mcp --record-dir` feed it. The event-text renderer moved into `antikythera-core`
(`event_text`) for both tools. Of the M4 acceptance items, the env
throughput and the review playback are met; the masked-PPO run and a
Claude Code game over MCP opened in the UI remain (slice 4).

Status 2026-11-17, M4 slice 2 (MCP) done: `antikythera-mcp` on rmcp 3.11 with
the nine tools of §9.2 over stdio and streamable HTTP, a game table,
seat-filtered text and events, and option resolution by number, text,
or label; an in-process client plays a full game in the test, and
`.mcp.json` registers the server for Claude Code. `antikythera-agents::by_name`
now returns `Box<dyn Agent + Send>` so an agent can sit behind a mutex.

Status 2026-11-17, M4 slice 1 (Python) done: `antikythera-py` with the thin
`Engine` binding, `simulate_batch` on rayon with the GIL released, the
tensor encoders, and the PettingZoo AEC environment (§9.1); 12 Python
tests including PettingZoo's `api_test`. The env runs a masked random
policy at 40,000 steps/s per process and 132,000 steps/s across 16
processes, so the ≥10k steps/s acceptance figure is met before any RL
code exists; the masked-PPO run itself is slice 4. `antikythera-core` gained
`determinize` and the labelled text view.

Status 2026-11-17, slice 7 (group recipients, then the second model
batch) done: `each <filter>` / `all <filter>` recipients, `without
<keyword>` filters, the imperative "Mill N cards", and the "All Sliver
creatures" static subject are in the engine, DSL, and templates (§6.4);
7 scenarios in `scenarios/m3/groups.scn`. Template authoring added 138
cards and the second model-author batch 45 (of 249). Corpus 4,124 cards
(2,959 Pauper, 27.6%; 3,083 Modern, 14.2%; gate 4,116 of 4,116 matching,
1 allowed), 147 hand-written and 112 model-authored, all
scenario-tested. Scenarios: 821 pass (1 skipped). The reasons the model
gives for the rest put filters over attacking and blocking creatures
next.

Status 2026-11-17, slice 6 (the first run's backlog, then the model
author at scale) done: kicker, flashback, landwalk, attacking and
blocking targets, base power and toughness until end of turn, and
filtered discard costs are in the engine, the DSL, the scenario runner,
and the templates (§6.4); 17 scenarios in `scenarios/m3/primitives-2.scn`
cover them with real cards. Template authoring added 170 cards and the
first 240-card model-author batch 67 more (28% accepted, with the
unsupported reasons recorded as the next backlog: group recipients
first). Corpus 3,929 cards (2,848 Pauper, 26.6%; 2,949 Modern, 13.6%;
gate 3,921 of 3,921 matching, 1 allowed), 140 hand-written and 68
model-authored, all scenario-tested. Scenarios: 670 pass (410
hand-written and primitive, 231 model-authored, 29 converted from XMage
of which 28 pass; 1 skipped for adjudication). Fuzz: 36,000 stress-deck
and 10,000 random-deck games, 0 panics, 0 unfinished.

Status 2026-11-17, slice 5 (model-driven authoring) built: `antikythera-cards
model-author` with the prompt pack, the gate-and-feedback loop, and
verified-on-acceptance writing (§6.4). Not yet run against the API (a
spend the user makes); the `--prompt-only` pack is checked. With this,
every part of the M3 plan exists; what remains is running it to grow
coverage, which is where the 500-card and 1,000-scenario targets now
stand or fall.

Status 2026-11-17, slice 4 (XMage converter) done, with the honest
result recorded in §7.1: the converter and its `wait`/`targeting auto`
runner support are in and 27 of 28 convertible tests pass as
`scenarios/xmage/`, but 5,895 of XMage's 6,802 tests name cards outside
the corpus, so the 1,000-scenario target is a coverage problem. Authoring
every format's template-coverable cards added 958 (corpus 3,675 cards,
2,649 Pauper, 2,801 Modern; gate 3,674 of 3,674). Scenarios: 421 (393
hand-written and primitive, 28 converted; 1 skipped for adjudication).

Status 2026-11-17, slice 3 (engine primitives from the authoring
backlog) done: counterspells including "unless its controller pays",
scry and surveil, cycling, discard effects, fight, once-per-turn
activations, any-color mana, the four combat restrictions, and
filter-based targets (§6.4). The DSL gained `then` joins, `cycling`,
`mana any`, `once`, `discard this`, restriction keywords, and filter
targets. The author's templates follow, and the corpus is 2,717 cards
(24.7% of Pauper, 9.9% of Modern), 2,716 matching Oracle text. 15 new
scenarios in `scenarios/m3/primitives.scn` cover each primitive with
real Pauper cards (393 pass); the runner learned to name a spell on the
stack as a target and to send a creature that must attack. Fixed on the
way: multi-paragraph spells authored as two `spell` statements ran only
their first paragraph (68 cards regenerated; the compiler now rejects
it).
- `antikythera-dsl` with round-trip printer; `antikythera-scenario` runner; XMage test
  converter; `aky-cards author`.
- Accept: 500 Pauper cards supported through the gate; 1,000 ported
  XMage scenarios passing or adjudicated.

**M4: Python, MCP, and review (4–6 weeks)**
- `antikythera-py` with PettingZoo AEC env and batch simulation; `antikythera-mcp`
  stdio and HTTP; `antikythera-cli`; `antikythera-review` v1 with store, game list, and
  step-by-step playback with the event log and legal option list.
- Accept: a masked-PPO self-play run on a fixed Pauper matchup trains
  without env errors at ≥ 10k steps/s on 16 cores; Claude Code plays a
  complete game via MCP; that game is opened in the review UI and
  stepped through from a recorded `GameRecord`.

**M5: Coverage and hardening**
- Pauper to ≥ 95% supported; Standard snapshot; modal and multi-face
  cards; remaining CR 702 keywords; IS-MCTS baseline agent; published
  benchmark harness.
- Accept (added 2026-11-17): ≥ 95% of Pauper-legal cards supported
  through the gate; multi-face cards (adventure, transform, split, and
  the rest Pauper uses) in the grammar and the engine; the IS-MCTS agent
  beats the greedy agent over a fixed matchup set; the benchmark harness
  published. After M5, Pauper coverage is maintenance per new set.
- Coverage order after Pauper (revised 2026-11-20): Standard, then
  Modern, then the full Arena card pool excluding Alchemy (digital-only
  rebalanced cards and Alchemy sets). Arena is not a legality format in
  the snapshot; its pool is Scryfall's `games` containing "arena" minus
  Alchemy. Baselines at the revision: Standard 30.9%, Modern 39.0%.
- Efficiency review (2026-11-20), same acceptance bar. The order above
  is the order in which pools must reach their target, not a rule that
  one pool is finished before the next is touched: features are picked
  by cards unlocked across Pauper, Standard, and Modern together, since
  Pauper's remaining buckets hold 8 to 18 cards each and Standard's 20
  to 57 (sagas, the prepare layout, Plot, Station), most of which count
  for Modern too. The template author (`aky-cards author --write`) runs
  for every target format after each wave; a dry run found 16 Pauper,
  196 Standard, and 1,421 Modern cards it can already write with no
  model. Each agent's model is set explicitly: Opus for all of them,
  after a matched 40-card trial in which Sonnet accepted 11 cards to
  Opus's 18 for the same token count. Feature agents no longer
  read this document, and each is told what the others are building so
  a primitive is built once. The procedure, briefs, and census scripts
  are in `scripts/coverage/`.

Status 2026-11-18, slice 1 (mana symbols and tokens) done: hybrid
(`{R/G}`), monocolored hybrid (`{2/W}`), and Phyrexian (`{R/P}`) symbols
in costs; the payment planner tries each way to pay them in a canonical
order and pays 2 life for a Phyrexian symbol only when mana can't cover
it (the player's choice of life over mana is not yet offered). Treasure,
Food, and Clue tokens; `mana any, sacrifice this` mana abilities
(Treasure, Lotus Petal), tapped after every other source; and generated
creature tokens: the author files "create two 1/1 white Soldier creature
tokens with flying" under a key naming the description, writes the
token's block (`name "Soldier"` gives its in-game name) to
`cards/tokens/`, and the printer names predefined tokens ("a Treasure
token"). Fuzzing the new cards found flashback casts offered without
their additional costs (Laughing Mad with an empty hand), fixed. Corpus
4,458 cards: 3,170 Pauper (29.6%), 3,391 Modern (15.6%); 839
scenarios pass (1 skipped); fuzz 0 panics, 0 unfinished; throughput
within 2% of M4.

Status 2026-11-18, slice 2 (conditions and protection) done:
conditional static abilities (CR 611.3a) for threshold, delirium,
metalcraft, "you control an Island", and "during your turn", judged as
the layers are applied (the turn change now bumps the characteristics
cache); ability words as labels (`label "Landfall" ...`); protection
from a color (no damage, enchanting or equipping, blocking, or targeting
by that color; a spell is now its own target source); devoid; changeling
(every creature type, with land, artifact, enchantment, and spell
subtypes interned first so a subtype knows whether it is a creature
type); and investigate. Corpus 4,740 cards: 3,346 Pauper (31.2%), 3,588
Modern (16.5%); 855 scenarios pass (16 new), 1 skipped; fuzz 0 panics,
0 unfinished; throughput within 2% of slice 1.

Status 2026-11-18, slice 3 (mana abilities, search, keywords) done:
activated abilities that only add mana are mana abilities (CR 605) that
resolve as they are activated, into the mana pool, with a color choice
for "one mana of any color" (Signets, Talismans, Prophetic Prism);
library search (CR 701.19) to hand, battlefield, or top, and
typecycling; shroud, fear, intimidate, shadow, horsemanship, skulk,
wither, infect with poison counters (CR 704.5c), exalted ("attacks
alone": attack events are now emitted after all attackers are
declared), persist, and undying. The keyword set is 64 bits; power and
toughness are stored as `i16` so `Characteristics` stays 72 bytes. Also
"another target <filter>" and spells' cycling lines printed after their
text. Corpus 5,169 cards: 3,614 Pauper (33.7%), 3,878 Modern (17.9%);
877 scenarios pass (22 new), 1 skipped; fuzz 0 panics, 0 unfinished;
throughput within 1% of slice 2.

Status 2026-11-18, slice 4 (multi-face cards) done: `layout` and `face`
blocks in the DSL, gated face by face against the snapshot's
`card_faces`; each face its own definition in the pool. Adventurers and
omens (CR 715): the spell face cast from the hand, the card exiled on an
adventure (or shuffled away, for an omen) as it resolves and the
creature castable from exile; split cards' halves (CR 709); transforming
double-faced cards (CR 712, 701.27) with werewolves' "no spells / two or
more spells last turn" conditions. The template author covers each
face; coverage now counts every layout (Pauper: 10,881 cards). Filters
gained positive supertypes ("basic land": the search templates had been
failing on it). Model-author batch 3 (500 of the shortest remaining
Pauper cards): 23 accepted; the 472 unsupported reasons are the next
slice's list (filter and target generality, "its controller", N targets
for any verb, edicts, X counts, blocking restrictions). Not yet: day/night
(daybound), disturb, Rooms, prepare, sagas. Corpus 5,321 cards: 3,714
Pauper (34.1%), 4,014 Modern (17.7%); 966 scenarios pass (10 new in
scenarios/m5/faces.scn, the rest batch 3's), 1 skipped; fuzz 0 panics, 0 unfinished; throughput 2% below
slice 3 (about 5% below M4 over the four slices, mostly priority-option
and mana-source enumeration: a perf pass is due).

Status 2026-11-18, slice 5 (DSL generality, from batch 3's reasons)
done: filters gained power, toughness, and mana-value comparisons, color
and type disjunctions, multicolored/colorless, and tapped, attacking,
and blocking status (checked by `GameState::status_ok`; combat changes
refresh the characteristics cache only when a permanent's static looks
at combat status); targets for typed spells ("target instant spell")
and graveyard cards ("target card from a graveyard"), and filters after
any target spec ("target creature with flying", "target artifact
creature"); "its controller" / "its owner"; several targets for exile
and return; edicts, top/bottom of library, "loses flying", hand reveals,
random and caster-chosen discards (Duress); blocking restrictions
("can't be blocked by Walls", "except by", "more than one", "can block
only"); "becomes blocked" and "blocks or becomes blocked" triggers.
Corpus 5,825 cards: 3,999 Pauper (36.8%), 4,367 Modern (19.2%); 979
scenarios pass (13 new in scenarios/m5/generality.scn), 1 skipped; fuzz
0 panics, 0 unfinished; throughput 2% below slice 4.

Status 2026-11-18, slice 6 (IS-MCTS agent) done; the M5 accept item "the
IS-MCTS agent beats the greedy agent" is met. `antikythera-agents::MctsAgent`
(`--agent1 mcts`, `mcts:N` for N iterations) is single-observer IS-MCTS
(Cowling, Powley & Whitehouse 2012): each iteration determinizes what
the searcher can't see, descends a tree of the searcher's own decisions
by UCB1 with availability counts, models the opponent with the greedy
policy, expands one node, plays the game out greedily for up to 400
decisions, and scores win/loss or a life-and-board estimate. It searches
priority, attack, block, target, and mode decisions (64 iterations by
default) and defers the rest to greedy. `scripts/mcts-vs-greedy.sh`,
six matchups of the built-in decks with the agents in both seats, 100
games each: MCTS won 744 of 1,200 (62%); the same script with greedy
against itself gives 615 of 1,200 (51%). Searching found an engine bug:
the count of block assignments overflowed with many blockers and
wrapped, so the engine enumerated an astronomically large set (24 GB);
the count now saturates. Agents get `choose_in(&Engine, ...)`, which the
simulator calls.

Status 2026-11-18, slice 7 (benchmark harness) done; the M5 accept item
"the benchmark harness published" is met: `antikythera-bench` and
[BENCHMARK.md](BENCHMARK.md). Tracks per §9.5: rated games against the
agent ladder in mirrored pairs (same seed and decks, controllers
swapped), the free agent ladder that anchors the ratings, and
win-this-turn puzzles (`scenarios/puzzles/`, whose scripted solutions
the scenario suite checks). One stateless Messages API request per model
decision with the fixed auto-pass policy (single-option decisions and
keeping the opening hand are automatic), up to two retries after an
illegal reply, then a counted greedy fallback; each decision's reply,
tokens, and latency go into the `GameRecord` (`notes`). `report` fits
Bradley–Terry Elo anchored on greedy at 1500 with a one-draw prior and
95% intervals, and shows cost only from prices given on the command
line. First results: greedy 1500, MCTS 1568 ± 41, random 1218 ± 49
(1,200 ladder games); a live pair of Claude Haiku against greedy won
both games with no invalid replies (87 decisions, about 18,500 output
tokens per game). M5's remaining accept item is coverage.

Status 2026-11-18, slice 8 (variable amounts) done: `Num::Count`
indexes a count table on the source card's definition (permanents
matching a filter, domain, cards in hand or graveyard, power, life),
evaluated as the effect happens, and printed in Oracle's three styles
("where X is the number of ...", "equal to the number of ...", "for each
..."); scaled pumps, and static "gets +1/+1 for each ..." in layer 7c
(a static counting cards in hand or life refreshes the characteristics
cache on hand moves and life changes). Corpus 5,931 cards: 4,053 Pauper
(37.2%), 4,449 Modern (19.6%); 988 scenarios pass (5 new in
scenarios/m5/counts.scn), 1 skipped; fuzz 0 panics, 0 unfinished;
throughput within 1% of slice 6.

Status 2026-11-18, slice 9 (batch 3's remaining reasons) done. The
target is now the whole 95% (the user set it on 2026-11-18, with a model
budget of $100 for this push). Optional targets ("up to two target
creatures", `TargetSpec::UpTo`; one "target" word names different
objects, CR 115.3); cost changes from statics and from the spell itself
(affinity, "costs {1} less for each", CR 601.2f), counted per battlefield
source so listing options costs nothing without one; protection from a
quality other than a color (`AbilityDef::Protection`); "can't attack or
block alone"; three-way and scaled mana ("Add {G} for each Elf");
maximum hand size statics; static conditions on the source (attacking,
enchanted, equipped) and on life totals; "you may pay {2}. If you do,
..." and "... unless you pay {1}". Fuzz found that a flashback spell
could target its own card in the graveyard (fixed, CR 601.2a). Corpus
6,236 cards: 4,231 Pauper (38.9%), 4,596 Modern (20.2%); 1,007
scenarios pass (19 new in scenarios/m5/slice9.scn), 1 skipped; fuzz 0
panics, 0 unfinished; throughput within 1% of slice 8.

Status 2026-11-18, slice 10 (keyword mechanics) done, with model-author
batch 4. Keyword abilities with a parameter compile to what they stand
for: bushido, soulshift, afflict, ward (a trigger on an opponent's spell
or ability targeting it), echo (a per-object "came under your control"
flag), unearth (abilities activated from the graveyard), buyback (a
cast flag and decision, like kicker), outlast, flanking (a keyword
trigger with a new "blocked by" trigger), and toxic (poison with combat
damage). Keyword actions proliferate, explore, and amass; "Exile this
card from your graveyard" costs; channel-style hand abilities with
targets; "Activate only as a sorcery." printed. Batch 4 (500 of the
shortest remaining Pauper cards, 105 accepted, about $20) is the first
since slice 5 and its 382 unsupported reasons are the slice 11 list.
Corpus 6,599 cards: 4,587 Pauper (42.2%), 4,881 Modern (21.5%); 1,369
scenarios pass (16 new in scenarios/m5/mechanics.scn, the rest from
batch 4), 1 skipped; fuzz 0 panics, 0 unfinished; throughput 1% below
slice 8.

Status 2026-11-18, slice 11 (batch 4's reasons) done. A pool table of
static conditions (`CardPool::intern_condition`) serves conditional
"enters tapped unless ..." (`Replacement::EnterTappedUnless`), "can't
attack/block unless ..." (`AbilityDef::AttackUnless`, checked as
attackers and blockers are listed), and intervening "if" clauses
(`Condition::Static`), evaluated by `GameState::condition_now`; new
conditions: a player's life, what defending player controls, controlling
none, raid and morbid (tracked per turn), cards in hand. Triggers:
becomes tapped/untapped (a new watch bit, so the watch mask is 16 bits),
is dealt damage, deals damage to a creature/player/opponent, cast
triggers with any filter. Modal triggered abilities (the mode is chosen
as the ability goes on the stack, `Effect::Modes`) and "choose one or
both" (a third, synthesized mode whose second half sees its own
targets). Effects: switch power and toughness, a land from the hand onto
the battlefield, "doesn't untap during its controller's (next) untap
step", "target opponent or planeswalker", "enchanted creature" as a
recipient. Events no trigger can watch now skip trigger detection.
Corpus 6,863 cards: 4,850 Pauper (44.6%), 5,099 Modern (22.4%); 1,388
scenarios pass (19 new in scenarios/m5/slice11.scn), 1 skipped; fuzz 0
panics, 0 unfinished; throughput 1% below slice 8.

Status 2026-11-18, slice 12 (quoted abilities) done, with model-author
batch 5 (500 cards, 110 accepted, about $19). Granted abilities are
registered in the pool and added in layer 6 (`Modification::AddAbility`,
`Effect::GrantAbility`); while a permanent with such a static is on the
battlefield, or an effect granted one this turn, activation listing and
trigger detection look at every permanent's current abilities rather
than at definitions alone. The template author authors the quoted
ability on its own. Target filters: type disjunctions and lists
("artifact, enchantment, or land"), listed negations ("nonartifact,
nonblack"), "that was dealt damage this turn"; "target creature an
opponent controls" after any verb. Fuzz found a cast whose target stopped
being legal as the card left the hand (a power counting cards in hand):
such a cast is now undone (CR 726) and not offered again until the state
changes. Corpus 7,094 cards: 5,081 Pauper (46.7%), 5,309 Modern
(23.4%); 1,756 scenarios pass (8 new in scenarios/m5/granted.scn, the
rest with batch 5's cards), 1 skipped; fuzz 0 panics, 0 unfinished.
Throughput not measured: the machine was loaded by other work.

Status 2026-11-18, slice 13 done: convoke and improvise (creatures and
artifacts as extra payment sources, used after mana sources),
"at the beginning of the next turn's upkeep" delays, "If that creature
would die this turn, exile it instead" (`Replaces::Dies`, locked to the
target), Aura-granted restrictions ("Enchanted creature can't attack or
block."); the template author tries every matching rule rather than the
first. Corpus 7,306 cards: 5,291 Pauper (48.6%), 5,472 Modern (24.1%);
1,761 scenarios pass (5 new in scenarios/m5/slice13.scn), 1 skipped;
fuzz 0 panics, 0 unfinished. Throughput: slice 12 within 1% of slice 11;
slice 13 3% below slice 12, 5.6% below slice 8 (no new hot function in
the profile; a perf pass is due). The pass found casting and resolution
deep-copying card definitions; borrowing through a clone of the pool's
`Arc` brought throughput back to slice 8's level (+4.7%).

Status 2026-11-18, slice 14 (face-down permanents) done. A face-down
object's definition is one of two built-in face-down definitions (a
nameless colorless 2/2 creature, the second with ward {2} for disguise,
CR 708.2a) while its `card` stays the physical card, so every
characteristic lookup, copy effect, and zone change already does the
right thing; casting face down sets the spell's definition (as casting
an adventure's face does) and costs {3}; turning face up is a special
action at priority (`Choice::TurnFaceUp`, CR 116.2b) that restores the
card's definition, adds megamorph's counter, and emits a TurnedFaceUp
event for "When this creature is turned face up" triggers; manifest
turns the library's top card face down before it moves. A count of
face-down permanents keeps the check off the hot path. Corpus 7,374
cards: 5,359 Pauper (49.3%), 5,511 Modern (24.3%); 1,766 scenarios pass
(5 new in scenarios/m5/face-down.scn), 1 skipped; fuzz 0 panics, 0
unfinished; throughput within 1% of the perf pass.

Status 2026-11-18, slice 15 done, with model-author batch 6 (500 cards,
63 accepted; this list included cards blocked on keywords, about $17,
about $56 of the $100 so far). Digging through the library (`Effect::Dig`:
look at or reveal the top N, take one or all matching cards, the rest to
the bottom or the graveyard), crew (a "tap creatures with total power N"
cost; the engine chooses which), costs and effects that return or tap a
chosen permanent ("Return a land you control to its owner's hand"),
"this Vehicle" / "this Equipment" as the self noun. Corpus 7,569 cards:
5,554 Pauper (51.0%), 5,683 Modern (25.0%); 1,977 scenarios pass (6 new
in scenarios/m5/slice15.scn, the rest with batch 6's cards), 1 skipped;
fuzz 0 panics, 0 unfinished; throughput within 1% of the perf pass.

Status 2026-11-18, slice 16 done: named counter kinds (stun, with its
untap replacement; charge, oil, spore, time, and the rest; keyword
counters granting their keyword in layer 6) and "Remove a charge
counter from this artifact" costs; evoke (an alternative cost and a
built-in "sacrifice it if evoked" trigger, kept on the permanent in its
cast flags); bloodthirst (players dealt damage are tracked per turn);
adapt; connive. Corpus 7,641 cards: 5,625 Pauper (51.7%), 5,749 Modern
(25.3%); 1,985 scenarios pass (8 new in scenarios/m5/slice16.scn), 1
skipped; fuzz 0 panics, 0 unfinished; throughput within 1% of the perf
pass.

Status 2026-11-18, slice 11 (batch 4's reasons) done. A pool table of
static conditions (`CardPool::intern_condition`) serves conditional
"enters tapped unless ..." (`Replacement::EnterTappedUnless`), "can't
attack/block unless ..." (`AbilityDef::AttackUnless`, checked as
attackers and blockers are listed), and intervening "if" clauses
(`Condition::Static`), evaluated by `GameState::condition_now`; new
conditions: a player's life, what defending player controls, controlling
none, raid and morbid (tracked per turn), cards in hand. Triggers:
becomes tapped/untapped (a new watch bit, so the watch mask is 16 bits),
is dealt damage, deals damage to a creature/player/opponent, cast
triggers with any filter. Modal triggered abilities (the mode is chosen
as the ability goes on the stack, `Effect::Modes`) and "choose one or
both" (a third, synthesized mode whose second half sees its own
targets). Effects: switch power and toughness, a land from the hand onto
the battlefield, "doesn't untap during its controller's (next) untap
step", "target opponent or planeswalker", "enchanted creature" as a
recipient. Events no trigger can watch now skip trigger detection.
Corpus 6,863 cards: 4,850 Pauper (44.6%), 5,099 Modern (22.4%); 1,388
scenarios pass (19 new in scenarios/m5/slice11.scn), 1 skipped; fuzz 0
panics, 0 unfinished; throughput 1% below slice 8.

**M6: Arena parity (after M5)**
- Support the cards available on MTG Arena (Standard, Alchemy-free
  Historic and Timeless pools as Scryfall lists them), so any Arena deck
  can be played. The size of that pool and the share already supported
  are measured at the start of M6, and the accept line set from them.

**M7: Public benchmark site (after M4; not scheduled)**
- `antikythera-bench` (§9.5): LLM harness with cost and token logging, the
  puzzle track, rated games against the agent ladder, rating pipeline,
  leaderboard, and public read-only replays.
- A command-line prototype of the harness against the built-in decks
  can precede M4; its purpose is to measure cost per game and decisions
  per game, the main unknowns.
- Accept: at least five models rated on both tracks with published
  methodology; every rated game opens as a replay; a second run of the
  same model lands within the stated rating interval.

**M8: Formats and events (started 2026-11-24, alongside M5)**
- §9.6: deck validation, then matches, tournaments, deck building by
  agents, sealed, and booster draft.
- Done: deck validation (`antikythera-formats`, `aky deck-check`, `antikythera-cards
  legality`).
- Accept: a seeded 32-player Swiss with a top 8, best-of-three with
  sideboards, runs to a final standings table with baseline agents and
  reproduces from its seed; the same event structure runs a draft stage
  when a fully implemented set (or cube) is available.

## 12. Open questions

1. **Flat clone vs. structural sharing.** Decided for flat clone and
   confirmed by M1 measurement (2.8 µs per clone mid-game, under the
   5 µs target). Revisit only if M2's effect rows change the picture.
2. **Attack/block declaration as sets vs. incremental.** Sets are
   cleaner for RL masking; combinatorial on wide boards. Proposed hybrid
   in §4.7; validate with the fuzzer on token decks.
3. **Mana payment granularity.** Canonical plans by default; is the
   fine-grained mode needed for correct play in Pauper? Probably rarely.
4. **DSL surface syntax.** Resolved 2026-11-17 (M3 slice 1): block
   per card, one statement per line, effects as a controlled English of
   verb phrases whose sentence structure the printer reproduces (§6.2).
   Chosen over Forge-like `Field:Value` for reviewability and over
   free-form English because every construct must compile to a closed
   primitive set; the 138-card port and the round-trip gate validated it.
5. **Round-trip strictness.** Exact Oracle match may be unachievable for
   older or oddly templated cards. Measure the hit rate on Pauper before
   deciding the allowlist policy.
6. **Observation encoding ownership.** Engine-side default vs.
   Python-side only. Default engine-side (fast, consistent), with a raw
   escape hatch.
7. **Commander and multiplayer.** APNAP ordering (CR 101.4) and
   multiplayer SBAs are designed in but untested until a later milestone.
8. **Licence choice.** Resolved: MIT (2026-10-29).
9. **Review UI frontend stack.** Resolved: TypeScript + SolidJS
   (2026-10-30). Whether to render the board as DOM or canvas is decided
   when the M4 playback view is built.
10. **Review tool hosting.** Local-only in v1. If games are to be shared
   with people outside the machine, it becomes a deployed service and
   needs a decision on access control and on where game records live.
   The benchmark site (§9.5) makes it a public read-only service.
11. **Benchmark rating method.** How many mirrored pairs give a stable
   Elo given Magic's variance, and whether model-vs-model games are
   affordable or the ladder of built-in agents has to carry the rating.
   Needs the cost-per-game measurement from the M7 prototype.
12. **Benchmark auto-pass policy.** Which priority passes are taken
   without asking the model. Too few and games cost too much; too many
   and the benchmark makes decisions the model should have made (holding
   up an instant, responding on the stack).
13. **Licensing footing for the site.** Whether the Fan Content Policy
   covers a rules engine and a benchmark built on it (§10), whether the
   README notice should change, and whether a name containing "MTG" is
   acceptable. Decide whether to ask Wizards for written permission
   before launch.

## 13. Sources

Comprehensive Rules: https://magic.wizards.com/en/rules (txt effective
2026-09-25). Academy Ruins API: https://api.academyruins.com/docs.
Scryfall: https://scryfall.com/docs/api, /bulk-data, /rate-limits,
/cards, /layouts, /rulings. MTGJSON: https://mtgjson.com.
Fan Content Policy: https://company.wizards.com/en/legal/fancontentpolicy.

Forge: https://github.com/Card-Forge/forge and its Card-scripting-API
wiki. XMage: https://github.com/magefree/mage. phase:
https://github.com/phase-rs/phase. arcana:
https://github.com/levineuwirth/arcana. rustmage:
https://github.com/altf4/rustmage. MTG-Ichor:
https://github.com/lcmaier/MTG-Ichor. cantrip-rs:
https://github.com/cantrip-rs/cantrip-rs. Argentum Engine:
https://github.com/wingedsheep/argentum-engine. mage-bench:
https://github.com/GregorStocks/mage-bench. ChessBench (models for the
benchmark site, §9.5): https://chessbench.org, https://chessbench.ai.
MageZero:
https://github.com/WillWroble/MageZero. WotC on Arena's rules parser:
https://magic.wizards.com/en/news/mtg-arena/on-whiteboards-naps-and-living-breakthrough.

Papers: Cowling, Ward & Powley, "Ensemble Determinization in MCTS for
MTG", IEEE TCIAIG 2012. Cowling, Powley & Whitehouse, "Information Set
MCTS", IEEE TCIAIG 2012. Churchill, Biderman & Herrick, "Magic: The
Gathering is Turing Complete", arXiv 1904.09828. da Costa Cunha et al.,
"Causal RL for Complex Card Games: An MTG Benchmark", arXiv 2605.06066.
Licato, Fields & Hollis, "Code Generation for Collectible Card Games with
Complex APIs", FLAIRS-36 2023.

Tooling: PyO3 0.30.1 https://pyo3.rs; maturin 1.15.0; PettingZoo 1.27.0
https://pettingzoo.farama.org/api/aec/; Gymnasium 1.4.0; OpenSpiel 2.0.2
`spiel.h`; MCP spec 2026-07-28
https://modelcontextprotocol.io/specification/2026-07-28; rmcp 3.7.0
https://github.com/modelcontextprotocol/rust-sdk; Rust 1.99.1, edition
2024. Crates: slotmap 1.1, smallvec 1.16, rayon 1.12, postcard 1.1,
rkyv 0.8, proptest 1.12, cargo-fuzz 0.13, criterion 0.8, insta 1.49,
logos 0.16, chumsky 0.13.

Status 2026-11-18, slice 17 done: template mismatch fixes ("another
target" kept through formatting and graveyard targets, attaching to a
created token, kicker before keywords) and model-author batch 7 (49 of
500 accepted; batches pause at about $75 of the $100 as the yield
falls). Corpus 7,728 cards: 5,709 Pauper (52.5%), 5,822 Modern (25.6%);
2,149 scenarios pass, 1 skipped; fuzz 0 panics, 0 unfinished;
throughput within 1% of the perf pass.

Status 2026-11-18, slice 18 done: casting from exile. An object's
`AltCast` says how a spell was cast (from hand, for its madness or
foretell cost, free, by suspend) or what an exiled card waits for.
"You may cast it" asks mid-resolution; a yes queues the card, and the
cast begins as the resolution finishes, before anything else. Madness
replaces the discard; suspend and foretell are special actions at
priority; suspend's upkeep trigger, rebound's delayed trigger, and
cascade's cast trigger are built-in abilities of the pool. Corpus 7,802
cards: 5,782 Pauper (53.1%), 5,886 Modern (25.9%); 2,157 scenarios pass
(8 new in scenarios/m5/exile-cast.scn), 1 skipped; fuzz 0 panics, 0
unfinished; throughput 0.8% below slice 17 and 2% below the perf pass.

Status 2026-11-18, slice 19 done: energy (a player counter, "you get
{E}{E}", "Pay {E}" costs and payments) and filters with an alternative
(`ObjFilter::or`: either side matches whole, characteristics and state;
qualifiers printed once are shared by both sides). Corpus 7,874 cards:
5,853 Pauper (53.8%), 5,955 Modern (26.2%); 2,167 scenarios pass (10 new
in scenarios/m5/slice19.scn), 1 skipped; fuzz 0 panics, 0 unfinished;
throughput 0.7% below slice 18, about 2.5% below the perf pass (a perf
pass is due).

Status 2026-11-18, slice 20 done: entwine (the synthesized all-modes
mode costs the entwine cost on top), discover (cascade with a mana value
limit, else to hand), escape (cast from the graveyard, exiling the
oldest other cards; "escapes with" counters), exploit (a keyword
trigger; "when this exploits a creature" abilities are queued by it, so
a creature that exploits itself still triggers). The exile-cast lists
moved out of `GameState` into a box. Corpus 7,906 cards: 5,886 Pauper
(54.1%), 5,988 Modern (26.4%); 2,174 scenarios pass (7 new in
scenarios/m5/slice20.scn), 1 skipped; fuzz 0 panics, 0 unfinished;
throughput 0.5% above slice 19, 2.1% below the perf pass.

Status 2026-11-18, slice 21 done: delve (graveyard cards as payment
helpers, exiled when used), modular, cumulative upkeep, exert (an
attack trigger), "target spell that targets ...", groups of targets as
one subject ("up to two target creatures each get"), and comma lists of
alternatives in filters; model-author batch 8 (56 of 500; batches end at
about $93 of the $100). Corpus 8,025 cards: 6,005 Pauper (55.2%), 6,092
Modern (26.8%); 2,362 scenarios pass, 1 skipped; fuzz 0 panics, 0
unfinished; throughput 0.5% below slice 20, 2.4% below the perf pass.

Status 2026-11-18, card-authoring agents: with the API budget spent,
Claude Code subagents author cards. Each takes 40 skipped Pauper cards,
drafts in a private directory against a frozen release binary
(`MTG_CARDS_DIR=drafts:cards` reads card files at run time and skips
unparsable ones), keeps a card only if it gates `Match` and its
scenarios pass, and reports what was missing for the rest. Those
reports drive engine fixes, after which the unsupported cards are
retried: new batches accept about 10%, retries about 45%. Four waves:
the corpus is 8,229 cards, 57.0% of Pauper; scenarios written by agents
are in scenarios/agents/.

Status 2026-11-18, later: feature agents in their own worktrees add
whole features (core, DSL, render, cards, scenarios) that are merged
into main: bite ("deals damage equal to its power to"), blocking
requirements and allowances (lure, must be blocked, blocks if able,
blocking several attackers with divided damage), and choices made as a
permanent enters or an effect resolves (chosen-color mana, "of your
choice" effects). Smaller additions: conditional and target-dependent
self cost reductions, "that much", activation limits, leaves-the-
battlefield / attacks-or-blocks / second-card-drawn triggers, main-phase
steps, "If <condition>, ..." clauses, and fixes the agents found ("that
creature" in spells, tapped-land conditions, "if you do" after a
mandatory action, enchanted-creature triggers). A per-player mana source
cache brought throughput back to the last perf pass (5.4% fewer cycles
per game). Corpus 8,431 cards: 58.7% of Pauper, 28.1% of Modern; 2,908
scenarios pass; fuzz 0 panics, 0 unfinished.

Status 2026-11-18, night: a census of the uncovered Pauper backlog
(bucketed by missing feature, with "sole blocker" counts) showed a flat
tail: about 180 cards were already expressible, and no feature unlocks
more than about 50 cards. Work since has been parallel feature agents in
worktrees, each taking two to four census buckets: conditions and
activation restrictions, same-name references, "instead" upgrades and
kicker counters, counter kinds and predefined tokens, cycling / cast /
batch enter triggers, boast / exhaust / power-up and named modes, and
self-reference wording (legendary short names, clause lists). Card agents
wrote the census's expressible cards (136 of 180 accepted). The engine
fixes from their reports: a spell's "each other creature" excludes its
targets, "if you do" after a failed condition, a sacrificed Equipment
still finds its creature, "exile then return it", and target-dependent
cost increases. A merge that scanned the battlefield on every step was
gated on a battlefield count (`turn_static_sources`); per-game
instructions are back below the pre-merge level. Pauper coverage 65.2%;
3,546 scenarios pass; fuzz clean.

Status 2026-11-19, early morning: two more waves of feature agents
(attack/block counts and conditional restrictions, Aura and Equipment
mechanics, optional actions and "this way" results, counterspell variants
and library placement, delayed and reflexive triggers with scaled counts,
ninjutsu / scavenge / dash / embalm / eternalize / backup / offspring /
bargain / saddle, automatic payment through activated mana abilities,
compound triggers, filter status words, spent-mana riders). Each merge was
checked for per-game cost by instruction count on a fixed seed: two
regressions (a per-step battlefield scan, per-set combat rule checks) were
found by bisecting merges and gated on battlefield counts
(`turn_static_sources`, `attack_rule_sources`); the engine ends level
with before the waves. Fuzz found one bug (free casts ignored additional
costs). Corpus 9,667 cards: 69.5% of Pauper, 32.4% of Modern; 3,900
scenarios pass.

Status 2026-11-19, later: two more waves of feature agents (graveyard
counts and deaths this turn, other players' step triggers and untap
restrictions, choose-a-source prevention and redirection, amounts from
characteristics and damage dealt, Equipment variants and animation,
impulse draw and library digs, removal variants and alternative costs,
heroic / valiant and counter filters; then dice / coins / votes, type and
colour changes, turn-history and cast-from conditions, triggered mana
abilities and storage lands, a choice of additional costs and multi-tap /
graveyard-exile costs, player-relative targets and punishers). Random
outcomes use the seeded game RNG; `determinize` reseeds it so search can't
see future rolls. Per-game cost by instruction count rose about 1.8% over
the fourteen merges. Corpus 10,109 cards: 75.1% of Pauper, 34.5% of
Modern; 4,367 scenarios pass.

Status 2026-11-19, evening: two final waves (scaled P/T and CDAs,
graveyard-zone triggers and library moves, combat triggers and
restrictions, snow mana and "until this leaves" exile, clash and
non-mana keyword costs, monarch / initiative / dungeons / the Ring /
speed / day-night, Role and Spawn tokens, optional and "then if"
follow-ups; then bestow and splice, cost reductions and multi-target
damage, revealed-hand knowledge kept through determinization, counters on
groups and sacrifice triggers, ability loss / protection / Slivers, and a
sweep of one-off phrasings including cast triggers, strive and
"Otherwise"). Fuzzing found two mid-event snapshot gaps (a mana-boost
color choice inside any payment; a legendary token meeting the legend
rule), both fixed with regression tests. Per-game cost rose about 2.6%
over the two waves. Corpus 10,711 cards: 80.6% of Pauper, 36.7% of
Modern; 4,982 scenarios pass.

Status 2026-11-20, overnight: three more waves of feature agents (small
keyword mechanics, overload / goad / conspire / banding / learn, mass and
per-player effects, reveal-and-branch, historic / devotion / same-name,
trigger variants, battles / Rooms / station, mana riders and blocking
allowances; then afterlife / extort / riot / living weapon / monstrosity /
jump-start / retrace / surge / spectacle / ingest / reinforce, counter
costs and kicker targets, library and hand effects with skip steps,
damage riders and excess damage, decayed / phasing / umbra armor / blight
/ cipher / manifest dread, a second one-offs sweep with {X} in activated
abilities; then casualty / teamwork / warp / ripple and "if you don't" /
turn-long delayed triggers). The keyword set grew past 64 bits
(`KeywordSet([u64; 2])`, `Characteristics` 80 bytes), `CastInfo` grew to
32 bits after two flags shared a bit, and three object marks were packed
into one byte to keep `GameObject` at 136. Per-game cost by instruction
count rose about 2% over the three waves. Corpus 11,347 cards: 86.3% of
Pauper, 38.9% of Modern; 5,578 scenarios pass.

Then a last small wave (encore / awaken / enlist / detain / storm /
replicate / assist / dredge; turning permanents face up or down and
looking at face-down creatures; entered-this-turn conditions, "that
player may pay", second-spell cost reductions). Corpus 11,423 cards:
87.0% of Pauper, 31.0% of Standard, 39.1% of Modern; 5,665 scenarios
pass; per-game cost flat.

Status 2026-11-20, later: the first wave under the efficiency review
(M5 above). The template author, run over Standard and Modern for the
first time, wrote 1,452 cards with no model. Eight feature agents then
ran with a partition of primitives: sagas / classes / cases; the prepare
layout and modal double-faced cards; plot / sneak / spree / gift /
freerunning; earthbend / waterbend / firebending / double; max speed /
station levels / empower Jace / behold / vivid / mobilize / repartee /
mayhem; converge / collect evidence / rooms / manifest dread / suspect /
blight / craft, with an optional additional cost; graft / vanishing /
multikicker / sunburst / transmute / daybound / disturb / soulbond; and a
catch-up of the template author to the card language, which wrote about
1,100 more cards. The seven feature branches added 498 cards. Merging
found three places where two branches had taken the same free bit (an
object mark, and `CastInfo` flags twice); a test now fails if two
`CastInfo` flags overlap. One primitive was still built twice: behold's
"you may behold" and the optional additional cost for collect evidence
and blight are separate paths. Open from the agents' reports: template
cards written before the catch-up may read "it" as the source where the
text means another object (the gate cannot tell); several new mechanics
have the engine choose where the player should. Per-game throughput fell
about 2.8% (mono-red mirror, pinned best of five). Coverage: 88.9% of
Pauper, 46.6% of Standard, 52.5% of Modern; gate 14,479 match; 6,010
scenarios pass.

Status 2026-11-20, evening: card agents and a second feature wave. A
matched trial of 40 uncovered Standard cards had an Opus card agent
accept 18 for 192k tokens and a Sonnet agent 11 for 200k; with Opus at
twice the price per token the cost per accepted card is about equal, so
all agents stay on Opus. Twenty batches of 40 Standard cards accepted
214 (about 27%, 18k tokens per accepted card); their `unsupported`
reasons chose the second wave's features: "triggers only once each
turn" (34 cards), back-references to a group ("those creatures",
"them"; 11), copying spells, tokens with exceptions, and abilities (56),
and two agents on renderer wording near-misses (76). The template author
then wrote 28 more. Agents also found forms that pass the gate with the
wrong meaning: `it` in a spell bound to the spell and not its target, a
modal spell compiled as a spell with one effect, a lost target on Fiery
Justice, chosen-type mana restrictions that never matched, and spell
copies of buyback or Adventure spells leaving the stack to hand or
exile. All are fixed. Two accepted cards broke the format/parse round
trip, which was not run before their commit; the whole test suite is now
run before every card commit. Open: a count in an ability granted to
another permanent reads the wrong card (Galuf's Final Act, Food Fight);
X in a permanent's enters trigger is 0 (Morlun is held back for it); a
scenario cannot choose a mode for a triggered or activated ability.
Coverage: 89.1% of Pauper, 53.7% of Standard, 54.5% of Modern; gate
14,926 match; 6,751 scenarios pass; random-deck fuzz clean over 30,000
games. The bench was not run.

Status 2026-11-21: the third wave. Ten more card batches accepted 112 of
400 Standard cards (28%), their scenarios now checking amounts and
targets. Seven feature agents, partitioned: land entry conditions,
additional land plays, opening-hand cards, hexproof from, and
player-level statics (84 cards); job select / harmonize / endure /
web-slinging / forage / impending (42); recruit / increment / storied /
airbend / fathomless descent / paradigm / cloak / pawprint modes (42);
commit a crime, finality counters, additional combat phases, extra
turns, counter-placement and damage-batch triggers, "the second time
this ability has resolved" (81); effects on the top of a library,
playing from it, discard-then-draw, granted flashback (117); renderer
wording near-misses (123); and the open bug list from the second wave.
Bugs fixed that changed cards already accepted: counts in granted
abilities read the granting card; X in a permanent's enters trigger is
the spell's X (Gadwick, Spiteful Banditry, Ajani's Anguish, and Dune
Drifter had run with 0); modal activated abilities always took the first
mode; graveyard abilities never paid a "sacrifice a ..." cost; "with
mana value X" on a group restricted nothing; a mode number above 7 was
truncated; an optional counter removal fired "when you do" with no
counter; greatest-mana-value and devotion counts read 0 in statics.
Scenarios can now choose the mode of a triggered or activated ability.
Merging found one more shared bit (two branches' `DefFlags`) and one
primitive built twice ("its mana value"; one version kept). Open: a
declined "up to N" target skips every later target
(`scenarios/m5/declined-up-to.scn`, skipped); a choose-two pair whose
modes share a target is not offered with one creature (Brigid's
Command); finality's exile is not offered as a replacement choice;
automatic payment may let a mana ability with a blight, evidence, or
behold cost through unpaid (unchecked); many counts still read 0 in a
static ability while the gate matches. Per-game throughput fell 4.0%
this wave (mono-red mirror, pinned best of five: 3,678 to 3,531
games/s). Coverage: 89.6% of Pauper, 60.3% of Standard, 57.1% of Modern;
gate 15,519 match; 7,556 scenarios pass; random-deck fuzz clean.

Status 2026-11-21, later: the fourth wave. Open issues now live in
`KNOWN-ISSUES.md` (wrong behaviour in accepted cards; forms that pass
the gate with the wrong meaning; missing features by cards reported),
which agents read, prune, and extend. Ten card batches accepted 96 of
400 (24%, down from 28%: the misses share few reasons now). Six feature
agents: the open bugs (declined "up to N" targets keep a slot; `it`
after a target in a trigger means the target, which corrected six
accepted cards; several wrong-meaning forms are compile errors now);
batched and new triggers, "triggers an additional time", tapped and
attacking (74 cards); replacement effects, "spell or permanent"
targets, end the turn, exchange control (54); "until your next turn"
and "for as long as" durations, free casts as an effect, keywords given
to spells (47); counts, joined conditions, and non-mana costs (80);
wording (36). The fuzz, run with a debug build for the first time,
found five older faults the release fuzz had not: a stale cache on a
draw-count static and on a token in a graveyard, phasing and unbestow
not recounting the board's sources, and a missing snapshot before a
spell copies a legendary creature. Debug builds now fail by name if the
layer pass is re-entered (the cause of two stack overflows). Per-game
throughput fell about 2% (3,615 to 3,560 games/s). Coverage: 89.8% of
Pauper, 65.6% of Standard, 58.8% of Modern; gate 15,915 match; 8,209
scenarios pass; fuzz clean in release and debug builds.

Status 2026-11-22: the fifth wave. Twelve card batches accepted 116 of
480: 32% of fresh Standard cards, 17% of Pauper cards (Pauper's tail had
not been through card agents before). Eight feature agents, each given
the still-uncovered cards whose earlier report named its area: missing
keywords and layouts (fading, annihilator, rampage, battle cry,
training, melee, dethrone, myriad, For Mirrodin!, level up, prototype,
blitz, forecast, split second, recover, escalate, prowl, miracle,
emerge; 140 cards); counts, conditions, and statics (71); wording (67);
named legendary tokens, X/X tokens, token copies with a count, giving
control to an opponent (47); modal heads, the Sieges, searching library
and/or graveyard (43); triggers, kept mana, other permanents entering
with counters (38); cards exiled with a permanent, cards you own in
exile, any permanent becoming a copy for a duration (23); and the open
bugs (14). The bug agent found that mass removal moved permanents one at
a time (a Wrath with three creatures gave a death-counting trigger two),
that mana value was ignored when choosing cards outside the battlefield,
and that a player gaining shroud or hexproof gained nothing; all fixed,
with "one or more" triggers now grouped by effect and "triggers an
additional time" looking back. Fixed on main: a static's condition on
power that gates an ability read the power before pump effects (a second
layer pass, taken only when such a condition is on the battlefield);
"put a stun counter on each of them" after a tap put none. A ward cost
that is a sacrifice was never enforced and is a compile error now (two
cards removed). The fuzz found emerge offering a cast it could not pay
for; the fuzz script had been hiding panicking runs behind a line limit.
Per-game throughput fell 3.4% (3,498 to 3,379 games/s), about 12% over
five waves, still not bisected. Coverage: 91.0% of Pauper, 70.7% of
Standard, 61.1% of Modern; gate 16,471 match; 9,087 scenarios pass; fuzz
clean in release and debug builds.

Status 2026-11-22: the sixth wave. Before it, binaries built at each
wave boundary put the throughput drop at 7.5% over five waves (about 2%
a wave, not the 12% the per-wave figures summed to), spread across the
hot paths with no single cause; a feature agent given only that
recovered it by profiling (a flag for cards with no alternative cast, a
slot-indexed characteristics cache, walking only the set keyword bits,
cheaper clones), with identical game outcomes on every seed compared.
Measured at the end with nothing else running: 3,770 games/s before the
first wave, 3,488 after the fifth, 3,685 now. Start-up had doubled
because sorting the parsed corpus moved whole cards; it sorts positions
now. Twelve card batches accepted 124 of 480: 34% of fresh Standard
cards, 14.5% of Pauper cards. Nine other feature agents: template drafts
that failed to parse (filter phrases rewritten into the card language,
filters comparing a characteristic with a count; 130 cards); keywords
(devour, amplify, tribute, haunt, reconfigure, cleave, champion, sweep,
grandeur, parley, voting, read ahead; 76); wording (49); counts and
statics (kicker with a non-mana cost, "Otherwise" after a conditional
static, damage assigned by toughness; 40); tokens, copies, and counters
(processors, "you may cast the copy", an X/X token's size as a copiable
value; 39); triggers and replacements (life loss as a replaceable
event; 38); layouts (aftermath, fuse, flip, meld; 34; mutate not
built); player choices (Curses, "choose one or more" heads, card names;
33); and the open bugs (12 cards, ward with a sacrifice cost, four
scenario-runner gaps). The bug agent found that "that creature" after a
target in an enters, attack, or cast trigger meant the source: about 28
accepted cards did the wrong thing and are right now without a file
change. Also fixed in accepted cards: a discard in the cost of a
graveyard ability was never paid; a card with no mana cost could be
cast from the hand for nothing; an edict ignored "other than enchanted
creature"; a delayed "return those cards" returned nothing. The template
author then wrote 24 cards (seven it offered were left out as wrong or
untestable). Coverage: 92.5% of Pauper, 74.7% of Standard, 63.6% of
Modern; gate 17,070 match; 10,120 scenarios pass; fuzz clean in release
and debug builds. Pauper needs 273 more cards for 95%; its card batches
yield less each wave (17%, then 14.5%), so the features its reports name
matter more than further batches.

Status 2026-11-22, later: the seventh wave, run to a cheaper procedure
after a review of the sixth (list and prompt generators in
`scripts/coverage/`, batch lists screened, six feature agents with a
30-card floor, agents keeping notes files and leaving shared files
alone, branches merged in turn and verified once, no Pauper card
batches). Agents used about 3.95M tokens against 7.4M for the sixth
wave. Four Standard card batches accepted 50 of 138; two ran on Opus
(26 of 70, 415k tokens) and two on Sonnet (24 of 68, 374k), so card
batches run on Sonnet from here. Six feature agents: the template author
and its phrases (118 cards; every wrong-meaning form then listed is
bound or rejected, and the author skips what had to be dropped by
hand); zones (112); mana (40; restricted mana kept per unit in the
pool, riders, mana-spent counts); counters and costs (40; 38 counter
kinds, tiered, pitch costs); transform (33); and rules text (66;
commander text in a game with no commanders, abilities any player may
activate, pack tactics). The template author then wrote 17 cards, all
accepted. Fixed in accepted cards: a dies trigger dealing "damage equal
to its power" dealt none; Loyal Cathar's return did not follow an exile;
a delayed trigger made by a copy. The fuzz afterwards found four older
engine bugs, each fixed with a scenario: an X cost counting the mana of
a source it also taps (Treasure Vault); "when enchanted creature leaves
the battlefield" firing for every creature, which beside a sacrifice
outlet never ended and held the fuzz for an hour and a half; evoke,
dash, warp, impending, sneak, and web-slinging offered without the
taxes the payment charged; and the legend rule arising from "becomes a
copy" with no snapshot. Since then a turn in which 1,000 spells and
abilities resolve is a draw (CR 104.4b; a loop a player could leave
draws too, the engine having no shortcuts), the baseline agents stop any
one ability at 50 activations a turn, and the fuzz scripts kill and
report a run that outlasts its limit. A debug `cargo test` overflowed
the test-thread stack loading the corpus; `.cargo/config.toml` gives it
16 MB. Coverage: 93.2% of Pauper, 76.8% of Standard, 65.5% of Modern;
gate 17,535 match; 10,858 scenarios pass; fuzz clean in release and
debug builds; 3,660 games/s (3,724 for the pre-first-wave binary in the
same run). Pauper needs 197 more cards for 95%.

Status 2026-11-23: the eighth wave, and Pauper at 95% (10,337 of
10,881 cards), the first M5 coverage target, with the acceptance bar
unchanged. Every agent worked its Pauper lines first. Eight feature
agents on Opus (about 3.6M tokens): graveyard and exile (69 cards;
graveyard casts, linked chosen exile, "can't be the targets" for cards
in graveyards); the template author (49); wording near-misses and wrong
bindings from earlier reports (42, 31 of them Pauper); transform and
mana (42; restricted mana by ability kind and spell property, Cavern of
Souls, mana abilities from the hand); counters and costs (37;
reveal-from-hand costs, {Q}, "remove X counters"); library (23; dig
splits, hand reveals); rules text (21); triggers (18). Eight Sonnet
card batches over the 253 Pauper cards no batch had tried accepted 59
(23%, against the 14.5% that stopped Pauper batches two waves ago:
those were retries of hard cards, these were fresh), and two more
retried 72 of their misses after the merges for 7. The template author
then wrote 12. About 5.3M agent tokens in all. Fixed in accepted cards:
an unearthed creature that left the battlefield was not exiled; an
emblem's triggered abilities never triggered; "a card of that color"
in a hand reveal matched nothing; a mana-value filter in a mana
restriction was ignored; a kicker check in a cast trigger read the
wrong spell; and a filter `named "X"` stood for no card when X was
compiled later, so Power Plant Worker's bonus never came (the pool now
reserves the later card's slot). Two branches built "Exile this card
from your hand" as a cost; they share one field. The fuzz found two
more faults, both fixed with scenarios: a face cast from exile did not
record where it was cast from, so restricted mana was offered and then
refused; and a static whose subject depends on being tapped (Saryth,
the Viper's Fang) was not re-read when a permanent tapped. Coverage:
95.0% of Pauper, 77.8% of Standard, 66.9% of Modern; gate 17,909 match;
11,521 scenarios pass in release and debug builds; fuzz clean in both;
3,661 games/s (3,778 for the pre-first-wave binary in the same run).
Standard is the next target: no Standard card is left untried, so it
moves by features and by retries of the cards its reports name.

Status 2026-11-23, later: the ninth wave, the first aimed at Standard.
No Standard card was left untried, so ten Sonnet batches retried 360
cards with old reports, each with its report as a hint: 22 accepted
(6%) for about 1.8M tokens. That does not pay and is recorded so in the
procedure; what is left in Standard needs a rule of its own per card or
small group. Six feature agents on Opus (about 3.0M tokens): the
template author (166 cards, almost all Modern: activated costs the
language had and the author skipped, `exert:` with targets, flickers);
zones (52; reveal lands, counted searches, partial hand reveals,
opening-hand reveals); triggers (40; "until end of combat", "the damage
prevented this way"); mana and costs (35; attack and block taxes,
Doubling Season, storage lands); rules text (35; changing a target,
"any player may", "becomes blocked"); wording (30). The template author
then wrote 6. The wording, zones, triggers and template agents were
also given the wrong-meaning forms in KNOWN-ISSUES.md: the seventh
wave's list is gone and most of the eighth's, each bound correctly or
made a compile error. Fixed in accepted cards: "token" was ignored in a
static's condition (Druid of the Spade had its bonus with no token); a
delayed trigger about a player did nothing; a mana ability removing X
counters took X as 0; a prevention's follow-up saw the whole damage;
"Cycling—Sacrifice a land" sacrificed nothing. Two pairs of branches
built the same form again (a no-duration grant; a counted search) and
were joined by hand. The fuzz was clean at the first run. Coverage:
95.3% of Pauper, 79.4% of Standard (4,099 of 5,164), 68.5% of Modern;
gate 18,288 match; 12,074 scenarios pass in release and debug builds;
3,598 games/s against 3,791 for the pre-first-wave binary in the same
run, 5% lower (3% after the eighth wave): due a profiling pass.

Status 2026-11-23, last of the usage period: the tenth wave, a small
one. A keyword census of the 1,065 uncovered Standard cards' latest
reports named conditions and counts, renderer near-misses, and
permissions to cast or play as the largest groups; three Opus agents
took those (counts and conditions 21 cards; permissions 9, Omniscience
among them; wording 7, with five more wrong-meaning forms bound
correctly, Through the Breach's among them), and three narrower ones
followed, one feature each: a granted ability that names the Equipment
granting it (9; Blazing Torch), ward with any cost (7; Emrakul, the
Exigent Doom), and choices about other players (13; Vines of Vastwood,
the Flagbearer rule, "controlled by the same player"). About 250k
tokens an agent, 2.0M in all with the profiling agent. That agent found
that waves seven to nine had added no instructions (callgrind counts
flat since before the first wave): the 5% loss was cache misses and
branch mispredicts from hot functions carrying more rarely used code.
It cut allocations and instructions on the paths every game runs (17%
fewer on the mono-red mirror), and the mirror is now 4,216 games/s
against 3,812 for the pre-first-wave binary in the same run. The fuzz
found three older faults, fixed with scenarios: a spree spell cast free
was offered with no mode payable; an Aura that enchants only a tapped
creature stayed on after it untapped; a Saga whose last chapter was
removed for want of a target was sacrificed without the state-based
check being marked. Coverage: 95.5% of Pauper, 80.2% of Standard
(4,142 of 5,164), 68.8% of Modern; gate 18,354 match; 12,223 scenarios
pass in release and debug builds; fuzz clean in both. Afterwards, with
what was left of the period: one more narrow agent (conditions on a
spell's X, "proliferate X times"; 8 cards) and a fix for two copies of
a granted triggered ability, which triggered once (two Snake Umbras):
Standard 4,143, gate 18,362, 12,247 scenarios, fuzz clean.

Status 2026-11-23, after a usage reset: two refactorings, then the
eleventh wave. A review of the code named the cost of ten waves of
narrow additions: each feature written in six places, families of
near-duplicate variants, twelve hand-rolled ways to offer a cast, and
caches invalidated by hand. Two no-behaviour-change agents took the
first steps. One gave every way of casting a single cost function for
offer and payment and a single way to begin a cast
(`engine/casting/ways.rs`, `engine/cast_way.rs`), finding about ten
casts that were offered and could not be paid. The other replaced the
per-event "this turn" conditions with one tally (`StaticCondition` 133
to 96 variants, `TurnLog` 25 fields to 3), with no card file changed.
The per-wave fuzz plays ten deck pairs, about 3% of the corpus, which
is why every wave met old faults; a sweep of 400 pairs on the debug
build found faults in 23, all fixed (stale caches, state-based checks
not marked, mid-event questions with no snapshot), and random decks no
longer draw the engine's internal definitions. The sweep is now part of
every wave's verification. Then fourteen narrow Opus agents, one
feature each with its cards named (about 4.5M tokens; 5.4M with the
refactorings): the template author (133 cards, and its regexes compiled
once: a three-format run in under a minute, from twenty), rule statics
(33), redirection and prevention (29), piles and named choices (22),
search variants (20), player groups (20), legend wording (16), copy
exceptions (16), hideaway and companion (14), battles (11), ability
grants (9), zone grants (9), face-down exile (8), "if you cast it"
(7). Two branches built overlapping forms once (hiding an exiled card)
and one was sent back to unify them. Coverage: 95.6% of Pauper, 81.8%
of Standard (4,224 of 5,164), 70.3% of Modern; gate 18,707 match;
12,852 scenarios pass in release and debug builds; fuzz and sweep
clean; 3,926 games/s (3,817 for the pre-first-wave binary in the same
run; 4,250 before this period: due another profiling pass).

Status 2026-11-24, the twelfth wave: seventeen Opus agents from a
verified main (about 5.5M tokens). Fourteen built one feature each
from what the eleventh wave's branches had left, with their cards
named: the template author (55 cards), wording near-misses (21), hand
conditions (17), copies of cards that aren't permanents (16), piles
and card names (16), search leftovers (15), bans and cost changes on
activated abilities (14), prevention follow-ups (14), the top of the
library as state (14), any-mana riders on play permissions (11),
grants outside the battlefield (11), per-player choices (11),
Equipment follow-ups (8), face-down exile (7), compleated (2). A
bug-fix agent took the open faults in accepted cards (a granted static
not applied, "can't attack alone" offered, evoke timing, a mana-source
choice that made payable casts unpayable, and others; two entries
turned out to be the rules). A profiling agent measured the previous
period merge by merge and took back 8.2% of a mirror game's
instructions and 36% of a random-deck game's: one linked exile had
made every action snapshot the whole state. Seven of the last eight
merges conflicted, each in a few lines; two branches took the same
`DefFlags` bit, of which one is now free. The sweep after the merges
failed in 12 of 400 pairs, from five faults: two were the wave's own
(the perf branch's battlefield view against the library-top cache key;
a granted static that reads tapped state), three were old and met by
new decks (an attack tax payable only with the attacker's own mana,
harmonize's tapped creature counted as mana, a destruction replaced by
umbra armor not counted as an action). After the fixes the release and
debug fuzz are clean and the sweep is clean in 399 pairs; the last is
one 94-turn game that the debug build does not finish in five minutes
and the release build plays in a second (which debug check is slow is
not found). Coverage: 95.8% of Pauper, 82.6% of Standard (4,267 of
5,164), 71.3% of Modern (16,197 of 22,718); 19,327 card files, gate
18,938 match; 13,339 scenarios pass in release and debug builds; 4,159
games/s on the mono-red mirror (3,921 at the wave's start, 4,265 at
the earlier peak), random decks 613 a core from 529.

Status 2026-11-25, the thirteenth wave: twenty Opus agents from a
partition made by reading the notes on all 892 uncovered Standard
cards, so every list was Standard first. Before launch `DefFlags`
became a u64 and `GameObject::marks` a u16 (`skip_untap` folded into
it, so the object stays 136 bytes) and each agent was given its own
bits; fourteen agents started at once and six as disk space freed (a
build tree is 8 to 10 GB). 467 cards by the gate (484 card files
with tokens; the agents' own counts overlap): the template author 133 (flavor
words before a dash, and an index of accepted cards' lines that writes
any card printing the same line, 17 of them Standard), wording 38,
put and return 29, counts 28, spell grants 25, set mechanics 25,
crossover-set mechanics 24, costs and mana 22, turn tallies 20,
conditions on "it" 20, relative filters 20, dig variants 19, copies
and becomes 16, transform and phases 16, players 15, casting from
exile 12, triggers 10, linked exile 6, graveyard permissions 6, and a
bug-fix agent 3 cards and thirteen faults. Most agents left more than
half their list: what remains in Standard needs a rule a card. Two
pairs of agents built the same thing ("three times that many tokens";
"no maximum hand size for the rest of the game") and two cards were
written twice. A debug-only panic from before the wave (a regeneration
shield spent on an indestructible creature) failed every agent's debug
test run and was fixed twice; the lead's test runs had been release
only and now include a debug run. Sixteen of twenty merges conflicted,
all keep-both except the last two (21 and 6 hunks); a word-level
three-way merge resolves SYNTAX.md's long table lines. The first
verification found two faults, both old: a legend that the legend rule
and another state-based action remove at once was moved twice, and a
"tap another artifact" cost was offered with the artifact whose
activated mana ability the cost's mana needed. After the fixes:
release and debug tests, 14,234 scenarios in both builds, both fuzzes
and all 400 sweep pairs are clean. Coverage: 96.0% of Pauper (10,441
of 10,881), 89.2% of Standard (4,608 of 5,164), 73.3% of Modern
(16,660 of 22,718); 19,811 card files, gate 19,405 match. Throughput
fell: 3,967 games/s on the mono-red mirror against 4,148 at the wave's
start, and about 15% a decision on random decks; not profiled.

Status 2026-11-25, the fourteenth wave: seventeen Opus agents, each
given one group of the thirteenth wave's "left" list in
KNOWN-ISSUES.md as its card list, plus a profiling agent and a bug-fix
agent. 282 cards by the gate (286 card files): the template author 83
(its line index now swaps colors, types, subtypes, keywords and
counter kinds one to one), event triggers 32, mana 21, targets and
filters 19, wording 18, players and turns 18, counts and tallies 16,
attack and delayed triggers 16, digs 15, put and other effects 13,
casting from exile and graveyards 12, linked exile 12, conditions 11,
copies and names 11, costs 7, bugs 1. The profiling agent measured the
thirteenth wave merge by merge in instructions per game: it had cost
the mirror 2.5%, two merges most of it (a red-mana loop at every step
end, a characteristics bump on every first damage), and random decks
far more through checks that were on for every game because a pool
flag is set by any card in the corpus; after its changes the mirror
runs 2.0% fewer instructions than after the thirteenth wave (0.5% more
than before it) and random:3 v random:4 29.7% fewer. The bug-fix agent
collapsed the two duplicates the thirteenth wave left and made the
compiler refuse the wrong-meaning forms it had recorded. Three merges
needed more than keep-both: a mana rider giving a spell haste, which
one branch built while another made the compiler refuse it; "those
creatures" in a delayed trigger, given two meanings by two branches;
and a card on the removed duplicate spelling. Three cards were written
by two agents (my assignment lists overlapped). The verification after
the merges was clean at the first run: release and debug tests, 14,788
scenarios in both builds, both fuzzes, all 400 sweep pairs. Coverage:
96.1% of Pauper (10,456 of 10,881), 91.8% of Standard (4,742 of
5,164), 74.6% of Modern (16,938 of 22,718); 20,097 card files, gate
19,687 match. Throughput: 4,037 games/s on the mono-red mirror (3,985
after the thirteenth wave, 4,158 before it); random decks 680 a core.

Status 2026-11-25, the fifteenth wave: card batches again, on cards no
agent had tried. Modern had 5,770 uncovered cards and reports for 513
of them, so 32 Sonnet agents took about 1,230 never-tried cards (127
Pauper and Standard, the rest Modern) against frozen binaries: 385
accepted (31%; the Pauper and Standard leftovers 14 of 127, the Modern
batches 10 to 19 of 40), at roughly a third of a feature agent's cost
a card. Six were held back at integration (three gate mismatches,
three format round trips) and fixed by a wording agent. A fifth of the
cards tried were wording near-misses (the language says the card, the
renderer prints it slightly wrong) and thirty lines reported a form
that gates Match and does the wrong thing, so a second phase ran
while the last batches finished: five Opus wording agents on the
near-miss lines (143 cards, 114 left), a bug-fix agent on the
wrong-meaning lines (thirteen faults: shield counters did nothing, "as
long as defending player controls" never held, a granted attack
restriction was not enforced, pronouns after puts and attack
triggers), the template author (62 cards after seven the batches had
also written; its line index now checks every candidate statement),
and a profiling agent (the fourteenth wave had cost the mirror 1.3%,
most of it one per-target check; 1.7% fewer instructions on the mirror
and 6.0% on frozen random decks, snapshots halved again). The wording
agents fixed a dozen more engine faults on the way (a kicker's X never
asked, a second "costs less if" line dropped, a block rule compared
with an unfilled count). The sweep after the merges failed in two
pairs, both old: a life condition inside "and" did not refresh the
characteristics cache, and a spree spell's mode list judged plain mana
sources only and then offered every mode. After the fixes: release
and debug tests, 16,008 scenarios in both builds, both fuzzes and all
400 sweep pairs are clean. Coverage: 96.3% of Pauper (10,476 of
10,881), 92.0% of Standard (4,752 of 5,164), 77.1% of Modern (17,524
of 22,718); 20,720 card files, gate 20,282 match. Throughput: 4,120
games/s on the mono-red mirror (4,046 at the wave's start).

Status 2026-11-25, the sixteenth wave: card batches and feature
agents together. 32 Sonnet agents took 1,280 more never-tried Modern
cards: 400 accepted (31%, 6 to 18 a batch); four were held back at
integration (two wrong meanings, two format round trips), one of them
fixed and added later. Eight Opus agents worked from the fifteenth
wave's missing-rule list: trigger events (keyword actions, damage by
a filtered source, becoming a target, attacks on you; 61 cards),
player effects ("your life total becomes N", "you win the game",
graveyard locks, cast bans; 42), conditions and tallies (the Theros
Gods' "isn't a creature", life lost with an amount; 36), targets and
filters (31), costs (21), counts (13), the template author (99
written, 91 after eight the batches also wrote; it now recombines one
accepted line's trigger with another's effect), and a profiling agent
(four changes, 5.1% fewer instructions per decision on frozen random
decks, the mirror flat). Four wording agents took 177 near-miss lines
from the first 23 batches and added 111 cards; a bug-fix agent took
the wrong-meaning lines (17 faults fixed, five forms now refused by
the compiler). The wording and bug-fix agents found a dozen engine
faults behind forms that gated Match (a "when you cast this spell"
trigger saw X as 0, a planeswalker that became a creature stopped
being a planeswalker, an alternative cost of life and several
permanents paid the life once a permanent, Guilty Conscience dealt
its damage to the wrong object). Two pairs of branches built the same
form under two names and three merges changed the wording of cards
the branch had not seen; each was settled at the merge. The sweep
after the merges failed in seven of 400 pairs, five faults: a spell
that makes permanents legendary (Leyline of Singularity), a
replacement created as a spell resolves meeting a static one, and a
dredge card discarded and drawn over by one effect each asked a
question with no snapshot; a count of untapped permanents did not
refresh as permanents tapped; a card cast as an ability resolved was
screened with that ability as its target. After the fixes: release
and debug tests (109), 17,634 scenarios in both builds, both fuzzes
and all 400 sweep pairs are clean. Coverage: 96.4% of Pauper (10,485
of 10,881), 92.1% of Standard (4,755 of 5,164), 80.7% of Modern
(18,323 of 22,718); 21,552 card files, gate 21,082 match. Throughput:
4,050 games/s on the mono-red mirror (4,065 at the wave's start).

Status 2026-11-26, the seventeenth wave: a short one, sized to the last
few points of a week's allowance. The template author wrote 22 Modern
cards. Twelve Sonnet agents took 467 never-tried Modern cards: 158
accepted (34%, 7 to 20 a batch); two needed a correction at integration
(Mutavault's "with all creature types" did not parse back; Ugin's
Insight). Three Opus wording agents with 90 near-miss lines and about
280k tokens each added 33 cards and reached about 50 lines: a renderer
change costs a rebuild and a full gate, so a short wording branch does
little, and the batches gave five times the cards for the same tokens.
No feature, bug-fix or profiling agent ran; the engine bugs and
wrong-meaning forms the batches reported are in KNOWN-ISSUES, not
fixed. Verification was clean at the first run: release and debug
tests (109), 18,034 scenarios in both builds, both fuzzes and all 400
sweep pairs. Coverage: 96.6% of Pauper (10,507 of 10,881), 92.1% of
Standard (4,756 of 5,164), 81.5% of Modern (18,525 of 22,718); gate
21,293 match. Throughput: 4,024 games/s on the mono-red mirror (4,002
for the wave's starting binary in the same run).

Status 2026-11-27, the eighteenth wave: Standard only, and the target
for Standard is now every card, not 95%. The template author had
nothing waiting and all but four of the 408 open Standard cards had
been tried, so the wave was feature agents alone: the 408 cards were
read and split into eighteen groups by the kind of rule each lacks
(counters, transform, costs, "this way" results, ...), one Opus agent
a group, each card on one list, with a bug-fix agent on KNOWN-ISSUES
sections 1 and 2 and a profiling agent. Twenty agents building and
testing at once ran the 28 GB machine out of memory: the kernel killed
the lead's process twice, and the agents were resumed from their
worktrees, the second time three at a time and only to commit and
write their notes. The branches added 282 Standard cards (11 to 22
each); the bug-fix branch closed seventeen entries. Five pairs of
branches had built the same form, each found at merge. Because the
agents had been told to leave `cargo test` to the lead, twelve cards
failed the format round trip after the merges; one agent fixed them.
Verification after that: release and debug tests (114), 18,880
scenarios in both builds, both fuzzes and all 400 sweep pairs clean at
the first run. Coverage: 96.7% of Pauper (10,520 of 10,881), 97.6% of
Standard (5,038 of 5,164), 82.8% of Modern (18,816 of 22,718); gate
21,584 match. The 126 Standard cards left are listed with what each
needs in KNOWN-ISSUES section 3. Throughput, quiet machine, pinned,
best of five: 3,901 games/s on the mono-red mirror (3,938 for the
wave's starting binary in the same run); the frozen random decks 711
games/s a core (684).

Status 2026-11-27, the nineteenth wave: the 126 Standard cards left,
split six ways by kind of rule, one Opus agent a list, six being what
the machine holds (four build jobs each, release tests and one debug
scenario run in the agent, everything heavier once by the lead). Each
branch was merged as it came back. The six added 58 cards (6 to 12
each). Two forms were built twice again (an effect named `Repeat` in
two branches, one renamed `RepeatEach`; "put that card from graveyard
into hand"), both found at merge; this time no card failed the round
trip, the agents having run that test themselves. Verification:
release and debug tests (114), 19,068 scenarios in both builds, both
fuzzes clean, 399 of 400 sweep pairs clean; the other timed out on one
game that takes seconds, an older fault the wave did not cause
(KNOWN-ISSUES section 4). Coverage: 96.7% of Pauper (10,521 of
10,881), 98.7% of Standard (5,096 of 5,164), 83.1% of Modern (18,874
of 22,718); gate 21,642 match. The 68 Standard cards left are listed
in KNOWN-ISSUES section 3. Throughput: 3,868 games/s on the mono-red
mirror (3,943 for the eighteenth wave's starting binary in the same
run); the frozen random decks 744 games/s a core (704).

Status 2026-11-28, the twentieth wave: the 68 Standard cards left,
split six ways again, same limits, each card taken one at a time,
cheapest first. The six added 32 cards (4 to 7 each). No form was
built twice. Three branches each added a `TurnEvent` and each set
`COUNT` to 47; it is 49. One branch found that an ability granting
more than one ability lost every grant after the first, and fixed it
for granted abilities (the other nested builders are unchecked:
KNOWN-ISSUES section 1). Verification: release and debug tests (114),
19,188 scenarios in both builds, both fuzzes and all 400 sweep pairs
clean. Coverage: 96.7% of Pauper, 99.3% of Standard (5,128 of 5,164),
83.2% of Modern; gate 21,674 match. The 36 Standard cards left are in
KNOWN-ISSUES section 3 by the mechanism each needs: eight shared
mechanisms cover 22, and 14 need one of their own. Throughput: 3,950
games/s on the mono-red mirror (3,960 for the eighteenth wave's
starting binary in the same run); the frozen random decks 711 games/s
a core (676).

Status 2026-11-28, the twenty-first wave: the 36 Standard cards left,
six agents again, each given mechanisms to build instead of a list to
sweep (durations, per-player choices and batched exile triggers,
copies, tallies and mana statics, target groups, digs and new kinds of
permanent). The six added 27 cards (3 to 5 each); one finished its
whole list, meld and the Equipment planeswalker among it. Agents also
closed the twentieth wave's open compiler question (every nested
ability builder now goes through `Compiler::nested`; no corpus card
compiled differently) and fixed five engine faults met on the way.
Verification: release and debug tests (116), 19,368 scenarios in both
builds, both fuzzes clean, 399 of 400 sweep pairs clean; the other is
a debug assertion (a choice between two replacement effects asked
without a snapshot) that the previous wave's binary also hits on the
same decks, so older than the wave (KNOWN-ISSUES section 1). Coverage:
96.7% of Pauper, 99.8% of Standard (5,155 of 5,164), 83.3% of Modern
(18,933 of 22,718); gate 21,701 match. The nine Standard cards left
are in KNOWN-ISSUES section 3. Throughput: 3,858 games/s on the
mono-red mirror against 4,026 for the eighteenth wave's starting
binary in the same run, 4% down and not yet attributed; the frozen
random decks level (696 against 698 games/s a core).

Status 2026-11-28, the twenty-second wave: Standard is complete, 5,164
of 5,164. Four agents took the nine cards left by mechanism (a counted
colored cost reduction, an Aura-attached trigger and duration, crafted
abilities; per-player targets and a lasting change into Treasure; one
target per card type and X in a disguise cost; one accessor for an
object's mana value, `GameState::mana_value`, which also gave melded
and transformed permanents their right mana values), a fifth traced
the two faults earlier sweeps had found (a shield counter not counted
by the snapshot gate; a quartic block declaration), and a sixth,
afterwards, built the last card, Leyline of Transformation: a static
ending `same off battlefield` adds its types in `base_characteristics`
for spells and cards off the battlefield, gated on a count of sources.
Verification on the final tree: release and debug tests (117 and 116),
19,457 scenarios in both builds, both fuzzes clean, 398 of 400 sweep
pairs clean. Both failures are older than the wave (the twenty-first
wave's binary fails the same way on the same decks): a layer-pass
re-entry from a battle's protector, fixed, and a stale characteristics
cache, not traced (two such are in KNOWN-ISSUES section 1). Coverage:
96.7% of Pauper, 100% of Standard, 83.4% of Modern (18,942 of 22,718);
gate 21,710 match. Throughput: 3,931 games/s on the mono-red mirror
against 4,036 for the eighteenth wave's starting binary in the same
run, 2.6% down; the frozen random decks 699 games/s a core against
683.

Status 2026-11-29, fixes after the twenty-second wave: three agents on
the faults that could come up in a real game. Fixed: Eriette's "that
Aura" follows the Aura that triggered (a second triggering object,
kept in `GameState::trigger_others`); Locus of Enlightenment's
once-each-turn limit holds for mana abilities; spells cast this turn
are judged as they were cast (`casts_this_turn`, `cast_as`); an
entering permanent is judged as it would exist on the battlefield (CR
614.12, `entering_characteristics`); three stale characteristics
caches (reads of exile, of a library's size, a card wished into a
hand). Found not to be faults: a Leyline of Transformation that has
lost its abilities still gives its type (layer 4 before layer 6), and
the snapshot gate already covers a stored replacement made in the same
resolution. Verification: release and debug tests (117 and 116),
19,479 scenarios in both builds, both fuzzes clean, all 400 sweep
pairs clean. Throughput: 3,836 games/s on the mono-red mirror against
4,043 for the eighteenth wave's starting binary in the same run, 5.1%
down (2.6% before these fixes), not attributed; the frozen random
decks 678 games/s a core against 668.

Status 2026-12-01, a new set (Star Trek): the snapshot of 2026-10-29
predated the set's release (2026-11-13), so its 294 new cards were
legal nowhere and no coverage figure counted them. With the snapshot of
2026-12-01 Standard is 5,460 cards and stood at 5,167 (94.6%). The
template author wrote 168 cards (97.0%); six Opus agents, one per group
of mechanics, wrote 156 of the 162 left in one round, and two more the
last six. New in the engine: beam me up (flashback's casting with a
creature returned to hand), face a dilemma (a trigger and a turn count
on choosing modes), assimilate, the New Planet land token and the count
of differently named lands, the Federation count (creature types among
non-Borg creatures), counter replacements limited to one kind, triggers
that trigger again, "enters tapped and attacking", "Permanents can't
phase in", a permanent card played from outside the game (sideboard
cards are objects in the command zone when the pool has The Holodeck),
an activated ability granted to a card in exile, and abilities that
apply to a player granted by an effect. Six older Spacecraft had the
abilities after their keyword level written as unconditional lines and
are station lines now. The sweep and the fuzz found three older faults
in casting: a delve spell cast from the graveyard counted itself as
payment (fixed), a permanent chosen for a cost could be sacrificed for
mana first (no longer panics; `KNOWN-ISSUES.md` section 1), and a cost
reduction that changes as the spell leaves the hand is offered a mana
short (open, same section). Standard 100.0% (5,460 of 5,460), Pioneer
86.1% (13,248 of 15,378), Modern 83.6% (19,247 of 23,010), Pauper 96.7%
(10,627 of 10,987); 22,548 card files, gate 22,036 match, 19,795
scenarios in both builds, release and debug tests, both fuzzes clean,
all 400 sweep pairs clean before the last fix. No bench was run.

Status 2026-12-02, a wave sized to 15% of a week's allowance: Modern
only. The template author found nothing before the wave. 24 Sonnet
agents each took 40 Modern cards no agent had tried and accepted 366
(38%, 11 to 21 a batch); 359 reached main (two did not gate there, five
fail the format round trip). Two Opus wording agents took the 282 older
near-miss lines and added 59 cards (nested quotes, "A or B creatures",
counter replacements that name their creature, two dozen wordings from
context); they also found that an emblem granting an ability did
nothing unless a permanent granted one too, and that a dig never took
"of the chosen type". The batches marked 14 accepted cards with an
engine bug and 12 forms that gate with the wrong meaning; an Opus agent
started mid-wave fixed the engine behind all 14 (a stack overflow in
the layer pass on "creatures with toxic have lifelink", "each other"
counted from the spell or Equipment instead of the creature pumped, no
last-known copy, a player's protection from everything, a searched Aura
entering unattached) and wrote six of the rejected cards. After the
wording branches the template author wrote eight more. Verification:
clippy, release and debug tests, 20,645 scenarios in both builds, both
fuzzes and all 400 sweep pairs clean; 3,790 games/s on the mono-red
mirror, the same as the wave's starting binary in the same run.
Coverage: Modern 85.5% (19,679 of 23,010; 19,247 before),
Pioneer 87.8% (13,500 of 15,378), Pauper 96.7%, Standard 100%; 23,013
card files, gate 22,468 match. 938 never-tried Modern cards are left.
