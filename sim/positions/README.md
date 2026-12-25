# Test positions

A position is a board, the play a strong player makes there, and the plays to avoid. `hillsim positions` sets each one up, lets a pilot play the seat from there and says whether it made the play.

```
hillsim positions positions                      # the skilled pilot on every position, 20 seeds each
hillsim positions positions --pilot skilled-fast # another pilot
hillsim positions positions --only "Stock Up" --verbose
hillsim positions positions --show --only Teferi # the board the engine built, nothing played
hillsim positions positions --check              # can every position be passed at all?
```

A position is played on several seeds (`--seeds`, default 20; the committed results use 100). The seed changes which deals of the hidden cards the pilot's lookahead tries, the order of each hand, and how a library dealt with `rest` is shuffled, so a pilot can pass on some seeds and fail on others ("mixed"). Five seeds can't tell a play made 80% of the time from one made always. The other seat is the skilled pilot (`--foe`) unless the position scripts it.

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
| `4c-green-boards.pos` | 4c Control against Mono-Green Landfall on small boards, from an outside play study (`../results/2026-12-15-outside-play-study.md`) |
| `4c-control-seat.pos` | 4c Control's own plays against Mono-Green Landfall, reduced from traced games by a second outside study (`../results/2026-12-15-control-seat-study.md`) |
| `control-role.pos` | The plays a control deck's role adds to the rule policy, and where they stop (`../results/2026-12-15-control-role.md`) |
| `kills.pos` | A win this turn that takes several spells, from games played by hand against the pilot (`../results/2026-12-25-hand-play.md`) |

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
| `rest A: FILE` | Player A's library is the deck file minus the cards placed elsewhere, shuffled by the seed. The path is relative to the position file. Placing more copies of a card than the list holds is an error. |
| `top A: "Card", 2 "Card"` | With `rest`: these cards of the list are the top of the library, the first one on top. Use it for the card a position depends on being drawn, or not drawn. |

Every other line is a setup line of the engine's scenario syntax (`engine/antikythera/crates/antikythera-scenario/SYNTAX.md`): `life`, `battlefield`, `hand`, `graveyard`, `library` (top card first; 40 Plains when left out), `start turn N P STEP`. Permanents can attack and tap at once, and a permanent takes `tapped`, `with 2 +1/+1`, `with 4 loyalty`. `seed` is not allowed: the run gives it. `--show` prints the board the engine built.

The pilot knows the other player's hand and library only as a set of hidden cards, as in a game. Its lookahead deals the hand from that set, so the library says what the other player could be holding.

Don't put the wanted card first among a library's top cards: a pilot that takes the first option it is shown would pass for nothing. Hands are put in an order the seed picks.

### `want` and `avoid`

A position passes on a seed when every `want` line holds and no `avoid` line does.

```
cast|play|activate|discard|keep|mulligan ["Name"]
cast "Name" at "Target"          cast "Name" at player B
attack ["Attacker"] [at "Planeswalker" | at player B]
block ["Attacker"] [with "Blocker"]
choose "Text"                    a card or permanent picked for an effect (text of the option contains it)
mode "Text"                      a mode of a modal spell
bottom "Name"                    scry to the bottom, or a mulligan's bottom card
mill "Name"                      surveil into the graveyard
accept ["Name"]                  the optional thing that card offers ("you may pay 2 life")
```

`activate` is never a mana ability: tapping Great Hall of the Biblioplex for mana does not meet `want activate "Great Hall of the Biblioplex"`, and making it a creature does.

`accept` names the card that makes the offer: `avoid accept "Sacred Foundry"` is broken by a pilot that pays 2 life for the Foundry to enter untapped. A land asks as it is played, so the `accept` is recorded before its `play`.

Each of these takes, in any order after the names:

- `during A` or `during B`: only on that player's turn;
- `in STEP`: only in that step (`upkeep`, `precombat_main`, `begin_combat`, `declare_attackers`, `declare_blockers`, `postcombat_main`, `end`, ...);
- `times N`: at least N times (`avoid cast "Storm Crow" times 2` allows one);
- `before <another act>`: both happen, in this order;
- `after "Name"` or `after nothing`: what the stack held when a recorded play was made (an object of that name, or nothing). It tells the guide when to make the play; a pilot's play is not judged by it.

And about the end of the window:

```
win                    the seat has won
alive                  the seat has not lost
life A >= 6            life B <= 3
open 2                 the seat has at least 2 untapped lands at the end of the window's last turn
count B "Craw Wurm" <= 0     permanents of that name a player controls
```

A line `only` (nothing after it) holds the seat to the plays its `want` lines name: any other cast, land, activation, attacker or blocker, or one more of a named play than its line says (`times`), breaks it. A position with `only` is also counted against its `want` lines play by play ("against the plays that were made" in the output): how often the seat made exactly those plays, how often its first play was the first line's (any line of the first declaration, where that is an attack or a block: its creatures have no order), the share of the named plays it made, and how many others it made. Lines carry no order past that, so a spell the player cast after combat counts the same cast before it.

### `foe`

Without `foe` lines the other seat is played by the `--foe` pilot. A `foe` line fixes part of what it does, and the pilot does the rest:

```
foe pass                         never casts, activates or plays a land
foe cast "Name" [at "Target", "Target" | at player A] [in STEP] [after "Name"]
                                 at the first chance; `in STEP` only in that step, `after` only
                                 while an object of that name is on the stack
foe play "Land" [in STEP]
foe activate "Name" [at ...] [in STEP] [after "Name"]    never a mana ability
foe attack all | none | "A", "B" [at "Planeswalker" | at player A]
foe block none
foe block "Attacker" with "Blocker"     these blocks and no others
foe as played
```

`foe as played` says the script is the record of what a player did. The casts, lands and activations then happen in the order of their lines, each at an empty stack unless it says `after`, and a later one waits for the earlier ones (a response with `after` is not waited for: the spell it answered may never be cast). Each waits too until what it is aimed at is there. An attacker's name stands for one creature, said twice for two, and not for every creature of that name, and it attacks the player unless its name says `at`. A scripted play, target, attacker or block that could not be had is reported by `--check` and keeps a recorded position from being imported.

## Recorded games

`hillsim import-positions FILE.jsonl --out DIR [--held A,B] [--tag NAME]` writes positions from a game played on the game table. FILE is what the table's tool writes from a decision log (`phase-decisions --cards card-data.json --positions LOG`, in `engine/phase`): the board at each point of the game where the stack was empty, with every play both players made from there to the end of the turn.

- The first point of a turn gives two positions, one for each player: the turn's player with the plays they made that turn as `want` lines ("real game: own turn"), and the other player with theirs ("real game: their turn", each play with its step). The other seat does what it did (`foe as played`), and `only` closes the list.
- A later point of a turn where a player began a play gives one for that player ("real game: rest of the turn"), with what happened earlier in the turn on the board (`lands_played`, `sick`, `damaged`). A later point with nothing played in the turn yet gives none: the turn's first point asks the same.
- A first hand kept or sent back gives a mulligan position.

Both hands and both libraries are the real ones, the libraries in their real order, so the seat draws what the player drew. A pilot still sees hidden cards only as a set.

A position is written only if this engine can replay it:

- every card is known here, and every play is one a line can say in full (not a spell with X, one cast another way such as warp, an ability of a card with several, or a play of a kind with no line such as crewing);
- once set up, the creatures have the power and toughness the table showed, nothing is on the stack and no card or life has moved (this engine runs the start step from its top, so a trigger of that step the table had already resolved would happen again), and this engine offers no play the table had ruled out (a loyalty ability already used that turn);
- the guide gets through the turn on three seeds making the recorded plays one for one and no other, while every play, target, attacker and block of the other seat's script happens.

Those go to `DIR/dev/`, or to `DIR/held/` for the seats named with `--held` (a seat that played a held-out deck: score it, don't read it). The ones set up and not replayed go to `DIR/unreplayed/` with the reason (`DIR/held-unreplayed/` for a held seat), and `DIR/TAG.import.json` counts everything, including the plays one engine offered at a decision and the other did not.

What the check does not see: a position that starts where the attack is declared starts one step earlier here, so the seat has one more chance to act than the player had; which target an activated ability took; an effect that lasts until end of turn and changes no creature's size. A `dev` position also shows the other seat's cards and plays, as its script. Where that seat played a held-out deck, read the positions for what the seat under test did and not for how the other deck was played.

Recorded games of the team are not committed to this repository: keep the imported files outside it.

## Checking a new position

Every card named in a `want`, `avoid`, `foe` or `top` line is looked up when the file is read, so a misspelt name is an error and not a line that holds for nothing.

`--check` puts a guide in the seat: it makes the wanted plays, refuses the avoided ones and follows the rule policy otherwise. A position the guide can't pass asks for something the rules don't allow there (a spell the lands can't pay for, a play the other player answered, a scripted `foe cast` that never happens), and it would fail every pilot for the wrong reason. Run it on many seeds and against more than one pilot in the other seat (`--check --seeds 300`, `--foe greedy`): a library dealt with `rest` or an opposing pilot's removal spell can break a position on a few seeds only. `cargo test` runs the check on every position in this directory on 40 seeds.

A `want cast ... during B` holds for a cast in their upkeep too. For a spell that should wait, say the step: `during B in end`.
