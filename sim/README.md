# hillsim: simulated matchups

Plays the team's decks against each other in best-of-three matches on the team's fork of [Antikythera](https://github.com/Epistemic-Technology/Antikythera) (`engine/antikythera`), many times, with seeded determinism, and reports match win rates and match points with intervals, with game 1, games 2–3, play and draw splits. Decks sideboard between games by the workspace's frozen guides, or by a default plan where no guide fits. Results go to the workspace's Matchups page under "Simulated", apart from matches people played.

## Run

Build with `cargo build --release`: `Cargo.toml` sets thin LTO and one codegen unit (Cargo doesn't take the engine's release settings from a path dependency) and mimalloc as the allocator. None of them changes a game.

```
cd workspace && npm run sim:guides -- ../sim/guides.json http://localhost:8787
cd ../sim && cargo build --release
./target/release/hillsim run ../harness/decks/meta-2026-12-14/izzet-prowess.txt ../harness/decks/meta-2026-12-14/selesnya-aggro.txt ../harness/decks/meta-2026-12-14/mono-green-landfall.txt --guides guides.json --trust ../harness/card-trust/standard.tsv --out report.json
cd ../workspace && npm run sim:push -- ../sim/report.json http://localhost:8787
```

The 17 Standard lists the workspace seeds are in `harness/decks/meta-2026-12-14/` (the same files as `workspace/seed/decks/`). Run against a local workspace (`workspace/README.md`); to read guides from or push to the team's deployed workspace, give its URL instead and export `TEAM_PASSWORD` first. Six of the lists are held out for calibration (see Calibration): don't use them for tuning.

`hillsim board DECK... --guides guides.json` prints each deck's sideboard plan against each other deck without playing.

`run` plays every pairing of the decks given, then an identical-list control for each deck. Options:

| Option | Default | Meaning |
|---|---|---|
| `--unit U` | `bo3` | `bo3` for best-of-three matches, `game1` for single games. |
| `--pairs N` | 200 | Seed pairs per pairing (two matches or games each). 200 pairs give about ±5 points, 1,200 about ±2. |
| `--seed S` | 1 | The run's seed. Each pairing plays its own run of seeds, starting at this seed plus an offset from the two deck names (the study's `base_seed`, also printed as "seeds from"); controls use S, S+1, ... |
| `--pilot P` | `skilled` | Pilot for every deck: `skilled` and its variants, `pilot`, `pilot-aggro`, `greedy`, `random`, `mcts:N` (see Pilots). |
| `--pilot-for NAME=P` | | Pilot for one deck (NAME is the file name without `.txt`). |
| `--controls N` | 400 | Matches (or games) in each identical-list control. 0 skips them. |
| `--replay-pairs N` | | At most N pairs a study in the replay check (by default a tenth of the pairs, up to 50 for single games and 20 in best of three). 0 skips it, for exploratory runs; the digest still lets a rerun check. The check costs about a tenth of a run's games. |
| `--trust FILE` | | Card trust file, `harness/card-trust/standard.tsv`: tab-separated `name`, `status`, `note`. `verified` and `fixed-in-fork` count as trusted. |
| `--board M` | `guides` | Sideboarding in games 2 and 3: `guides` (a frozen guide where one fits, else the default plan), `default` (the default plan for every deck) or `none`. |
| `--guides FILE` | | Guide file from `npm run sim:guides`. Repeatable. Without one, `guides` means the default plan everywhere. |
| `--core-outs N` | 4 | Threat and engine copies the default plan may take out. |
| `--games-csv` | | Also write every game as CSV. |
| `--threads N` | all cores | Results don't depend on it. |

With the team password set on the server, `export TEAM_PASSWORD=...` before `sim:guides` and `sim:push`.

The skilled pilot costs about 0.4 core-seconds a game, so close to a core-second a best-of-three match. Every pairing, control and replay check of a run shares one pool of threads, one game or match a task, so cores don't wait at the end of one study for its slowest game. On a 4-core cloud box, the 11 development decks as single games at 50 pairs without controls take about 5.3 minutes (5,500 games; 7.2 before the speed-up of 2026-12-15), and as best-of-three matches at 30 pairs about 8.5 minutes (3,300 matches; 12.2 before). All 17 meta decks took 40 minutes as single games at 50 pairs with 400-game controls and 47 as best-of-three matches at 30 pairs before that speed-up; they were not rerun, since six of them are held out for calibration (expect roughly 30 to 35). Control decks against themselves are the slowest games. The one-step `pilot` plays four decks at 1,200 pairs in about 35 seconds. `mcts:50` costs about 4 to 6 core-seconds a game, so keep it to small checks.

## Comparing lists of one deck

`run` is the wrong tool for a card swap. The engine shuffles a library by position, and `run` fills the positions in the order a list names its cards, so a list with one card changed draws unrelated hands from the same seeds (three cards swapped in 4c Control: a different opening hand in 40 seeds of 40). The difference between two such runs carries the noise of both, about ±6 points at 400 games each.

`compare` plays the lists on the same deals:

```
./target/release/hillsim compare base.txt with-card-x.txt with-card-y.txt --vs ../harness/decks/meta-2026-12-14/mono-green-landfall.txt ../harness/decks/meta-2026-12-14/izzet-prowess.txt --pairs 400
```

`--vs` takes every path after it up to the next option, so give the lists first and `--vs` after them.

The first list is the base and the others are variants of it, with the same number of main-deck cards. Every list plays every opponent over the same seed pairs, and each variant is reported as its difference from the base with a 95% range taken over the differences seed by seed.

- **Layout.** The lists are laid out slot by slot before the shuffle: the cards every list has come first, by name, then the base's other cards, and a variant keeps every card it shares with the base in the base's slot. A list with one card changed differs from the base in one slot of 60, so from one seed both shuffle alike and the games are the same until the changed card is drawn or a choice differs. The order of a file's lines doesn't matter, and with two lists it doesn't matter which is the base (the difference only changes sign). Variants are lined up with the base, not with each other, so compare two variants by running one as the base. The base's own layout depends on the variants it is run with, so its win rate moves a little from run to run; the differences are what a run measures.
- **Seeds** come from `--seed` and the opponent's main deck. No file name goes in, so renamed files play the same games, and the same opponent deals the same games in every run on one `--seed`. Any other `--seed` gives other deals (the number is hashed, not added). Two opponents with the same main deck would play on the same seeds and are refused.
- **What it prints.** For each opponent, the base's win rate, and for each variant its win rate, the difference with its 95% range (Student's t over the seed pairs), the share of seed pairs where it scored the same as the base, the share of game-1 deals that open on the same seven cards, and how many times the games an unpaired comparison would need for the same range. In the first runs a one-card swap was worth four to five times the games, a two-card swap about three times and a five-card swap under two: the more slots differ, the sooner the games part. With more than one opponent there is a line over all of them, each opponent counting the same. Notes say what the single studies would: cards the card check has not verified (`--trust`), named when they are among the swapped ones, and a guide that could not be used.
- **Units.** `--unit game1` (the default here) plays single games on the main decks, which is also the way to compare two post-board configurations: write each as a list. `--unit bo3` plays matches with sideboarding (`--board`, `--guides`, `--core-outs` as in `run`; game 1 reads none of them). The sideboarded decks are laid out the same way, and each list's plan and the opponent's plan against it are printed by their cards. A difference in best of three is the cards alone only when both sides board the same way against base and variant. A note says when they don't: the opponent's default plan reads the list in front of it, and a guide belongs to one registered 75 and names its opponents, so a changed list gets the default plan where the base has a guide. `--pilot` names the lists' pilot and `--vs-pilot` the opponents'.
- **The report** (`--out`, default `hillsim-compare.json`) holds every list's score in every seed pair, so a difference can be recomputed, each list's study id, digest and replay check, and every list and opponent as it was laid out.
- **Replaying a seed.** `--lists-out DIR` writes every list and opponent as it was laid out for game 1, and `trace` or `usage` on those files with the seed from the report plays the same game. The files are layout files: one card a line in library order under a first line that marks them. An ordinary list says how many of each card, and its reader puts the copies of a card together, which a layout does not. Any command reads a layout file as the deck in that order. The decks after sideboarding are laid out inside a best-of-three run and are not written.

Three cautions. A difference is the card in this pilot's hands: a card the pilot plays badly loses here whatever it is worth to a person, so look at `hillsim usage` for the changed cards first. With several variants the best one looks better than it is: play the one you would pick again with another `--seed`. And the result is against these opponents' lists with this pilot, in games no pilot has yet been shown to play like the public does (see Calibration).

## How a study is built

- **Best of three** (`antikythera-match`). Each seed is played as two matches, one with each deck on the play in game 1. After that the loser of a game chooses, and the pilots always play first. The pair is the sampling unit: the interval is a normal interval over pair scores. Match points (3 a win, 1 a draw) are the spec's primary endpoint.
- **Sideboarding** (`src/board.rs`). Before each game after the first, each deck switches to its configuration for the side it will be on. Since the pilots always play, the loser of the last game is on the play (after a drawn game, whoever chose last chooses again), so the side is known before the choice; the report counts any game where that was wrong (there should be none).
  - A deck uses the newest frozen guide in the guide file whose version has exactly its 75. The branch is the one for the opponent (matched by the opponent's workspace deck name or file name, ignoring case and punctuation) on that side, or for either side, else the unknown-opponent branch. Branches with a condition are skipped, since the simulator can't tell whether it holds; the guide compiler guarantees a plain fallback.
  - **Notes.** With `--board guides`, a plan that isn't the guide as written carries a note: no guide file, no workspace version with exactly this 75 (naming the closest version and the cards that differ), a version without a frozen guide, a guide that doesn't apply, a side without a plain branch (main deck), or conditional branches skipped for this opponent. The note is in the plan's one-line summary, so it shows in the run's output, in the report (`board.note` and `board.summary` per side), in `hillsim board` and `compare`, and on the workspace's Simulated grid (the cell is marked and the detail says what differs). `--board default` and `--board none` are chosen on purpose and carry no notes.
  - Without a frozen guide, the **default plan** (`default-v3`): each card gets a role from its Oracle text (creature removal, sweeper, counterspell, discard, artifact and enchantment removal, graveyard hate, lifegain spells) and a score against the opponent's registered main deck (its creature count, instants and sorceries, artifacts and enchantments, graveyard use, curve). A counterspell is scaled by the share of the opponent's spells its words let it counter (Flashfreeze against a deck with no red or green cards is worth nothing). Targets of the card's own side ("target creature you control") and additional costs don't count. The best sideboard cards replace the weakest situational main-deck cards one for one while the score gain is at least 0.5, eight swaps at most. Situational means an instant or sorcery with a role, or a noncreature permanent all of whose abilities have one. Threats and engines (creatures, planeswalkers, The Ooze, a Case) can go out too, but only for a gain of at least 0.6 and at most four copies (`--core-outs N`; 0 keeps them all). Threats are scored for the matchup: expensive ones lose value against aggro, planeswalkers and bigger creatures gain against control; among equals the more expensive card goes first. About one pairing in seven still makes no swap. It sees the opponent's whole main deck, which a player who has seen one game doesn't. It's a guess: check it with `hillsim board`, and freeze a guide in the workspace where it matters.
  - Each configuration is checked like a registered deck: the same 75, at least 60 in the main deck, and for guides at most 15 in the sideboard. A guide that doesn't apply falls back to the default plan, with a note in the report.
  - Guide card names are compared like the workspace compares them (accents, curly apostrophes, split-card spacing), front face only. If the same 75 is registered more than once, the version with the most recently frozen guide is used.
  - The report gives each side's plan (source, guide id and version, branch per side, cards in and out, main and sideboard counts, and how many post-board games each configuration was played in), and a caveat line. The mode and the plans are part of the study id, and the digest covers which seats sideboarded (unchanged when nobody did), so a changed guide or plan gives a new study and replays stay exact.
  - In the workspace, results with different sideboarding (guides, default, none) are separate grids, like different pilots. Each cell says how both sides sideboarded.
  - The identical-list control sideboards both seats with the deck's plan against itself; the control says how.
- **Single games** (`--unit game1`). Each seed is played twice with the decks' seats swapped; the engine flips for the play from the seed, so each deck is on the play in one game of the pair.
- **Seeds.** Each pairing has its own seeds, derived from `--seed` and the two deck names, the same whatever else is in the run and in whichever order the decks are named. (Before, every pairing used the same seeds, so a deck drew the same hands against every opponent and its results across pairings moved together. No cell was biased, but a deck's average over its opponents was about 1.8 times less certain than its cells suggested.) A change of pilot on the same pairing still plays the same seeds. A changed list does not draw the same hands from them: use `compare` for that.
- **Identical-list control.** Each deck plays itself with seats fixed. Seat 0 should win half. A failed control points to a pipeline, engine or pilot bug. With a 95% interval, about one control in twenty fails by chance, so rerun a failure on fresh seeds (`--seed`) with more matches before hunting a bug.
- **Accounting.** Every match or game ends with a result or as unresolved: a game that hit 50,000 decisions (the match crate counts it as a drawn game; hillsim counts the match as unresolved, never as a draw) or an engine or pilot fault. Seeds and messages are kept to reproduce. Pairs with one unresolved member are left out of the interval, and the report gives the range the win rate could take if every unresolved one went one way.
- **Replay check.** The first tenth of the pairs (at most 20 in best of three, 50 for single games, fewer with `--replay-pairs`) are played again and must match game for game. Each study also has a digest over every game, which a rerun must reproduce on any thread count.
- **Study id.** A hash of the deck lists, the order their cards are named in, pilots, unit, seeds, game cap, hillsim sources, engine commit and card database hash, and in best of three the sideboard mode, both plans and the order of the cards in each plan's decks. The order counts because the shuffle is by position: the same 75 written in another order draws other hands from the same seeds (its `hash` in the report stays the same; the study id does not).
- **Card trust.** Each side lists its main-deck cards not marked verified. Without a trust file every card counts as unchecked.

Every result is labeled exploratory simulation: no pilot passes the calibration check below yet.

## Pilots

`skilled` is the default. It has five parts:

- **Card roles** (`src/profile.rs`): what each card does, read from its Oracle text. Removal, counterspells, sweepers, pump spells and their size, card draw, ramp, cost reductions ("costs {1} less for each Forest"), and lands that make a colour only beside another land type.
- **A rule policy** (`src/policy.rs`) that answers every kind of decision the engine asks: mulligans and what to bottom (a seven whose lands pay for none of its spells goes back, with a land that fetches a basic counted for the basics left in the library, and the land the hand can spare goes to the bottom), which land to play by the colours the hand still needs, what to cast and in what order, targets, attacks and blocks including two blockers on one attacker and blocks made only to stay alive, how combat damage is divided, the legend rule, what to take with a search or a look at the top cards, what to discard, what to take from an opponent's revealed hand, when a sweeper kills enough to be worth it and in which size, when to answer a spell, and when to tap attackers (at the opponent's beginning of combat, the last moment before they are declared).
- **An evaluation** (`src/eval.rs`) of a position from one side: life, creatures by what they threaten, cards in hand by whether they can be cast soon, lands up to what the hand needs, and what the graveyard can still give: a card with a use from there (flashback, harmonize, a creature that returns itself), and the best card that a reanimation or recursion card in hand can take, by that card's own reach and limit. A permanent with an ability that pays again and again (a creature that grows with every land, an enchantment that makes a token with every land, a lifegain trigger) is worth more than its size or cost, so removal goes to it while it is small.
- **A lookahead** (`src/search.rs`). At a decision that matters, each sensible option is tried in a copy of the game: the policy plays both seats until the pilot's next turn begins, and the evaluation scores where that leaves it. Each option is tried on four deals of the cards the pilot can't see, the same four for every option. "Keep the mana open" is one of the options in a main phase, which is how the pilot comes to hold up a counterspell, and so is each play followed by keeping the rest of the mana open (a two-drop with the counterspell still up). Among targets, permanents of one name are tried once while they are alike and separately once they differ (tapped, damaged, with counters or an Aura, attacking or blocking). A pilot looks ahead at about 30 decisions a game.
- **A strategic model for choosing cards** (`src/strat.rs`, `src/cards.rs`). Where an effect offers cards (Stock Up's two of the top five, Duress, scry and surveil, a discard), a card is worth what it does to the chance of winning in the hand it would join or leave, as a model fitted to the pilot's own games reads the position: a sweeper is worth more against four creatures than against none, and removal more with something it kills. See "The strategic model" below.

The pilot never reads hidden cards: every copy is dealt afresh from what could be in the opponent's hand and the libraries (`Engine::determinize`). A decision in the middle of an event can't be dealt afresh, so there the rule policy answers without a lookahead (about one decision in ten of those the lookahead would have taken).

Variants, for checks: `skilled-fast` is the policy alone (about 100 times faster), `skilled:N` tries N deals instead of 4, `skilled-deep` looks ahead to the pilot's second turn, `skilled-hand` and `skilled@FILE` choose the evaluation, and `skilled+FILE` the strategic model that chooses cards (`skilled+cards.tsv@score.tsv` for both). Two more families measure what the parts are worth and where:

- `skilled-no` with letters leaves kinds of decision to the policy alone: `A` attacks, `B` blocks, `P` what to cast or activate, `L` which land to play, `I` targets and modes. `skilled-noAB` looks ahead at everything but combat. Two letters are not kinds of decision: `T` takes away the "this play, then keep the mana open" options, and `C` has the rules choose cards by cost and lands. `skilled-noCT` is the pilot of the third round, game for game.
- `skilled-nest` has the imagined opponent look ahead too on its own turn (two deals) where the policy alone played it, `skilled-nestall` also at its responses on the pilot's turn, and `skilled-nestboth` has the pilot's own later decisions inside a lookahead looked ahead at as well. They cost 10 to 60 times as much a game.

`pilot` is the first pilot: Antikythera's one-ply greedy agent plus a mulligan rule (keep 2 to 5 lands at seven and six, keep any five) and a bottom choice (a land if more than half the hand is land, else the most expensive spell). `pilot-aggro` also attacks with everything when its creatures kill in two swings and its clock beats the opponent's. `greedy`, `random` and `mcts:N` are the engine's stock agents, there to check that a finding holds across pilots.

Two findings about the older pilots that change how to read their results:

- **Combat damage.** When an attacker's damage has to be divided, the engine's first option gives all of it to the first blocker. `pilot`, `pilot-aggro` and `greedy` take the first option, so in every earlier study a blocked trampler dealt nothing to the player and a double-blocked attacker hit one blocker. The skilled pilot divides damage itself.
- **Seat bias.** The first controls found a seat bias in greedy (helpful player-targeted spells such as Practiced Offense were aimed at player 0 from both seats). It is fixed in the fork.

### The strategic model

`src/strat.rs` is a model of who wins from a position, read the way a player reads one when choosing a line. Its 55 inputs are for the player whose turn is starting and for the other player, each on its own: life, creatures and other permanents, mana, cards in hand, how much of next turn's mana the hand can use, lands short of the hand or spare, what each side's attack takes and who is ahead in the race, evasive power, removal in hand with and without a creature it kills and the worth of the best one, a sweeper in hand against the other side's extra creatures, counterspells and mana held open, planeswalker loyalty, how many creatures a sweeper in the other deck would take and threats kept back from it, card draw, who is ahead if the game goes long, and the hand-set evaluation as one input. It has no weight for any card by name, so it can't learn that a deck wins, only what a position is worth.

The weights are a logistic regression on the pilot's own games:

```
hillsim strat-dump DECK... --pilot skilled-noC --games 100 --seed 2 --out d2.f32
python3 analysis/fit_strat.py d2.f32 --out weights.tsv
```

`strat-dump` plays every pairing of the decks (mirrors too) and writes the inputs at the start of each turn with whether the player on turn went on to win. Runs with different seeds (below 512) can be fitted together. `--explore 8` (the default) takes 8% of a player's own main-phase decisions at random, so the games pass through positions the pilot would not choose. `fit_strat.py` holds back one game in ten and prints, on those, the log loss and how often the favoured side won, for the model and for the hand-set evaluation alone, then the weights by size of effect and how far the model is off deck by deck. Use the development decks only. Give `--pilot skilled-noC` so that the games don't depend on the weights being replaced.

The shipped weights (`src/strat_weights.tsv`, fitted to 6,600 games of the 11 development decks) are used for card choices. They cost about 20% of run time (9% to 49% by deck; the players inside a lookahead choose cards this way too); `skilled-noC` runs without them. On held-back games they predict the winner a little better than the hand-set evaluation (log loss 0.535 against 0.556). `skilled+FILE` chooses cards by another weights file, and `skilled@FILE` scores the lookahead with one (`skilled@src/strat_weights.tsv` for the shipped weights). A run stops before its first game if a file doesn't read. The name of a `+FILE` can't hold an `@`.

What the card choices read and don't: an offer is read when the effect's text says where the card goes (into the pilot's hand, a discard, a card out of a hand it is shown); any other offer, such as a card to exile from a graveyard, stays with the rules, and so does which land to take. Cards of the other player's hand that no effect shows are never read: in the copy of the position the model looks at they are dealt afresh from their hand and library together, as many as they hold. That is one deal, where a lookahead tries four.

`analysis/sides.py BASE REPORT...` prints the spell decks' share of games against the creature decks in each report, and each report's change from BASE pairing by pairing with a range from the spread over pairings: the number the calibration gap comes down to (see `results/2026-12-14-skilled-pilot.md`).

### What was tried and left off

- **A fitted position model** (`src/value.rs`, `hillsim value-fit DECK...`). A logistic model of who wins from a position, fitted on self-play: counts for each side, what is in play, in hand and in the graveyard card by card, and the hand-set evaluation as one input. It uses game results only. On 66,000 games it predicts the winner of a held-back position 74% of the time, but a pilot that scores its lookahead with it was level with the hand-set evaluation head to head (50.3% over 1,320 games, range 47.6 to 53.0), so no weights are shipped (`src/value_weights.tsv` is empty) and `skilled` uses the hand-set evaluation. `skilled@FILE` plays with a weights file, and a run stops before its first game if the file doesn't read.
- **The strategic model as the lookahead's evaluation** (`skilled@src/strat_weights.tsv`). It predicts held-back winners better than the hand-set evaluation and passes a few more test positions (90% of seeds against 89%), but head to head it wins 48.9% of 4,400 games against the default pilot, the spell decks' share against the creature decks does not move, and it costs 11% more run time. On a first build the spell decks gained two points with every deck on it and nothing with only the spell decks on it: when both decks of a pairing change pilot, split a gain by who changed (`--pilot-for`) before believing it. The numbers are in `results/2026-12-15-fitted-evaluation.md`.
- **A spell before the land.** The lookahead at the land drop only compares lands. A version that also tried a card-drawing spell before the land, and the land before a spell the policy puts first, was worth 0.2 points (standard error 0.4) to the deck that had it over 11,000 games (a comparison only half paired, see the write-up), and with every deck on it the spell decks lost 1.5 points (0.7) to the creature decks. Left out; the numbers are under "Third round".
- **A longer lookahead.** `skilled-deep` won 47.4% against `skilled` over 880 games (range 44.1 to 50.7) at about twice the cost. A lookahead inside it (next point) did not rescue it.
- **A lookahead inside the lookahead** (`skilled-nest`, `-nestall`, `-nestboth`). The idea was that options are compared through futures a weaker player plays out. On 4c Control against Mono-Green Landfall it changed nothing for either side or for both (20% to 28% for 4c Control over 100 games each, 25% without), at 10 to 60 times the cost.
- **Evaluation weights by deck** and **a pilot that sees the hidden cards** were tried on scratch builds and are not in the code: no set of weights for life, board and hand was better beyond noise for a spell deck than the plain evaluation (the defensive ones were 3 to 13 points worse), and seeing the opponent's cards was worth 2 to 6 points to a spell deck and 8 to Mono-Green.

The numbers of the others are in `results/2026-12-14-skilled-pilot.md` under "Second round" and "Third round".

## Calibration

`analysis/calibrate.py OUTSIDE REPORT... [--set dev|held|all]` scores a report against the public matchup matrix in `data/` (several reports of the same pilots on different seeds are pooled). It reports, over the cells with at least 20 public matches:

- **gap**: the match-weighted mean difference between simulated and public win rate, beside the gap sampling noise alone would give;
- **extra error**: what is left of the gap once sampling noise is taken out, in points;
- **r**: the correlation of the two win rates around 50%, beside what a perfect simulator would get from these sample sizes;
- **slope**: public results against simulated ones on the logit scale, through even odds (1 is calibrated, 0 is no signal). The simulator's own sampling noise pulls the slope toward zero, so it is given corrected for that noise and raw, the raw one beside what a perfect simulator would show;
- **favourite**: how often the simulator names the same favourite where the public cell is clearly not even.

A report passes with extra error of 7 points or less, a corrected slope of at least 0.5 and the favourite right in at least 70% of clear cells. A game-1 report is turned into match win rates with p²(3 − 2p). r and the slope count every cell from both decks' sides, so they don't depend on which deck is listed first, and two decks that share a public archetype (4c Sacrifice and Jund Sacrifice) are averaged into one cell. The simulator's sampling error is taken from the report's own interval for each pairing.

A second block scores the same cells with each deck's overall strength in the simulator taken out: the simulated log-odds of a pairing minus the difference of the two decks' average log-odds against every other deck in the report. What is left is how much better or worse the pairing goes than the two decks' averages say. It separates two kinds of error: a deck that is too strong or too weak against everyone (mostly how well the pilot plays that deck) and a pairing that goes wrong on its own. It is a diagnostic; a report passes or fails on the first block. The first line also gives the gap of calling every cell even, the bar any estimate has to beat, and each block ends with the best the simulated numbers could do as they stand: scaled by one factor fitted on the other cells, with the gap measured on the cell left out.

The thresholds were set before any tuning. The way r and the slope are computed was corrected after an independent review and before any held-out result was read: the first version depended on the order of the deck names and compared the slope with a reference that left out the simulator's noise.

The decks were split once, before any tuning. Six are held out: `azorius-control`, `dimir-control`, `izzet-mission`, `jund-sacrifice`, `4c-sacrifice`, `mono-red-aggro`. A cell is held out if either deck is. Pilot work looks only at the other eleven: no traces, card usage or matchup numbers of the held-out decks. The held-out cells are scored once a round, as summary numbers. Whoever tunes on a held-out result has to say so, and from then on those cells are development cells.

Results so far are in `results/2026-12-14-skilled-pilot.md`. No pilot passes.

## Test positions

`hillsim positions positions` plays the pilot from set boards and says whether it made the play a strong player makes there: 63 positions on tempo, card advantage, roles, threats and answers, sequencing, combat, instant speed, mulligans and card selection, from strategy articles and from our worst matchup. It answers a different question from calibration: which plays the pilot gets wrong, not how often it wins. `--pilot NAME` tests another pilot, `--only TEXT --verbose` shows what it did in one position, `--show` prints the boards, and `--check` (also run by `cargo test`) makes sure every position can be passed. The format is in `positions/README.md`, the first results in `results/2026-12-15-test-positions.md` and the default pilot's since then (89% of seeds, 53 positions on every seed, 6 on none) in `results/2026-12-15-fitted-evaluation.md`.

## Diagnostics

- `hillsim trace A B --seed S` prints one game turn by turn. `--explain` adds what each lookahead weighed, `--verbose` adds passes and taps, `--on-play 0|1` fixes who starts. S is a game's own seed (`game_seed` in the games CSV, or a study's `base_seed` plus the pair's number); `--second` prints the second game of that pair, where B has the first seat.
- `hillsim usage A B --games N` plays game 1s and prints, per deck, its win rate, mulligans, attacks, blocks and damage a game, and for each card how often it was seen and cast, on which turn, how often on the opponent's turn, and how often it was stuck in hand at the end. The last two columns are the games with the card in the hand the deck kept (`opened`) and the share of those it won (`won%`): set beside the deck's overall win rate, they show which cards the deck wins and loses with in this pairing under this pilot. With 1,000 games a four-of is in about 400 kept hands, so differences under 5 points are noise. A card cast under another name (the second half of a split card) shows as cast without being seen, and lands that left play are undercounted.
- `hillsim usage A B --overrules` also prints, per deck, how often the lookahead chose something else than the rule policy would have, and the pairs seen most often ("cast Stock Up" against "keep the mana open"), with the mean margin in the evaluation's units (past about 100, a game was won or lost inside the lookahead). A pair that comes up again and again is a rule the policy lacks.
- `hillsim cards DECK...` prints every distinct card with its rules text, and `hillsim bench A B` times engine copies and short play-outs.
- `analysis/versus.py X Y DECK DECK...` compares two pilots: each pairing is played twice on the same seeds with the pilots swapped, so the decks' own strength cancels.

## Not yet

- **Pilots that pass calibration.** What is known to be missing is in `results/2026-12-14-skilled-pilot.md`, and what a fitted evaluation did and did not change in `results/2026-12-15-fitted-evaluation.md`.
- **Unverified-card exposure per game** (share of games where an unverified card was actually played) needs the event log; today a card counts if it is in the deck.
