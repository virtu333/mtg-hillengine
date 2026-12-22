# Positions from a recorded team game (2026-12-18)

> **Correction, 2026-12-22.** Where this page sets the spell decks' share of games (about 37% to 38%) beside the public 48% and 54%, it compares games, every pairing alike, with matches weighted by how often a pairing is played. Like for like the simulator stood at about 24% (60 days) and 27% (30 days). Changes from one pilot to another are not affected. See `2026-12-22-review-fixes.md`.

Exploratory. One recorded match, so every number here is small. It says how often the pilot plays a turn the way a teammate played it, which is not the same as playing it well.

## Summary

- A recorded Phase game now becomes hillsim test positions: `phase-decisions --positions` writes the board at every point a board alone can set up, with the plays that followed, and `hillsim import-positions` writes a `.pos` file from it (`positions/README.md`, "Recorded games"). A position is kept only if the simulator replays the recorded plays on it, one for one.
- The only recorded team match so far (three games, Dimir Control against Azorius Momo) replays whole in Phase (1,309 decisions, none lost) and gives 186 positions. The simulator replays 127 of them as played: 73 for the development deck (Azorius Momo) and 54 for the held-out one. The others are set aside, each with its reason.
- The real positions stay out of this repository. They are in the project's shared files (`sim/real-positions/`).
- On the development seat the skilled pilot made exactly the player's plays in 42% of the 19 turns it played from the start, and in 67% of the 36 turns it picked up part way through. On the other player's turn it agrees almost always (99%), because in 14 of those 15 positions the player did nothing.
- **A longer lookahead does not agree more.** Three turns ahead: 38% of own turns, against 47% for the default pilot now. The rules alone: 39%. An earlier run to the end of the game with 16 deals, at 15 times the cost, was no better either. Three turns ahead also moves nothing in the development-deck calibration (spell decks win 37.5% of 3,000 games against 38.1%, a change of −0.6 points, between −2.9 and +1.6).
- **One play the record showed is fixed.** The player sent two fliers at a planeswalker together; the pilot sent an attacker there only if it removed the planeswalker alone, and spent a removal spell on it. Attackers now go together, only as many as it takes. Own turns played as the player did go from 42% to 47% (that one turn), and the hand-written positions from 82% to 84% of seeds (two that failed on every seed now pass).
- **That fix does not help calibration.** With it the spell decks win 37.4% against 38.1% (−0.7 points, between −1.5 and +0.1): the creature decks now remove Dimir's planeswalkers more often. It is the right play and it moves the number slightly the wrong way, within noise.
- The held-out seat (Dimir Control) was scored once: 18% of 16 own turns the same, with 1.2 plays a turn that the player did not make. The pilot does more with a control deck's mana on its own turn than the player did.
- What is needed next is more recorded games, not a deeper search. One match gives 19 own turns of one deck.

## What was built

**Phase (`engine/phase/crates/server-core/src/position.rs`).** The exporter replays a decision log as the review code does and stops at every clean point: a player has priority or is about to declare attackers, the stack is empty, no mana is floating and no attack is under way. It writes a position there if it is the first of the turn or if the player to act does anything but pass. A position holds both seats' zones (hands and library order included), each permanent's state (tapped, summoning sick, damage, counters, what it is attached to, a chosen colour or type), the turn, step and lands played, the plays made earlier in the turn, and the plays made from there to the end of the turn with their targets, steps, X, how a spell was cast, and what they answered. A play it cannot describe (crewing, a card turned face up) is written as `other`, so the list is never taken for more than it is. A turn that was not replayed whole, was cut short by a concession, or holds a takeback is flagged. A mulligan decision is a position of its own kind. Player names are left out.

**Antikythera (`engine/antikythera`).** A scenario can now say what a mid-turn board needs: a permanent is `sick` or `damaged N` or has `chosen X`, and a player has already played a land (`lands_played A: 1`).

**hillsim (`src/real.rs`, `src/positions.rs`).** The importer writes each position for the seat it asks: the turn's first position for both seats ("own turn", "their turn"), a later one for the player who acted ("rest of the turn"), and the first hand ("mulligan"). The seat's recorded plays are `want` lines and the position ends with `only`, so any other play breaks it. The other seat is scripted to make its recorded plays in order, at the targets it chose (`foe as played`).

A position with `only` is also counted play by play: the share of runs with exactly the recorded plays, the share whose first play was the recorded one, the share of recorded plays made, and the plays made beyond them.

## What is kept

A position is written to `dev/` or `held/` only if:

- every play in it is one a line can say in full: not a spell with X, one cast another way (warp, evoke, flashback), an ability of a card with several, or a play of a kind with no line;
- once set up, the creatures have the power and toughness the table showed, nothing is on the stack and no card or life has moved (this engine runs the start step from its top, so a trigger the table had already resolved would happen again), and this engine offers no play the table had ruled out;
- a guide that makes the wanted plays gets through the turn on three seeds making them one for one and no other, while every play, target, attacker and block of the other seat's script happens.

An independent review of the first version found that check too loose in several ways (one cast could answer for two lines; a begin-combat trigger fired a second time; a planeswalker could be activated twice). Each is now a test in `real.rs`, and the numbers here are from the stricter check. They are lower in count and about the same in what they say.

| | |
| --- | ---: |
| decisions in the log | 1,309 |
| not replayed by Phase | 0 |
| positions exported | 186 |
| written for the development seat | 73 |
| written for the held-out seat | 54 |
| set up, not replayed as recorded | 18 |
| not set up | 91 |

Not set up: the same decision as the turn's first position (48), an ability of a card with several (10), a spell cast by warp, evoke or flashback (15), a spell or ability with X (6), a later hand of a mulligan (6), a turn that was not whole (4), a spell aimed at a player and a creature (2).

Not replayed: a recorded cast could not be made (5), a creature's size differed (4, Momo's bonus until end of turn), a start-step trigger would happen again (2), a loyalty ability already used that turn was on offer (2), a play of the other seat never happened (3), an attack (1), a block (1). The cards behind the casts: a spell cast for free through a copy of Superior Spider-Man, Starfield Shepherd, Curious Farm Animals, a token copy of Sage of the Skies.

Where both engines were asked the same question (73 decisions), they offered the same plays in 67. The table alone offered to activate Restless Reef (2) and cast Starfield Shepherd (2); this engine alone offered a Jace ability (2).

## How the pilot played the development seat

73 positions, 10 seeds each. "Same plays" is the share of runs with exactly the recorded plays.

| Pilot | Own turn (19): same plays | first play the same | recorded plays made | other plays a turn | Rest of the turn (36): same plays | Their turn (15) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `skilled-noW` (the pilot before this work) | 42% | 60% | 73% | 0.66 | 67% | 99% |
| `skilled-fast` (rules, no lookahead) | 39% | 60% | 73% | 0.77 | 58% | 100% |
| `skilled-turns3` (three turns ahead) | 38% | 59% | 74% | 0.65 | 63% | 92% |
| `skilled` (attackers together at a planeswalker) | 47% | 65% | 78% | 0.51 | 67% | 99% |
| the guide (what a position allows) | 100% | 95% | 100% | 0 | 100% | 100% |

The guide's 95% is the ceiling for "first play": lines carry no order, and in one turn the player attacked before casting. The pilot kept 2 of the 3 opening hands the player kept.

Where it still differs on its own turn (12 of 19 turns, some on a few seeds only and some in two ways):

- **Which land** (4 turns). Hallowed Fountain on turn one where the pilot plays Plains; Island or Floodfarm Verge where it plays Multiversal Passage or Plains.
- **A flash creature in the main phase** (3 turns). The player cast Malcolm, Alluring Scoundrel on their own turn three; the pilot holds it for the opponent's end step. That is the pilot's rule and may be the better play.
- **Rest in Peace** (2 turns). The player cast it against Dimir Control; the pilot discards it to a looter. Nothing in the pilot values a card that stops the opponent's graveyard.
- **Which spell** (2 turns). Sage of the Skies or Quantum Riddler where the player cast Practiced Offense or Steamcore Scholar.
- **Doing nothing** (1 turn). The player passed with six lands; the pilot cast Sphinx of False Conclusions on 3 seeds of 10.

And the one it no longer differs on: in game three, turn eight, the player sent two fliers at Jace together. The old pilot cast Get Lost on Jace and attacked the player.

## The planeswalker rule and calibration

`policy.rs`, `attack_target`. The defender's planeswalkers are taken in turn, and each is given, from the attackers with no target yet, the ones that remove it for the least power. An attacker is not sent at a planeswalker the rest of the attack won't finish. All of them go at the player when that is lethal and the defender has no untapped creature. `skilled-noW` is the pilot without it, and plays the same games as the pilot did before (same numbers on all 30 pairings below).

Tests: five positions in `positions/combat.pos` and `attackers_share_out_between_a_planeswalker_and_the_player`. Three of the positions the old rule fails on every seed. The other two are cases the review found the first version of the new rule got wrong (two planeswalkers, and lethal on paper into a blocker).

Development decks, game one, 50 pairs a pairing, seed 1001. Share of games the six spell decks win against the five creature decks (public data: 48 to 54%):

| Pilot | Spell side | Change | Range |
| --- | ---: | ---: | --- |
| `skilled-noW` | 38.1% | | |
| `skilled-turns3` (before the rule) | 37.5% | −0.6 | −2.9 to +1.6 |
| `skilled` | 37.4% | −0.7 | −1.5 to +0.1 |

By deck the rule moves only the two with planeswalkers: Dimir Midrange −2.8 points, Dimir Reanimator −1.4. The held-out decks were not scored: nothing here is a calibration gain to confirm.

## Limits

- One match. The 19 own turns are one deck in one matchup with one player.
- Agreement is not quality. Some recorded plays are worse than the pilot's.
- A position starts from the true hidden cards, as the game had them. The pilot's lookahead deals the opponent's hand from the list as it always does.
- A turn the simulator cannot replay is left out, so cards the engines play differently, and turns with X spells and warp, are under-represented. For this deck that is 6 of its 25 own turns.
- A position that starts where the attack is declared starts one step earlier here, so the seat has one more chance to act than the player had.
- The check does not see which target an activated ability took, or an effect until end of turn that changes no creature's size.
- A development-seat position shows the held-out deck's cards and plays as the other seat's script.
- Bot games are recorded since V0.9 but none had been uploaded when this was run.

## Commands

```
# engine/phase
phase-decisions --cards CARD_DATA --positions LOG.jsonl.gz > positions.jsonl
# sim
hillsim import-positions positions.jsonl --out OUT --held A --tag TAG
hillsim positions OUT/dev --pilot skilled --seeds 10
hillsim positions positions --pilot skilled --seeds 20
D=../harness/decks/meta-2026-12-14
hillsim run $D/{4c-control,azorius-momo,dimir-midrange,dimir-reanimator,izzet-prowess,izzet-spellementals,boros-momo,lifegain,mono-green-landfall,selesnya-aggro,selesnya-landfall}.txt \
  --unit game1 --pairs 50 --controls 0 --replay-pairs 0 --seed 1001 --pilot PILOT --out PILOT.json
python3 analysis/sides.py BASE.json PILOT.json
```
