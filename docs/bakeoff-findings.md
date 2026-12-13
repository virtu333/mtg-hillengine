# Engine bake-off: findings and recommendation

Snapshot of the Claude Doc "Engine bake-off: findings and recommendation", 13 December 2026. The doc is the live copy.

## Recommendation

Do not build the custom Rust kernel now. Antikythera already meets the simulation bars measured so far: it runs real Standard decks at 300 to 700 games per second on one core, copies a game state in about 6 µs, replays games exactly, and has a definition for every Standard card. Its gaps are small enough to close in a private fork.

- **Simulation:** adopt Antikythera as the first simulation engine, behind the adapter. Before trusting its numbers, write the remaining scenarios of the 200-scenario set and run differential games against Forge, because its whole Standard pool was written in the last seven weeks.
- **Team play:** still open. Phase has not been measured, because this session could not reach MTGJSON, which Phase needs to build its card database. A follow-up thread on the new environment does that. XMage, the fallback, lacks 63 of 311 cards in the newest set (Star Trek), which matters for Limited.
- **Drop:** SA-engine, which is about 35 times slower than Antikythera on the same decks and whose clean-room claim can't be relied on. gorge, which its author has deprecated in favor of a Commander-first successor.
- **Keep:** Forge as the rulings comparator and AI baseline. It is complete on Standard and its seeded simulations reproduce exactly.

A game here means two agents playing random or simple legal moves. Search agents will be far slower per game; the throughput only says the engine itself is not the bottleneck.

## Scorecard

Antikythera is the only candidate that clears every simulation bar measured here. Bars are from the spec's bake-off table; a dash means not measured.

| Criterion | Pass bar | Antikythera | SA-engine | gorge | Forge | XMage |
| --- | --- | --- | --- | --- | --- | --- |
| Standard cards defined | Every card in the test decks | 5,473 of 5,473 | 5,473 of 5,473 | 5,473 of 5,473 | 5,473 of 5,473 | 5,395 of 5,473 |
| Rules correctness | 200-scenario set | 35 of 35 pilot scenarios | — | — | — | — |
| Determinism | Identical hashes on two machines | Pass on one machine, two thread counts | Pass on one machine | Pass (hash-chained log) | Pass on one machine | Not run; one shared random generator |
| State copy | Under 10 µs mid-game | 5.8 µs | 6.6 µs | — | Not designed for it | Not designed for it |
| Throughput, one core, real decks | No bar in the spec | 300 to 700 games/s | 9 to 18 games/s | About 26 games/s with its bot | About 0.5 games/s with its AI | — |
| Hidden information | Per-player views exist | Yes | Yes | Yes, server-enforced | Yes | Yes, server-enforced |
| Cards are data | Not code | Yes, its own card language | Yes, Forge syntax | Yes, compiles Forge scripts | Yes, its scripts | No, one Java class per card |
| Provenance | Clean license history | MIT; cards written from Oracle text | Claims clean-room; 1,724 scripts match Forge's exactly | Uses Forge's GPL scripts | GPL-3.0 | MIT |
| Code we could own | Readable, maintainable fork | Readable; 7 weeks old | — | Deprecated | Large, mature | Large, mature |
| Play client | Smooth team play | None (command line) | Demo table only | Browser client | Desktop | Desktop client and server |

## Speed

Antikythera runs real Standard games 35 times faster than SA-engine and over 10 times faster than gorge, on one core of a 4-core 2.1 GHz cloud machine. At its slowest matchup, a million random games takes about 14 minutes on four cores.

| Matchup | Antikythera, random agents | Antikythera, greedy agents | SA-engine, random | gorge, its heuristic bot | Forge, its AI |
| --- | --- | --- | --- | --- | --- |
| Azorius Momo vs Jund Sacrifice | 315 games/s | 701 games/s | 8.9 games/s | 26 games/s | 0.5 games/s |
| Azorius Momo vs Mono-Green Landfall | 366 games/s | 663 games/s | 11.4 games/s | 25 games/s | 0.5 games/s |
| Jund Sacrifice vs Mono-Green Landfall | 611 games/s | 643 games/s | 18.3 games/s | 29 games/s | 0.5 games/s |

- The agents differ by engine, so compare within a column more than across. Random games run about 470 to 690 decisions each; greedy games end sooner, which is why they run faster.
- Antikythera's README claims 3,800 games/s per core. That figure is for simple built-in decks; real Standard decks run 6 to 12 times slower, which its README warns about.
- Forge's figure includes its AI thinking, and 20 games took about 40 seconds including JVM start-up.
- State copy: Antikythera 5.8 µs per clone after 200 decisions of a built-in game; SA-engine 6.6 µs on its own 134-object test position (its README says 4.84 µs). Both meet the spec's 10 µs bar. Both were measured while other builds ran, so they are upper bounds.
- Antikythera holds about 750 MB in memory once its card pool is loaded, and loading takes about a second per process. A long-running worker pays this once.

## Card coverage

The Standard pool is 5,460 legal cards plus 13 banned, not the 4,700 the spec quotes from SA-engine. Four engines define all 5,473; XMage lacks 78, most of them from the newest set.

The list comes from the Scryfall snapshot of 1 December 2026 that Antikythera ships, and it matches Forge's own Standard definition (21 sets, Wilds of Eldraine through Star Trek) once split and room names are lined up. Standard drops to 15 sets on 29 January 2027.

| Engine | Standard (5,473) | Star Trek set (311) | 40-card Star Trek Limited deck (23 spells) | What "defined" means here |
| --- | --- | --- | --- | --- |
| Antikythera | 5,473 | 311 | 23, passes its Limited deck check | A card file that compiles; its deck check refuses anything it can't play |
| gorge | 5,473 | — | — | Every primitive the Forge script names is implemented |
| Forge | 5,473 | 311 | 23 | A card script exists |
| SA-engine | 5,473 | — | 23 | A script exists and loads |
| XMage | 5,395 | 248 | 18 | The card is registered in a set class |
| Phase | not measured | not measured | not measured | Needs its MTGJSON build |

- All 83 distinct cards in the four Standard test decks are defined in every engine except XMage, which lacks Q, Stacking the Deck.
- XMage's other gaps by set: The Hobbit 9, Reality Fracture 4, Marvel Super Heroes 1, Avatar 1. For Limited on the newest set, XMage is not usable yet.
- "Defined" is not "correct". The next two sections cover correctness.

## Determinism and replay

Every engine that was run reproduced its games exactly on the same machine. None has yet been checked across two machines, which is the spec's bar.

| Engine | What was run | Result |
| --- | --- | --- |
| Antikythera | 500 recorded games, Azorius Momo vs Jund, once with 4 threads and once with 1 | All 500 record files byte-identical |
| Antikythera | `aky replay` on 100 of those records | Winner reproduced 100 of 100 times |
| SA-engine | 100 games, same seeds, run twice, hashing every event | Identical hash |
| gorge | `mtgsim -verify`, which replays each game and checks its hash chain | Every game matched |
| Forge | `sim -s 42`, 10 games, run twice | Game logs identical once timestamps are removed |
| XMage | Not run | Its shuffles draw from one process-wide random generator, so a game's seed isn't isolated |

Antikythera's game record holds the engine version, seed, both decks, every action, the result and the turn count, in a few kilobytes. It does not hold a card-database hash or periodic state hashes, both of which the spec requires so that a divergence is caught where it starts. Adding them to a fork is small work.

Antikythera's simulator plays single games and has mulligans, but no play-or-draw choice, best-of-three or sideboarding. The spec makes the sideboarded best-of-three match the default unit, so that has to be built on top.

## Rules correctness

Antikythera passed all 35 scenarios written for this bake-off, and every disagreement in the first run turned out to be a mistake in the scenario, not the engine. That is encouraging, but 35 is a pilot, not the spec's 200.

The scenarios are in the repository at `harness/scenarios/pilot.scn`. Each expected result was worked out by hand from the Oracle text and the Comprehensive Rules, not copied from any engine. 31 involve cards from the test decks; 4 are classic interactions from the spec's list of traps.

- **Covered:** replacement effects (Torch the Tower's exile, Rest in Peace, Wolverine's damage healing, Quantum Riddler's extra draw), last known information (The Ooze counting counters on a creature that died, Fling with a pumped creature), zone-change identity (a flickered creature makes a spell aimed at it fizzle; Daydream returns a new object), triggers and their suppression (Karn, Argent Defender and Torpor Orb against landfall and enters triggers; Blood Artist seeing a whole board die at once), layers (Humility with Opalescence; The Wondrous Wasp removing abilities; Blood Moon on Urza's Saga), copies (Clone copying a Hydra with counters; Sage of the Skies copying itself), costs (Momo's once-a-turn discount, Sapling Nursery's affinity, Vicious Rivalry's X), countering a spell or a triggered ability, the legend rule, deathtouch, flashback into a transformed Saga.
- **First run:** 21 of 25 passed. Of the 4 failures, 2 were my own wrong expectations and 2 were scenario syntax. Blood Moon no longer kills Urza's Saga: since 2023, CR 714.4 sacrifices only a Saga that has chapter abilities. And Opalescence affects only other enchantments, so with Humility first, Humility is a 4/4. The engine had both right.
- **Lesson for the spec:** hand-written expectations are wrong often enough that a disagreement must be triaged against the rules text before it counts against an engine. This is the judge's role the spec describes.
- **Engine's own suite:** 26,779 scenarios pass, 1 skipped, in 6 seconds. Many are converted from XMage's tests.
- **Known issues it publishes:** in several places the engine makes a choice the player should make, for example which creatures crew a vehicle, which counter to remove, and the order of token-creation replacements. For simulation these slightly understate a skilled player; for human play they would be visible. See KNOWN-ISSUES.md in its repository.
- **Not run:** the pilot on the other engines. Each has its own scenario format, so this needs a port. Differential runs against Forge were not run either.

## Outside claims checked

| Claim | Source | Finding |
| --- | --- | --- |
| Antikythera has 100% Standard availability | Its README and the outside review | True at the definition level: 5,473 of 5,473, and all four test decks pass its playability check. Its README itself says availability is not correctness. The last Standard cards landed on 28 November 2026, in the 22nd of a series of LLM-assisted authoring waves; the repository's first commit is 24 October 2026. |
| Antikythera runs about 3,800 games/s per core | Its README | Plausible for its simple built-in decks; 300 to 700 on real Standard decks here. |
| Antikythera's cards pass a round-trip gate against Oracle text | Its design notes | Not checked: the gate needs Scryfall's bulk data, which this session could not reach. |
| SA-engine's 33,000 card scripts are clean-room | Its README | Unproven either way. Comparing with Forge's scripts for the same cards, and ignoring lines that restate public card data (Oracle text, name, cost, types, P/T, keywords): 1,724 of 31,289 cards (5.5%) have scripting identical to Forge's, 22% of scripted lines match word for word, and 15% of lines over 60 characters do. A shared syntax explains some of this, since ability lines quote the Oracle text, but not obviously all of it. Don't rely on the clean-room claim without asking its author. |
| SA-engine clones a game in 4.84 µs and runs 33 random games/s | Its README | 6.6 µs and 24 games/s on its own test deck here, under load; 9 to 18 games/s on real decks. |
| gorge is a candidate | The spec | Its README now says it is deprecated in favor of gaussian, a Rust engine that is Commander-first. gaussian is not a candidate for two-player Standard today. |
| XMage's tests are MIT and convertible | The spec | Antikythera has already converted many of them into its scenario suite. |

## End-of-game data for the adapter

No engine examined emits a match-level record with per-game play or draw, deck version and winner, which is what the workspace's ingest endpoint takes. The adapter will assemble it in every case.

| Engine | What it gives at the end of a game | Gap for the adapter |
| --- | --- | --- |
| Antikythera | A JSON record per game: engine version, seed, both decklists, every action, result, turns, free-form metadata | No match grouping, no explicit play-or-draw field, no sideboard |
| gorge | A per-game match record file with a hash-chained event log, the seed and every hidden card | Holds hidden cards, so it must not be shown to players or committed |
| Forge (simulation) | Text log lines: game number, winner, turn count, match score | Must be parsed; no structured export in sim mode |
| XMage server | A table record per finished match: players and games won (result.proto). If enabled, serialized game snapshots for replay | No per-game winner, play or draw, or decklist. Per-game data needs a hook in the server's game controller |
| Phase | Not measured | The follow-up thread checks how it numbers the games of a match and reports results |

## Not measured yet, and next steps

The team-play half of the bake-off is the bigger gap: it needs Phase built and teammates at the table.

1. **Phase, in a new thread on the new environment.** Build its card database from MTGJSON, measure Standard and Star Trek coverage, run the pilot scenarios by hand in its client, run it headless for speed and determinism, and check best-of-three, sideboarding, reconnection and how it reports results. Play a few games in its browser client to judge feel.
2. **Team play test.** Two teammates take Azorius Momo A and B against the two fixed decks through upload, play, capture and analysis, on Phase if it passes and on a private XMage server if not. Play feel needs people; nothing here measures it.
3. **Grow the scenario set to 200** and port it to Forge, so each scenario is checked by two engines. Disagreements go to the rules text first, then the judge.
4. **Cross-machine determinism.** Run the same 10,000 seeded Antikythera games on a second machine, ideally a laptop on a different CPU, and compare records.
5. **Fork gaps in Antikythera:** card-database hash and state-hash checkpoints in the record; play-or-draw, best-of-three and sideboarding; the places where the engine chooses for the player.
6. **Round-trip gate.** Run Antikythera's Oracle round-trip check once Scryfall is reachable.

Runs here were on a 4-core cloud machine with 15 GB of memory. Nothing needed more, so modest hardware is enough for this stage.

## Sources and raw results

- Harness, test decks, scenarios and raw outputs: `harness/` in [virtu333/mtg-hillengine](https://github.com/virtu333/mtg-hillengine), branch `claude/project-thread-kr5b2n` (`harness/results/` holds the run logs).
- Plan and spec: `docs/spec.md` in the same branch, a snapshot of the spec doc.
- Engines, checked out on 13 December 2026: [Antikythera](https://github.com/Epistemic-Technology/Antikythera) at ee7b1e9a0, [SA-engine](https://github.com/smallchao/SA-engine) at d47afebc, [gorge](https://github.com/adams-shaun/gorge) (deprecated; successor [gaussian](https://github.com/mtg-by-numbers/gaussian)), [Forge](https://github.com/Card-Forge/forge) master, [XMage](https://github.com/magefree/mage) master, [Phase](https://github.com/phase-rs/phase) at 5f386bef65 (not built).
- Test decks: rounded from archetype averages on [MTGGoldfish's Standard metagame page](https://www.mtggoldfish.com/metagame/standard#paper) (7-day paper view, fetched 13 December 2026): Azorius Momo, Jund Sacrifice, Mono-Green Landfall. They are not real players' lists.
- Comprehensive Rules, 25 September 2026 edition, as shipped in Antikythera's `data/cr`, for CR 714.4.
