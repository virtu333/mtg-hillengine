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

A hand is sampled slot by slot, each card weighted by the likelihoods for that slot. The keep check depends on the whole hand, so it is applied by drawing several candidate hands and resampling them. The model never assigns zero, since people misplay.

**Strength** is the exponent β that every behavioural likelihood is raised to. "Counts" (0) uses decklist and card counts only. "Standard" (0.5) takes the square root. "Full" (1) applies the model as written. This follows Dave's spec (Phase-Hand-Reading.md).

**Decklists.** Under open decklists, the bot knows the opponent's registered game-1 main deck, never their post-sideboard 60. Under closed decklists, it is given candidate lists (gauntlet or meta decks, each with a prior weight). The posterior over those lists is the prior times the multivariate hypergeometric chance of the cards seen so far, with a small per-copy allowance for flex cards a list doesn't contain. Each sampled world draws a list from that posterior. If an assumed list runs short, the remaining hidden slots become blank "Unknown card" faces, so no real card is ever left in place.

## Turning it on

* **Native or tests:** `config.with_hand_reading(strength, k)`, and optionally `hand_reading.decklists = DecklistKnowledge::Closed(lists)`.
* **WASM bridge:** put the options on the difficulty label, for example `Medium+read=standard`, `Medium+read=full+k=2`, or `Medium+read=standard+lists=closed`. Every bridge entry point, including the scoring workers, passes the label through. Closed lists are installed per engine instance with `set_ai_closed_decklists(json)`.
* **Measuring:** in `ai-duel` single-matchup mode, set `PHASE_AI_P0_READING` / `PHASE_AI_P1_READING` (a strength) and optionally `PHASE_AI_READING_SAMPLES`.

## Known gaps

* **Face-down permanents** (manifest dread, disguise, cloak) keep their real identity in the sampled world. Hand reading doesn't resample them yet.
* **Played-instead-of reads aren't modelled yet.** These are reads from what a player chose over what (Otter over Talent, a basic over Spirebluff Canal), and the stack-response reads in Dave's spec. Only passes and land drops count as evidence.
* **Card ids.** The `card_id` of a resampled hidden card is still the real card's instance id. Upstream notes that the scoring path never reads it, but the fairness test only checks names and order.
* **Observation timing.** Observations come from the states the bot sees when it is asked to decide. If the bot is never asked during an opponent's end step, it gets no non-play evidence for that turn. That costs evidence but never fairness.

## How the same model could serve hillsim (not built)

hillsim's skilled pilot (`sim/src/search.rs`, `Skilled::evaluate`) already averages each candidate over fresh deals of the hidden cards. The deal comes from Antikythera's `Engine::determinize` (`antikythera-core/src/view.rs`), which redraws the opponent's hand uniformly from their real remaining cards. Adding hand reading would take three pieces:

1. **Observation log.** The sim sees every event, so it can build the same per-turn public snapshots as `ObservationLog::observe`: hand and library sizes, land drops, and untapped lands with their colours at the end step. It would do this from each seat's view after each turn. This is simpler than in Phase because the sim is never missing a step.
2. **Weighted deal.** Give `determinize` an optional per-opponent hand sampler, so the redraw of the hand slots uses the belief's slot weights (the same `sample_hand` algorithm) instead of a uniform shuffle. The library gets the remainder. Ideally the belief would live in a small engine-neutral crate (Dave's `hand-range` idea), taking only card faces (type, cost, colours, flash) and the log. Phase and the sim would each supply an adapter.
3. **List knowledge.** Today the sim deals from the real remaining cards, which is open-list knowledge plus exact post-board knowledge. Closed-list studies would deal from the candidate-list posterior instead. Default sideboarding also sees the opposing main deck (`sim/src/matches.rs`). Those runs need a separate label.

Study design: the sim's valid use is comparing variants under the same pilot (see `sim/results/2026-12-14-skilled-pilot.md`). So the first study would be paired: the same seeds and decks, with pilot reading strength 0 against Standard against Full. It would report the win-rate change, how often decisions change, and the cost per game. The calibration report found that even full hidden information barely moved 4c Control against Mono-Green (23% to 26% in 100 games). So we should not expect better reads alone to close the sim's gap with public data. The first payoff is likely in matchups where holding up interaction matters.
