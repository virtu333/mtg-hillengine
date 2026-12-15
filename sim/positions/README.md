# Test positions

A position is a board, the play a strong player makes there, and the plays to avoid. `hillsim positions` sets each one up, lets a pilot play the seat from there and says whether it made the play.

```
hillsim positions positions                      # the skilled pilot on every position, 5 seeds each
hillsim positions positions --pilot skilled-fast # another pilot
hillsim positions positions --only "Stock Up" --verbose
hillsim positions positions --show --only Teferi # the board the engine built, nothing played
hillsim positions positions --check              # can every position be passed at all?
```

A position is played on several seeds (`--seeds`, default 5). The seed changes which deals of the hidden cards the pilot's lookahead tries and how a library dealt with `rest` is shuffled, so a pilot can pass on some seeds and fail on others ("mixed"). The other seat is the skilled pilot (`--foe`) unless the position scripts it.

The positions say what the right play is. Most come from strategy articles, turned into the simplest board that shows the idea; where good players could disagree the position is marked `judgement`. A position that is wrong is a bug: correct it or delete it.

## Files

| File | Principle |
| --- | --- |
| `tempo.pos` | mana and tempo |
| `cards.pos` | card advantage |
| `role.pos` | role and racing, life as a resource |
| `answers.pos` | threats and answers |
| `sequencing.pos` | sequencing, information |
| `combat.pos` | combat |
| `instant-speed.pos` | instant speed |
| `odds.pos` | thinking in probabilities |
| `mulligans.pos` | mulligans |
| `selection.pos` | card selection |
| `4c-green.pos` | 4c Control against Mono-Green Landfall with the real lists |

Positions that use real lists use development decks only, never a held-out deck (`../README.md`, "Calibration").

## Format

```
position "the removal before the card draw when the clock is short" {
  principle role and racing
  source Mike Flores, Who's the Beatdown? (the control role)
  why Both spells get cast over the next two turns either way. Murder first means one Courser attacks instead of two.
  life A 9
  battlefield A: 2 "Island", 2 "Swamp"
  hand A: "Murder", "Divination", "Island"
  library A: 10 "Island", 10 "Swamp", 10 "Murder", 10 "Divination"
  battlefield B: 2 "Centaur Courser", 4 "Forest"
  hand B: "Forest"
  library B: 20 "Forest", 20 "Grizzly Bears"
  start turn 8 A precombat_main
  until turn 9
  want cast "Murder"
  avoid cast "Divination"
  want life A >= 6
}
```

Lines about the position:

| Line | Meaning |
| --- | --- |
| `principle NAME` | Required. Results are grouped by it. |
| `source TEXT`, `why TEXT` | Where the idea comes from, and why the play is right on this board. |
| `judgement` | Good players could disagree. |
| `seat A` or `seat B` | The seat under test (default A). |
| `until turn N` | The pilot plays through the end of turn N. Default: the turn play starts in. |
| `mulligan` | A keep-or-mulligan question about `hand A`; nothing is played. |
| `rest A: FILE` | Player A's library is the deck file minus the cards placed elsewhere, shuffled by the seed. The path is relative to the position file. |

Every other line is a setup line of the engine's scenario syntax (`engine/antikythera/crates/antikythera-scenario/SYNTAX.md`): `life`, `battlefield`, `hand`, `graveyard`, `library` (top card first; 40 Plains when left out), `start turn N P STEP`. Permanents can attack and tap at once, and a permanent takes `tapped`, `with 2 +1/+1`, `with 4 loyalty`. `seed` is not allowed: the run gives it. `--show` prints the board the engine built.

The pilot knows the other player's hand and library only as a set of hidden cards, as in a game. Its lookahead deals the hand from that set, so the library says what the other player could be holding.

### `want` and `avoid`

A position passes on a seed when every `want` line holds and no `avoid` line does.

```
cast|play|activate|discard|keep|mulligan ["Name"]
cast "Name" at "Target"          cast "Name" at player B
attack ["Attacker"] [at "Planeswalker"]
block ["Attacker"] [with "Blocker"]
choose "Text"                    a card or permanent picked for an effect (text of the option contains it)
mode "Text"                      a mode of a modal spell
bottom "Name"                    scry to the bottom, or a mulligan's bottom card
mill "Name"                      surveil into the graveyard
```

Each of these takes, in any order after the names:

- `during A` or `during B`: only on that player's turn;
- `in STEP`: only in that step (`upkeep`, `precombat_main`, `begin_combat`, `declare_attackers`, `declare_blockers`, `postcombat_main`, `end`, ...);
- `times N`: at least N times (`avoid cast "Storm Crow" times 2` allows one);
- `before <another act>`: both happen, in this order.

And about the end of the window:

```
win                    the seat has won
alive                  the seat has not lost
life A >= 6            life B <= 3
open 2                 the seat has at least 2 untapped lands
count B "Craw Wurm" <= 0     permanents of that name a player controls
```

### `foe`

Without `foe` lines the other seat is played by the `--foe` pilot. A `foe` line fixes part of what it does, and the pilot does the rest:

```
foe pass                         never casts, activates or plays a land
foe cast "Name" [at "Target"]    at the first chance
foe attack all | none | "A", "B"
foe block none
```

## Checking a new position

`--check` puts a guide in the seat: it makes the wanted plays, refuses the avoided ones and follows the rule policy otherwise. A position the guide can't pass asks for something the rules don't allow there (a misspelt card, a spell the lands can't pay for, a counterspell the other player answered), and it would fail every pilot for the wrong reason. `cargo test` runs this check on every position in this directory.
