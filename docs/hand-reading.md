# Hand reading for the Phase bot

Thread "Give the Phase bot hand reading", December 2026. Code: `engine/phase/crates/phase-ai/src/hand_reading.rs`, with hooks in `determinize.rs`, `search.rs`, `config.rs`, `session.rs`, and the WASM bridge (`engine-wasm/src/lib.rs`).

## What changed

Upstream Phase plays with perfect information. Every difficulty searches the real game state, so the bot can see your hand and both libraries in order. Upstream made that choice on purpose because it keeps the bot stronger. We don't want it for team practice.

With hand reading turned on, the bot never decides on the real state. At each decision it does four things:

1. It records what the table can see in an observation log kept on the AI session: the active player's step, hand and library sizes, land drops, which lands they control and which are untapped (with their colours), and on turn 1 how many cards each player kept.
2. It builds a **belief** over each opponent's hand from that log and the opponent's decklist.
3. It builds one **sampled world**. Every card the bot cannot know is replaced or reordered: the opponent's hand is drawn from the belief, their library is filled from the rest of their list, the bot's own library is shuffled except for cards it has seen there, and the game's random generator is reseeded. The bot's own hand and every public zone stay exactly as they are, so the bot's legal actions are the same as in the real game.
4. It runs the normal Phase decision code (search, combat, every shortcut) inside that world. With `k > 0`, the search also averages over `k` more worlds drawn from the same belief. In the browser, each scoring worker builds its own world, so the pool of workers gives the same kind of averaging.

The chosen action is then checked against the real game's decision contract, as it always has been.

## The belief

Each piece of evidence is a likelihood: how likely the opponent's play was if they held a given card. It applies only to the hand slots that were already in hand when the evidence was seen. That count is the hand size now minus the cards that have left the library since. This is a lower bound, so old evidence fades as the hand turns over.

| Evidence (per opponent turn seen through its end step) | Cards it marks down |
|---|---|
| No land drop | Lands (they'd have played one) |
| Mana left untapped at end of turn | Sorcery-speed cards whose cost and colours fit that mana. Instants and flash cards are exempt, because holding mana up for them is normal. |
| Land drop entered tapped | Sorcery-speed plays that needed exactly one more untapped land (half weight), and instants (weak) |
| Kept hand (turns 1 to 5) | Hands whose land count would be an unusual keep |
| Cast something smaller than their mana allowed (a two-drop on three lands, one left) | Sorcery-speed cards bigger than what they cast that the leftover mana couldn't pay for but the turn's lands could: "a two-drop instead of the three-drop" |
| Played a land other than a fast land while a fast land would still enter untapped | Fast lands (Spirebluff Canal and the like): a basic over a fast land early says they don't hold one |
| Let an opposing spell resolve with mana up (any time, not just their turn) | Counterspells they could have cast with that mana |
| Cast nothing during another player's turn, with mana open at its end | Flash creatures they could have paid for; instant removal (weakly), when that player had a creature to hit |

Every mana read counts sources the way the table sees them: one untapped land is one source of the colours it makes, so a Plains and an Island can pay {W}{U} but not {U}{U}. Hybrid, two-generic hybrid ({2/U}), colourless ({C}) and colourless hybrid symbols are each matched to a source; Phyrexian symbols count as paid with life.

The stack read watches each spell on the stack with every other player's untapped lands. When the spell leaves the stack and a player cast nothing in the meantime, that player let it resolve.

**Top of the library.** When an opponent may cast cards from the top of their library (Eladamri, Korvecdal; Future Sight) and ends their turn without doing so, the read covers their top card instead of their hand: cards of the allowed types they could have cast become less likely to be on top (strongly if the mana they left up could pay for it, weakly if the turn's lands could). It holds until their library changes. The sampled world draws its top card from that read.

A hand is sampled slot by slot, each card weighted by the likelihoods for that slot. The keep check depends on the whole hand, so it is applied by drawing several candidate hands and resampling them. The model never assigns zero, since people misplay.

**Strength** is the exponent β that every behavioural likelihood is raised to. "Counts" (0) uses decklist and card counts only. "Standard" (0.5) takes the square root. "Full" (1) applies the model as written. This follows Dave's spec (Phase-Hand-Reading.md).

**Decklists.** Under open decklists, the bot knows the opponent's registered game-1 main deck, never their post-sideboard 60. Under closed decklists, it is given candidate lists (gauntlet or meta decks, each with a prior weight). The posterior over those lists is the prior times the multivariate hypergeometric chance of the cards seen so far, with a small per-copy allowance for flex cards a list doesn't contain. Each sampled world draws a list from that posterior. If an assumed list runs short, the remaining hidden slots become blank "Unknown card" faces, so no real card is ever left in place.

**Reveals and looks.** Cards the bot has seen stay exactly what they are. A hand revealed by Thoughtseize or Duress is pinned through the engine's knowledge facts (CR 701.20a). Evidence from before the reveal then covers only the cards drawn since, so a read never lands on a card the bot has seen. A library card the bot's own view shows, such as a top card seen with Mishra's Bauble or one Eladamri, Korvecdal lets its controller look at, keeps its identity and its place. The engine's own visibility rule (`library_ids_hidden_from`) decides which those are.

## Fairness

A second outside review (December 15) listed ways the real game could still reach the sampled world. Each was reproduced with a test before it was fixed: two real states that differ only in what the bot may not see must give the same world. All five tests fail with the fix taken out.

* **Post-board list.** The AI session analyses each deck (profile, archetype, plan, synergy) from the current main deck, which after sideboarding is the opponent's real 60. In a sampled world the opponent's deck pool now holds the list the bot assumes (the registered list, or under closed lists the candidate list drawn for that world), and `AiSession::for_world` re-analyses the opponents from it. Remaining-deck counts read the same pool.
* **Back faces.** A sampled card kept the real card's back face, so a modal double-faced card with a land back still offered a land play. Sampled cards now carry their own back face. A test compares the legal actions of the two worlds.
* **Face-down cards.** Cards exiled face down were subtracted from the unknown pool by their real identity. They are now unknown slots, resampled like hand cards.
* **Opening hand.** The kept-hand count could be read before mulligans finished. It is read only once the pregame is over.
* **Stale library pins.** A card revealed once and later shuffled away stayed pinned to its place. The engine's library visibility now decides.

Two more fixes: a browser scoring worker reseeds its copy of the game, which made the observation log think a new game had started at every decision (the log now maps the worker's seed back to the game's), and labels such as `VeryHard+read=standard` now use the VeryHard worker pool (the client matched the label exactly). Forced decisions, with one candidate, skip building a world.

## Turning it on

* **Native or tests:** `config.with_hand_reading(strength, k)`, and optionally `hand_reading.decklists = DecklistKnowledge::Closed(lists)`.
* **WASM bridge:** put the options on the difficulty label, for example `Medium+read=standard`, `Medium+read=full+k=2`, or `Medium+read=standard+lists=closed`. Every bridge entry point, including the scoring workers, passes the label through. Closed lists are installed per engine instance with `set_ai_closed_decklists(json)`.
* **Measuring:** in `ai-duel` single-matchup mode, set `PHASE_AI_P0_READING` / `PHASE_AI_P1_READING` (a strength) and optionally `PHASE_AI_READING_SAMPLES`. `PHASE_AI_P0_DIFFICULTY` / `PHASE_AI_P1_DIFFICULTY` play one seat at another preset. `PHASE_AI_SEAT_STREAMS=1` gives each seat its own policy generator, and under measurement a reading seat's worlds are seeded from the game seed and the state, so changing one seat's settings leaves the other seat's draws alone. `PHASE_AI_CALIBRATE_OUT=<file>` writes each seat's reads of its opponent at Counts, Standard and Full at every checkpoint, with the hand the opponent really held; `harness/phase/hand_read_calibration.py` scores them.
* **Bot style (the team bot):** the workspace Play sheet's Bot row picks Strongest (the default) or Typical player and sends `?style=`. The client maps it in `teamBotDifficulty` (`teamtable/TeamStart.tsx`): Strongest is `Medium+read=standard`, Typical player is `Easy+read=standard` (see "Round three measurements" for why). `?read=` still overrides the strength, and `?read=perfect` gives upstream's all-seeing bot for testing; the sheet no longer offers it.

* **The team bot's list knowledge:** the workspace Play sheet has Open and Closed under Lists. Closed sends `?lists=closed`; the client then installs the team's decks (the team-decks feed, ours and the gauntlet, equally weighted) as the candidates before the bot's first decision (`adapter/aiHandReading.ts`, `config/teamClosedDecklists.ts`).
* **The bot's reads, for the after-match compare:** the bridge records the bot's read of each opponent at the end of each of their turns and after each reveal, 48 sampled worlds each. `get_ai_hand_reads()` (adapter `getAiHandReads()`) returns `[{ game, turn, opponent, reason: "end_of_turn" | "reveal", read: { hand_size, cards: [{ name, chance }], evidence, lists } }]` for the match so far. Installing a game clears it, so a reload mid-match loses the earlier reads. In `ai-duel`, `PHASE_AI_READS_OUT=<file>` writes the same records per game.
* **Reading a hand for a player** (the practice panel): `hand_reading::read_hand(log, state, observer, opponent, reading, samples, seed)` returns the opponent's hand size, the chance each card name is in hand, the evidence the read rests on (`EvidenceNote`: kept hand, no land drop, mana left up, tapped land drop, curve, land choice, passed on a spell, top card unplayed, each with its turn), and under closed lists the chance of each candidate list. It works for any seat because it reads only what `observer` may see. The `ObservationLog` must have observed the game's states up to `state`; a replay can feed it every state in order.

## Measured strength

`ai-duel` at Medium, seed 1000, 100 games per run. Each matchup ran three times on the same seeds: both seats with perfect information, then seat 0 reading at Standard, then seat 1 reading at Standard. The table gives the reading seat's wins against that same seat's wins when both see everything.

| Matchup | Seat 0 reads | Seat 1 reads | Time per game |
|---|---|---|---|
| Red mirror | 53 vs 54 | 46 vs 46 | +15% |
| Green mirror | 48 vs 56 | 57 vs 44 | +14% to +20% |
| Blue mirror | 57 vs 50 | 42 vs 50 | +2% |
| Prowess mirror | 49 vs 47 | 50 vs 51 | about the same |
| Azorius vs Prowess | 2 vs 1 | 96 vs 99 | about the same |
| Delver vs Green | 43 vs 45 | 56 vs 55 | +26% to +44% |

Across the 1,200 games the reading seat won one game more than the seeing seat did (the noise on 100 games is about ±10). So at Medium, taking perfect information away costs no strength we can measure, and the bot is a bit slower. Medium's search is shallow and rarely uses the opponent's hidden cards, which probably explains it. Stronger presets weren't measured.

## Round three measurements

`ai-duel`, 100 games per run, with each seat on its own policy stream (`PHASE_AI_SEAT_STREAMS=1`), so a change to one seat leaves the other seat's draws alone.

**Reading strength at Medium** (seed 1000). Of the four matchups run, three were too one-sided to say anything (Blue Control lost every game to Black and almost every game to Green, and Azorius lost 92 to 7 to Gruul). In Delver against Green, the reading seat won 36 to 45 games against 42 (seat 0) and 58 (seat 1) when it saw everything, for every strength: inside the noise of about ±10.

**Reading at VeryHard** (seed 2000; reading seat's wins against that seat's wins when both see everything):

| Matchup | Seat 0 reads | Seat 1 reads |
|---|---|---|
| Green mirror | 55 vs 53 | 48 vs 47 |
| Red mirror | 48 vs 49 | 49 vs 51 |
| Delver vs Green | 49 vs 49 | 49 vs 51 |

So reading costs no measurable strength at VeryHard either.

**Presets** (both seats reading at Standard). VeryHard against Medium, each seat once: green mirror 52 and 52, red mirror 43 and 47, Delver vs Green 37 (VeryHard Delver) and 53 (VeryHard Green), prowess mirror 54 and 57 (one run hit the action cap). VeryHard won 48% of 700 games and took about 2.5 times as long. Easy against Medium: Easy won 332 of 800 (41.5%). Medium is therefore the strongest preset we can measure here, and Easy a clearly weaker one.

**Calibration** (reads at all three strengths from the same checkpoints, against the hand really held; 2,683 checkpoints in two matchups). Brier score over all card names: Counts 0.1542, Standard 0.1529, Full 0.1532. Over the names the evidence moved by more than 0.1: Counts 0.2119, Standard 0.2044, Full 0.2071. The reads move cards the right way (marked-down cards were held 19.5% of the time against a 33.6% prior), and Full overshoots a little, so Standard is the best-calibrated strength. The opponents were Phase's own bots, not people.

**Multiple worlds** (`k=3`, Medium) didn't change win rates in Delver vs Green (36 and 64 against 36 and 55 for one world) and roughly doubled the time per game, so it stays off by default.

**Open issue:** one run (Azorius vs Gruul, seat 1 reading at Counts) never finished; one VeryHard prowess-mirror game hit the 10,000-action cap. Neither was traced.

## Known gaps

* **Same-cost choices.** "Otter over Talent", a choice between two cards of the same cost, isn't modelled: it needs a model of which card a player prefers, not just what they could afford. The curve read only covers choosing a smaller play over a bigger one.
* **Stack reads cover counterspells only.** Combat tricks and removal held through combat aren't read yet. Flash creatures and removal held through a whole turn are.
* **Mana from creatures and rocks** isn't counted in the curve and stack reads, only lands.
* **Card ids.** The `card_id` of a resampled hidden card is still the real card's instance id. Upstream notes that the scoring path never reads it, but the fairness test only checks names and order.
* **Hand-set likelihoods.** The rates are fixed numbers; they don't yet depend on the turn, the archetype or the board, and they aren't learned from games. The calibration runs score them against Phase's own bots, which don't play like people.
* **`score_candidates`** (the public scorer without a session, used only by upstream tests) doesn't apply hand reading. Every decision path does.
* **Observation timing.** Observations come from the states the bot sees when it is asked to decide. If the bot is never asked during an opponent's end step, it gets no non-play evidence for that turn. That costs evidence but never fairness.

## How the same model could serve hillsim (not built)

hillsim's skilled pilot (`sim/src/search.rs`, `Skilled::evaluate`) already averages each candidate over fresh deals of the hidden cards. The deal comes from Antikythera's `Engine::determinize` (`antikythera-core/src/view.rs`), which redraws the opponent's hand uniformly from their real remaining cards. Adding hand reading would take three pieces:

1. **Observation log.** The sim sees every event, so it can build the same per-turn public snapshots as `ObservationLog::observe`: hand and library sizes, land drops, and untapped lands with their colours at the end step. It would do this from each seat's view after each turn. This is simpler than in Phase because the sim is never missing a step.
2. **Weighted deal.** Give `determinize` an optional per-opponent hand sampler, so the redraw of the hand slots uses the belief's slot weights (the same `sample_hand` algorithm) instead of a uniform shuffle. The library gets the remainder. Ideally the belief would live in a small engine-neutral crate (Dave's `hand-range` idea), taking only card faces (type, cost, colours, flash) and the log. Phase and the sim would each supply an adapter.
3. **List knowledge.** Today the sim deals from the real remaining cards, which is open-list knowledge plus exact post-board knowledge. Closed-list studies would deal from the candidate-list posterior instead. Default sideboarding also sees the opposing main deck (`sim/src/matches.rs`). Those runs need a separate label.

Study design: the sim's valid use is comparing variants under the same pilot (see `sim/results/2026-12-14-skilled-pilot.md`). So the first study would be paired: the same seeds and decks, with pilot reading strength 0 against Standard against Full. It would report the win-rate change, how often decisions change, and the cost per game. The calibration report found that even full hidden information barely moved 4c Control against Mono-Green (23% to 26% in 100 games). So we should not expect better reads alone to close the sim's gap with public data. The first payoff is likely in matchups where holding up interaction matters.
