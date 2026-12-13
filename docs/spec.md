# MTG competitive engine: plan and spec

Snapshot of the Claude Doc "MTG competitive engine: plan and spec" (revision 59), taken 2026-12-13. The doc is the live copy; this file is for reference inside the repo. Diagrams are in the doc and are only named here.

## Summary

Start on an existing engine and put the team's effort into what no engine provides: deck versioning, automatic tracking of rules-enforced play, and analytics that say what to test next. Phase, a browser-based Rust engine, is evaluated first for team play, with a private XMage server as the fallback and Forge as a comparator. Simulation, search, and optimization follow in the order their compute cost allows. Whether to build a custom Rust kernel is decided later, from the measured shortfalls of the engines we have used.

The plan rests on five positions.

1. **Existing engines ****come first, and a custom kernel has to earn its place.** Phase, XMage, and Forge can host rules-enforced team play now. The kernel design in this document is the bar any simulation engine must meet. We build it only if no existing engine can be brought to that bar at lower cost.
2. **Correctness is ****measured, not assumed.** An engine's claim that a card is available is not a claim that it is correct. A deck enters measured play only when every card, token, and sideboard configuration in it has been checked, and rules are verified several independent ways.
3. **The pilots are the weak link, so they are measured.** No public agent plays constructed Magic well. Every simulated number carries a trust grade based on how the agents compare with people and with real tournament results.
4. **Statistics are designed in.** Paired seeds, luck adjustment, sequential stopping, and holdout confirmation are what make a one-card difference detectable. They depend on engine features, such as controlled shuffles and exact replay, that decide which engine can run simulations.
5. **Value ships before the hard research pays off.** The team workspace, playtest client, mana and mulligan tools, and the metagame model on real data are useful without strong agents. None of it matters unless play is smooth enough that the team prefers it to MTGO, so play feel is scored from the first evaluation. Learned agents and automated deck discovery come after.

The order of work is fixed and the dates are not. Standard comes first, then Modern, with Pioneer deferred. Limited play comes when the adopted engine covers a whole set, and waits otherwise. The tool is private only. Who builds it and what hardware to buy stay open until the engine evaluation reports. Compute is limited, so the phases are ordered by the compute they need, and self-play training comes last.

## Goals and scope

The product is rules-enforced Magic with three things built on it: a playtest client for people, a simulation service for machines, and an analysis layer over the game records both produce. Scope is two-player Magic: constructed in Standard and Modern, and Limited games with 40-card decks from the same card pools. Best-of-three sideboarded matches are the default unit of measurement.

### Who uses it

| User | What they do with it | What they need from it |
|---|---|---|
| Player | Plays test games against teammates or an AI pilot, drills specific spots | Correct rules, a fast interface, scenario setup, takebacks, shareable replays |
| Deck builder | Compares versions of a list, tunes flex slots and sideboards | Matchup win rates with intervals, card-level contribution, an optimizer |
| Team analyst | Forecasts the field, computes metagame-weighted expected value, studies mulligans | Batch simulation, reproducible experiments, data export |
| Engine developer | Adds cards, fixes rules bugs | A card language, a test harness, differential testing against other engines |

### Goals

1. **Rules fidelity.** Implement the Comprehensive Rules as written for two-player games. A card either works correctly or is marked unsupported. It is never silently wrong.
2. **Coverage.** Every Standard-legal card first, then every card that appears in Modern decks with real metagame share, then full Modern. New sets playable by the end of preview season, before release.
3. **Determinism.** Any game can be reproduced bit for bit from the engine version, card data version, decklists, seed, and decision log.
4. **Speed.** The core is fast enough for search-based agents and for millions of games per experiment. Targets are in the simulation section.
5. **Useful agents.** AI pilots are strong enough that simulated results carry information, and the system measures and reports how far to trust them.
6. **Statistical honesty.** Every number ships with a sample size and an interval. The tooling makes it hard to fool yourself.
7. **A playtest experience better than MTGO or Arena for testing.** Gameplay at least as smooth as MTGO. No clock, takebacks, arbitrary starting positions, unreleased cards on the day they are previewed.

### Non-goals

- A public consumer client. There is no matchmaking, economy, or collection.
- Multiplayer formats, drafting, and pack generation in the first version. Limited support starts with playing decks the team brings in.
- Distributing card images. The client fetches them from Scryfall at display time.
- Superhuman play. The agents are measurement instruments, and the plan treats their skill as a variable to be controlled.
- Un-sets, ante, dexterity cards, and other things outside tournament constructed.

## Build versus borrow

The recommendation is to adopt an existing engine for team play, own everything around it, and decide on a custom kernel later. Evaluate Phase first, in the browser, on the team's real decks. Keep a private XMage server as the fallback and Forge as a comparator. When simulation work starts, test the headless Rust engines against the kernel requirements below.

This reverses the earlier version of this document, which expected to build a kernel first. An outside review made the case and I agree with it. The team gets tracked play much sooner. The tool is private, so owning a fork is acceptable. And the kernel decision is better made with measured shortfalls in hand than with a forecast.

### What exists

| Engine | Language, license | State in December 2026 | Useful to us | Limits |
|---|---|---|---|---|
| [Forge](https://github.com/Card-Forge/forge) | Java, GPL-3.0 | 74,888 commits. Near-complete card pool. Desktop and Android clients. Headless `sim` mode. | Comparator for rulings and for play. Oracle for differential tests. Baseline AI. | State is a mutable object graph that is slow to copy, so search is slow. Its own [AI notes](https://github.com/Card-Forge/forge/wiki/ai) rate the AI poor to okay with control and "pretty bad" with most combo. GPL applies if we ever distribute. |
| [XMage](https://raw.githubusercontent.com/magefree/mage/master/readme.md) | Java, MIT | 32,000+ unique cards. About 9,000 unit tests. Server-enforced hidden information. | Fallback for team play, on a private server. Its tests are MIT and can be converted. Second oracle. | One Java class per card, opaque to analysis. Heap-heavy: [MageZero](https://github.com/WillWroble/MageZero) measured about 150 search simulations per second per thread and 250 games per hour on 13 threads. |
| [phase](https://github.com/phase-rs/phase) | Rust, WASM, React; MIT or Apache-2.0 | 8,310 commits. 34,300+ cards parsed from MTGJSON. Browser client, dedicated server with a lobby, deck import, and peer-to-peer play. Its README says thousands of cards are unimplemented. 1,500 open issues. | First candidate for team play. It runs in a browser, so teammates install nothing. | Correctness of parser-generated cards is unknown. Its README does not mention best-of-three, sideboarding, replay, or reconnection, so each needs checking in the source and in play. |
| [Antikythera](https://github.com/Epistemic-Technology/Antikythera), formerly mtg-engine | Rust, MIT | 2,346 commits. Reports all 5,460 Standard cards and 91.9% of Modern as available in its December 1 snapshot, and says availability does not mean every interaction is correct. 24,834 scenario tests. About 3,800 random games per second per core on simple boards. Python and PettingZoo bindings, an MCP server, an IS-MCTS agent. | First candidate for headless simulation. Its round-trip gate is the best card-verification idea in the field (see Card representation). | No play client. The correctness behind its availability figure is unmeasured by us. It publishes a known-issues list. |
| [SA-engine](https://github.com/smallchao/SA-engine) | Rust; MIT or Apache-2.0 | Claims 99.6% of Standard and 99.7% of Modern. 4.84 µs state clone. 33 full random games per second per core. No AI, UI, or networking. | Performance reference for copy-on-write state. | 24 commits is thin evidence for 33,000 correct cards. The scripts use Forge's syntax and the repo says they were written clean-room, which we cannot verify. |
| [gaussian](https://github.com/mtg-by-numbers/gaussian) | Rust, Apache-2.0 | Maps all 3,329 Comprehensive Rules ids to one home each in the code. Commander-first. Early. | The rule-traceability idea. | Not built for two-player constructed or simulation. |
| [Argentum](https://github.com/rwaldron/argentum-engine) | Kotlin | Cards as pure data in a Kotlin DSL. Gym environment. Alpha-beta AI. | Confirms cards-as-data works. | JVM. No published coverage or benchmarks. |
| MTG Arena's rules engine (closed) | C++ and CLIPS | The core knows only base rules. Card behavior is generated from English card text by a parser that handles about 80% of new cards without manual work, per a [2023 Wizards article](https://magic.wizards.com/en/news/mtg-arena/on-whiteboards-naps-and-living-breakthrough). | Proof that compiling Oracle text works at production scale. | Not available. |
| gorge | Go, Apache-2.0. Uses Forge's GPL-3.0 card scripts, fetched at build time. | Every game is a deterministic, hash-chained event log that replays byte for byte. Server, browser client, and a bot interface over HTTP. A second engine, dirac, runs the cards it supports faster for search. Its site says it is not yet at rules parity with mature engines. | Bake-off candidate. The closest existing fit to the determinism and replay requirements. | Rules gaps are unmeasured by us. Inherits the semantics of Forge's scripts. |
| MTG Kernel | Rust and Python, MIT | 12,193 commits. Pauper catalog by default, a partial Foundations set, and a 225-card Standard build for MageZero's decks. Calls itself early-stage research. | Reference for a deterministic Rust kernel with a training stack attached. | Narrow card catalogs. |

The field changed in 2026. Several Rust engines appeared within a year, most of them written with heavy AI assistance, and none has been proven in competitive testing. Writing cards in volume is now cheap, and verifying them is still expensive.

### What simulation needs that the mature engines lack

1. **Cheap state copy or undo.** Search-based agents copy the game state millions of times.
2. **Bit-exact determinism.** Same inputs, same game, on every machine.
3. **A decision API with no callbacks.** The engine is a function from state and action to new state and events. It never blocks a thread waiting for a player.
4. **Information-set views built in.** The engine can say exactly what each player knows, and can sample hidden states consistent with that.
5. **Cards as inspectable data.** Tools and agents can read what a card does without running it.
6. **No global state.** Hundreds of games run in one process.

Forge and XMage were designed as desktop games and have none of the first four. Retrofitting them means rewriting the state model, which is most of an engine. None of the six is needed to host tracked human play, which is why the two jobs are scored separately.

### The bake-off

The bake-off scores two jobs separately, because the engine that hosts human play best need not be the one that simulates best.

**Job one, hosting team play, is tested now.** Phase is tried first, then a private XMage server, with Forge as a comparator for rulings. The test uses two versions of one real team Standard deck and two fixed opposing decks. The teammates who will use the tool take those decks through upload, play, capture, and analysis.

**Job two, simulation, is tested when Phase 3 starts.** Antikythera, gorge with its fast path, Phase run headless, and SA-engine are measured against the simulation criteria, next to a throwaway kernel spike of our own.

| Job | Criterion | Pass bar |
|---|---|---|
| Team play | Playable matchups | Every matchup pair in the test is fully playable: all 75 cards on each side, every sideboard configuration, and the tokens and other objects the cards create |
| Team play | Match structure | Best-of-three with sideboarding between games, the play or draw choice, mulligans, concessions, and draws, each recorded per game |
| Team play | Capture accuracy | A 16-match block is recorded with no unexplained difference from what the players saw |
| Team play | Recovery | A dropped connection or a server restart mid-match resumes the same match, with nothing lost or counted twice |
| Team play | Hidden information | Each client receives only its own player's view |
| Team play | Play feel | Teammates rate it at least as smooth as MTGO on the same matchup. Minutes per game, clicks per turn, and misclicks are logged |
| Team play | Admin | Under 30 seconds of manual work per match after it ends |
| Simulation | Rules correctness | Pass rate on a 200-scenario set we write covering layers, replacement effects, copy effects, and zone-change identity |
| Simulation | Determinism | 10,000 seeded games produce identical state hashes on two machines |
| Simulation | State copy cost | Under 10 µs for a mid-game board |
| Simulation | Hidden information | Per-player views exist or can be added without restructuring |
| Simulation | Card format | Cards are data, not code |
| Both | Provenance | Card definitions have a clean license history |
| Both | Code we could own | The code is readable enough that we would be content to maintain a private fork |

For team play the rule is Phase if it passes and XMage if Phase fails. If both fail, price the missing pieces of the closer one before considering anything larger. A private fork is acceptable because nothing is distributed, and fixes go upstream where the project wants them.

For simulation, an engine that passes is adopted or forked. The custom kernel is built only if every candidate fails and the measured gaps cost more to close in a fork than a kernel costs to write. The kernel design in the sections below stays in this document as the specification those candidates are measured against.

The outside review reported details from reading source code that affect whether tracking can attribute each game to the right seat and deck configuration: how Phase numbers the games of a match and separates the registered pool from the submitted 75, and how XMage shuffles seat order and reports the end of a game separately from its result. I have not verified these. The bake-off checks them first.

### Keeping the choice reversible

The tracking layer, the experiment system, the evidence store, and the team workspace sit behind an engine adapter and do not depend on which engine runs underneath. Team play can run on one engine and simulation on another, and either can be replaced without redoing the rest. On an adopted engine we use its card format, and we build the IR only if we build the kernel. Each study runs on exactly one engine. A second engine may check a position afterward, with the position set up explicitly in both. Sharing a seed does not work, because two engines read the same seed differently.

### Licensing

Phase is MIT or Apache-2.0 and XMage is MIT, so a private fork of either carries few obligations. Forge is GPL-3.0. GPL obligations start when software is distributed, and handing a teammate a modified desktop client is distribution to that teammate, so check what reaches teammates' machines before modifying Forge. Running it unmodified, or as a separate process driven through its command line, avoids the question. Software licenses, card data terms, card imagery, and each deck site's import terms are separate questions and are checked separately. This is not legal advice.

## Architecture

The system is one rules engine with every other component outside it, reached through one adapter. The diagram shows the target design with our own kernel in the middle. On an adopted engine the same components apply, and the adapter hides which engine is underneath.

_[Diagram in the doc: system architecture · one kernel and ten components around it]_

Card data is compiled once into a versioned database. The kernel is the only code that knows the rules. Agents plug into both the simulation runner and the game server, so people and simulations face the same pilots.

### Components

| Component | Job | Built with |
|---|---|---|
| Rules kernel | Holds game state and applies the rules. No I/O, no clock, no threads, no floats. | Rust |
| Card compiler | Turns Oracle text into typed card definitions and runs the acceptance gates | Rust, with an LLM-assisted authoring loop |
| Card database | Versioned card definitions, per-card support status, format legality by date | Files in git, compiled to a binary blob |
| Agents | Heuristic pilots, search, neural networks, archetype playbooks | Rust for play, Python and PyTorch for training, ONNX for inference |
| Simulation runner | Runs experiments: many games, fixed seeds, declared stopping rules | Rust workers, a job queue, Parquet output |
| Game server | Hosts human games, enforces hidden information, stores records | Rust (axum), WebSocket, Postgres |
| Web client | Playtest table, replays, scenario editor, dashboards | TypeScript and React, with the kernel compiled to WASM |
| Verification harness | Scenario tests, fuzzing, differential runs against Forge and XMage | Rust, plus adapters to the Java engines |
| Analysis layer | Statistics, metagame model, optimizer, notebooks | Python bindings (PyO3), DuckDB, Polars |

### Design rules

1. **The kernel is a pure state machine.** `apply(state, action)` returns a new state and a list of events. When a choice is needed, the kernel returns a typed decision listing the legal options. It never calls out.
2. **Randomness lives in the state.** A seeded, counter-based generator with separate streams for each player's shuffles and for other random effects. Agent randomness stays outside the kernel. Changing one agent does not change anyone's draws.
3. **Libraries are sampled lazily.** A library is a known top segment, an unordered middle, and a known bottom segment. The next card is drawn from the unordered part when it is needed. This makes hidden-state sampling for search nearly free and makes paired-seed experiments possible.
4. **Events are the single source of truth.** The client animates them, the log stores them, triggers match on them, and analytics queries them.
5. **Cards are data.** The kernel interprets a typed intermediate representation. A native-code escape hatch exists for the few cards that need it, and each use is tracked.
6. **Everything is versioned.** Each game record carries the engine version, the Comprehensive Rules date, and the card database hash.

### Why Rust

The kernel needs value-type state that copies in microseconds, no garbage-collection pauses, and a WASM target so the same rules run in the browser. Rust gives all three, and its enums fit the rules well. The evidence against the JVM is XMage's measured search throughput. C++ would match Rust on speed but costs more in memory-safety bugs during fuzzing. The cost of Rust is slower early iteration, which the test harness offsets.

## Rules kernel

This section and the card section after it say what a simulation engine must do. Candidates are measured against them in Phase 3, and they become the design if we build our own. The kernel implements the Comprehensive Rules as a set of explicit state machines over an immutable-by-default game state. The hard parts are known in advance, and the design handles each from the start because they cannot be added later.

### State model

- **Objects and identity.** A card that changes zones becomes a new object with no memory of the old one (rule 400.7). The state separates the physical card from the object it currently is. Effects that track a card across zones do so explicitly.
- **Last known information.** When an effect needs the characteristics of something that has left, the kernel reads a snapshot taken as it left.
- **Characteristics are computed.** An object stores its copiable values. Its current characteristics come from applying continuous effects in layer order. Results are cached and invalidated when an input changes.
- **Storage.** Objects live in flat arrays with copy-on-write chunks. A clone copies a few pointers. An incremental hash of the whole state supports determinism checks, loop detection, and search transposition tables.

### Subsystems

| Subsystem | Rules | What it must get right |
|---|---|---|
| Turn structure and priority | 500s, 117 | Every step and phase as explicit states. Extra turns, extra phases, and skipped steps. Auto-passing is a client and agent policy, not kernel behavior. |
| Casting and activating | 601, 602 | The full announce, choose, target, cost, pay sequence as a resumable sub-machine with rollback to a checkpoint when the action turns out to be illegal. |
| Stack and resolution | 405, 608 | Targets rechecked on resolution. Copies of spells. Abilities that exist independently of their source. |
| Triggered abilities | 603 | Leaves-the-battlefield triggers that look back in time. State triggers. Delayed and reflexive triggers. Intervening-if clauses. Ordering by active player then non-active player, with each player ordering their own. |
| Continuous effects | 611, 613 | All seven layers and the power and toughness sublayers. Timestamps. Dependency, including dependency loops. Characteristic-defining abilities. Locked-in versus recomputed sets of affected objects. |
| Replacement and prevention | 614 to 616 | The affected player chooses the order. Each effect applies once per event. Self-replacement effects first. Effects that change how a permanent enters need a look ahead at how it would exist on the battlefield. |
| State-based actions | 704 | All checked at once, repeated until none apply, then triggers go on the stack together. |
| Costs and mana | 106, 118, 601.2f to h | Mana with restrictions and riders. Cost increases, then reductions, then floors. Alternative and additional costs. Hybrid, Phyrexian, X, convoke, delve. |
| Combat | 506 to 511 | Attack and block restrictions and requirements solved together as a constraint problem. Free damage assignment among blockers under the current rules. First strike, double strike, trample over multiple blockers. |
| Copy effects | 707 | Copiable values, copies of copies, copying while another copy effect or a face-down status applies. |
| Match structure | Tournament rules | Best-of-three, sideboarding, play or draw choice, London mulligan, companion, cards from outside the game. Limited deck rules. |

### Decisions and the action space

Every point where a player chooses is a typed decision: priority action, targets, modes, value of X, trigger order, attackers, blockers, damage assignment, replacement order, cards to search for, scry and surveil choices, mulligans, bottoming, sideboarding.

Two pieces of design matter more for agents than anything else in the kernel.

- **Canonical actions.** Four identical untapped Mountains produce one action, not four. Identical tokens are interchangeable. Without this, search wastes most of its budget on duplicates.
- **Mana payment as a solver.** Choosing which lands to tap is a constraint problem. The kernel recommends a default payment that keeps the most future options open. Every legal payment stays available to people and to agents. Search may skip payments it can prove equivalent, and the legality layer never removes one. Humans get the same solver as an auto-tapper with a preview.

### Loops and shortcuts

Modern has decks that win through loops of dozens of steps. The kernel detects repeated states by hash, lets a player propose "repeat this sequence N times", and ends the game in a draw when a mandatory loop has no exit. A macro system records named sequences so a human can run a combo with one click and an agent can treat a known loop as a single action.

### Hidden information

Each object in a hidden zone carries a record of which players know what it is. Knowledge persists: if I looked at your hand on turn two, I still know the cards that have not left it. Knowledge can also be lost, for example when a known card is shuffled away, and the record tracks that too. `view(player)` builds a redacted state from these records. A fuzz test checks that two states differing only in information a player lacks produce identical views for that player.

Search agents never receive a copy of the true state. They ask for sampled worlds built from their own view. Built-in pilots are audited the same way as external ones, and the audit covers logs, error messages, timing, and the order in which options are listed.

### Traps that sink engines when handled late

1. Zone-change identity and last known information.
2. Dependency between continuous effects. Blood Moon with Urza's Saga and Dress Down with Construct tokens are standard Modern test cases.
3. Replacement effects that need a player choice in the middle of an event.
4. Copiable values, especially with face-down, transformed, and merged permanents.
5. One player controlling another player's turn.
6. Phasing, which is neither leaving nor staying.
7. Simultaneous events and "one or more" triggers that must see the batch.
8. Linked abilities, where one ability refers to what another one on the same object did.
9. Casting from zones other than the hand, with permissions and alternative costs stacking.
10. Cards with two sets of characteristics: split, adventure, modal double-faced, omen.
11. "As though" effects and text-changing effects.
12. Rolling back a cast after mana abilities have revealed hidden information.

Each of these gets a design note and scenario tests before the first card that needs it is written.

### Out of scope

Subgames, ante, dexterity cards, and multiplayer-only rules are recorded in a register of unsupported semantics. A deck containing a card that needs one is rejected with a clear message.

## Card representation and coverage

Cards are data in a typed intermediate representation (IR). A parser and an LLM-assisted authoring loop produce the IR from Oracle text, and a card is admitted only after passing automated gates. Coverage is prioritized by what tournament decks actually play.

### The IR

A card definition is a tree of typed parts: costs, selectors (filters over objects and players), effect primitives, conditions, durations, trigger patterns, replacement patterns, and static abilities tagged with their layer. Keywords are macros that expand into the same parts. I expect 150 to 250 effect primitives to cover Standard and Modern. That number is an estimate from how other engines are structured, and the first authoring pass would test it.

Data beats code-per-card for four reasons.

- Agents and analytics can read what a card does. "Is this removal?" and "does this have an enters trigger?" become queries.
- Tests can be generated from the definition.
- Static checks catch whole classes of error, such as a target with no legality filter.
- Neural agents can embed a card from its structure, so a new card is not a blank to them.

A native Rust escape hatch covers cards the IR cannot express. The target is under 2% of supported cards, and each one is listed.

### Authoring pipeline

1. Nightly ingest pulls new and changed cards from Scryfall.
2. A grammar-based parser handles templated text. Arena's parser reaches about 80% of new cards this way.
3. For the rest, an LLM proposes the IR and scenario tests, given the Oracle text, rulings, and similar cards already accepted.
4. The gates below run. A failure goes back to step 3 with the error, then to a human after a few attempts.
5. A human reviews anything that touches a new primitive, a replacement effect, or a layer interaction.

The LLM writes and the gates decide. Unverified output never enters the database.

### Acceptance gates

| Gate | What it checks |
|---|---|
| Round trip | The IR renders back to English that matches the current Oracle text after normalization. This catches misreadings, and it fires again when Wizards changes the text. The idea comes from mtg-engine. |
| Scenarios | Each card has tests. Scryfall rulings are the main source, since each ruling describes a specific interaction and its result. |
| Differential | Scripted lines with the card produce the same result in Forge and XMage, or the difference is explained. |
| Fuzz | Random games with the card in random decks finish without a crash or an invariant failure. |
| Human sign-off | A player or judge has seen it work in real games. |

Each card carries a status: unsupported, compiles, tested, or verified. Simulations refuse decks with cards below "tested" unless overridden, and results record the lowest status involved.

### Coverage strategy

The Standard pool is about 4,700 cards and Modern about 22,300, by [SA-engine's count](https://github.com/smallchao/SA-engine). Standard [drops from 20 sets to 15](https://magic.gg/news/metagame-mentor-saying-goodbye-to-six-sets-in-standard-rotation) on January 29, 2027, so the first target is the post-rotation pool.

The metric that matters is deck coverage: the share of tournament decklists from the last 90 days in which all 75 cards are at "tested" or better. Card count overstates progress. Tournament decks draw on a small part of each pool, so a queue ordered by copies played, weighted by recency, reaches high deck coverage long before full card coverage.

| Target | Deck coverage | Card coverage |
|---|---|---|
| End of Phase 1 | Top 10 Standard archetypes at 100% | About 1,500 cards |
| End of Phase 2 | 99% of Standard decklists | All of Standard |
| End of Phase 3 | 90% of Modern decklists | Modern cards with tournament play in the last two years |
| Phase 5 | 99% of Modern decklists | All of Modern |

Limited adds a second measure, set coverage. For each set the team plays Limited with, every card in the set must be at "tested", because Limited decks are mostly commons and uncommons that constructed never uses. The newest set is authored whole before older sets are filled in, since Limited testing is heaviest in a set's first weeks.

### Keeping up

Standard received seven sets in 2026. That is roughly 2,000 new cards a year and a new set every seven weeks, each with mechanics that may need kernel work. This is a permanent cost, and the pipeline exists to make it small.

- **Preview season.** Cards enter the pipeline the night they appear on Scryfall. The goal is a full set playable a week before prerelease, which is when testing for the first tournaments happens.
- **New mechanics.** The kernel work starts from the mechanics article, weeks before the full card list.
- **Rules updates.** Each new Comprehensive Rules edition is diffed against the last, and every changed rule opens a review item.
- **Bans and legality.** Legality is stored by date, so an experiment can run "as of" any day, including a hypothetical ban or unban.
- **Custom cards.** The team can define cards that do not exist, to test a rumored printing or a what-if.

## Data sources and licensing

Card data comes from Scryfall and MTGJSON, rules text from Wizards, and tournament results from our own collectors. The tool stays private and free, which is the posture the published policies fit best.

| Source | What we take | Terms that matter |
|---|---|---|
| [Scryfall bulk data](https://www.scryfall.com/docs/api/bulk-data) | Oracle Cards (text, types, costs, legality) and Rulings. Images at display time only. | Exported daily. [API rules](https://scryfall.com/docs/api): no paywall, no repackaging, the software must add value, keep artist and copyright visible, cache for at least 24 hours, about 10 requests per second. |
| [MTGJSON](https://mtgjson.com/faq/) | AllPrintings, set structure, tokens, SQLite export | MIT license. Daily builds. No images. |
| Comprehensive Rules | The rules text, as the specification and as the index for the traceability matrix | Published by Wizards as a document. The engine pins one edition at a time. The newest I found referenced is dated November 6, 2026. |
| MTGO published decklists | League and Challenge lists | The broadest sample of the online metagame. Lists only, no match results. |
| Melee | Decklists and round-by-round results from Pro Tours, Regional Championships, and large opens | The best public source of real matchup win rates. Check its terms before collecting at volume. |
| Aggregators (MTGGoldfish, MTGTop8, MTGDecks) | Cross-checks and archetype names | Secondary. Prefer primary sources. |
| The team's own games | MTGO and Arena logs from teammates, and every game played on this platform | Ours. The only source of human decision data, which the agents need. |

Community tooling for tournament data has gone stale. [MTGODecklistCache](https://relatedrepos.com/gh/Badaro/MTGODecklistCache), the usual JSON cache of MTGO, Melee, Manatraders, and Topdeck events, was last updated in June 2025. Plan to run our own collectors and to borrow the rules-based approach of MTGOArchetypeParser for labeling archetypes.

### Legal posture

Wizards' [Fan Content Policy](https://company.wizards.com/en/legal/fancontentpolicy) allows free fan content with an "unofficial" notice, forbids charging for access, and does not address software directly. It also forbids using Wizards' IP in other games. A private team tool that is never distributed is not the case the policy addresses, so the policy neither forbids it nor clears it. Forge and XMage have operated in public for well over a decade, which is precedent and not permission.

The rules we follow:

- Private hosting, team logins only.
- No card images stored or shipped. The client loads them from Scryfall.
- No charge for access, ever, without legal advice first.
- The standard unofficial-content notice in the client.
- No use at the table. Using the tool during a sanctioned match is outside assistance.

## Rules verification

A wrong engine produces confident wrong numbers, so correctness is established by several independent lines of evidence, each of which catches errors the others miss.

| Method | How it works | What it catches |
|---|---|---|
| Rule traceability | Every Comprehensive Rules id maps to a code location and tests, or is marked out of scope. The November 2026 edition has 3,329 ids, per gaussian's index. | Rules never implemented. Rules changed by a new edition. |
| Scenario tests | A declarative format: set up a board, take actions, assert results. Sources are the examples inside the Comprehensive Rules, Scryfall rulings, XMage's roughly 9,000 tests, and cases written by a judge. | Wrong interactions between specific cards and rules. |
| Differential testing | The same arranged position and decision sequence runs through each engine. Engines read a shared seed differently, so positions are set up explicitly, with the library order fixed. Adapters compare life totals, zones, and characteristics at checkpoints. Disagreements are triaged by a person. | Errors nobody thought to write a test for. Sometimes the other engine is the wrong one. |
| Property and fuzz testing | Random legal play over random decks, checking invariants: every card is in exactly one zone, state-based actions reach a fixed point, serialization round-trips, identical seeds give identical hashes, views leak nothing. | Crashes, corrupted state, nondeterminism, information leaks. |
| Golden replays | Every recorded game must replay identically on a new engine version, unless the change is a declared rules fix. | Regressions. |
| Human play | A "report rules bug" button in the client captures the state and log. Each report becomes a scenario test. | Everything else. |
| Card gates | Round trip against Oracle text, described under Card representation. | Misread cards. |

### Study preflight

Before a simulation study runs, the platform checks everything the two lists can reach: both main decks, every sideboard configuration in the guides, tokens and other objects the cards create, and cards fetched from outside the game. Anything below "tested" blocks a validated run. If unsupported behavior appears mid-run, the run stops and keeps the trace. Scenario expectations cite the rules edition they were written against, since a rules update can reverse an expected result.

### Settling disputed rulings

Most rules questions are settled by reading the Comprehensive Rules, and an LLM with the rules text does that well as a first pass. A judge is for the cases where that fails. The typical one: our kernel, Forge, and XMage disagree, more than one reading of the rules looks defensible, and someone has to decide which behavior goes into the test suite. These cluster around layer dependencies, replacement-effect ordering, and copy effects. My estimate is a few dozen across Standard and Modern.

The order of appeal is the rules text, then the published rulings for the cards involved, then a person. The team has a judge for this. It is an occasional need and not a standing role, and nothing in Phases 0 or 1 waits on it.

### Measures

- Rules bugs reported by humans per 1,000 games played.
- Differential agreement rate, by format.
- Scenario count and pass rate.
- Share of simulated games that involved any card below "verified".

The last one goes on every simulation result. A matchup number built on unverified cards says so.

## Determinism, replay, and logging

A game is fully described by a small record, and replaying that record on the same engine version reproduces the game exactly.

### The determinism contract

Same engine version, card database, decks, seed, and decisions give the same bytes on every platform. To hold that:

- No iteration over unordered maps, no floating point, no wall clock, and no threads inside the kernel.
- The random generator is counter-based and part of the state.
- Streams are separate: one per player's library, one for coin flips and random effects. Agents bring their own.
- A state hash is recorded at intervals, so a divergence is caught at the step where it happens.

### The game record

| Part | Contents |
|---|---|
| Header | Engine version, rules edition, card database hash, both 75-card lists, seed, agent names with versions and settings |
| Decisions | The ordered list of choices each player made |
| Checkpoints | State hashes every N decisions |
| Annotations | For human games: timing, takebacks, comments, tags |

A record is a few kilobytes. The full event stream is rebuilt by replaying it. For analytics, events are also written in columnar form, each with the id of the effect that caused it, so a query can attribute damage, cards drawn, or mana spent to a source.

### What this buys

- **Replays** that step forward and back, and that anyone on the team can open from a link.
- **Branching.** Fork a replay at any decision and play a different line, against a person or an agent.
- **Positions.** Any state serializes to a file. "Here is the board, what is the play?" becomes a shareable object.
- **Reproducible experiments.** Every simulation result can be rerun and audited game by game.
- **Bug reports that reproduce.** A report is a record, not a description.

### Kinds of branch

A branch answers different questions depending on what it keeps, so each one carries a label that its descendants inherit.

| Kind | What is kept | Valid use |
|---|---|---|
| Exact replay | Seed and every decision | Audit a game, reproduce a bug |
| Fixed-world branch | The actual hidden cards and future draws | Show a missed line. This is hindsight and is labeled as such. |
| Information-set branch | Only what the player knew. Hidden cards are resampled from a belief model. | Estimate which line was better at the time |
| Edited scenario | A constructed position | Drills and rules tests. It has no natural frequency. |

### Versions

Old records stay tied to the engine version that made them. Builds are kept, including the WASM build, so an old replay opens in the old kernel. After a rules fix, a tool reports which stored games would now play out differently.

## AI agents

The pilots are the weakest link in every simulated result. The plan builds a ladder of agents, measures each rung against people and against real tournament data, and reports how much to trust each number.

### Where the field stands

No public agent plays constructed Magic at a strong human level. Forge's AI is heuristic and, by its own documentation, bad at combo and control. MageZero, an AlphaZero-style agent on XMage, averaged 47.9% against minimax bots in matchups where its author estimates a human would win about 61%. It was limited to 250 games per hour. A May 2026 [benchmark paper](https://arxiv.org/abs/2605.06066) reports that PPO agents beat random play on five Standard archetypes, which is a low bar.

The game is hard for known reasons: hidden hands and libraries, a large and irregular action space, long games, combos that take many exact steps, and the need to play around cards the opponent may hold. A fast kernel removes the throughput limit that held back earlier work. It does not remove the rest.

### The ladder

| Level | Agent | Purpose | Arrives |
|---|---|---|---|
| 0 | Random legal play | Fuzzing and throughput tests | Phase 1 |
| 1 | Heuristic pilot driven by card IR tags: curve out, remove the best threat, attack when combat math favors it | Baseline. Fast enough for huge samples. | Phase 1 |
| 2 | Information-set Monte Carlo tree search with sampled opponent hands and heuristic rollouts | First pilot that plans. Budgets of 0.1, 1, and 10 seconds per decision. | Phase 2 |
| 3 | Archetype playbooks: human-written plans, mulligan rules, combo macros, and sideboard maps that constrain the search | Combo, control, and prison decks that generic search plays badly | Phase 3 |
| 4 | Tuned evaluation: a value function fitted to the outcomes of games the platform has already simulated, and a move prior imitating human games | Stronger search at little training cost. Trains and runs on CPUs. | Phase 4 |
| 5 | Belief modeling: infer the opponent's archetype, list, and likely hand from what they have done | Playing around things. Bluffs. | Phase 4 |
| 6 | Value and policy networks trained by self-play in a league of decks and agents | The strongest general pilots. Needs sustained GPU time. | Phase 5, if compute allows |
| 7 | Game-theoretic subgame solving at key decisions, in the style of ReBeL and Student of Games | Research track. Not on the critical path. | Phase 5 |

### Improving agents on limited compute

Self-play training at scale is the one expensive item in this plan, and it is deferred to Phase 5. The cheaper route comes first and gets much of the practical benefit.

- **Every simulation is training data.** Games run for matchup experiments already contain positions and outcomes. Fitting a value function to them costs CPU-hours.
- **Features before deep networks.** A linear or gradient-boosted evaluation over hand-built features such as life, cards in hand, board power, mana, and clock is quick to train, quick to run inside search, and easy to inspect. Chess engines were tuned this way for years.
- **Small networks next.** A compact network over card embeddings trains on one consumer GPU or a short rental.
- **Use what the team knows.** Playbooks and human game records stand in for millions of self-play games on the decks the team knows best.
- **Rent in bursts.** When one experiment needs GPUs, rent them for that experiment against a stated budget.

### Design notes

- **Search under hidden information.** Information-set MCTS (Cowling, Powley, and Whitehouse, 2012) searches over what the player knows, sampling the hidden cards each iteration. Its known flaw is strategy fusion, where the search assumes it can act differently in worlds it cannot tell apart. Sampling from a belief model instead of uniformly, and searching over information sets instead of single worlds, reduce it.
- **Beliefs.** The prior on an opponent's deck is the metagame share of each archetype and the spread of real lists within it. Each card seen updates it. The hand estimate is a particle filter: sample hands, keep the ones consistent with the opponent's plays under a model of how they play.
- **Networks.** Cards are embedded from their IR and their text, so a card printed last week has a sensible representation. Training uses a league of opponents to avoid learning to beat one bot.
- **Human data.** Every game on the platform yields state and action pairs. These train a prior toward human-like play and give a test set of expert decisions.
- **Language models.** A model call per decision is too slow and too costly for bulk simulation. Language models are useful for writing playbooks from primers and replays, explaining games in review, and as an occasional sparring partner. The kernel exposes a tool interface so this costs little to support.

### Measuring the pilots

| Measure | Method |
|---|---|
| Relative strength | An Elo ladder across agent versions, per archetype |
| Strength against people | Matched sets between teammates and the agent, with the same deck on both sides in turn |
| Decision quality | A curated set of positions per archetype with expert-consensus answers, plus lethal-finding puzzles |
| Calibration to reality | Simulated matchup win rates compared with real results from Melee. A cell where the simulation says 62% and tournaments say 48% means the pilots are wrong for that matchup. |
| Stability | Win rate as a function of search budget. A result that flips between 1 and 10 seconds of search is not trusted. |
| Exploitability | Train a best-response agent against a fixed pilot. A large gain means the pilot has a leak that deck optimization will find and abuse. |

Each matchup gets a trust grade built from these. The grade is displayed with every simulated number.

## Simulation platform

The platform runs declared experiments across many cores, caches every result by its inputs, and is sized so that a matchup question gets an answer within an hour or two on one large machine.

### Throughput targets

These are targets for one core on a mid-game board. Phase 0 measures what is achievable and revises them.

| Measure | Target | Reference point |
|---|---|---|
| State clone | Under 2 µs | SA-engine reports 4.84 µs for 134 objects |
| Kernel steps | Over 1 million per second |  |
| Full games, random play, real decks | Over 2,000 per second | mtg-engine reports about 4,200 on effect-free boards. SA-engine reports 33 with full cards. |
| Full games, heuristic pilots | Over 200 per second |  |
| Search simulations inside MCTS | Over 20,000 per second | MageZero on XMage measured about 150 |

### What an answer costs

Assume a search pilot at 0.1 seconds per decision and about 150 decisions per game. That is 15 core-seconds per game, so a 64-core machine plays about 15,000 games an hour, or about 6,000 best-of-three matches. A matchup measured to plus or minus one point needs about 9,600 matches, which is under two hours. The decision count is an assumption to be measured.

Heuristic pilots are hundreds of times cheaper, and the same question takes seconds. The platform offers both, labeled.

### Running on limited compute

The platform is usable on a desktop if pilots are chosen to fit the question. These figures follow from the throughput targets and the 150-decision assumption.

| Question | Pilot | 8-core desktop | 64-core machine |
|---|---|---|---|
| One matchup to plus or minus 2 points (2,400 matches) | Heuristic | About 4 seconds | Under 1 second |
| One matchup to plus or minus 2 points | Search, 0.1 s per decision | About 3 hours | About 25 minutes |
| One matchup to plus or minus 1 point (9,600 matches) | Search, 0.1 s per decision | About 12 hours | About 1.6 hours |
| 15-deck matrix, 105 pairings, plus or minus 2 points | Heuristic | About 7 minutes | About 1 minute |
| 15-deck matrix, 105 pairings, plus or minus 2 points | Search, 0.1 s per decision | About 14 days | About 1.7 days |

On a small machine, heuristic pilots cover breadth and search pilots are kept for the few questions that decide something. Paired seeds and adaptive allocation move earlier in priority, because each cuts the games a question needs. A full search-pilot matrix is a short cloud rental when it is wanted.

Development itself is light. The test suite, fuzzing, and differential runs fit on a desktop overnight. Card authoring spends LLM calls, and ordering the queue by deck coverage puts that spend on cards people play.

### How it runs

- **One game per task, nothing shared.** Games are independent. The card database is read-only and shared.
- **Batched inference.** With neural agents, many games run as lightweight tasks and send positions to one inference service on a GPU, the way self-play systems for Go and chess do.
- **Experiments are declared.** A spec names the decks, pilots and their budgets, the matchup grid, the seeds, and the stopping rule. The spec plus the engine and card versions hash to an id.
- **Results are cached by that id.** The same question is never computed twice. A changed card definition invalidates only the experiments that used the card.
- **Adaptive allocation.** In a grid of matchups or a field of deck variants, games go where they reduce uncertainty most. Clear losers stop early.
- **Storage.** Records and events land in Parquet. DuckDB and Polars query them. Nothing needs a cluster until the data is far larger than expected.
- **Scale-out.** Start on one large machine. Move to spot instances behind a job queue when overnight runs stop fitting.

### Outcome accounting

Every assigned match ends in one classified record: a result under the rules, a concession, a compute limit reached, a pilot failure, an engine failure, or unsupported behavior. A compute limit is reported as unresolved and never as a draw. Infrastructure failures are retried with the same inputs, and the failed attempt is kept. Long games are never dropped, because dropping them favors fast decks. A result is not promoted while unresolved matches could change it. A rules fix marks every finding that depended on the old behavior as stale.

### Resignation

Games can end early when one side's win probability is beyond a threshold, which saves a large share of compute. A sample of resigned games is played out to check the threshold is not biasing results.

## Quantitative testing and statistics

Every reported number carries its sample size, an interval, and a trust grade for the pilots, and the tooling is built around the three ways teams fool themselves: small samples, many comparisons, and bots that do not play like people.

### Units and intervals

- The unit is the best-of-three match with sideboarding, because that is what tournaments score. Game one, post-board, play, and draw splits are reported under it.
- A single matchup gets a Wilson or Beta-posterior interval.
- A matchup matrix gets a hierarchical model: each deck has a strength, each pair has an interaction, and noisy cells are pulled toward what the rest of the matrix implies.

### How many matches

At a 50% win rate, the 95% interval half-width is 0.98 divided by the square root of the match count.

| Precision | Matches needed |
|---|---|
| Plus or minus 2 points | 2,400 |
| Plus or minus 1 point | 9,600 |
| Plus or minus 0.5 points | 38,400 |
| Detect a 1-point difference between two lists, unpaired, 80% power | About 39,000 per list |

A team's 20-match playtest set has a half-width of 22 points. That is the gap this platform closes.

### Variance reduction

A one-card swap moves a win rate by a point or less. Detecting that by brute force is expensive, so the platform leans on four techniques.

| Technique | How it works here | Expected gain |
|---|---|---|
| Paired seeds | Lists A and B play the same opponent with the same opponent shuffles. Cards shared by A and B keep the same positions in the library. The difference is measured per pair. | Large for small changes. To be measured. |
| Luck adjustment | A value network scores each draw step. The estimator subtracts the luck of the draws from the result, as AIVAT does for poker, where it cut the required sample by more than a factor of ten. | Potentially several-fold. Needs the Phase 4 value function. |
| Stratification | Balance play and draw exactly. Reweight by opening-hand land count to its known distribution. | Modest and free. |
| Duplicate play | When comparing two pilots, each plays both sides of the same deals. | Large for agent evaluation. |

These depend on the separate random streams and lazy library sampling in the kernel. They cannot be added to an engine that was not built for them.

### Guarding against false findings

- **Sequential testing.** Experiments stop on a declared rule, using confidence sequences that stay valid under repeated looks. Checking a dashboard every ten minutes does not inflate the error rate.
- **Many comparisons.** An optimizer that tries 200 swaps will find some that look good by chance. Winners are picked on one set of seeds and confirmed on fresh seeds. The confirmed estimate is the one reported.
- **Shrinkage.** Card-level effects are estimated together and pulled toward zero, so the top of a ranked list is not dominated by noise.

### The pilot confound

Sampling error is the small problem. The large one is that every simulated number is conditional on the pilots.

- Results are reported across pilot levels and search budgets. A finding is called robust when its sign holds across them.
- Some decks are harder to play than others. A weak pilot underrates them. The budget curve for each side shows when this is happening.
- Simulated matchups are compared with real tournament results wherever real samples exist, and the gap is modeled.
- Human playtest results update the simulated estimate. Twenty real matches cannot measure a matchup alone, but they can correct a simulation that is five points off.

### Study design rules

- **Primary endpoint.** Match points per round, 3 times the win probability plus the draw probability, with raw wins, draws, and losses stored. Match win rate is reported beside it.
- **Matches are played, not multiplied.** A match result is never computed from game-one and post-board averages. Who chooses to play first, what each player knows, and the time left all depend on earlier games.
- **Two kinds of comparison.** A fixed-pilot comparison changes cards and holds play constant, which measures the card under existing play. An adapted comparison gives each list equal tuning effort for its own guide and mulligans, then freezes both. The second is the one that informs a registration.
- **A/A controls.** Identical lists run against each other through the whole pipeline. Any measured edge is a pipeline bug.
- **Protected matchups.** A change is accepted only if the overall gain clears its threshold and the lower bound in each protected matchup stays above an agreed loss limit. Too little data is unresolved, not a pass.
- **Missing field.** If the modeled decks cover 90% of the field, a 2-point gain against them is worth 1.8 points, and the unmodeled 10% could put the true figure anywhere from minus 8.2 to plus 11.8. That range is stated and never normalized away.
- **Four uncertainties, shown separately.** Sampling error, pilot behavior, field forecast, and engine or card coverage. Only the first is a confidence interval.
- **Luck adjustment is verified first.** Gains reported for poker are not assumed here. The estimator is checked on small cases with known answers before it is used on real studies.

### From win rates to tournament results

A tournament simulator takes a matchup matrix and a field, runs Swiss rounds and a cut to top eight, and returns the probability of making day two, top eight, and winning. It models the field shifting toward winning decks in later rounds. This turns "plus 1.5 points against the field" into the number a player cares about.

## Metagame, sideboards, mulligans, and optimization

The question a team actually asks is which 75 cards to register for a specific tournament. Answering it needs a forecast of the field, a matchup matrix with sideboarding, and an optimizer that respects noise.

### Metagame model

- **Shares with uncertainty.** Archetype shares come from collected results, weighted toward recent events, and are held as a distribution. A Pro Tour field and an MTGO league are modeled separately.
- **Archetype labeling.** Rules per archetype, plus clustering to notice a deck that has no rule yet. A new cluster in this week's results raises an alert and joins the gauntlet.
- **Opposing lists are sampled.** The gauntlet draws each opponent's 75 from the real spread of lists for that archetype. Testing against one stock list overfits to its card choices.
- **Fused matchup matrix.** Real results and simulated results are combined in one model. Real data anchors the well-sampled cells, and simulation fills the rest.
- **Where the field is going.** The matrix defines a game between deck choices. Its equilibrium mix is a reference point, and replicator dynamics from the current shares give a forecast of next week. The team's best choice is the best response to the forecast.
- **Expected result against the field.** Uncertainty in both shares and matchups is carried through, so the output is a distribution of field win rate for each candidate deck.

### Sideboarding

More than half the games in a best-of-three match are played after sideboarding, and most testing underweights them.

- A sideboard plan is a first-class object: cards in and out per matchup, separately for play and draw. People write them, and the optimizer can propose them.
- The opponent's plan is modeled too, sampled from plans consistent with their list.
- The platform produces a slot value table: for each sideboard card, the match win rate it adds in each matchup, weighted by that matchup's share. Choosing the 15 becomes a small assignment problem over that table.
- Post-board play can be practiced directly. A human session can start at game two with chosen plans.

### Mulligans and opening hands

- **Keep or mulligan charts.** Seven-card hands are grouped into classes by land count and key cards. The classes that cover most of the probability are each played out thousands of times as a keep and as a mulligan to six, per matchup, on the play and on the draw. The output is a chart and a list of hands where the result disagrees most with the team's instinct.
- **Bottoming.** The same method evaluates which card to put on the bottom after a London mulligan.
- **Hand quiz.** Players drill those disputed hands in the client and see the measured answer.
- **Mana analysis.** For a specific list, the exact probability of casting each spell on curve, counting tapped lands, fetches, and modal lands. This needs no opponent and no strong agent, so it ships in Phase 1.
- **Goldfish distributions.** For aggro and combo, the distribution of the kill turn with no interaction, and how it moves when a card changes.

### Deck optimization

The objective is match win rate against the forecast field, with sideboarding, and it is noisy and expensive to evaluate. Plain hill climbing on a noisy objective climbs noise, so the optimizer is built as follows.

1. **Search space.** Start from a seed list. Candidates are cards played in the archetype's real lists, plus any the team nominates. Moves are single swaps, land count changes, and moves between main deck and sideboard.
2. **Racing.** Many variants start with small samples. Clear losers are dropped and games concentrate on contenders.
3. **Paired evaluation.** Every variant is compared to the seed list on the same seeds.
4. **A response surface.** A model of win rate as a function of card counts is fitted across all evaluated variants. It yields the marginal value of each copy of each card, including the drop from the third copy to the fourth, and proposes the next variants to try.
5. **Holdout confirmation.** The final list is confirmed on fresh seeds and against pilots that were not used during the search.
6. **Robustness.** The objective can be the worst case over plausible fields instead of the average.

The main failure mode is optimizing against the bots. If the pilots never play around a sweeper, the optimizer will fill the deck with sweepers. The guards are a varied population of opposing pilots, holdout pilots, the exploitability measure from the agents section, and a person reading the result before anyone acts on it.

Further rules for the search:

- **Package moves.** Some improvements need several cards to change together, such as a payoff with its enablers and mana. Single swaps miss these because each step alone loses.
- **An archive, not one leader.** Near-ties with different matchup profiles are kept. Candidates are compared on field score, worst-case regret, and how hard they are to play.
- **Confirmation budget is set aside before the search starts.**
- **Counterplan test.** Before confirmation, the opposing side gets equal tuning time against the candidate, including a changed sideboard plan.
- **Baselines.** The optimizer is compared with random legal search and with the team's own proposals at equal budget. It earns its place by finding more confirmed gains per hour.
- **Unplayable is not weak.** A candidate the pilots cannot play well goes to playbook work or to human testing. It is not ranked on its simulated score.
- **Ties go to the list the pilot plays best,** recorded as a team decision and not as a statistical result.

### Strategy optimization

The same machinery tunes how a deck is played. A playbook has parameters: how aggressively to mulligan, when to hold removal, which land to fetch first. Two versions of a rule can be tested against each other over 50,000 games. These are questions teams now settle by debate.

### Day-zero metagame

The most ambitious use is a new set. A population of decks and pilots plays itself, new lists are generated from the new cards, losers are replaced, and the population drifts toward where the real metagame will settle. A team that can run this during preview season arrives at the first tournament with a week-three understanding of the format. It depends on everything else in this document working, which is why it sits in Phase 5.

## Team workspace and testing protocol

The workspace holds the team's preparation: lists, open questions, sessions, sideboard guides, and the packet each pilot takes to an event. It needs no rules engine, so it ships in Phase 0 and makes every later phase more useful.

### Registry

- **Versions.** Every list is immutable and hashed, with a readable diff against its parent. Main deck, sideboard, mulligan rules, sideboard plan, and play notes are versioned separately and linked into one bundle.
- **Legality by date.** A list is checked against the format as of the event date: 60-card minimum, sideboard of at most 15, copy limits and their exceptions, companions. Nothing assumes exactly 75 cards.
- **Staleness.** Editing a list marks the guides, drills, and results that depended on the old version.

### Question backlog

Every test starts from a question with an owner and an answer that would change a decision. Questions are ordered by the chance the answer changes the decision, times the cost of being wrong, divided by the hours needed. The captain can reorder with a stated reason.

### Sideboard guides that compile

A guide stores the intended deck after boarding for each branch: matchup, play or draw, and what has been seen. The tool computes the ins and outs from the current configuration, so a game-three change does not repeat the game-two swap. The compiler blocks illegal counts, cards outside the registered list, branches with no fallback, and overlapping conditions. It warns when there are more cards to bring in than defensible cuts, or when a plan thins a color. Every guide needs a branch for an unknown opponent.

### Session modes and evidence labels

| Mode | What is allowed | What the result counts as |
|---|---|---|
| Exploration | Open hands, coaching, takebacks, forced draws | Ideas and drills. Never a win-rate sample. |
| Controlled human test | Frozen lists and guides, normal information, no coaching, every assigned match counted | Human comparative evidence |
| Tournament rehearsal | Event clock, paper procedure, no assistance | Readiness: pace and execution |
| Validated simulation | Supported cards, frozen pilots, a declared protocol | An estimate conditional on the pilots |
| Exploratory simulation | Anything else, including unverified cards or pilots | Screening only |
| Exact analysis | A stated mathematical model | Exact within that model |

A takeback or a revealed hand changes a session's mode, and the label follows every branch made from it. Sources are shown side by side and are not merged into one number.

### Human testing protocol

- **Crossed blocks.** Two pilots, two plans, on the play and on the draw, give eight games in about 90 minutes. This exposes how a plan wins or loses. It is far too small to settle a close matchup.
- **Blind review.** Before seeing hidden cards or the outcome, reviewers commit to a line and a confidence. A second pilot gets the position with exactly what the player knew. Disagreements are recorded and assigned one follow-up test.
- **Predictions.** Each session opens with a short prediction and closes with what changed. The team ballots privately on the registration a week out and again the day before.
- **Fresh deals for people.** A human who has seen a deal is not shown it again from the other side.
- **Paper rehearsal.** The engine handles triggers and bookkeeping that a paper player must remember. Rehearsal mode makes the player announce them and runs the event clock.

### Preparation packet

Each pilot gets a frozen release: the registered list with a checksum, matchup sheets, the unknown-opponent plan, the hard keeps, drills, unresolved risks, and any minority view with the condition for switching. A later edit makes a new release. After the event, the team scores what it believed against what happened.

## Human playtest product

The client is a private web app where teammates play rules-enforced games against each other or an agent, with testing features that MTGO and Arena do not have. If it is slower or more annoying than MTGO, the team will not use it, and the human data the agents need never arrives.

### Play

- **Remote play.** The server holds the true state and sends each client only that player's view. Sessions survive a dropped connection.
- **Spectating.** Teammates watch with one hand visible, both, or neither.
- **Deck import.** Plain text, MTGO and Arena exports, links from common deck sites, and SealedDeck.Tech pools for Limited.
- **Speed.** Configurable stops, automatic passing when nothing can be done, an auto-tapper with a preview and override, hotkeys, and combo macros. No clock.
- **AI opponents.** Any gauntlet deck at a chosen strength. An agent can also take over a seat partway through a game.

### Testing features

| Feature | What it does |
|---|---|
| Scenario editor | Build any position: board, hands, graveyards, life totals, top of library. Save it and share it. |
| Takebacks and rewind | Step back to any earlier decision, by agreement or freely in practice mode |
| Branching | Replay from turn three with the other line. Branches are saved as a tree under the original game. |
| Controlled draws | Start with a chosen hand, give the opponent their best draw, or fix the top cards |
| Post-board practice | Start at game two or three with chosen sideboard plans and a chosen side on the play |
| Open-hand and coaching modes | One or both hands face up, for teaching and for talking through lines |
| Manual mode | A card the engine does not support can still be played, with players adjusting the state by hand. The game is flagged and kept out of statistics. |
| Proxies | Custom and previewed cards are playable as soon as they are defined |
| Review | After a game, a win-probability graph and the decisions where the agent's evaluation disagreed most with the play made |
| Automatic logging | Every match is recorded with deck versions, tags, and notes. No spreadsheet. |

Manual mode matters more than it looks. Without it, one unsupported card in one deck sends a whole session back to another client.

### Technology

The kernel runs in the browser as WASM, so legal moves, previews, and replays respond instantly without a server round trip. The server stays authoritative for live games. Voice stays on whatever the team already uses.

### Security

A team's lists and results before a tournament are secrets. The service is privately hosted, with individual logins, access groups so sub-teams can keep work separate, an access log, and no third-party analytics.

### Design effort

Rules accuracy alone will not move a team off MTGO. The plan budgets for a designer and for regular sessions watching teammates use the client.

## Limited play

Limited games arrive with Standard in Phase 2, because a Limited deck is 40 cards from sets the engine already has to cover. The first version plays decks the team brings in. Opening packs and drafting come later.

### What it takes

| Piece | Work |
|---|---|
| Deck rules | A Limited match type: 40-card minimum, no four-copy limit, any number of basic lands, the rest of the pool as the sideboard, and free re-sideboarding between games. This lives in the match layer. The kernel does not change. |
| Import | Paste a deck or pool in Arena or MTGO text format, or give a SealedDeck.Tech pool link. Pool and deck are stored together, so the builder shows what was left out. I could not read SealedDeck.Tech's link and export formats from its site, so the exact integration is to be confirmed. |
| Deck builder | A pool view sorted by color, cost, and type. Build 40, and save several builds of one pool. |
| Set coverage | Every card in the set at "tested", as described under Card representation. This is the real cost of Limited. |
| Sets outside Standard | A set the team drafts that is not Standard-legal needs its own coverage pass, done on request. |

### What Limited gets from the platform

- **Which 40.** Builds of one pool are compared on paired seeds. The search space is one pool, so the optimizer runs on a desktop.
- **Lands and splashes.** The Phase 1 mana tool answers 16 or 17 lands, and what a splash costs, for the exact 40.
- **Credible bots sooner.** Limited games turn on curve and creature combat, which heuristic and search pilots handle far better than constructed combo and control. I expect simulated results to be trustworthy here before they are in constructed.
- **Opponents.** Limited has no metagame of stock lists. The gauntlet is the team's own logged decks, and later decks built automatically from generated pools.
- **Card rankings for a set.** Card impact measured across many decks gives an in-house rating for every card in a set, available before public win-rate data exists.

### Later

- **Sealed pool generation.** This needs each set's booster make-up. MTGJSON's set files carry booster configurations, as I recall, which needs confirming.
- **Drafting.** Pods of eight with teammates and pick bots in the remaining seats. This is a separate piece of client and agent work and sits in Phase 5 unless the team wants it sooner.
- **Archetype win rates.** Color-pair performance by simulation once pools can be generated and built automatically.

## Analytics

The analysis layer answers why a deck wins or loses, in addition to how often.

| Tool | What it shows |
|---|---|
| Card impact, observed | Win rate when a card is in the opening hand, drawn, or cast. Quick, and biased by when cards get played. |
| Card impact, causal | The simulator forces a card into the opening hand in half the games and compares. Because the engine controls the shuffle, this is a randomized experiment. |
| Opposing card impact | Which of the opponent's cards swing a matchup most |
| Loss taxonomy | Lost games grouped by cause: mana screw, flood, color problems, a specific opposing card, racing a turn too slow |
| Mana report | Color-screw rate, missed land drops by turn, share of turns with unused mana |
| Game shape | Game length, win probability by turn, how often each side is the one attacking |
| Player decision review | For human games, each player's decisions against the agent's evaluation, with trends over time |
| List sensitivity | How a matchup changes across the range of opposing lists |
| Metagame dashboard | Shares and trends, the fused matchup matrix with real and simulated values side by side, and each candidate deck's expected result |
| Nightly gauntlet | The team's current lists against the updated field every night, with a report of what moved |

All data is available as Parquet files and through a Python package, for teammates who want notebooks. A natural-language query assistant over the same data is a later addition, with every answer linked to the experiment and replays behind it.

## Roadmap

The work runs in six phases, Standard first and Modern second, with tools the team can use shipping in every phase. No dates are fixed. Phase sizes assume about four engineers and stretch in proportion with fewer.

_[Diagram in the doc: roadmap · six phases, each with an exit gate]_

Each phase ends at a gate the team can check. Phase 2 is highlighted because it is the first point where the team's real tournament preparation runs on the platform.

### Exit criteria

| Phase | Rough size | Exit criteria |
|---|---|---|
| 0. Bake-off | 1 month | Fork-or-build decision made on measured results. Card and tournament data ingest running nightly. Metagame dashboard live on real data. Team workspace live: registry, legality check, session logging. Forge in use for team play. One real team question answered by an exact calculation. |
| 1. Kernel | 3 months | Top 10 Standard archetypes fully supported. 2,000 scenarios passing. One million seeded games replay identically. Throughput targets met or revised. Mana and opening-hand tools in the team's hands. Sideboard guides compile and a preparation packet exports. |
| 2. Standard | 3 months | 99% of Standard decklists supported. Remote play works for a full testing session. Search pilots running. First simulated matchup matrix published next to real results. The team prepares for one real event on the platform. Limited games playable from imported 40-card decks. |
| 3. Modern | 3 months | 90% of Modern decklists supported, including the main combo decks with macros. Paired-seed experiments, optimizer, and mulligan charts in use. One real deck decision made from a result confirmed on holdout seeds. Nightly gauntlet running. |
| 4. Stronger agents | 5 months | A tuned evaluation, trained on games already simulated and on human games, beats the plain search pilots by a clear Elo margin. Agents match the team's median player on five archetypes in matched sets. Simulated matchups within four points of real results on well-sampled pairs. Review mode live. |
| 5. Frontier | Open-ended | Day-zero metagame runs for a new set. Full Modern. Self-play training at scale, if compute allows. Pioneer and other formats. Drafting and pack generation. Reviewed each quarter. |

### Work that never stops

- A new Standard set about every seven weeks, with kernel work for its mechanics.
- Comprehensive Rules updates, ban announcements, and Oracle text changes.
- Rules bug triage from human play.
- Gauntlet upkeep as the metagame moves.

Budget one engineer's worth of time for this from Phase 2 onward.

### Staffing assumption

| Role | Load |
|---|---|
| Kernel engineer | Full time |
| Cards and verification engineer | Full time |
| Agents and simulation engineer | Full time |
| Client and server engineer | Full time from Phase 1 |
| Rules judge | Occasional, for disputed rulings |
| Designer | Contract, during Phases 2 and 3 |
| Team players | Regular test sessions, bug reports, playbooks |

Who builds this is undecided. AI coding agents carry most of the card authoring and a large share of the rest, which is what makes four engineers plausible for this scope. With fewer people, the order of work stays the same and each phase takes longer. One person with coding agents should expect about twice the sizes shown.

### Building with coding agents

Coding agents will write most of the cards and much of the platform, so the review rules matter more than the headcount.

- One person owns architecture and release decisions.
- Expected behavior is written first, from the rules and rulings, and not by the agent that writes the implementation. A generated rule and a generated test that agree prove nothing.
- Tasks are small enough for the owner to review.

| Change | Review |
|---|---|
| Reports, imports, metadata | Ordinary engineering checks |
| A card built from existing primitives | Oracle text and rulings check, plus scenarios |
| A new primitive or a card-specific exception | An independent reading of the rules and an interaction review |
| Priority, layers, costs, replacement effects, visibility, randomness | Full kernel review and the affected regression families |
| Estimators, stopping rules, optimizer objectives | Methods review with hand-checkable examples |
| Anything that exports hidden state | Access tests and a data-flow review |

### The competitive calendar

With no fixed dates, the calendar informs priorities and nothing more. Standard rotates on January 29, 2027, which makes the post-rotation pool the first coverage target. Wizards' [2027 announcement](https://magic.wizards.com/en/news/announcements/everything-new-for-competitive-play-in-2027) lists Modern Spotlight events in April and May 2027 and puts Pioneer into Regional Championship play and October Spotlight events. Pioneer is deferred. Its pool sits between Standard and Modern, and it can follow Modern in Phase 5.

## Risks and open questions

The largest risk is that the pilots stay too weak for simulated matchup numbers to mean much, and the plan is ordered so that the product is worth having even if that happens.

### Risks

| Risk | Likelihood | Effect | Response |
|---|---|---|---|
| Agents play well below the team's level, especially combo and control | High at first | Simulated matchups mislead | Trust grades on every number. Calibration against real results. Playbooks. The playtest client, mana tools, mulligan charts, and metagame model do not depend on strong agents. |
| Rules bugs bias results without anyone noticing | Medium | Wrong conclusions held with confidence | Seven verification methods. Card status on every result. A set process for disputed rulings. |
| The optimizer exploits bot weaknesses | High | Recommended lists that fail against people | Varied and holdout pilots. Exploitability checks. Human review before acting. |
| The team keeps using MTGO | Medium | No human data, no adoption | Design investment. Manual mode. Features MTGO lacks. Forge in the interim to build the habit of logging. |
| Set releases outpace maintenance | Medium | Coverage decays within months | The authoring pipeline. A standing maintenance budget. Deck coverage tracked as a live metric. |
| LLM-written cards are subtly wrong at scale | Medium | Same as rules bugs | Gates decide, not the model. Round trip, scenarios, differential, human sign-off. |
| Performance targets are missed | Low to medium | Search agents are slower, experiments cost more | Phase 0 spike measures early. Targets have slack against what other engines report. |
| A forked engine's upstream stalls or diverges | Medium if we fork | We own code we did not design | The bake-off checks code quality as well as tests. A fork is taken only if we would be content to own it. |
| Wizards objects | Low while private | Shutdown | Private, free, no images, unofficial notice. Legal advice before anything public. |
| Data sources change terms or block collection | Medium | Metagame model goes stale | Several sources. Polite collectors. The team's own results as a floor. |
| A leak of team lists or findings | Low | Lost competitive edge | Private hosting, access groups, logs. |
| Scope | High | Nothing finishes | Each phase ships something the team uses. Phase 5 items stay in Phase 5. |

### Decisions

| Question | Status | Effect on the plan |
|---|---|---|
| Private or public | Decided: private only | Nothing is distributed, so the GPL concern about Forge does not arise. The technical reasons against building on Forge stand. |
| First format | Decided: Standard, then Modern | As planned. |
| Pioneer | Deferred | Revisit after Modern. |
| Dates | None fixed | The roadmap gives order and rough size only. |
| Who builds it | Open | Sets the pace, not the order. |
| Judge | Decided: the team has one | Disputed rulings go to the team's judge, after the rules text and published rulings. |
| Compute | Limited | No 64-core machine or GPUs for now. Agents improve by cheap methods first. Self-play training at scale moves to Phase 5. Broad questions use heuristic pilots, and search pilots are kept for a few. |
| Limited | Added | Play with imported 40-card decks arrives with Standard in Phase 2. Whole-set coverage becomes a requirement. Drafting and pack generation come later. |

### What would change the plan

- A bake-off candidate passes. We fork, and Phase 1 shrinks.
- More compute becomes available. Self-play training moves forward from Phase 5 into Phase 4.
- Agents stall below usefulness after Phase 4. Effort moves to what works without them: human playtesting, exact analysis of mana and opening hands, scenario study, and the metagame model on real data.
- Wizards publishes official game data or tooling. The collectors and possibly the card pipeline get simpler.

## Sources

Pages read for this document, December 12, 2026.

- [Forge repository](https://github.com/Card-Forge/forge) and [Forge AI notes](https://github.com/Card-Forge/forge/wiki/ai)
- [XMage readme](https://raw.githubusercontent.com/magefree/mage/master/readme.md)
- [phase](https://github.com/phase-rs/phase), [mtg-engine](https://github.com/Epistemic-Technology/mtg-engine), [SA-engine](https://github.com/smallchao/SA-engine), [gaussian](https://github.com/mtg-by-numbers/gaussian), [Argentum](https://github.com/rwaldron/argentum-engine)
- [MageZero](https://github.com/WillWroble/MageZero)
- [Causal Reinforcement Learning for Complex Card Games: A Magic The Gathering Benchmark](https://arxiv.org/abs/2605.06066)
- [On Whiteboards, Naps, and Living Breakthrough](https://magic.wizards.com/en/news/mtg-arena/on-whiteboards-naps-and-living-breakthrough), Wizards of the Coast, July 2023
- [Scryfall API documentation](https://scryfall.com/docs/api) and [bulk data](https://www.scryfall.com/docs/api/bulk-data)
- [MTGJSON FAQ](https://mtgjson.com/faq/)
- [Wizards of the Coast Fan Content Policy](https://company.wizards.com/en/legal/fancontentpolicy)
- [Metagame Mentor: Saying Goodbye to Six Sets in Standard Rotation](https://magic.gg/news/metagame-mentor-saying-goodbye-to-six-sets-in-standard-rotation), December 3, 2026
- [Everything New for Competitive Play in 2027](https://magic.wizards.com/en/news/announcements/everything-new-for-competitive-play-in-2027), November 14, 2026
- [MTGODecklistCache listing](https://relatedrepos.com/gh/Badaro/MTGODecklistCache)

- [gorge](https://adams-shaun.github.io/gorge/) and [MTG Kernel](https://github.com/mtg-kernel/mtg-kernel)
- Two other specs for the same problem, supplied by Dave: Competitive MTG Testing Lab, and MTG Competitive Research Platform v0.1. The team workspace, session modes, sideboard guide compiler, branch kinds, study design rules, outcome accounting, and review rules for coding agents are adapted from them.

Figures about other engines are those projects' own claims and were not independently tested. Research papers named without a link (information-set MCTS, AIVAT, ReBeL, Student of Games) are cited from memory. Throughput targets, phase sizes, and expected gains are my estimates.
