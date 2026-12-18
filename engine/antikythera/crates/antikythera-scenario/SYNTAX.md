# Scenario file syntax

Scenario files (`*.scn`) hold rules tests: set up a board, script actions at
points in the turn structure, run the engine, and assert on the result. The
runner drives the engine through its ordinary decision interface, so every
scripted action is checked against the engine's own list of legal options.
An action that is not legal fails the scenario; so does an action whose point
in the game is never reached.

Players are `A` (index 0) and `B` (index 1). Comments start with `#` or
`//`. Card names are quoted (a quote inside a name is `\"`: `"Dr. Leonard \"Bones\" McCoy"`). One statement per line.

```
scenario "name" {
  <setup lines>
  <scripted actions, run_to, and assert lines in any order>
}
```

## Setup

| Line | Meaning |
|---|---|
| `life A 15` | Starting life (default 20). |
| `poison B: 2`, `energy A: 3` | Starting poison or energy counters (`assert poison B 2`, `assert energy A 2` check them). |
| `battlefield A: "Grizzly Bears", 2 "Forest", "Hill Giant" tapped, "Flight" on "Grizzly Bears", "Phantom Tiger" with 2 +1/+1` | Permanents A controls. `N "name"` repeats; `tapped` taps; `on "name"` attaches an Aura to that permanent (either player's); `with N +1/+1` (or any counter kind: `-1/-1`, `+1/+0`, `-0/-1`, `oil`, `arrowhead`, ...; a two-word kind with an underscore, `double_strike`, here and in `assert counters`) puts counters on it (`with 2 -1/-1 and 1 +1/+1`: several kinds). Permanents count as controlled since the turn began, so they may attack, unless marked `sick` (after `tapped`): `"Grizzly Bears" sick` has not been under its controller's control since their most recent turn began (CR 302.6); it stops being so when that player's next turn starts, so with a start in the untap step of its controller's turn the word does nothing. `damaged N` (after `sick`) is damage already marked on the permanent this turn (CR 120.6): `"Hill Giant" tapped damaged 2`. `chosen Island` (after `damaged`; a color, or a type, quoted if it has a space) is what was chosen as the permanent entered: `"Multiversal Passage" chosen Island`, `"Cavern of Souls" chosen Human`. A token's name ("Soldier", "Food") sets up a token (CR 111.1): it ceases to exist once it leaves the battlefield. Where several token definitions share a name ("Wolf"), the definition's own key names one (`"2/2 green Wolf creature"`); the permanent is still named "Wolf" in assertions. Timestamps follow listing order, player A first. |
| `lands_played A: 1` | Lands A has already played this turn (CR 305.2), for a start inside A's turn after its untap step (the count starts over as a turn begins). |
| `sideboard A: "Lightning Bolt", 2 "Serra Angel"` | Cards A owns outside the game (CR 400.11a: the sideboard), for "a card you own from outside the game" (North Wind Avatar, Extrapolate the Impossible, Turtles Forever). They are not objects until an effect brings one in; such a choice is `choose "Serra Angel"` like any other card choice. |
| `hand A: "Lightning Bolt"` | Cards in hand. |
| `graveyard A: ...`, `exile A: ...` | Likewise. |
| `library A: "Top Card", "Next Card"` | The library, top card first, in exactly this order. Without this line the player gets 40 Plains so draws succeed. `library A:` with nothing gives an empty library. |
| `start turn 2 B precombat_main` | Where play begins: turn number, active player, and step (default `untap`). Default `start turn 1 A`. There are no mulligans; the starting player skips the first draw as usual. Each player has begun the turns they would have if the players had taken turns in order from turn 1, ending with this one ("your first, second, or third turn of the game": `start turn 5 A` is A's third turn, B's second). |
| `opening hand` | Before play begins, each player, starting with the active player, is asked about each card in their hand with "If this card is in your opening hand, you may begin the game with it on the battlefield." (CR 103.6a): `turn 1 A: accept "Leyline of Sanctity"` puts it onto the battlefield, `decline` keeps it in hand; unscripted, it is put onto the battlefield. Without this line hands are not asked about. |
| `seed 7` | RNG seed (only matters if something random happens: shuffles, die rolls, coin flips, cards chosen at random). The same seed gives the same outcomes, so a scenario picks one for the result it tests. |
| `skip "reason"` | Parse but do not run (for adjudicated disagreements). |

The same zone may be listed more than once; the lines accumulate.

## Scripted actions

```
turn <N> [<step>] <player>: <action>
illegal turn <N> [<step>] <player>: <action>
```

An action fires the first time its player is offered a matching decision
during that turn and step. With additional combat phases (CR 500.8),
`turn 2 declare_attackers combat 2 A: attack "X"` fires only in the
turn's second combat phase (counted from 1; any combat step, and the
main phase that follows it until the next combat begins). `illegal` inverts the check: the action must
*not* be among the legal options when the point is reached; the default
choice is taken instead. Either way the point must be reached, or the
scenario fails. An `illegal` cast or activation with `targeting` also
passes when the action is legal but one of the scripted targets is not,
or is never asked for (checked by taking the action on a copy of the
game, with the scripted X).

| Action | Default step | Notes |
|---|---|---|
| `play "Forest"` | `precombat_main` | Play a land from hand. |
| `cast "Shock" targeting "Hill Giant"` | `precombat_main` | Targets are comma-separated: `"name"`, `B "name"` (controller-qualified), or `player B`. Exactly as many as the spell needs (any number within a variable group's bounds); `targeting auto` takes the engine's first legal option for each (what converted XMage tests use when the test let XMage pick). `none` declines an optional ("up to one") target and keeps the later ones in place: `cast "Explosive Entry" targeting none, "Grizzly Bears"` (CR 601.2c); with nothing legal for it the engine declines it unasked, and `none` still holds its place. A target "chosen at random" (Goblin Test Pilot) is picked by the engine and is not scripted. Add `in response to "Spell"` to fire only while an object of that name is on the stack, and `in response to trigger "Gruff Triplets"` only while an ability of a source of that name is (after the creature spell has resolved, while its enters trigger waits). Sorcery-speed spells wait for an empty stack and retry at the player's next priority in the same step. A face's name casts that face: an adventure or split half from the hand, or the prepare spell of a prepared permanent the player controls (`cast "Rampant Growth"`, a copy, CR 722.3c), or a modal double-faced card's back face (`cast "Photon, Living Light"`; a land face is `play "Murkwater Pathway"`, CR 712.12). A card named in neither the hand nor exile nor the top of the library may be one of the player's `sideboard` cards a permission lets them play (The Holodeck: `cast "Serra Angel"`, `play "Forest"`). |
| `cast "Abrade" mode 2 targeting "Rod of Ruin"` | `precombat_main` | A modal spell (CR 700.2): `mode N` (1-based) chooses the mode before targets; the targets are the mode's. For a spree spell (CR 702.172), N is the set of modes as bits: `mode 1` the first, `mode 2` the second, `mode 3` both, `mode 4` the third, `mode 7` all three; the targets are the chosen modes' in order. For "choose one or more" and "choose up to N" (CR 700.2), N is the set as bits the same way, "up to N" ending with no mode at all after the sets. For a pawprint spell (CR 700.2i), N numbers the combinations in dictionary order (see the DSL's `pawprint`; for the Seasons, `mode 5` is the first mode five times, `mode 13` the second twice, `mode 15` the third). Unscripted, the first mode with legal targets is chosen. |
| `cast "Twin Bolt" targeting "Grizzly Bears", player B dividing 1, 1` | `precombat_main` | A spell that divides damage or counters among its targets (CR 601.2d): `dividing` gives each target's share, in target order, after `targeting`. Unscripted, the engine's first division. A variable number of targets ("X target creatures", "any number of target ...", CR 601.2c) takes as many as are scripted; the rest are declined. |
| `cast "Blaze" x 3 targeting player B` | `precombat_main` | `x N` chooses X for a spell with {X} in its cost (CR 601.2b); the scenario fails if the player cannot pay for it. Unscripted, X is 0. `replicated N` (in the same place) pays a replicate cost N times (CR 702.56a), and `multikicked N` a multikicker cost (CR 702.33c); unscripted, none; `illegal ... replicated N targeting ...` checks that N times can't be paid. `paying_life N` (after `x`) pays N of the spell's Phyrexian mana symbols with 2 life each (CR 601.2b, 107.4f: `cast "Dismember" paying_life 1 targeting "Hill Giant"`); the scenario fails if that many can't be (the rest of the cost unpayable, or too little life), and `illegal ... paying_life N targeting ...` checks it; unscripted, as few as the mana allows. |
| `cast "Bone Splinters" sacrificing "Goblin" targeting "Hill Giant"`, `cast "Tormenting Voice" discarding "Forest"` | `precombat_main` | Additional costs (CR 601.2h): what to sacrifice or discard. The order is `from graveyard`, `kicked`, `mode`, `x`, `sacrificing`, `discarding`, `targeting`. Unscripted, the engine's first option. `other_cost` (after `alternative`) pays the second of two additional costs ("sacrifice a creature or pay {3}", CR 601.2b): `cast "Lash of the Balrog" other_cost targeting "Hill Giant"`; otherwise the first that can be paid. |
| `cast "Mardu Scout" dashed` | `precombat_main` | Cast for the dash cost (CR 702.109). (`evoked` likewise casts for the evoke cost, CR 702.74; `warped` for the warp cost, CR 702.185, and `from graveyard warped` from the graveyard by "You may cast this card from your graveyard using its warp ability."; `free` from hand without paying its mana cost by a static permission such as Omniscience's, CR 118.9; `sneaked` for the sneak cost during the declare blockers step, CR 702.190, with `sacrificing "Grizzly Bears"` naming the unblocked attacker it returns (`from graveyard sneaked` casts the card from the graveyard that way, Ninja Teen); `impending` for the impending cost, CR 702.176; `webslung` for the web-slinging cost, CR 702.188, with `sacrificing "Grizzly Bears"` naming the tapped creature it returns; `harmonized` from the graveyard for the harmonize cost, CR 702.180, with `tapping "Hill Giant"` naming the creature tapped to reduce it; `alternative` for the alternative cost the card's own text offers, CR 118.9, or one a permanent gives it (Leyline of Mutation; a card exiled with a permission to play it is found there too), with `sacrificing "Mountain"` naming the permanent it sacrifices or returns; `prototyped`, `blitzed`, and `prowled` are the same, named for prototype, blitz, and prowl, CR 702.160, 702.152, 702.76.) A bargained spell (CR 702.166) names what it sacrifices with `sacrificing "Ornithopter"`, and then takes the targets "If this spell was bargained, target ..." gives it; unscripted, it isn't bargained. Casualty (CR 702.153) likewise: `sacrificing "Grizzly Bears"` pays it; unscripted, it isn't paid. |
| `cast "Nimbus Naiad" bestowed targeting "Grizzly Bears"` | `precombat_main` | Cast for the bestow cost as an Aura spell (CR 702.103); the target is the creature it enchants. |
| `cast "Dreamtail Heron" mutated targeting "Grizzly Bears"` | `precombat_main` | Cast for the mutate cost (CR 702.140); the target is the creature it merges with. As it resolves `accept "Dreamtail Heron"` puts it over the creature (the default), `decline "Dreamtail Heron"` under. `from graveyard mutated` casts it from the graveyard (Brokkos, Apex of Forever). |
| `cast "Electrickery" overloaded` | `precombat_main` | Cast for the overload cost (CR 702.96), without targets. |
| `cast "Clutch of Currents" awakened targeting "Hill Giant", "Forest"` | `precombat_main` | Cast for the awaken cost (CR 702.113); the land it awakens is the last target. |
| `cast "Baithook Angler" disturbed` | `precombat_main` | Cast the card transformed from the player's graveyard for its disturb cost (CR 702.146); the targets are the back face's. |
| `cast "Burn Trail" conspired targeting player B` | `precombat_main` | Conspire the spell (CR 702.78), the engine tapping two creatures that share a color with it; unscripted, it isn't conspired. As the copy is made, `choose "Hill Giant"` gives it a new target (CR 707.10c); unscripted, it keeps the spell's. `teamwork` likewise casts a spell using teamwork, the engine tapping the creatures. |
| `cast "Kodama's Might" splicing "Glacial Ray" targeting "Grizzly Bears", player B` | `precombat_main` | Splice cards from hand onto an Arcane spell (CR 702.47), in order (comma-separated), after `discarding` and before `targeting`; the targets are the spell's own, then each spliced card's. Unscripted, nothing is spliced. `illegal cast ... splicing "X"` casts the spell and checks that X is not offered for splicing. |
| `cast "Goblin Bushwhacker" kicked` | `precombat_main` | Pay the kicker (CR 702.33), and a buyback (CR 702.27) or offspring (CR 702.175) cost, or an optional additional cost ("you may collect evidence 6", "you may blight 1"). The engine offers the choice only when the kicker can be paid on top of the cost; unscripted (or unaffordable), the spell is not kicked. "Buyback—Sacrifice a land." takes `kicked sacrificing "Forest"`. `gift` (in the place of `conspired`) promises a gift (CR 702.174): `cast "Into the Flood Maw" gift targeting "Darksteel Relic"`; the targets are those the spell has with the gift promised ("If the gift was promised, instead ... target ..." replaces the others). Unscripted, the gift isn't promised, unless only the promised spell has legal targets. |
| `cast "Atarka Efreet" face_down`, `unmorph "Atarka Efreet"` | `precombat_main`; any step | Cast a morph or disguise card face down for {3} (CR 702.37c); turn the face-down permanent that is that card face up (CR 116.2b). A face-down permanent is named "face-down creature" in assertions. `illegal ... unmorph` checks it can't be turned face up there (its morph cost can't be paid). A morph cost that discards or returns takes the engine's first option. `unmorph "Aurelia's Vindicator" x 2` chooses 2 for the X in its cost (CR 107.3; without `x`, 0). |
| `unlock "Widow's Walk"` | `precombat_main` | Special action: unlock that locked door of a Room the player controls by paying its half's mana cost (CR 709.5e). |
| `suspend "X"`, `foretell "X"`, `plot "X"` | Special actions: suspend, foretell, or plot (CR 702.170a; as a sorcery, so it defaults to `precombat_main`) card X from the hand. `suspend "Fungal Behemoth" x 3` chooses X for "Suspend X" (CR 702.62a; unscripted, 1). A foretold or plotted card is then cast with `cast "X"` on a later turn. |
| `turn 3 upkeep A: cast "X" targeting ...` | A card cast by a trigger as it resolves (suspend, rebound, madness, cascade) is always cast when the trigger offers it; a scripted `cast "X"` there supplies its targets. A card in the graveyard that nothing offers to cast at priority waits for the effect that casts it ("you may cast target instant card from your graveyard without paying its mana cost"); a card chosen from the hand for such an effect is `choose "X"`. |
| `cast "Firebolt" from graveyard targeting player B` | `precombat_main` | Cast with flashback (CR 702.34) from the player's graveyard, for the flashback cost; the card is exiled as it leaves the stack. An Adventure half's name (`cast "Dread Whispers" from graveyard`) casts that half of the graveyard card, as a permission like "you may cast it from your graveyard as an Adventure" allows. A card a permission lets the player play ("Mill a card. You may play that card this turn.", Tablet of Discovery) is cast as the permission allows, for its mana cost, and goes to the graveyard (CR 601.3); `from graveyard flashback` casts it with flashback (or escape) instead (`Choice::CastGraveyardWay`). |
| `attack "X", "Y"` | `declare_attackers` | Several `attack` lines for the same turn combine into one declaration. `attack "X" at "Jace Beleren"` (or `at player B`) says what the creature attacks when the defender controls a planeswalker (CR 508.1a); unscripted, the player. `illegal attack "X" at "Jace Beleren"` attacks with X and checks it can't attack that planeswalker (a goaded creature, CR 701.15b). |
| `choose "Grizzly Bears"` (step `declare_attackers`) | `declare_attackers` | With banding (CR 702.22c), after attackers are declared each attacker with banding in turn leads a band: each `choose` adds the named attacker to the band being formed; unscripted (or `choose done`), the band is closed. A creature blocking one creature of a band blocks the band. |
| `block "Attacker" with "Blocker"` | `declare_blockers` | Several lines combine. The same attacker may be named twice to double-block it, and the same blocker twice for a creature that can block several attackers (CR 509.1a). |
| `assign "Attacker" to "Blocker" 2, player B 4` | any combat damage step | Divide combat damage among blockers (and the player, with trample). A blocker blocking several attackers divides its damage among them the same way: `assign "Palace Guard" to "Grizzly Bears" 1` (a recipient left out gets 0). Unscripted divisions take the engine's first option. |
| `discard "Card"` | `cleanup` | Choice when discarding to hand size. Also the card chosen from another player's revealed hand to discard or exile ("You choose a nonland card from it"): `turn 1 precombat_main A: discard "Shock"`. For "discard two cards unless you discard an artifact card", `discard "X"` discards that artifact card and `choose done` (any step) declines it, so the player discards two cards instead (each a `discard` line). |
| `trigger "Blood Artist" targeting player B` | any step | A triggered ability of that source. When the player controls several triggers waiting to go on the stack, the scripted ones go first, in file order (the first put on the stack resolves last). `targeting` gives the ability's targets, chosen as it goes on the stack (CR 603.3d), and `dividing 2, 1` after them each target's share of a divided amount (CR 601.2d), as for `cast`. `trigger "Aven Surveyor" mode 2 targeting "Hill Giant"` chooses the mode of a modal triggered ability (CR 700.2, 603.3c; 1-based, before `targeting`); the targets are the mode's. Unscripted triggers take the engine's first option (the first mode with legal targets). `illegal trigger "Kor Hookmaster" targeting "Grizzly Bears"` checks that target is refused; a legal `trigger` line of the same source at the same point then gives that trigger its targets (otherwise the engine's first legal one). With several targets (`targeting "A", "B"`), the legal ones before the first refused one are taken and that one is checked; all legal fails. |
| `surveil "Hill Giant"`, `scry "Forest", "Island"`, `surveil none` | any step | Which of the cards looked at go to the graveyard (surveil, CR 701.42a) or the bottom (scry, CR 701.18a), in any order; the rest stay on top. Unscripted, all stay on top. |
| `apply "Furnace of Rath"` | any step | When several replacement or prevention effects apply to one event, the affected player chooses which applies first (CR 616.1): apply the effect from that card. Unscripted choices take the engine's first option. |
| `activate "Prodigal Sorcerer" targeting player B` | `precombat_main` | Activate an ability of a permanent the player controls (CR 602). `mode N` (after `ability N`, before `x`) chooses the mode of a modal activated ability (CR 700.2; 1-based; the targets are the mode's; unscripted, the first mode with legal targets): `activate "Lost Jitte" mode 2 targeting "Hill Giant"`. `x N` (after `ability N` and `mode N`) chooses X for an ability with {X} in its cost, or "exile X cards" (unscripted, 0). `paying_life N` (after `x`) pays N of the ability's Phyrexian mana symbols with 2 life each (CR 602.2b, 601.2b); unscripted, as few as the mana allows. `ability N` picks the Nth of the permanent's activated abilities (a planeswalker's loyalty abilities, CR 606); `sacrificing "Goblin"` names the permanent paid for a "sacrifice a ..." cost and `discarding "Forest"` the card for a "discard a card" cost; `targeting` gives the ability's targets. A permanent with several activated abilities offers the first whose costs can be paid. Sorcery-speed abilities (equip) wait for an empty stack like sorceries. Mana abilities are not activated this way; the engine taps for mana as part of paying costs. A card's ninjutsu (CR 702.49) is activated from the hand the same way, `sacrificing` naming the unblocked attacker returned. `activate B "Flailing Soldier"` activates an ability of a permanent that player controls ("Any player may activate this ability.", CR 602.1). |
| `keep oldest "Isamaru, Hound of Konda"` / `keep newest ...` | any step | Under the legend rule (CR 704.5j), which of the player's legendary permanents of that name to keep. Unscripted, the oldest is kept. |
| `accept "Gravedigger"` / `decline "Gravedigger"` | any step | The answer to that card's "you may" as its spell or ability resolves. Unscripted, yes. Also where an owner puts that card "on their choice of the top or bottom" of their library (or "second from the top or on the bottom", or the card revealed by a clash, CR 701.23): `accept` is the top; and whether to pay for "counter it unless that player pays" of that card (ward): `decline "Owlin Shieldmage"` doesn't pay; for "Ward—Sacrifice a creature." (and "unless they sacrifice ..."), `accept "Vein Ripper"` sacrifices, the permanent named by `choose "Grizzly Bears"`, and `decline` doesn't. And an effect's "you may cast that card" as it resolves (CR 608.2g, Breaching Dragonstorm, Chandra, Torch of Defiance): `decline "Hill Giant"` doesn't cast it; unscripted it is cast. With "flip two coins and ignore one" (Krark's Thumb, CR 705.3) and the coins differing, `accept "Krark's Thumb"` keeps the heads (won) coin and `decline` the tails (lost) one; unscripted, heads. Several copies offered in turn ("You may cast the copies", Infinite Diversity): one `cast "Lightning Bolt" targeting ...` (or `decline`) line each, in order; each cast takes its own line's targets. |
| `wait` | `precombat_main` | Pass priority until the stack is empty before any later action of this player at the same point fires (so a second spell is cast after the first resolves rather than in response to it). |
| `copy "Serra Angel"` / `copy B "Serra Angel"` / `copy nothing` | any step | What a Clone enters as a copy of (CR 707), or nothing. Unscripted, the engine's first option (a copy). |
| `choose red`, `choose Island`, `choose Merfolk` (or quoted) | any step | A color or type chosen as a permanent enters ("As this land enters, choose a color") or as an effect resolves ("the color of your choice"); also the color of mana of any color. "The color or colors of your choice" asks a color at a time: `choose blue`, `choose red`, `choose done`. `illegal ... choose Wall` checks that it is not offered. Also what an effect acts on as it resolves ("tap another untapped creature you control", "return up to two lands": `choose "Forest"`, `choose done`), and which alternative of "A or B" (`choose "2"`, 1-based), and X chosen as an effect resolves ("you may pay {X}": `choose "3"`), what an effect has a player sacrifice or return ("return another permanent you control to its owner's hand", "each player sacrifices a creature", the permanent sacrificed for "unless they sacrifice ...") and the card a library search finds, and the card put from the hand onto the battlefield by "you may put a creature card from your hand onto the battlefield" (`choose "Grizzly Bears"`, or `choose done` for none; for these a `choose` naming none of the options waits for a later decision). Unscripted, the engine's first option (white; the first type). A card to dredge instead of drawing (CR 702.52): `choose "Greater Mossdog"`; for the draw step's draw, script it in the upkeep (the step whose passing leads to the draw); unscripted, the card is drawn. |

Step names: `untap`, `upkeep`, `draw`, `precombat_main` (`main1`),
`begin_combat`, `declare_attackers`, `declare_blockers`,
`first_strike_damage`, `combat_damage`, `end_combat`, `postcombat_main`
(`main2`), `end`, `cleanup`.

Unscripted decisions: keep the hand, pass priority, declare no attackers or
blockers, take the first option otherwise (including trigger order, trigger
targets, the order of replacement effects, the legend rule, where the
first option keeps the oldest permanent, modes, "you may" clauses, what
to copy, colors and types chosen, and what to sacrifice or discard for a
cost; X is 0).

Names resolve against the current state when the action fires. A copy is
named after what it copies (a Clone copying Serra Angel is `"Serra Angel"`
until it leaves the battlefield). Where a player controls several objects
of the same name, `attack` and `block` lines pick distinct ones in order;
targets and assertions must be unambiguous: qualify with `A`/`B` if both
players control one, and with `oldest`/`newest` if one player controls
several (`newest A "Serra Angel"`). A name that is not on the battlefield
is looked up in graveyards, for "target creature card in your graveyard",
and then in exile (by owner), for "target exiled card with warp".
A `cast` or `play` of a card not in the hand or playable from exile takes
the top card of the player's library of that name, for "You may cast
creature spells from the top of your library".
A target that names an object that is not a legal choice falls back to
an ability on the stack from a source of that name, for "target
activated ability" (`cast "Rust" targeting "Aeolipile"`).

## Running

| Line | Meaning |
|---|---|
| `run_to turn 2 postcombat_main` | Run until the first decision at or after that point (default step `untap`), or the game ends. |
| `run_to end` | Run until the game is over. |

Statements execute in file order; actions are registered up front, so an
action placed after a `run_to` that has already passed its point is an
error.

## Assertions

```
assert life B 17
assert battlefield A contains "Grizzly Bears"      # at least one
assert battlefield A contains 2 "Grizzly Bears"    # exactly two
assert graveyard B lacks "Hill Giant"
assert hand A count 7
assert power "Grizzly Bears" 5          assert toughness B "Hill Giant" 3
assert damage "Hill Giant" 2
assert tapped "Mountain"                assert untapped "Serra Angel"
assert winner A      assert draw      assert game_over      assert not game_over
assert turn 3        assert step precombat_main        assert stack count 0
assert stack top "Blood Artist"         # a spell by name, or an ability by its source's name
assert has "Grizzly Bears" flying       assert has not "Serra Angel" vigilance
assert is "Humility" creature           assert is not "Urborg, Tomb of Yawgmoth" swamp
assert is "Dryad Arbor" green           # types, supertypes, land/creature subtypes, colors
assert is "Mishra's Factory" "Assembly-Worker"   # quote a subtype with punctuation
assert counters "Grizzly Bears" +1/+1 3     assert counters "Jace Beleren" loyalty 5
assert attached "Holy Strength" to "Grizzly Bears"
assert no_abilities "Serra Angel"
assert has newest A "Grizzly Bears" haste   # the most recent of several
assert known A "Island"     assert unknown B "Island"   # a card in a library or hand revealed to / looked at by that player, a face-down permanent by its card name, a card exiled face up, or a card exiled face down that the player may look at (CR 406.3)
assert face_down "Shock"     assert face_up "Shock"   # a card of that name in exile is exiled face down (CR 406.3) / face up
```

Zones: `battlefield` (by controller), `hand`, `graveyard`, `library`,
`exile` (by owner). Tokens are named after their definition ("Soldier",
"Goblin") and assert like any permanent; qualify with `A`/`B` when both
players have some.

## Example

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

Run the corpus with `cargo test -p antikythera-scenario` or
`target/debug/aky scenario [paths] [--verbose]`.

## Designations

Setup: `speed A: 3` gives a starting speed (CR 702.179). Assertions:
`assert monarch A` (or `none`), `assert initiative B`, `assert daynight
day` (`night`, `neither`), `assert speed A 2`, `assert tempted A 1` (times
the Ring has tempted A), `assert ring_bearer A "Grizzly Bears"` (or
`none`), `assert blessing A yes` (or `no`), `assert story A yes` (an enduring
story, CR 702.195), `assert dungeon A "Lost Mine
of Phandelver" "Goblin Lair"` (or `none`), `assert completed A 1`. A
dungeon, an arrow out of a room, and the choice between "lose life" and
"unless they ..." are `choose "2"` (1-based) choices; the Ring-bearer is
`choose "Grizzly Bears"`.
