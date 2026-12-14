# Known issues

The open-issue list for the engine and the card language. One entry per
issue, one or two lines, naming the affected cards and the scenario that
reproduces it where there is one.

- Fixing an issue: delete its entry in the same commit, and un-skip or
  add its scenario.
- Finding one: add an entry in the same commit as whatever exposed it.
- Before a coverage wave, read this file when partitioning work; after
  merging, add what the agents reported (`scripts/coverage/README.md`).

Section 3 is a backlog, not a bug list: it records what card agents
reported missing, so the next wave's features can be chosen by count.

## 1. Wrong behaviour in accepted cards

Cards in the corpus that pass the gate and their scenarios but do the
wrong thing in some case.

- **A variable target group is assumed to come last.** A group written
  first is compiled last (`TargetMap::group`), and since the
  twenty-first wave (feature-q21) an optional target joined to it as one
  subject moves with it (`TargetMap::ups`, Graceful Takedown) and a
  reflexive ability's own targets are not remapped through the
  enclosing group (Thorin, Mountain-king). Still open: two groups in one
  ability, and a group with a plain (non-optional) target joined to it
  as one subject. No accepted card known.
- **Finality counters: the exile is not a replacement choice.** It is
  applied when the zone change is performed, so another effect that
  moves a dying permanent elsewhere always wins (CR 616.1 gives the
  affected player the choice).
- **Destroying several groups at once is ordered, not simultaneous.**
  "All permanents attached to creatures" is destroyed first so the
  Equipment is found; other combinations may still miss objects.
- **Engine-picks-for-player approximations.** Forage as a cost (exiles
  the three oldest graveyard cards, else sacrifices a Food); "Remove a
  counter from this creature" of any kind (-1/-1 counters first, then
  kinds that don't change power or toughness, then the rest); the second
  land of "Kicker—Sacrifice two lands" (Bog Down), the
  first other matching permanent, which may be an untapped land; the
  creatures tapped for crew and saddle (the fewest with enough power),
  which decides which "saddles a Mount or crews a Vehicle" trigger
  (Canyon Vaulter, Reckless Velocitaur) fires; a
  processor's cost ("Put a card an opponent owns from exile into that
  player's graveyard", Oracle of Dust: the longest exiled); several
  mechanics from the first wave have the engine choose where the player
  should.
- **Thousand-Year Storm:** the "cast before it this turn" count has an
  edge case with spells cast while it is on the stack.
- **Token-creation replacements apply in a fixed order** (tokens
  instead of others, then added tokens, then doubling) rather than the
  order the player chooses (CR 616.1).
- **Reflexive trigger on a token:** "it" may read the token where the
  text means the triggering object.
- **A chosen-name cast ban is judged at priority only** (Meddling Mage,
  Nevermore, Voidstone Gargoyle): a spell of that name cast by an effect
  (cascade, "cast it without paying its mana cost") isn't stopped, as with
  "Your opponents can't cast spells during your turn." The same holds for
  the exiled-name and bounced-name bans (`PlayerStaticKind::ExiledName`,
  `Effect::BanOwnerName`: Ixalan's Binding, Exclusion Ritual, Ashiok's
  Erasure, Circu, Dimir Lobotomist, Reflector Mage) and the timed bans
  (`Effect::CastBan`: Sphinx's Decree, Calamity's Wake, Ranger-Captain of
  Eos, Single Combat, Azor, the Lawbringer); `PlayFrom` (Drannith
  Magistrate) and `cast_forbidden` (Teferi, Dosan, Irencrag Feat) do stop
  effect casts. Reflector Mage's ban reads the bounced object's
  definition, so a Clone copying something bans "Clone", not the copied
  name.
- **A player's protection from a color** (Seht's Tiger) stops targeting
  and damage but not an Aura of that color enchanting the player (a
  Curse, CR 702.16c). No card in the corpus combines them yet.
- **"Whenever you activate an ability of a creature" misses automatic
  mana payment:** the engine taps a creature's mana ability to pay a
  cost without activating it as an ability, so it doesn't trigger (CR
  605.3a says it should). Elrond, Moon-Reader uses it.
- **A copy effect with a duration replaces the definition** (Mirrorweave,
  Mirage Mirror, Shapesharer): it is undone by restoring the old values
  when it ends, not as a layer-1 effect with a timestamp (CR 613.2a); a
  second copy effect on the same permanent before the first ends keeps
  the first from being undone.
- **"Exiled with" links whatever its ability moves to exile**: a card
  exiled by a replacement effect (Rest in Peace) while the ability
  resolves is linked to the permanent too. No card known to care.

- **"Each Dragon you control enters with an additional +1/+1 counter"**
  (`Replaces::OthersEnter`) judges the entering permanent by its printed
  card, not as it would exist on the battlefield (CR 614.12), and an
  entering permanent carries counters of at most two kinds
  (`Enter::more`), so a third kind is dropped (Dragonstorm Globe, Gev,
  Giada).
- **Life lost by exchanging life totals** (CR 701.12c) changes the
  total directly, so a life-loss replacement (Bloodletter of Aclazotz)
  doesn't see it. No card in the corpus combines them.
- **Choosing the order of a permanent spell's own "enters" replacements
  panics** ("choice Replacement ... does not fit flow Priority") as it
  resolves. "Enters with counters" replacements commute and skip the
  choice; two that don't (none known in the corpus) would hit it.
- **"If it enters as a creature"** (Teferi's Time Twist) is judged by the
  returned card's printed types, not as it would exist on the
  battlefield (CR 614.12).
- **Mana kept "until end of turn" and firebending's mana** assume the
  player's other mana is spent first (`PlayerState::turn_mana`,
  `combat_mana`): spending the kept mana in an earlier step leaves other
  mana in the pool to be kept instead.
- **Left by the fixes after the twenty-second wave** (fix-a24, fix-b24,
  fix-c24; none has a corpus card that reaches it unless said):
  - Snapshot gate (`may_need_mid_decision`): `Effect::Regenerate` is not
    in `Effect::asks`, so a resolution that makes a regeneration shield
    and then destroys that permanent, with another destruction
    replacement on it, would ask without a snapshot; and
    `shield_counters` turns on only once a shield counter has been put
    in the game, so a resolution that puts the first one and then deals
    damage or destroys, with another such replacement in play, would
    too.
  - An entering permanent judged as it would exist on the battlefield
    (CR 614.12, `entering_characteristics`): the gate counts battlefield
    permanents with a layer 4 or 5 static, not emblems or stored
    effects, and not ability- or power-changing statics. A permanent
    put onto the battlefield earlier by the same instruction is left
    out only during a resolution, and only as a source of effects.
  - Spells cast this turn (`casts_this_turn`, `cast_as`): a spell's
    record is refreshed as it leaves the stack through
    `move_object_now` only. "Another" for the permanent a spell became
    has no link to the spell's record and is judged by its printed
    values with a Leyline's types. A cast limit judging the spell about
    to be cast (`spell_cant_be_cast`, `printed_matches`) reads the
    printed card without a Leyline's types (reachable: Leyline of
    Transformation with "can't cast more than one <type> spell each
    turn").
  - Cache bumps: `StaticCondition::NoCardInHand`, `EachHandEmpty` and a
    hand condition nested in and/or/not are not in `hand_reader`, and a
    static granted by another permanent that reads exile or a library
    doesn't set `EXILE_STATIC` or `LIBRARY_STATIC`.
- **Twenty-second wave, approximations in accepted cards:**
  - The Legend of Yangchen, chapter I: two players may choose the same
    permanent (exiled once); no ruling found either way. Chapter I on
    another player's turn (starting with the controller, not the active
    player) has no scenario.
  - A morph or disguise cost with both {X} and a discard or return part
    asks only for X (no printed card has both). A granted embalm on a
    card with X in its mana cost pays X as 0.
  - Mana value (`GameState::mana_value`, feature-v22: a copy with no
    mana cost has 0, a melded permanent the sum of its front faces, a
    transformed permanent its front face's) is still read from the
    definition in `antikythera-agents/src/greedy.rs` and `antikythera-py/src/encode.rs`
    (heuristics and features), and by design in `printed_matches` (a
    ban judging a card before it is cast), cost changes judged on the
    face being cast, `bend_cap` and granted-cost comparisons.

- **Restricted mana in the pool** (CR 106.6; `GameState::restricted_pool`):
  payment spends unrestricted floating mana before restricted units,
  which is legal but not what a player would choose; restricted and
  rider mana can't pay a cost an effect asks for (ward, "unless its
  controller pays", cumulative upkeep); it empties at the end of the
  step unless `keep mana` added it (then at cleanup); and payment
  never activates an ability whose `add` carries `only to ...` or `spent
  on ...`, nor a mana ability with a rider (Twitching Doll, Pyramid of
  the Pantheon; in the eighteenth wave Redshift, Rocketeer Chief's "Add X
  mana of any one color ... Spend this mana only to activate abilities",
  and an `activated {T}: add {U} or {R} only to cast noncreature spell`
  or `activated {T}: add {U}; <rider>` line such as Temple of Cyclical
  Time's "Remove a time counter from this land": the `mana {U} or {R}
  only to ...` line form is the one to prefer for plain restricted
  mana): the player activates it first.
- **Costs where the engine still picks for the player.** The permanents
  a cost sacrifices, taps, returns or exiles and the hand cards it
  discards or exiles are the player's choice, each one
  (`choose_cost_picks`, `choose_tap_picks`; scenarios/m5/cost-picks.scn).
  Still the engine's pick: the graveyard cards a cost exiles ("exile two
  cards from your graveyard": the oldest that match, sparing the
  spell's targets), a processor's exiled cards, craft's materials, the
  cards collected as evidence, the creature blighted, and what is
  foraged. A tap pick is offered only if the mana can still be paid;
  with more than twelve candidates the engine's own pick is used. From
  the eighteenth wave: behold and reveal costs (a permanent first, or for
  `choose or reveal`, Monstrous Emergence's `Behold::strongest`, the
  greatest power; a player choice needs `choose_cost_picks` and a
  mid-decision snapshot); "collect evidence X" as an effect
  (`COLLECT_EVIDENCE_X`, a `u32::MAX` sentinel: X is the ChooseX
  decision's default, the most); craft's materials whenever a graveyard
  card will do (graveyard first, and for "one or more" every other
  matching graveyard card and never more permanents: Saheeli's Lattice,
  Sunbird Standard; among permanents the player now chooses each).
- **"As this creature enters, it becomes your choice of ..." isn't a
  copiable value** (Primal Plasma, Corrupted Shapeshifter, Primal Clay):
  a copy doesn't get the chosen values (CR 707.2 says it should), and a
  copy entering doesn't get to choose.
- **"For each opponent, ..." assumes two players** (Hapatra, the Desert
  Frost, Lich's Relic, Riptide Gearhulk, Celebrate the Mountain-king,
  The Theorist, Jace Beleren): it happens once.
- **A leaves-the-battlefield trigger granted by another permanent that
  leaves at the same time** may still be missed: the pre-check looks at
  the departing object's own grants, not at grants that left with it.
  The eighth wave could not reproduce it with an Aura granting its own
  creature a dies trigger (`scenarios/m5/granted-leaves-together.scn`);
  a permanent granting a leaves trigger to other permanents is untested
  (no corpus card).
- **Engine picks, eighth wave:** a reveal-from-hand cost reveals the
  first matching cards in hand, which matters where the revealed card's
  mana value or power is used (Living Destiny, Induce Despair, Disaster
  Radius, Charge of the Forever-Beast); "sacrifice any number of
  creatures" as a cost lets the caster choose the number and the first
  creature only (Vicious Betrayal), and as a trigger's effect sacrifices
  every matching permanent (Malevolent Witchkite); Cavern of Souls'
  spell is uncounterable only if payment happened to spend Cavern's
  mana; "an opponent chooses one of them" (Murmurs from Beyond) asks the
  next player.
- **Engine picks and approximations, ninth wave:** attack and block
  taxes (Propaganda, Ghostly Prison) are paid automatically, a
  declaration being offered when each attacker could be paid for at its
  cheapest target; "pay {0} for the first equip each turn" is always
  taken (Kíli); "any player may" asks from the active player on, though
  some rulings start with the controller; only a single target can be
  changed (Bolt Bend); a reveal land reveals the first matching card;
  "Tap three untapped Elves you control: Add {G}{G}{G}" (Heritage Druid)
  and a granted `activated {T}: add {G}{G}` are activated by hand, not
  used by payment; "the first creature spell each turn costs less"
  judges earlier spells by their printed characteristics; "until end of
  combat" made outside combat lasts to the end of the turn's next
  combat.
- **Found in the eleventh wave and still open** (the twelfth fixed the
  rest):
  - The controller of a hideaway permanent can't decline to play the
    exiled card once the condition holds.
  - A spell limit ("can't cast more than one spell each turn") counts
    spells cast earlier in the turn, before the limiter arrived (the
    rule; recorded for review, no known discrepancy).
  - A creature put onto the battlefield attacking always attacks the
    player; its controller should choose the player or a planeswalker
    (CR 508.4). That it ignores "can't attack you" is the rule (CR
    508.4c). The eighteenth wave's bugs branch did not attempt it: it
    needs a mid-resolution choice and its snapshot gating.
  - Under "Players can't draw cards" a draw is skipped silently; an
    effect that counts "cards drawn this way" counts 0. No card known
    to combine them.
  - "Each opponent may ... or ..." and "unless that player sacrifices"
    act on every opponent inside each payer's turn: right for two
    players only.
- **Found in the twelfth wave, in cards that are in:**
  - A mana ability's Phyrexian symbols are still paid without asking.
    "Spend mana as though it were mana of any type" leaves Phyrexian
    symbols as they are, and does not reach a kicker or buyback cost
    added during the cast; Chromatic Orrery covers spells and activated
    abilities only (not ward, echo or "unless its controller pays").
  - A filter's mana value still sees a face-down exiled card's printed
    value (CR 406.3a: 0). Left open: Beseech the Mirror and Discover the
    Impossible go through the same check and need the printed value (CR
    406.3b); a fix has to tell those casts apart.
  - A card with a mandatory additional cost of its own cast by a
    granted retrace or jump-start skips its own additional cost.
  - Sanctum Prelate's ban judges the printed mana value with X as 0;
    name bans until your next turn are not checked for a free cast made
    during a resolution (as Meddling Mage's).
  - "the rest" and "not chosen this way" read the resolution's last
    choice only. "a card exiled with this" copies every linked card
    (right while one is linked).
  - A modal double-faced card's land face played as a land is not
    offered "enters as a copy"; a permanent spell with "enters tapped
    as a copy" would enter untapped. No such card known.
  - Mana abilities with a rider the payment planner doesn't know
    (`rest_ok`) are usable only by activating them by hand; cost
    changes to mana abilities with a mana cost apply only where the
    planner uses them. Not audited.
- **Engine picks, twelfth wave:** "an opponent chooses" among searched
  cards, and one target per player, assume two players; "choose a
  number" offers 0 to 20; of several granted graveyard ways one is
  offered (flashback, then jump-start, retrace, mayhem), a card's own
  sneak cost is used ahead of a granted one, and a top card castable
  for life or for mana is cast for mana; a granted foretell's cost is
  always the mana cost less {2}; looking at a new top card while a
  spell is being cast is not held back.
- **Found in the thirteenth wave, in cards that are in** (the fourteenth
  wave's bugs branch left these open: no corpus card does the wrong
  thing, or the fix is a mechanism of its own):
  - Several spells cast "from among" exiled cards (`Effect::CastAmong`:
    Etali, Improvisation Capstone, Doom Reigns Supreme) are offered one
    card at a time and cast in exile order, not the player's order;
    castability is judged for all before the first is cast, so one that
    loses its only target to an earlier one is dropped as its cast
    begins. The fix is a decision loop in the middle of the resolution.
  - "Lands you control enter untapped" always wins (The Wandering
    Minstrel): the player can't order the replacements (CR 616.1) to
    have a land enter tapped. No card known to want that; replacement
    ordering by the player is the missing mechanism.
  - Mill and "one or more" draw replacements (The Water Crystal, Quantum
    Riddler) see only `mill` and `draw_n`; other draw paths are not
    audited. Mulligan draws don't use `draw_n`, but no permanent exists
    to see them.
  - Bumi's "Only land creatures can attack during that combat phase"
    applies to the next additional combat phase to begin
    (`GameState::pending_combat_attackers`), which may be another
    effect's queued before it.
  - The Kingpin of Crime's group is fixed as the ability resolves (a
    granted keyword until end of turn): a creature that later has
    toughness greater than its power isn't covered (CR 611.2c).
  - "You have protection from each of your opponents" (Absolute Virtue)
    assumes two players; an opponent's Aura falls off the player as a
    state-based action but can still be put onto the battlefield
    attached to them.
  - "Each player who does" after "each player may" (Step Between Worlds,
    Turtles in Time) splits a following draw off the `PlayerMay`;
    another verb there would run inside each player's "may".
  - "Except for tokens you control" assumes two players: it is filled in
    as "nontoken, or controlled by the other player" (Ajani
    Unrelenting).
  - Automatic payment activates a mana ability with a spend restriction
    (`Effect::SpendOnly`: Great Hall of the Biblioplex, Tablet of
    Discovery's {R}{R}, Clement, the Worrywort's Frogs) only to cast a
    spell, where the restriction allows it (`ability_mana::PayFor`). For
    an activated ability, foretelling, or a special action whose
    restriction would allow it ("Spend this mana only to activate
    abilities"), the player activates it by hand first. Nor does payment
    plan one whose source a triggered mana ability adds to (CR 605.1b),
    or whose mana is only partly restricted.
  - "Card types among spells you've cast this turn" (April O'Neil,
    Hacktivist) reads the cast cards' printed types, not the spells as
    they were on the stack. Only an effect changing a spell's types
    would differ.
  - Several cards put onto the battlefield at once enter one at a time,
    each seeing the earlier ones enter (CR 603.6a; Ghalta, Stampede
    Tyrant, Rise of the Dark Realms, Push the Limit, "return all"). The
    fix is a simultaneous-entry mechanism.
  - "Choose new targets" doesn't refuse a change that makes a kept
    target illegal (CR 115.7d). No corpus card known.
  - Granted spell keywords ("Instant and sorcery spells you control have
    lifelink") read the spell's printed types, and "cards that have an
    Adventure" a face-down exiled card's printed layout. No corpus card
    known.
  - A linked permission's finality rider (Intrepid Paleontologist) and
    "mana of any type can be spent" attach to the linked card, not the
    permission: any cast of it from exile while its permanent is under
    the caster's control gets them.
  - A copy that keeps its own name (`except { named this }`) is named so
    by `GameState::obj_name`, but `ObjFilter::named` compares the copied
    definition, so "named" filters still match the copied card's name.
    No card known to care.
  - Rowan's Grim Search puts the two cards back on top in the order they
    were; the player doesn't choose (as the other "any order" digs).
  - Reveal-until digs (`dig N until`) don't count for "cards revealed
    this way". No card asks.
  - A dig's "instead" sentence is placed by string search
    (`dig_alt_clause`); a base text with neither ". " nor "the rest"
    would print it last. None known.
  - "Deals 4 or more damage" (Spinneret and Spiderling) is judged per
    recipient: combat damage split among several recipients doesn't add
    up. The fix is a batched damage trigger summing one combat damage
    event across recipients.
  - King T'Challa is written `transform this` on a `modal_dfc` card; its
    scenario tests only the draw trigger.
  - `if player is damaged this way` prints "they" by rewriting a leading
    "It <verb>s" (Sonic Shrieker); a body starting otherwise keeps "it".
  - An optional waterbend cost is offered by checking mana sources and
    tappers, not restricted mana (as kicker's check).
  - "Exile a creature you control" as an activation cost (The Soul
    Stone) links nothing to the source.
- **Engine picks, thirteenth wave:** `add produced` ("one mana of any
  type that land produced") adds the kind the tapped permanent made most
  of, and payment foresees that mana only when the permanent makes one
  kind; of several permissions to cast a graveyard card
  (`GrantedWay::Cast`, `Effect::GraveCastTurn`) the one with the fewest
  riders is used (no added cost first, then no finality counter), and a
  card's own graveyard way or a granted flashback, jump-start, retrace
  or mayhem is used ahead of them (CR 601.3 lets the player choose);
  foraging as the added cost is the engine's pick.
- **Found in the fourteenth wave, in cards that are in:**
  - A mana multiplier ("it produces three times as much of that mana
    instead", `Replaces::TappedForMana`: Nyxbloom Ancient, Mana
    Reflection, Virtue of Strength) is foreseen by payment only when each
    mana the permanent makes is of one known kind. A dual land is tapped
    as one mana and the extra goes into the pool afterwards, so a spell
    that needs the extra mana can't be cast with it; an activated mana
    ability making one of several kinds, tapped while paying, gets no
    extra mana; restricted mana from a `mana ... only to` ability is not
    multiplied.
  - "Whenever you cast a spell using mana produced by this"
    (`SpellFrom::ManaFromThis`: Tecutlan, Barracks of the Thousand) sees
    only the permanents payment tapped for the spell: mana made with it
    earlier (by hand, or kept in the pool) and then spent doesn't count.
  - "Those creatures" after an attack trigger (Sabotage Strategist,
    Garruk, Curse Breaker; `GameState::note_attackers`) are the
    creatures attacking that player as the ability resolves, so one
    removed from combat in response isn't pumped; they should be the
    attackers as declared.
  - Per-object "the first time this turn" (Captain America, Living
    Legend; Stalwart Successor; `GameState::object_events`) counts only
    while its card is on the battlefield: a creature tapped before
    Captain America entered, then tapped again, counts that tap as its
    first.
  - Geralf, the Fleshwright's "for each other Zombie that entered this
    turn" is the filtered entered count less one: if the triggering
    Zombie stopped being a Zombie before resolution, one too few is
    counted.
  - A bare `pay {..}` outside `you may` (the Pacts: "pay {2}{B}. If you
    don't, you lose the game") is paid automatically whenever the
    player can; the player is never asked (`Effect::Pay` outside
    `YouMay`).
  - Token copies from Moonlit Meditation and Mirrormind Crown are made
    from the permanent's copiable definition (`GameObject::def`): a copy
    exception it has (`except`) or an X/X size (`sized`) is not carried
    over (`tokens_to_create` returns definitions only).
  - "Same name" filters (`SameWhat::Name`) compare definitions, not
    names: two permanents an effect named the same (two Humble
    Merchants) don't share a name, and a set name equal to a real card's
    doesn't match that card's "named" filter. The legend rule and the log
    use the set name. No card known to care.
  - Once a renaming or "is legendary" effect has been in the game
    (`GameState::renamed`, sticky), `name_of` reads characteristics: a
    caller asking a name between a change and its `cbump` caches stale
    characteristics (the debug build's stale-cache check catches it).
  - `enchanted by aura you control` (`StatusQuals::aura_yours`, Archon of
    the Wild Rose, Eriette of the Charmed Apple) matches nothing outside
    a static ability's affected set and an attack ban: a target or group
    with it would need the judging player passed to `status_ok`.
- **Engine picks, fourteenth wave:** a card with an alternative cost of
  its own is offered only that one, not a permanent's granted one too
  (Force of Will under Leyline of Mutation), and of several permanents
  granting one (Leyline of Mutation, Conspiracy Unraveler) the first is
  used; a card cast "from your graveyard" or "from each opponent's
  graveyard" by an effect paying its costs (Bilbo, Thief in the Night;
  Flotsam // Jetsam) is chosen from the cards castable now, and its rider
  is combined with any other permission's for that card (the most
  generous wins); a once-each-turn graveyard permission
  (`GraveRider::once`) ranks after one without a limit, so a second
  source's unlimited permission is used first (CR 601.3 lets the player choose); "Then
  choose an opponent" (Memories Returning) takes the one opponent.
- **Found in the fifteenth wave, in cards that are in:**
  - Flanking granted to a creature that already has flanking triggers
    once, not twice (Cavalry Master on Benalish Cavalry): keyword sets
    don't count instances (CR 702.25b).
  - The aftermath half of Reduce // Rubble cast from a graveyard takes
    no targets, scripted or unscripted; the same text cast from the hand
    scripts fine.
  - A noncreature artifact animated in the declare attackers step, after
    attackers are declared, is not offered a block (Foriysian Totem,
    Guardian Idol); animated at the beginning of combat it is. Reported
    by a card agent; the bugs branch did not reproduce it.
  - Doubling Season with Oath of Gideon: the printed loyalty now joins
    the event's loyalty counter entry in `entering_counters`, so the
    intrinsic doubling (`skip(given)`) skips it, and a planeswalker
    entering under both gets twice 1 plus its printed loyalty instead of
    twice (printed + 1).
  - `they` after an attack trigger is the attackers as the ability
    resolves, as "those creatures" is (above), not as declared.
  - A third "This spell costs ... less to cast if ..." line on one card
    would overwrite the second (`CardDef::cond_cost2`). No card known.
- **Found in the sixteenth wave, in cards that are in:**
  - The offer for "costs {1} less for each creature tapped this way"
    counts every untapped creature as tappable, without checking that
    the mana stays payable; X options are then checked exactly, so an
    offer may come with no payable X when the creatures are the mana
    sources. No card known to hit it in play.
  - A Theros God that loses all abilities (Humility, Dress Down)
    probably becomes a creature: its "isn't a creature" static is an
    ordinary static ability, though the rulings keep it applying (CR
    613.8). Not tested.
  - The template author's corpus index now joins one line's trigger or
    cost with another line's effect (`corpus_recombine`). Effects with
    "that", "it", "they", "this way", "defending" or "chosen" don't
    move, nor heads that work from another zone; a head whose meaning
    depends on its effect some other way would give a line that gates
    Match and means something else. None was found in the 42 cards
    written so (each has a scenario).
  - In a trigger, `each other player` is the controller's opponents, not
    the players other than the triggering player (`each other than that
    player` is that form; Zenith Chronicler is written with it since the
    wave of 2026-12-10). The corpus's `each other player sacrifices`
    cards mean the opponents, which is right.
  - `player lost 4 life this turn` and `player discarded this turn` are
    "you or any one opponent" (an `Or` of `TurnWho::You` and
    `TurnWho::Opponent`); there is no per-player "any player"
    (`TurnWho::Anyone` sums). `CastInfo::from_battlefield` is set only
    on a move to a graveyard and stops reading "this turn" if the card's
    timestamp changes there.
  - `CantCastFrom` and `CantCastBy` judge the whole card's printed
    characteristics, not the face being cast (an Adventure or split half
    cast from exile under Soulless Jailer). No test card.
    `ForEachMovedController` renders its sentence by putting the first
    word in the third person and "your" as "their"; only `create` is
    tested.
  - `StatusQuals::attacking_you` and `damaged_you` don't restrict
    outside targets and effect groups (a static ability's affected set,
    a trigger's subject). No card uses them there yet.
  - A printed "1+*" power (Nighthawk Scavenger) is read as 1 by the
    gate, and its `cda power plus 1 ...` counts the 1 too: outside the
    battlefield its power is 1, not 1 plus the count (CR 604.3). No card
    or scenario depends on it.
- **Engine picks, eleventh wave:** the cards exiled by a "search their
  graveyard, hand, and library for cards with that name" (hand first);
  the
  creature copied by "a copy of one of them" (Twilight Diviner); the
  cheapest of several granted flashback costs; an optional cost whose
  discount the offer assumed can't be declined unless the full cost is
  payable.
- **Engine picks and approximations, the tenth wave's follow-ups:**
  collect evidence and blight paid as a ward cost are chosen by the
  engine; the Flagbearer rule forces only the last eligible target, a
  group of "any number of" targets counts as one, and a forced "up to
  one" target can't be declined; "can't be the target of spells" counts
  anything on the stack that isn't an ability as a spell (no corpus card
  uses it yet).
- **Approximations, tenth wave:** a static free cast (Omniscience,
  Dracogenesis, Weftwalking) is offered from the hand only, and not for
  split, Adventure or modal double-faced halves; a spell cast free from
  the hand does not rebound; "damage dealt to it this turn" reads the
  damage still marked; in scenarios, "you may put a creature card from
  your hand onto the battlefield" takes `choose "X"` / `choose done`
  (unscripted it takes the first card).
- **Approximations, eighth wave:** "until this card is cast from exile"
  ends when the card leaves exile by any route (the Masked cycle); a
  card cast by "You may cast this card from your graveyard" counts as
  cast with flashback and as having a flashback cost (Gravecrawler,
  Skaab Ruinator); "counts as a card named X" applies to any source of
  that name, not only spells (Pardic Firecat); "one mana of any type"
  offers colors only when a color is possible (Reflecting Pool); "a cost
  that contains {C}" or "{X}" is judged on the printed cost; "if this
  ability has been activated four or more times this turn" counts every
  counted ability of the source; a mana ability activated from the hand
  or made by an effect is never used by automatic payment (Simian Spirit
  Guide); "if a creature card is revealed this way" counts a top card
  kept revealed by another effect even if the optional reveal was
  declined (Delver of Secrets).
- **Loops** end the game in a draw once 1,000 spells and abilities have
  resolved in one turn (`MAX_RESOLUTIONS_PER_TURN`). That is the rule for
  a loop of mandatory actions (CR 104.4b). A loop a player could leave
  should instead be given a number of repetitions and then stop (CR
  732.2a); the engine has no shortcuts, so a player who never stops draws
  too. The baseline agents stop themselves first (`ActivationGuard`: any
  one ability at most 50 times a turn). A loop that never uses the stack
  (state-based actions feeding each other) is not caught.

- **Seventeenth wave, an engine bug a card batch reported** (not
  reproduced by the lead yet): a kicked `instead` over a divided
  prevention loses the division (Pollen Remedy, not added: unkicked each
  target gets the full shield, kicked the player's damage is not
  prevented).

- **Eighteenth wave, Hushbringer:** `trigger never permanent when
  creature enters or dies` suppresses every trigger of the dying event
  (dies, leaves-the-battlefield, "put into a graveyard from the
  battlefield"); its rulings let a "put into a graveyard from anywhere"
  ability of the dying card itself still trigger. No corpus card
  combines them.
- **Eighteenth wave, Lightstall Inquisitor:** "Each land played this way
  enters tapped" (`CastRider::land_tapped`) is read only when the land
  is played from exile (put onto the battlefield with `Enter::tapped`, a
  replacement-free "enters tapped"); a permission over a graveyard card
  with the same rider would not tap it. No card needs that yet.
- **Eighteenth wave, `impulse ... by <who>`:**
  `PlayUntil::YourNextEndStep` ends at the end step of the permission's
  holder (`PlayableExile::player`), not of the effect's controller, so a
  card giving another player the permission "until your next end step"
  would end it on the wrong player's end step. No card combines them
  yet.
- **Eighteenth wave, Nowhere to Run:** "ward abilities" are recognized
  by shape (`triggers.rs` `is_ward`: a "becomes the target of a spell or
  ability an opponent controls" trigger whose only effect is "counter it
  unless ... pays/sacrifices"), so a non-ward trigger worded like ward
  (Frost Titan's; none in the corpus) would also stop triggering under
  it.
- **Eighteenth wave, Maximum Carnage:** chapter I ("Until your next
  turn, each creature attacks each combat if able and attacks a player
  other than you if able") compiles to goading each creature (`goad
  spelled`), so the creatures count as goaded for anything that reads
  goaded (nothing in the corpus does beyond goad's own rules).
- **Eighteenth wave, The Everflowing Well // The Myriad Pools:** a
  permanent that "becomes a copy of that spell" after the spell has left
  the stack copies nothing; it should use the spell's last known
  copiable values (CR 707.2, 608.2h). Only if the spell is countered or
  exiled in response to the trigger.
- **Eighteenth wave, Roxanne, Starfall Savant:** payment can't foresee a
  triggered mana ability adding "one mana of any type that artifact
  token produced" for a permanent whose mana ability makes restricted
  mana (a Powerstone token): a cast that needs the extra mana is not
  offered, though tapping by hand would work.
- **Eighteenth wave, Kambal, Profiteering Mayor:** `Recipient::Batch`
  ("for each of them") skips a batch member that has left the
  battlefield by resolution; it should be copied as it last existed (CR
  707.2, 111.4). The batch is found by entry timestamps from the
  triggering object on, at most `trigger_amount` of the filter's
  permanents.
- **Eighteenth wave, Taskmaster, Mercenary Mimic:** `exactly` in a copy
  exception ("he's a legendary Human Mercenary Villain creature") keeps
  the copy's card types: a copy of an artifact creature stays an
  artifact, where the Oracle reading makes it only a creature (CR
  707.9b, 205.1a).
- **Eighteenth wave, Taigam, Master Opportunist:** `SuspendSpell` sets
  the exiled card suspended whatever its definition says, but
  `GameState::is_suspended` (for "target suspended card") still requires
  the definition's `suspend`, so a card given suspend this way isn't a
  "suspended card" to those effects (CR 702.62b).
- **Eighteenth wave, Molten Exhale:** cast at instant speed, the behold
  is forced by leaving out the "nothing" half of its two additional
  costs; the offer is made only while a Dragon is controlled or a Dragon
  card is in hand.
- **Eighteenth wave, Monstrous Emergence:** a permanent chosen for a
  `choose or reveal` behold is noted in the resolution's this-way log as
  a `Moved` from `Zone::Stack` to `Zone::Stack`, which
  `Moved::is(ThisWay::Revealed)` also accepts, so "the power of the
  creature you chose or the card you revealed" reads it. A
  pseudo-record: a real "chosen" list on `ThisWayLog` would be cleaner.
- **Eighteenth wave, Soul Immolation:** `blight X` as a spell's
  additional cost always prints and enforces its cap ("X can't be
  greater than the greatest toughness among creatures you control"); an
  uncapped "blight X" would need a flag.
- **Eighteenth wave, Banner of Kinship:** "As this enters, choose ..."
  was asked only as the zone change was performed, after the permanent's
  own "enters with a counter for each ... of the chosen type"
  replacement had counted with no type chosen. Fixed for that case (the
  replacement asks first and the zone change reuses the answer,
  `GameState::entering_chosen`); another replacement reading the choice
  as the permanent enters (none known) would still see none.
- **Eighteenth wave, Innkeeper's Talent:** counters given to players
  (poison, energy) are numbers, not proposed events: only "put twice
  that many" on a permanent or player (`CountersBy::YouOrPlayers`)
  scales them, by `player_counter_factor`; a "that many plus one" for
  players, or "if one or more counters would be put on a player" by
  anyone, is not supported.
- **Eighteenth wave, `ObjFilter::matches` and mana value:** it doesn't
  read a filter's mana value. `Replaces::OthersEnter` ignored it ("Each
  other creature you control with mana value 5 or greater enters with
  ..." applied to every creature) and now checks each side of the filter
  by the card's mana cost; other callers with a `mana_value` filter on a
  card not on the battlefield may have the same gap (not audited).
- **Eighteenth wave, Thunderous Velocipede:** a mana value after the
  last side of an `or` filter ("creature or Vehicle card with mana value
  2 or less") used to bound only that side; parsing now shares it with
  the earlier sides (unless the side after `or` has its own article).
  Corpus cards with that shape change meaning to what they say; none but
  Thunderous Velocipede was checked by scenario.
- **Eighteenth wave, Fblthp, Impossibly Lost:**
  `OpponentsDealtCombatDamage` ("When one or more of your opponents are
  dealt combat damage") joins all combat damage dealt at once as one
  batch (`join_batch`): with several opponents dealt damage in one step
  it triggers once, as written, but its triggering player is the first
  opponent only.
- **Eighteenth wave, Torch the Tower:** "and you scry 1" after a clause
  whose subject is "it" is a narrow render rule (`render.rs` clause
  join: only `scry` after an "it" subject); other imperative verbs after
  "it deals ..." still print without "you".
- **Eighteenth wave, Magmatic Galleon:**
  `OpponentsCreaturesExcessNoncombat` computes the excess at the damage
  event from the damage already marked (the event's amount subtracted;
  with wither or infect none is marked) and the source's deathtouch; two
  damage events to one creature in one effect are judged one at a time,
  as they are dealt.
- **Eighteenth wave, `Replacement::HealFirst`:** it clears
  `deathtouch_damage` along with the marked damage before the new damage
  is dealt.
- **Eighteenth wave, Undead Sprinter:** "If you do, this creature enters
  with a +1/+1 counter" is judged as "cast from the graveyard with
  flashback" (`CastInfo::flashback` and `cast_from() == Graveyard`), so
  a granted flashback, or another permission that casts it with
  flashback from the graveyard, gives the counter too.
- **Eighteenth wave, Muldrotha, the Gravetide (engine pick):** "a
  permanent spell of each permanent type" takes, for a spell of several
  types, the first type still open in the order artifact, enchantment,
  planeswalker, battle, creature (CR 601.3 lets the player choose); a
  land played uses the land type, and a land played from the graveyard
  while "You may play lands from your graveyard" also applies doesn't
  use Muldrotha's land.
- **Eighteenth wave, Mikey & Don, Party Planners (engine pick):** the
  counter is given when any permission that lets the top card be cast
  has the rider; several permissions at once aren't told apart.
- **Eighteenth wave, Kellan, the Kid:** `Effect::CastFree` now sets "if
  you do" (`ctx.did`) to whether a spell will be cast; before, it left
  it as it was. No accepted card is known to have relied on the old
  behaviour.
- **Eighteenth wave, Tarrian's Journal // The Tomb of Aclazotz:** "is a
  Vampire in addition to its other types" is applied only on the path
  that puts a finality counter (the rider always has finality on that
  card), so a rider with a subtype and no finality would drop the type;
  the one-shot permission is removed as the cast begins, before payment.
- **Eighteenth wave, Feral Encounter:** "At the beginning of the next
  combat phase this turn" is `TriggerSpec::Next(BeginningOfStep {
  BeginningOfCombat })` with `this_turn`: it fires once and ends at
  cleanup.
- **Eighteenth wave, Expose the Culprit:** a cloaked or manifested card
  with disguise or morph turns face up only for its morph or disguise
  cost (`face_up_cost`, casting.rs); a creature card cloaked or
  manifested may also be turned face up for its mana cost (CR 701.58b,
  701.40b), and Expose the Culprit cloaks disguise cards. Fix: offer
  both costs (two `Choice::TurnFaceUp` variants or a cost choice). Its
  "in a face-down pile, shuffle that pile" is not hidden information: an
  agent can tell which cloaked permanent was which card from the order.
- **Eighteenth wave, Yarus, Roar of the Old Gods:** "you turned a
  permanent face up this turn" (`TurnEvent::TurnedFaceUp`) counts the
  special action for its player and an effect for the effect's
  controller, so Yarus's "then turn it face up" counts for Yarus's
  controller though the permanent is its owner's.
- **Eighteenth wave, Frantic Scapegoat (engine pick):** "suspect one of
  the other creatures" suspects the first creature of the batch
  (`TriggeringOneOfOthers` compiles to the triggering object), not the
  player's choice.
- **Eighteenth wave, North Wind Avatar, Extrapolate the Impossible,
  Turtles Forever:** cards outside the game (`PlayerState::sideboard`)
  exist only in scenarios: `Setup` from decks (sim, MCP games) has no
  sideboard, so these find nothing there (correct for a game without a
  sideboard, CR 400.11a). Determinizing for search leaves a sideboard as
  it is (known to its owner only; nothing reveals it to the AI).
- **Eighteenth wave, Discerning Financier:** `Recipient::AnotherPlayer`
  ("Choose another player. That player gains control of ...") compiles
  to the opponent: right with two players; with more, the effect's
  controller should choose (it is the first opponent).
- **Eighteenth wave, controlling another player** (CR 723,
  `Effect::ControlPlayer`): the controlled player's decisions are put to
  the controlling player (`Decision::player` is rewritten;
  `Engine::controlled_player` says whose decision it is), but hidden
  information is not shared (CR 723.4: the controller should see the
  controlled player's hand and face-down permanents). Drivers that look
  up objects by `Decision::player` (the scenario runner outside
  `attack`, the MCP server, the AI's own view) read the controlling
  player's zones for a controlled decision.
- **Eighteenth wave, a re-mentioned player target:** render.rs
  `Ctx::subj` printed "it" for a targeted player named a second time as
  a subject; it now prints "they" only after an "If they lost life this
  turn" condition (`Ctx::players_they`). Elsewhere a card writing
  `target N` for a player twice would still print "it" (none in the
  corpus does).
- **Eighteenth wave, The Earth King:** "for up to that many basic land
  cards" in its attack trigger counts the matching attackers as the
  trigger fires (CR 508.1m); a creature removed from combat before it
  resolves still counts.
- **Eighteenth wave, The End and Deadly Cover-Up (engine pick):** "any
  number of cards with the same name" finds every such card (CR 701.19b
  lets the searcher choose fewer), as for Unmoored Ego.
- **Eighteenth wave, Inspiring Call:** `those creatures` after a count
  re-reads the group as the effect happens, not the objects counted:
  right unless something between the count and the effect changes which
  creatures match (nothing can within that spell).
- **Nineteenth wave (feature-a19), Close Encounter (engine pick):**
  "choose a creature you control or a warped creature card you own in
  exile" takes the one with the greatest power, as Monstrous Emergence's
  behold does.
- **Nineteenth wave (feature-a19), Urgent Necropsy (engine pick):** its
  collect evidence X picks the cards, as every evidence cost does. Only
  targets whose running total of mana value the graveyard can pay are
  offered, and the cast is never undone for evidence (a target leaving
  between choice and payment doesn't matter: the total is read again as
  it is paid).
- **Nineteenth wave (feature-a19), Crashing Wave:** "distribute three
  stun counters among any number of tapped creatures your opponents
  control" puts the counters one at a time (three counter events, chosen
  in turn), not as one division; a "whenever one or more counters are
  put" trigger would see separate events.
- **Nineteenth wave (feature-a19), a permanent spell's cost moves:** a
  permanent spell whose costs moved something (sacrificed, returned,
  discarded) now resolves with those moves as its "this way" log while
  it enters (`begin_this_way` around the permanent branch of
  resolution), so enters-with counts read them. Nothing else in that
  branch read the log before; a card relying on an empty log there
  would now see the cost's moves.
- **Nineteenth wave (feature-b19), `as this transforms: <effects>`**
  (Sephiroth's Super Nova) applies its effects without a snapshot check
  of its own: an effect there that asks a question would be a mid-event
  decision `may_need_mid_decision` doesn't know about. The only card
  makes an emblem, which asks nothing; a compile check rejecting asking
  effects there would close it.
- **Nineteenth wave (feature-b19), secret choices:** "secretly choose"
  (A Killer Among Us) marks the permanent `OBJ_SECRET_CHOICE` and
  `GameState::determinize` redraws another player's secret choice from
  among the options (feature-l20), but only `ChoiceKind::CreatureTypeIn`
  choices are redrawn: a secret choice of another kind would be visible
  to every player. No other kind is chosen secretly in the corpus.
- **Nineteenth wave (feature-c19), Back for Seconds passes through the
  hand:** "put one of those cards ... onto the battlefield instead of
  putting it into your hand" is applied after the return
  (`ChooseAct::ThisWayHandToBattlefield`), not as a replacement, so an
  ability that triggers on a card put into a hand sees the card (no such
  card is in Standard with it now). A replacement would need the
  bargained choice made before the move.
- **Nineteenth wave (feature-c19), "attacking you" in a static
  condition:** `condition_now` used to ignore `attacking_you`,
  `attacking_opponent` and `damaged_you` in a battlefield count
  (`on battlefield N creature that's attacking you or planeswalker you
  control`); `player_quals_ok` is now applied for the condition's
  controller. No corpus card used such a filter in a condition before
  Tomik, Wielder of Law.
- **Nineteenth wave (feature-d19), Maralen's `linked_once_use`** ("once
  each turn") looks only at the linked permissions of the card's
  sources: a card both linked to such a source and playable by an
  impulse permission (`PlayableExile`) would use up the once-each-turn
  permission even when cast by the impulse one. No corpus card does both.
- **Nineteenth wave (feature-e19), a token copy of an Aura:**
  `create_token_copy_of` now has its controller choose something it
  could enchant as it enters (CR 303.4f; it was created unattached and
  died to state-based actions: Yenna, Redtooth Regent). With nothing it
  could enchant it is still created and then goes to the graveyard
  (SBA 704.5m), where the rule says it isn't put onto the battlefield.
- **Nineteenth wave (feature-e19), Kraven the Hunter, simultaneous
  deaths:** "with the greatest power among creatures that player
  controls" compares the dying creature's last known power only with the
  creatures its controller still controls; creatures leaving in the same
  event (a wrath) aren't compared, so each may count as the greatest
  (its ruling looks at the board immediately before). `lki_status_ok`
  would need the event's batch of leaving objects.
- **Nineteenth wave (feature-e19), coin flips and prevention blocks:**
  `Effect::FlipCoin` now sets the resolution's `did` to whether the flip
  was won (after its branch ran); nothing reads it yet, but an
  "Otherwise" after "If you win the flip" would now work. A prevention
  `{ ... }` block's trigger object for damage to a player is now the
  damage source (it was none), so `controller of that source` and `it`
  there read the source.
- **Nineteenth wave (feature-e19), base power** (Kutzil, Malamet
  Exemplar; Sovereign Okinec Ahau) is worked out by a layer pass of its
  own per call (`layers::base_power`), not cached: a board full of them
  in a combat-damage trigger runs one pass per creature checked.

- **Twentieth wave (feature-g20), a set card type keeps the old
  subtypes.** `Effect::Animate` with its card types set (`becomes ...
  indefinitely` without `in addition`, `is ... and loses other card
  types`, `is 3/3 Robot artifact creature with flying`) keeps the
  permanent's old subtypes of the card types it keeps: Bonesplitter
  returned by Brilliance Unleashed is a 3/3 Robot artifact creature that
  is still an Equipment. CR 205.1a has the new subtypes replace the old
  unless the effect says they are kept (CR 205.1b). Mostly harmless (an
  Equipment that's a creature can't equip, CR 301.5c), but "is it an
  Equipment" reads wrong.
- **Twentieth wave (feature-j20), Fabrication Foundry (engine pick):**
  "Exile one or more other artifacts you control with total mana value
  X" stops picking once the total is made, so an artifact with mana
  value 0 is never added to the exiled set (the rules allow it; it
  changes only what is exiled).
- **Twentieth wave (feature-j20), The Masamune's granted ability** is
  modelled as the Equipment's own `TriggerAgain` on the equipped
  creature (as Wizard's Staff): a creature that loses all abilities
  still has its death triggers doubled while equipped.
- **Twentieth wave (feature-l20), a target check "of the chosen
  type":** `nth_target_matches` (`Effect::IfTarget`) used to match the
  filter without filling in the source's choice (`chosen_filter`), so
  "if target ... is of the chosen type" never held; it now fills it in.
  No corpus card had such a check before A Killer Among Us; listed
  because the behaviour changed.
- **Twentieth wave (feature-l20), delayed triggers keep the creating
  ability's amount:** `Effect::Delayed` used to give the delayed trigger
  `trigger_amount: 0`; it now passes the creating ability's amount, or,
  when the ability counts a remembered exile group (h20), that group's
  index plus one (section 4, "Merges can collide silently"). An event
  delayed trigger still takes its event's amount as it fires. A step
  delayed trigger whose effects say `that much` used to read 0 and now
  reads the creating ability's amount (Mana Sculpt relies on it through
  `Effect::FixAmount`); no other corpus card was found reading it there.
- **Twentieth wave (feature-l20), Wilt-Leaf Liege's cause:** "If a
  spell or ability an opponent controls causes you to discard this
  card" is judged by the top of the stack while a resolution is running
  (`this_way` is `Some`): a discard by a resolving spell or ability
  another player controls. A discard an opponent's static ability or
  cost causes outside a resolution would not count (no Standard card
  makes you discard that way); the replacement is not offered as a
  choice beside madness (the Liege has no madness).

- **Twenty-first wave (feature-m21), an intervening "if" on a delayed
  trigger is an effect condition.** Stolen Uniform's "When you lose
  control of that Equipment this turn, if it's attached to a creature
  you control, unattach it" compiles the "if" as an `IfCondition` in
  the delayed ability's effects (the delayed builder sets `condition:
  None`): the trigger goes on the stack when the Equipment isn't
  attached to your creature and does nothing. Same outcome; only the
  trigger is visible.
- **Twenty-first wave (feature-m21), `Duration::WhileCounter` on a
  permanent that never got the counter** (it can't have counters): the
  effect still begins and lasts until the next state-based pass ends
  it. Nothing can act in between.
- **Twenty-first wave (feature-m21), `name_unlike` outside Rooms**
  ("that doesn't have the same name as ...") still compares
  definitions; it compares names only when one side is a Room. A
  face-down or copy case is unchanged.
- **Twenty-first wave (feature-n21), "each player puts any number ...
  from hand onto the battlefield" enters player by player** (Worlds
  Within Worlds): each player's cards enter as that player finishes
  choosing, in turn order, not all together after the choices as CR
  101.4 has it (as `Effect::EachPutsFromGraveyard` does for Exhume).
  Enters triggers see them all either way; an "as enters" choice that
  reads the battlefield or a replacement counting creatures can differ.
- **Twenty-first wave (feature-n21), `Effect::ReturnToHand` and
  `Recipient::ExiledThisWay`:** it used to skip cards in exile ("put the
  cards exiled this way into their owners' hands" did nothing); it now
  takes them. Listed because the behaviour changed.
- **Twenty-first wave (feature-o21), several pending casts from one
  effect** ("You may cast that card", "You may cast any number of the
  copies") are queued in `ExileCasts::pending` and cast one after
  another, each offered because it was payable alone. One the mana left
  can't pay is now skipped (CR 707.12) instead of panicking, but the
  first payment's land choice can strand the next: Divination paid with
  a Mountain leaves Lightning Bolt unpayable though both fit the lands
  (the casts pop last-offered first and the mana solver doesn't look
  ahead).
- **Twenty-first wave (feature-p21), a behold of a chosen type**
  (`may behold 2 creature of chosen type`, Celestial Reunion) offers
  only the creature types its candidates list (`behold_types`): two
  changelings alone, or a changeling and a card of a type no other
  candidate has, pay for no offered type. The list should hold every
  creature type when a changeling is a candidate.
- **Twenty-first wave (feature-p21), `StaticCondition::UnspentMana`**
  (Ozai, the Phoenix King) keys the characteristics cache through
  `DefFlags::TOP_STATIC` / `top_key` with the pool sizes mixed in, not
  a flag of its own, so `mana_key` for mana sources also varies with
  the pools while such a static (or a top-card static) is in play.
- **Twenty-first wave (feature-p21), waterbend from an activated
  ability** is counted as the ability is announced (`activate`, like the
  loyalty and exhaust tallies), before its costs are paid; a waterbend
  paid with X = 0 still counts.
- **Twenty-first wave (feature-q21), a chosen-name search takes the
  engine's pick.** `exile up to 4 with chosen name from zones of target
  opponent` (Unmoored Ego, The Rise of Sozin) exiles the first four
  found, hand, then library, then graveyard; the player should choose
  which, and may choose fewer.
- **Twenty-first wave (feature-q21), a reflexive ability after an
  attach names the host.** `Effect::Reflexive` gives the reflexive
  ability the last permanent the resolution attached something to
  (`ThisWayLog::attached`) as its object when it created nothing. The
  two other cards with an attach before "when you do" (the Equipment
  "attach it ... When you do, equipped creature fights", Curse of the
  Werefox) don't read the object; check a future card reading `that
  creature` there.
- **Twenty-first wave (feature-r21), digs by type or color
  (`Effect::Dig::per`):** unscripted, the engine's first option is a
  card, never `Done`, so a random agent takes one card of every open
  kind (legal, but for Sanar, Innovative First-Year the most cards
  exiled). The question for a card of several types is
  `DecisionKind::ChooseOption { def }` with `Mode(i)` options indexing
  the card's open types in `CardType` order; an agent sees only
  numbers, and a decision kind naming the types would read better.

- **Star Trek wave (snapshot of 2026-12-01), a cost that changes as
  the spell leaves its zone:** a cast is offered at the cost the card
  has while still in hand, and paid at the cost it has on the stack (CR
  601.2f). Molten Monstrosity ("costs {X} less, where X is the greatest
  power among creatures you control") with an Empyrial Plate on the
  biggest creature is offered a mana short and panics in payment
  ("cast was offered only when payable"; random:312 vs random:1312,
  seed 322, debug or release). The same fault for delve from the
  graveyard is fixed (Dig Through Time under Lier). A fix costs every
  offer as if the card had left its zone, which is the priority
  listing's hot path.
- **Life a spell's costs pay and life its mana abilities pay** are
  combined in the offer for additional, alternative and warp costs
  (Bitter Triumph with Great Hall of the Biblioplex or Starting Town at
  3 life), not for a flashback cost's life or a target's life cost.
- **A permanent chosen for a cost can also pay its mana by sacrificing
  itself.** Mana is paid before the chosen permanent is sacrificed,
  returned or exiled, and the payment doesn't keep that permanent's
  sacrifice-for-mana ability out: a Treasure chosen for Disappearing
  Act's "return a permanent you control to its owner's hand" is
  sacrificed for mana and the return then finds nothing (it used to
  panic with "invalid SlotMap key used"; random:205 vs random:255, seed
  893). The cost is treated as paid. Right: such a permanent may be
  tapped for mana first, but not sacrificed for it.
- **Star Trek wave, approximations in new cards:**
  - Beam me up picks its creature with the sacrifice machinery, so a
    creature that "can't be sacrificed" can't be returned for it; the
    same holds for every `ChosenCost::Return` cost (web-slinging,
    sneak).
  - "Scotty can't be beamed up" excludes every permanent that grants
    beam me up, not only the one that gave the spell its way.
  - Salt Vampire's look at the hand is logged as a reveal.
  - Kira Nerys, Firebrand: the engine picks what the entering creature
    attacks (whatever the controller's first attacker attacks); the
    ruling lets the player choose.
  - A one-kind counter replacement under "plus one" adds one to every
    kind a permanent enters with (only doubling is limited to its
    kind; no card has a one-kind "that many plus one").
  - Dominion Saboteur enters with at most two kinds of the copied
    permanent's counters.
  - "They can't attack this turn" (Peace in Our Time) doesn't stop an
    attack on a battle.
  - Assimilate makes the card a Borg artifact creature once it is on
    the battlefield, so "enters" abilities see the plain card (Borg
    Cube, Death Is Irrelevant); it acts on one card at a time.
  - "Tap N untapped <filter> you control" costs: the engine picks the
    permanents and may tap the source itself (Worf, Honor-Bound
    Warrior). Part of the engine-picks entry above.
  - A dig's `take all ... onto battlefield` puts the cards there one at
    a time (Branching Timeline, Will Riker, First in the Field).
  - `x where <count> N or more` (The Destruction of Praxis) counts
    again as the condition is checked.
  - Warp Speed's "Lands you control enter untapped" always wins, as The
    Wandering Minstrel's does (CR 616.1 gives the player the order).
  - A spell cast from outside the game (The Holodeck) or under a
    graveyard permission and rewound for want of a legal target goes
    to the hand, and its once-a-turn use stays spent.
  - Sideboard objects are made at game setup, and only when the pool
    has The Holodeck (`CardPool::outside_play`); an effect adding a
    card to a sideboard mid-game would need to make its object.
  - An ability that applies to a player works when an effect grants it
    (Nog, Ambitious Cadet) but not when a static ability grants it; and
    after one such grant every `player_statics_of` call walks the
    battlefield (the count is never lowered).
  - A modal spell cast while another spell resolves (The Caretaker's or
    Captain Sisko's free casts) faces its dilemma as any cast does; no
    scenario covers it.
- **Star Trek wave, the scenario runner:** an `illegal` line with `mode
  N` doesn't check the mode (it reports "was legal" or "mode N is not
  available"), so a mode that can't be chosen can't be tested as a
  refusal (Captain James T. Kirk, Set Phasers to . . .). Dathon, His
  Heart Open's counter choice is `choose "N"` by the order of the
  permanent's counter list, not by kind name.

- **Wave of 2026-12-02, found by card batches and left open:**
  - `DefenderControls` holds for a source that isn't attacking while
    another creature you control attacks (the Tanglewalker fix), so
    "this gets +N/+0 as long as defending player controls ..." on a
    creature that stayed home applies during your combat.
  - Innocent Traveler // Malicious Invader: the opponent's sacrifice is
    taken with no choice to decline, so the +2/+0 branch has no
    scenario.
  - An ability placed inside its own `except { }` block no longer
    overflows the stack when it is a labeled ability (Artisan of Forms,
    fixed in the wave of 2026-12-08: the renderer prints "this
    ability"); other shapes may still recurse, with no guard in the
    compiler.
  - Scenario runner: `battlefield` setup doesn't apply "enters with
    counters"; an `illegal trigger` line can't be checked when the
    trigger has no legal target (it is removed unasked); a bare token
    with toughness 0 named in setup dies at the first state check.

- **Wave of 2026-12-06, not fixed:** a card found by discover that
  turns out not to be castable as the cast begins (its only targets
  are gone) stays in exile; it should go to its owner's hand
  (CR 701.57a). Found while fixing the Return the Favor sim panic.

- **Wave of 2026-12-08, found by the wording and feature agents and not
  fixed** (accepted cards; from the agents' notes):
  - `an opponent` as a recipient (`an opponent gains control`, `an
    opponent draws`) compiles to each opponent: right with one opponent,
    wrong in a multiplayer game, where the caster chooses one (Akroan
    Horse, Baleful Mastery, Wishclaw Talisman). Adeline, Resplendent
    Cathar's tokens likewise attack what the source attacks, else an
    opponent (`CreatedAttack`), not each its own opponent.
  - Spending {S}: snow mana floating in the pool before the spell is
    cast counts as not {S} (the pool doesn't remember its source), as
    the `{S}` cost payment already does (Tundra Fumarole).
  - A target-keyed cost increase (Sphinx of New Prahv) is counted in the
    priority offer only when every legal target of a required target
    spec is taxed; a spell whose targets are all taxed another way (an
    up-to spec) may be offered, find no payable target, and be undone.
  - Teferi, Mage of Zhalfir's "creature cards you own ... have flash" is
    the cost changer's spell grant: it covers spells its controller casts
    and owns, not a card its owner casts while another player controls
    Teferi.
  - `CastAmong` ("from among them") also takes cards the resolution
    milled (Jace's Mindseeker): a resolution that both exiles and mills
    offers both.
  - Life: `life floor N` (Worship) caps the loss computed from damage
    before the LoseLife replacements, so "loses twice that much life"
    (Bloodletter of Aclazotz) can still take a player below the floor;
    the loser's loss in an exchange of life totals
    (`Effect::ExchangeLife`, `ExchangeLifeBetween`) bypasses `lose_life`, so floors and LoseLife
    replacements don't see it ("can't change" does block it, CR
    701.12b); `drew_from_empty_library` is cleared only by `lose_instead`
    (Exquisite Archangel), so with Platinum Angel gone a long-ago empty
    draw still loses (CR 704.5b looks only at draws since the last
    check).
  - Skip-a-step statics (`PlayerStaticKind::SkipStep`: Dragon
    Appeasement, Eon Hub, Solitary Confinement, Gibbering Descent) skip
    only the turn's own beginning phase, not an additional upkeep-only
    one; a "skips their next draw step" one-shot isn't used up by a draw
    step a static already skips (CR 614.10b).
  - Kruphix, God of Horizons' "that mana becomes colorless instead"
    ignores firebending's combat mana and drops other players'
    restricted mana, as Ozai's red form does.
  - Dice advantage (Pixie Guide, Barbarian Class) emits only the kept
    roll's `RolledDie` event.
  - "Wasn't cast" (`Replaces::EntersUncast`: Containment Priest,
    Hallowed Moonlight, Mistcaller) judges the zone the card enters from:
    a card put onto the battlefield from the stack without being cast
    would be missed (none known).
  - "An opponent searched their library" (Archive Trap,
    `TurnEvent::Searched`) counts only searches made by `Effect::Search`.
  - Underworld Sentinel's "put all cards exiled with it onto the
    battlefield" returns each card under its owner's control, not the
    Sentinel's controller's (CR 110.2a); it differs only if control of
    the Sentinel changed.
  - An `unshuffled` search still shuffles in the engine (wording only)
    and the `shuffle` after it shuffles again (Peregrination, Stonehewer
    Giant, Verdant Crescendo); shuffle triggers fire on every
    `shuffle_library`, a mulligan's too (no card is on the battlefield
    then).
  - A creature that may assign its combat damage as though it weren't
    blocked (`Keyword::AssignsAsUnblocked`), blocked by a creature with
    banding: the engine asks `damage_assigner`, the banding player, for
    the whole division, so that option is theirs too. Not tested against
    the rulings.
  - Counter moves: `move 1 counter from <a> onto <b>` of any kind asks
    the kind only when the source has two or more kinds, and a move of
    `count` above 1 asks once per counter.
  - Draw replacements with effects (`Replacement::DrawEffects`: Sages of
    the Anima; Tomorrow, Azami's Familiar; Eruth, Tormented Prophet) ask
    mid-event, so a game with such a card snapshots before every action
    while any replacement exists (a cost in speed, not a wrong result).
    `GameState::chosen_links` ("the chosen creature", Zenos yae Galvus //
    Shinryu, Transcendent Rival) is never pruned and is carried in every
    cloned state.

- **Wave of 2026-12-10, found and not fixed** (accepted cards and the
  rules the build agents added; from the `New` sections of the agents'
  notes, less what w28-bugs and w28-bugs2 and later agents fixed):
  - Multiplayer: Tasigur, the Golden Fang's "an opponent" picks the next
    opponent in turn order; `defending player graveyard N or more`
    (Vantress Gargoyle) is any opponent, as `defending player poisoned`
    is. Two-player games are exact.
  - Mana and payment: payment foresees only the color with the most
    devotion for Nykthos, Shrine to Nyx and Nyx Lotus (a lower color
    only when the ability resolves outside payment); payment never
    activates Doubling Cube or Titans' Nest's graveyard ability (a
    player activates them first); a triggering spell's payment isn't
    steered toward the mana that earns Inga and Esika's or Boreal
    Outrider's bonus; mana floated before an activation counts as spent
    but not as Treasure mana or by source (`ActivationSpent`); spent-on
    riders that trigger (Hall of the Bandit Lord, Guildmages' Forum) go
    on the stack above the spell, and a spell still on the stack as the
    turn ends loses Hall's haste (`spell_grants`); Bladecoil Serpent's
    grant is N identical effects. Blood Sun doesn't stop a land's own
    entering replacements (the entering check ignores ability-removing
    statics).
  - Exile and linked cards: abilities that work from exile see only
    face-up cards; the time-counter trigger of a suspended card sees
    removals through `remove_exiled_counters` only, and the last-counter
    trigger is judged when triggers are detected; a relation to "the
    exiled card" (`SameOf::Exiled`: Strata Scythe, Semblance Anvil,
    Mourner's Shield and others) matches any card linked to the source,
    and a card links its exiles by a text test ("as the exiled card",
    "with the exiled card"); Calix, Destiny's Hand's exile until a
    second target leaves links the card to the enchantment (CR 607.2a
    would not); `ExileTop` links its cards on any definition with
    `links_exile` (only Ugin, the Ineffable has one).
  - Characteristics and copies: a token sized by `created pt` (Ritual of
    the Returned, Gemini Engine) has no copiable P/T, so a copy is 0/0;
    party in a static (Archpriest of Iona, Ravager's Mace) reads
    controllers from the object, not a layer-2 change being applied; a
    later "no maximum hand size" and Inspired Idea's reduction aren't
    ordered by timestamp; protection from a mana value (Mistmeadow
    Skulk) counts a stack spell's X as 0; Bloodbraid Marauder's and
    Molten Disaster's conditional keyword is judged once, as the spell
    is cast; `isnt legendary` (Aeve, Progenitor Ooze) makes the game
    read names from characteristics (a cost in speed).
  - Entering and replacements: "as this enters, <effects>" asks as it
    enters and doesn't commute with another enters replacement of the
    same permanent (the known ordering panic); Essence of the Wild's
    "enter as a copy" is applied in the pipeline like any other entering
    replacement, after a Clone has chosen, and Gather Specimens judges
    the printed card; Invasion of Amonkhet // Lazotep Convert's back
    face cast from a defeated Siege ignores its enters-as-a-copy
    replacement; Vorinclex, Monstrous Raider's doubling and an
    opponent's halving are applied in a fixed order (CR 616.1 lets the
    affected player choose); a search attached to a host (Runed Crown,
    untested for lack of a Rune card) attaches after the card enters.
  - Triggers and conditions: `CountersSpell` takes the top of the stack
    as the counterer; an intervening `if in graveyard` (Firemane Angel)
    isn't checked again on resolution (CR 603.4); graveyard cards with a
    static (Wonder) take printed characteristics, so a copy or "lose all
    abilities" there wouldn't reach them; Ephara, God of the Polis
    counts itself as "another creature" entering last turn; "at the
    beginning of your second main phase" triggers in every postcombat
    main phase; Phytotitan's "their next upkeep" is the card owner's,
    untested for a stolen Phytotitan; Chance for Glory's "that turn" is
    the extra turn taken first; copies "for each other creature the
    spell could target" (Zada, Hedron Grinder, Mirrorwing Dragon,
    Precursor Golem) go on the stack in battlefield order, not the
    copier's; `TurnEvent::ToGraveyard` is now logged by the graveyard's
    owner.
  - Combat: Silent Arbiter's one-attacker limit reconciles "attacks each
    combat if able" only, not block requirements (CR 509.1c); a ninjutsu
    creature is attacking before its enters event, a sneaking one after;
    trample over planeswalkers (Thrasta, Tempest's Roar) takes the
    engine's first division unscripted; convoke records (Venerated
    Loxodon) leave out creatures with mana abilities and count only
    spells with convoke of their own; epic's copy may keep a stale
    target and fizzle.
  - Rules approximations to check against the rulings: Carth the Lion's
    extra loyalty counter is put on before the rest of the cost; Squee,
    Dubious Monarch's graveyard cast counts as an escape; "you may cast
    <filter> spells from among them" judges the exiled card's
    characteristics; Inferno Trap judges a source as a creature when it
    first dealt damage; Silver Scrutiny's flash is enforced by capping X
    at instant speed, so a flash granted by another source is capped
    too; Fortify (Darksteel Garrison) is an ordinary activated ability
    and nothing else about Fortifications is modelled; `with level up`
    is judged by the ability's shape; `attached to your creature`
    outside the layers compares the host's and the attachment's
    controllers; `AttachOnly` isn't handled for Auras; `change target of
    <spell> to <recipient>` (Captured by the Consulate) takes the
    recipient's first object and no player; Agonizing Memories' "in any
    order" is the order of choice; a random discard now names its card
    (`Effect::DiscardRandom`), so corpus cards with "it" or "that card"
    after one changed meaning (no scenario failed; not swept).
  - Choices: untap limits (Stoic Angel, Dovin Baan's emblem) ask through
    the "you may" decision ("You may choose not to untap"); `any number
    ... chosen` with one candidate takes it unasked (Glorious
    Protector); `put hand on bottom of library` asks once per card;
    Elixir of Immortality's one shuffle decompiles as two sentences, and
    decompile of the new `if target opponent ...` conditions and
    Coalition Victory's is lossy (decompile is unused).
  - Tools: `model-author --prompt-only` fails outright when any card
    file in `cards/` doesn't parse; scenarios can't name a permanent a
    resolving spell just put onto the battlefield (Call of the
    Death-Dweller's choice prints `"?"`), nor a card moved into a
    library earlier in the same resolution (Spin into Myth); a `discard`
    line defaults to `cleanup` and, left unnamed, panics the engine at a
    priority decision instead of failing; a scenario starting mid-game
    has no record of earlier turn ends ("entered since your last turn
    ended", Premature Burial); `choose done` isn't asked after every
    candidate of a `tap any number ... chosen` is picked.
- **The legend rule after a face-down legend is turned face up panics.**
  Turning a face-down legendary creature face up (a special action with
  nothing on the stack) while its controller has another permanent of
  that name asks which to keep from the priority flow, which can't take
  the answer ("choice KeepLegend does not fit flow Priority"). Repro:
  Akroma, Angel of Fury on the battlefield, a second one cast face down
  and unmorphed. The same question after a cast, ninjutsu, craft, meld,
  flicker or graveyard return is handled.

## 2. Forms that pass the gate with the wrong meaning

- **Wave of 2026-12-10, found by card batch t00 and not fixed** (card
  not written; the card agent's own report, unchecked):
  - Necropotence: `delayed this: put that card into hand at beginning of
    your next end step` gates Match but the scenario shows the card is
    never put into hand (hand stays 0; no ZoneChange) for a card exiled
    face down from the top of the library; only `return the exiled card
    to hand` works, and it prints "Return the exiled card to its owner's
    hand" (not Oracle's "Put that card into your hand")

- **Wave of 2026-12-06, found by card batches and not fixed** (cards
  not written; each line is the card agent's own report, unchecked):
  - Acidic Soil: 'deal count equal land they control damage to each
    player' gates Match but scenario (A 4 lands, B 5 lands) deals 5 to
    both players: 'they' is read as the opponent, not each damaged
    player; the form meaning 'that player controls' prints 'that player
    controls' instead of 'they control'
  - Amphin Mutineer: "exile up to 1 target non-Salamander creature;
    controller of that creature creates 1 ..." gates Match but the token
    goes to the trigger's controller, not the exiled creature's
    controller; the working form "its controller creates" renders "Its
    controller" instead of "That creature's controller" (RENDER). Needs
    token 4/3 blue Salamander Warrior creature.
  - Battle Cry: 'delayed this: whenever creature blocks this turn, it
    gets +0/+1 until end of turn' gates Match but 'it' does not bind to
    the blocking creature (neither blocker nor attacker got +0/+1 in a
    scenario); 'that creature' renders differently and 'triggering it'
    is rejected (no triggering object in a delayed trigger)
  - Bison Whistle: Match gates but the independent second 'if it is
    creature card' re-checks the card already put onto the battlefield
    (Appa went battlefield then to hand); no else-if form in DSL
  - Brudiclad, Telchor Engineer: only 'copy of that created token' gated
    Match for 'becomes a copy of that token' after 'choose a token you
    control'; it refers to the just-created Myr, and a scenario (choose
    Soldier) shows no token becomes a copy of the chosen one. No form
    copies the chosen token (copy of chosen token prints 'a token you
    control')
  - Cauldron Dance: the gating form "put creature card from hand onto
    battlefield; that creature gains haste indefinitely; delayed that
    creature: sacrifice" matches, but "that creature" resolves to the
    earlier reanimated target, so the hand creature gets no haste and
    (with an empty hand) the reanimated creature is sacrificed; "that
    card" binds right but prints "It gains haste"
  - Goblin War Cry: 'target opponent chooses creature they control; each
    other creature they 1 control can't block this turn' gates Match,
    but in a scenario the chosen creature cannot block either (other
    creatures, including the chosen one, are barred): 'other' is not
    relative to the chosen creature
  - Hashaton, Scarab's Fist: gates Match with "create tapped token copy
    of that created card with exceptions" (printed form "that card"),
    but in a scenario the {2}{U} is paid and no token is created (copy
    of the just-discarded card in the graveyard); "token copy of it"
    prints "of it" and fails the same way
  - Hulk's Thunderclap: 'additional cost may behold Gamma creature' +
    'if additional cost paid, destroy target ...' gates Match, but with
    a Gamma beheld the destroy never happens (the form does not see
    behold as paying the additional cost); 'if beheld' works but renders
    "If a Gamma was beheld" not "If this spell's additional cost was
    paid". Also the conditional third target is demanded at cast (spell
    uncastable with no noncreature artifact/enchantment in play)
  - Incite Rebellion: 'for each player, deal count equal creature they
    control damage to that player and each creature that player
    controls' gates Match but deals no damage at all in a scenario (both
    players have creatures); the 'their creature' form that counts per
    player prints 'that player controls' instead of 'they control'
  - Klauth, Unrivaled Ancient: `keep mana add X mana any combination
    count where total power attacking creature only to cast spells`
    gates Match but adds no/too little mana in a scenario (two
    attackers, power 6, nothing castable); `count equal total power
    attacking creature` adds the right mana but renders "add mana in any
    combination of colors equal to the total power of attacking
    creatures" (RENDER vs "add X mana ... where X is the total power
    ...")
  - Kynaios and Tiro of Meletis: gates Match with 'each player does you
    may put land card from hand onto battlefield then each opponent who
    didn't draws 1 card', but the scenario shows an opponent with no
    land in hand never draws (who-didn't only tracks discard/sacrifice,
    not 'put a land onto the battlefield')
  - Mimic Vat: gates Match, but 'if you do, return each other card
    exiled with this' also returns the card just exiled (scenario: Bolt
    a Bears, Bears goes graveyard->exile->graveyard at once), so imprint
    never keeps a card; 'each other' is only 'the rest after a chosen
    one'
  - Pyre Zombie: 'if you do, return that card to your hand' gates Match
    but in play the card stays in the graveyard (mana paid, no return:
    'that card' has no referent in a graveyard trigger); the form that
    works prints 'return this card to your hand' not 'return it'
  - Rinoa, Angel Wing: gates Match with 'triggered do once each turn
    whenever one or more attacking creature you control die: you may
    return one of them to battlefield tapped with 1 flying counter', but
    in a scenario the trigger resolves and returns nothing (one of them
    is not wired for a dies batch)
  - Selfless Exorcist: 'exile target creature card from a graveyard;
    that target 1 bites this' gates Match, but in a scenario the exiled
    card deals no damage to the Exorcist (the bite from an exiled card
    does nothing)
  - Storm King's Thunder: 'copy that spell times x new targets' gates
    Match but X is the copied spell's X (Bolt cast with X 0: no copies),
    not Thunder's X; no form for the delayed trigger reading its
    source's X
  - Surge to Victory: 'delayed this: whenever creature you control deals
    combat damage to a player this turn, copy exiled card may cast free'
    gates Match (power pump works) but the delayed trigger resolves
    without copying or offering to cast the exiled card (copy exiled
    card / copy target 1 both do nothing in the scenario)
  - Swashbuckler Extraordinaire: 'sacrifice one or more Treasure chosen;
    when you do, up to that much target creature gains double strike'
    gates Match, but a scenario (sacrifice 2 Treasures) shows the
    reflexive trigger resolves with no targets chosen and no double
    strike (that much after a sacrifice count seems to be 0; scripted
    trigger targeting never offered)
  - The Promise of Kahless: 'return all andlist other Klingon or Warrior
    creature card from your graveyard' gates Match, but the 'other' does
    not exclude the creature sacrificed to it: the sacrificed Warrior
    itself returned to the battlefield (scenario: Skilled Battlecarver
    sacrificed, then back on battlefield)
  - Vengeful Regrowth: `create count that many [land] returned this way
    "4/2 ..."` gates Match but the scenario shows 0 tokens created after
    returning 2 lands (that many does not count lands returned to
    battlefield); `count each land returned this way` works as a count
    but renders "for each land returned this way"
  - Vronos, Masked Inquisitor: +1 "delayed up to 2 another target
    planeswalker you control: they phases out at the beginning of the
    next end step" gates Match but the delayed trigger never phases the
    planeswalkers out; forms that do phase out render "Choose up to two
    ... It phases out"
- **Wave of 2026-12-02, found by card batches and not fixed** (cards
  not written):
  - "that much" with no event amount: `sacrifice any number land chosen
    then add {C} that much` (Mana Seism) adds nothing; `remove any
    number charge counters from this: deal that much damage` (Geistflame
    Reservoir) deals 0; `deal 2 times that much damage instead` in a
    reflexive "instead" (Surtland Flinger) deals 0. Neheb, Dreadhorde
    Champion's "add {R} that much" after discarding is unchecked.
  - `for each opponent, exile up to 1 target creature that opponent
    controls and that player gains ... life` (Luminate Primordial)
    gives the life to the controller.
  - `if target 1 is with mana value at most count equal Ally you
    control` (Agadeem Occultist) is never true.
  - `return that card to your hand` in a dies trigger is
    `Recipient::CreatedObject` outside a delayed trigger: it gates and
    returns nothing (Athreos is written with `return it`).
  - "that player" outside a trigger, with no earlier target naming a
    player, falls back to the triggering player: nobody.
  - `attached to that creature` in a `delayed this:` ability means the
    source itself (Gift of Immortality is written with `delayed that
    creature:`); the compiler should refuse it.
  - `put ... counters on target 1` prints "on it" and means the first
    target (The Elderspell is written with `on it`).
  - `exile each creature you control; delayed each creature you
    control: return those cards ...` (Ghostway) returns nothing, and
    `delayed them:` likewise after an untargeted group exile: no form
    returns the cards a group exile moved.
  - `they gain haste until end of turn` right after `create N "..."`
    doesn't reach the tokens; `those tokens gains haste` prints the
    same and works. No corpus card has the first form after a create.
  - `if spent treasure` in an activated ability reads the mana spent
    to cast the permanent (Forsworn Paladin, Jetmir's Fixer).
  - `that player controls` in an attack trigger's count is the
    attacking player, not each damaged opponent (Mjölnir, Storm
    Hammer).
  Refused by the compiler since this wave: a plain `they control` count
  when a target player gains or loses life (write `they N control`).
The renderer prints the right Oracle text for these, but the compiled
card does something else. Scenarios catch them; the gate does not. Fix
by rejecting the form at compile time or by binding it correctly.

- **Found in the eighth wave and still open:**
  - `return that card to battlefield` in "Whenever a creature is put
    into your graveyard" returns nothing; `triggering card` works
    (Angelic Renewal, accepted with that form). A fix needs to know
    which of about thirty effects set the created object. The
    eighteenth wave's players branch found the cause: "that card"
    outside a delayed ability parses as `CreatedObject`, so in a
    "whenever a creature ... dies" trigger with nothing created `return
    that card ...` gates Match and does nothing (`triggering card` prints
    "that card" too); a parse error there would catch it.
  - An "If you do" after a target check (`if target 1 is ...`) reads the
    check, not an earlier optional action. No card has that order.
- **Found in the fourteenth wave:**
  - `they gain haste until end of turn` after `create N "..."` in a cast
    trigger or an activated ability prints "They gain haste until end of
    turn." but `they` is a group named before or the triggering spell
    (`TriggeringThey`), not the created tokens, so they don't gain haste.
    `those tokens gains haste` works (Ovika, Enigma Goliath), and the
    template writes it after a `create` since the fifteenth wave; no
    corpus card has `create ...; they gain`. A refusal of `they` there
    would be safer.
  - A group of `other` tokens (`group_into`) excludes every token the
    resolution created, not only the one the sentence names: "Create two
    tokens. Then exile all other tokens" would keep both. No card known.
  - `it is <types> ... and loses other card types` uses `BecomeTypes`,
    which keeps Land: a returned Dryad Arbor stays a land. No test card.
  - A trigger's object filter with a count bound ("with mana value equal
    to this creature's power") now restricts in a cast trigger only;
    other trigger kinds don't fill the bound. None known in the corpus.
  - `EffectCond::Did` means something only inside `Effect::IfAny`;
    `decompile` of an `Instead` with it, of a
    `StaticCondition::TriggerIs` from a hand-built definition, and of
    `StaticCondition::DefenderMostLife` or `ThatLostLife` (eighteenth
    wave, tallies) is `unreachable!`; decompile is unused.
- **Found in the fifteenth wave** (each card is left out unless noted; the
  sixteenth wave's bugs branch fixed two of them and did not attempt the
  rest):
  - Siege Dragon: in `whenever this attacks if defending player controls
    no Wall: it deals 2 damage to each creature without flying that
    player controls`, `that player` is the triggering player, so the
    attacker's controller's creatures take the damage; `... defending
    player controls` renders "defending player controls". Needs a "that
    player" form for the defending player in an attack trigger.
  - Sepulchral Primordial: `that player's graveyard` inside `for each
    opponent, you may put up to 1 target creature card from that
    player's graveyard onto battlefield` is the controller's own
    graveyard.
  - Marsh Casualties: `if kicked, those creatures gets -2/-2 until end of
    turn instead` after `each creature target player controls gets
    -1/-1` binds nothing. `each creature that player 1 controls` works
    but prints "creatures that player controls".
  - Ib Halfheart, Goblin Tactician: in `sacrifice it; if you do, it
    deals 4 damage to each creature blocking it` the sacrificed creature
    has no blockers left; it needs the blockers as they last were.
  - Hostile Hostel // Creeping Inn: a chosen graveyard exile (`you may
    exile 1 creature card from your graveyard chosen`) is not linked to
    the source, so "exiled with this creature" counts nothing.
  - Psychic Intrusion (`exiling nonland card from graveyard or hand; may
    cast that card remains spend any color`) and Kheru Spellsnatcher
    (`counter target spell to exile; may cast that card remains free`):
    no permission to cast the exiled card is granted. Psychic Intrusion
    works with the `split` form.
  - Sanctum Guardian: `this turn, replace damage from chosen source to
    any target: prevent next time` gives the ability a real target;
    without `to any target` it renders "would deal damage this turn".
  - Fear, Fire, Foes!: `each other creature with same controller` after
    `deal X damage to target creature and deal 1 damage to` is not bound
    to the first target's controller, so the caster's creatures are
    damaged too; `controller of target 1 controls` prints "that player
    controls".
  - Vengeful Strangler // Strangling Grasp: in `controller of enchanted
    sacrifices 1 nonland permanent of their choice then that player loses
    1 life`, `that player` is the Aura's controller. `then controller of
    enchanted loses 1 life` renders "then loses 1 life".
  - Cyclical Evolution: `exile this; put 3 time counters on this` in a
    spell puts no counters on the exiled card (`this` doesn't follow the
    card into exile), so it is never suspended. It prints as two
    sentences and gates Mismatch; a rendering joining them would make
    it a wrong-meaning form. It needs an "exile this with N time
    counters" effect (Arc Blade and Reality Strobe, section 3).
  - Silence the Believers: `all Aura attached to target 1` after `any
    number of target creature` prints "and all Auras attached to them"
    but takes only the first target's Auras. The template doesn't write
    it.
- **Found in the sixteenth wave** (each card is left out unless noted):
  - Frost Titan: in a becomes-targeted trigger, `counter that spell
    unless its controller pays {2}` binds the spell only in the `first
    time each turn` form and otherwise prints "counter that creature";
    `it` after "tap target permanent" in the trigger would be the
    triggering object.
  - Dragon Turtle: `they` after `tap this and up to 1 target creature an
    opponent controls` binds neither, so both untap normally; `this and
    target 1 doesn't untap next untap steps` prints "It and it don't
    untap".
  - Synchronized Strike: `target 1 each get +2/+2` after `untap 0 to 2
    target creature` pumps nothing.
  - Join Forces (in, written another way): `they gets +2/+2` after
    `untap up to two target creatures` in a spell is the triggering
    player (`TriggeringThey`), not the targets; `targets 1 to 2 gets`
    works and prints "They each get".
  - Witherscale Wurm (in, written another way): `it` after `whenever
    this deals damage to an opponent:` is not the source, so "remove all
    -1/-1 counters from it" removed nothing; `from this`, also printed
    "from it", works. `whenever this deals combat damage to a player:
    ... from it` works (Ammit Eternal).
  - Avacyn's Collar: `whenever equipped creature dies if this is Human`
    tests the Equipment and prints "if it's a Human"; there is no "if
    the dying equipped creature was a <type>" condition.
  - Golden-Tail Trainer: `spells Aura or Equipment you cast cost {X}
    less count where power` discounts nothing; `{1} less count where
    power` works but prints "for each power". Since 66276a94e the
    `{X}` spelling with a count parses as the `{1}` one, so it reduces;
    whether it still prints right was not checked.
  - Dragonspark Reactor (in, written another way): `deal that much
    damage` in an activated ability or a spell reads the absent
    triggering event's amount (`Num::ThatMuch`) and deals 0; the card
    repeats the count.
  - Grave Betrayal: `that creature is black Zombie in addition` after a
    delayed return is applied as the trigger resolves, to the card in
    the graveyard; `delayed it: at beginning of the next end step,
    return it ... and it is black Zombie in addition` works but prints
    the sentences in another order.
  - Nahiri's Resolve: a chosen exiled group (`exile any number ...
    chosen`) isn't `those cards` in a delayed trigger, so nothing
    returns; no form binds a chosen group.
  - Molten Firebird (held at integration): the only form that gates
    Match puts "you skip your next draw step" inside the delayed return,
    so the skip is set at the end step, not as the dies trigger
    resolves.
  - Duskmantle Seer: in `each player reveals top card, loses count equal
    mana value of that card life then puts it into hand`, "that card"
    and "it" are the last revealed card for every player.
  - Heartless Hidetsugu: `for each player, deal count equal half down
    life damage to that player` reads the controller's life total and
    prints "half your life total".
  - Necrotic Plague: `its controller chooses target creature one of
    their opponents controls` gates as a target the Aura's controller
    chooses; the dying creature's controller should.
  - Walk the Aeons (`buyback sacrifice 3 Island` sacrificed one Island)
    and Riders of Gavony (`protection from creature of chosen type`
    granted nothing) gated Match with the wrong meaning; the bugs branch
    now refuses both forms (`buyback sacrifice land`, one permanent, and
    `protection from Bear`, a fixed type, work), so they are missing
    features now.
- **Template-author cards written before the first wave's catch-up**
  may read "it" as the source where the text means another object. Not
  audited.

- **Seventeenth wave, forms the batches found and avoided** (each works
  written the other way): `create ...; they gain first strike`
  (use `those tokens`, Mardu Charm), `delayed this: return that card`
  on a dies trigger (use `delayed triggering it`, Liesa, Forgotten
  Archangel), `delayed it: sacrifice it` after a put (use `delayed that
  card`, Incandescent Soulstoke).

- **Eighteenth wave, Saw: `other than that creature` in an untargeted
  choice excludes nothing.** `SameRef::NotTriggering` is judged only for
  targets (`GameState::trigger_rel_ok`); in `you may sacrifice 1
  permanent other than that creature chosen` (`Effect::ChooseAct`) and
  in `SacrificeChosen` the triggering creature can be chosen. Saw is
  written with `other than enchanted`, which `ChooseAct` now honours;
  any card using `other than that creature .* chosen` in `cards/` means
  the wrong thing (not swept).
- **Eighteenth wave, a filter's count bound outside `chosen_filter`.**
  The counts branch fixed `Effect::IfCard` ("if it is with mana value at
  most count ..." was always true) and `choose_copy_on_entering` (a
  clone's bound offered every creature), and the transform branch fixed
  choose-group candidates; other places that match an `ObjFilter` with
  `status.bound` outside `chosen_filter`, such as static conditions
  (`StaticCond::YouControl`), still ignore the bound. Worth a sweep.
- **Eighteenth wave, a trailing `if target N is ...` covers the whole
  sentence**, so `mill 2 cards then destroy target 1 if target 1 is ...`
  checks before the mill and skips the mill when the check fails. The
  counts branch added `if target N last is` (the last clause only); an
  accepted card written the first way with a `then` before the checked
  clause may mean the wrong thing (not swept).
- **Eighteenth wave, Cut Propulsion: `bites twice itself`** prints
  "deals twice that much damage to itself" wherever it is written; it is
  twice its power, which is "twice that much" only right after the
  `bites itself` it replaces. Outside an "instead" the wording would be
  wrong.
- **Eighteenth wave, `those players control`:** `ThatPlayer::Targets` is
  honoured by `CountExpr::Permanents` only; a group (`each creature
  those players control`) would match every player's creatures
  (`that_player_in` returns no restriction). No card known.
- **Eighteenth wave, `CountExpr::BatchPower`** ("the total power of
  those creatures") is read only as a token's `sized` amount (it
  compiles to the trigger's amount, the `LeavesBatch { power }` sum);
  elsewhere it would read the triggering object's power, which a batch
  has none of.
- **Eighteenth wave, Rise of the Deathbringer: `count ... drawn this
  way`** counts every card the resolution put from a library into a
  hand, a searched or returned card too (`ThisWay::Drawn` is a zone
  pair, not a draw event). Rise of the Deathbringer only draws.
- **Eighteenth wave, Miasma Demon: after `you may discard any number
  cards chosen`, the ability's `that much` becomes the number
  discarded**, so a trigger with its own amount ("whenever you gain
  life, you may discard any number of cards ...") would lose it after
  the discard. No card known.
- **Eighteenth wave, `topped this way`** records only what a scry or
  surveil left on top; a "put it back on top" by another effect isn't
  counted.
- **Nineteenth wave (feature-c19), `put that card from graveyard into
  hand`** (Enlightened Confidant; kept at merge as
  `PutMilledThatCardToHand`, with no filter) takes any card the
  resolution milled or surveilled into the graveyard: right only after a
  `surveil 1` guarded by the `if you graveyarded ... this way` check
  (one card at most).
- **Nineteenth wave (feature-d19), `they N control`** (Cloak and Dagger,
  Entwined) is wording only on the AST (`Filter::they_control` with
  `that_player`); `decompile` doesn't set `they_control`, so a
  decompiled card prints "that player controls". The gate renders from
  the parsed card, so it doesn't see this.
- **Nineteenth wave (feature-e19), Summon: Fenrir:** "the creature with
  the greatest power or tied for the greatest power" is compiled as "a
  creature you control with the greatest power of all" (`greatest_all`),
  the same meaning in another form.

- **Twentieth wave (feature-i20), "they own" read as "an opponent
  owns".** Binding Negotiation's "put a face-up exiled card they own
  into their graveyard" compiles to `ChooseAct::ExileFaceUpToGraveyard`
  with the filter's `who` Opponents, not the target opponent: the same
  in a two-player game, wrong with more opponents.
- **Twentieth wave (feature-i20), a nested "repeat this process".**
  `Effect::RepeatProcessWhile` wraps everything before the sentence
  whose condition holds `repeat this process`; with a condition inside
  a condition (`if A, if B, repeat this process`) the outer condition's
  list would become the process. No card known.
- **Twentieth wave (feature-l20), decompile:** `Effect::FixAmount` and
  the secret-choice flag decompile lossily (the delayed ability with
  `that much`; `choose ... for this`); decompile is not used on the
  corpus.
- **Twenty-first wave (feature-m21), "that creature" in
  `YouControlGreaterMv`:** `you control greater mana value than that
  target N <filter>` always prints "than that creature", whatever the
  target's noun. Right for Evil's Thrall, the only card using it.
- **Twenty-first wave (feature-q21), the outer group index leaks into a
  reflexive ability when the group is last.** With the enclosing
  ability's variable group as its last target (no remap), `self.many`
  still holds the enclosing index while the reflexive's sentences
  compile, so a reflexive `target N` equal to it compiles as "the group
  to the end of the list" of the reflexive's own targets. Harmless with
  one reflexive target; no card known.

- **Star Trek wave (trk-modes):** `tap target creature and put 1 stun
  counter on it` in a spell's mode gates Match ("Tap target creature and
  put a stun counter on it.") and puts no counter on the target (`it`
  is not the target there); `... on target 1` works (Set Phasers to
  . . . is written that way). Not checked outside a mode.
- **Star Trek wave, wording keyed on the shape of the text (render
  only):** Kai Winn's "casts ... or activates ..." joins any
  `Trigger::Either` of the two opponent triggers; Brazen Bluff's "That
  player" is any `ThatControllerOf` a "spell an opponent controls";
  Vulcan Mind-Meld's passage is any pair of face-down `ExilePlayable`
  sentences. `count that many land sacrificed this way` (Genesis
  Device) counts cost sacrifices too; its `land` filter is what keeps
  the Device itself out.

- **Wave of 2026-12-08, forms that gate and mean something else** (from
  the wording and feature agents' notes; the cards named were written
  another way or left out):
  - `permanent` before `spell` is filler: `white permanent spell` means
    any white spell. `format` writes `permanent` as the noun of any
    filter with no card type (`green spell` round-trips as `green
    permanent spell`), so giving the word its meaning needs `format` to
    drop that filler first (tried and reverted by w27-bugs). A permanent
    spell is written `noninstant nonsorcery ... permanent spell` (the
    Defilers). Likewise `search legendary permanent card` finds any
    legendary card (Sisay, Weatherlight Captain is written `legendary
    noninstant nonsorcery card`).
  - A bare `X` in a spell with no {X} and no X cost reads 0: "deals X
    damage ... and you gain X life, where X is ..." gates with the X
    doing nothing (Profane Prayers, Feast of Flesh and Lantern Flare are
    written with the count twice). No compiler check (X has many
    sources: faces, additional costs, "X is" riders); the corpus isn't
    audited.
  - `that much` in an activated ability without an amount reads 0,
    except after "remove all <kind> counters" (Ashling the Pilgrim's
    form, fixed); the parser refuses it only in triggers without one.
  - Kicks: `times kicked` reads multikicker kicks only, so a plain
    kicker counts 0 (`times that spell kicked` takes the larger);
    `kicked first`, `kicked second` and `kicked twice` compile on a card
    with one kicker and are never true (`static_cond` can't return an
    error). No corpus card.
  - Mana spent: `no mana spent it` (`ThatNoneSpent`) outside a cast
    trigger is always false and not refused, and reads the source, not
    a target spell (Nix can't be written); "spent to cast it" in an
    activated ability (`StaticCond::ManaSpent`) reads the source's cast,
    not the mana paid to activate (Forsworn Paladin, Jetmir's Fixer).
  - Back-references that name nothing or the wrong object, each with a
    working form: `they` after `create` in a spell
    (`Recipient::TriggeringThey`; `those tokens gain` works, Eiganjo
    Uprising); `it` after an untargeted graveyard put in a spell (`it
    gains haste`; `that token` works); `it` after `gain control of
    target creature` in a spell is the spell (`target 1 gains haste`
    works, Grab the Reins); `that creature` in a trigger whose
    triggering object isn't the creature meant (`choose target creature
    that player controls; that player sacrifices that creature` in a
    combat damage trigger; `that target 1` works, Ashling, the
    Extinguisher); `that card` inside `if that land is ..., ...` after a
    graveyard-card target is the triggering land (`that target 1` works;
    Emeria Shepherd left out); `that player may search` in an activated
    ability after a target that isn't "an opponent controls" (no one
    searches; `controller of that target 1 may search` works, Arcum
    Dagsson); `put that card onto battlefield` in a `whenever permanent
    an opponent controls is put into a graveyard` trigger (`put
    triggering card` works, Prince of Thralls); `transform it` after
    `exile target creature; then if 3 cards exiled with this, ...` is
    the exiled target (`transform this` works; Profane Procession not
    written). The compiler should refuse the first form of each.
  - `this gains ability { ... } indefinitely` in a `when you cast this`
    trigger gives the spell the ability; the permanent it becomes
    doesn't have it (Thief of Existence not written).
  - `<each player> gains control of <group>` without `they own` gives
    every object to the first player (`GiveControl` takes one player).
    No card.
  - `owner of target spell or red or green permanent` means any spell,
    or a red or green permanent (Aether Gust's closest form; not
    written).
  - An optional exile in a trigger is linked for "the exiled card" only
    under `you may` (`link_exile`); under `if you do` or a condition it
    isn't, so the return gets nothing. `exile top 1 card of each player;
    if it is ...` doesn't read the exiled cards (the `target player`
    form does, Scrib Nibblers).
  - Hofri Ghostforge: "the exiled card" in the granted leaves trigger
    of a token copy's `except` block isn't linked to the card the
    creating ability exiled (the copy dies, the card stays in exile).
  - `<return ...> with N additional counters if <condition>` makes the
    whole return conditional (Vigor Mortis and Necromantic Summons are
    written with an `instead` sentence). The render rule for that
    sentence ("that creature enters with ...") checks only its own
    shape, not that the sentence before returned the same target.
  - `you own` in a trigger's filter is honoured for returned, dies and
    leaves triggers; enters and other trigger kinds ignore it. `you
    control N unowned permanent` in a static ability isn't judged by
    owner in the layers' count. No card uses either.
  - `count each <filter> sharing type with it` reads the triggering
    creature in a trigger, else the source (only Shared Animosity uses
    it); a sized token whose definition is 0/N keeps toughness N, right
    for X/1 tokens and wrong for an X/X token defined 0/N (none:
    all are 0/0, or Ghalta and Mavren's 3/3); `dealt damage by enchanted
    this turn` is read only by replacement effects (Kumano's Blessing).
  - Sage's Reverie's form (`static enchanted: +1/+1 count each thatare
    Aura you control attached to creature`) overflows the stack in
    release: the count reads the host's characteristics while the layers
    compute them.
  - Render only: `destroy each ... without fate counter, then ...` (a
    comma before `then`) prints "Destroy all ... on them" (without the
    comma it prints ", then"); restriction keywords in a mixed keyword
    grant go through `restriction_phrase`, which returns "" for some
    (lure is fixed, the rest not audited).
  - Lotus Ring's granted "Sacrifice this artifact" is written
    `sacrifice this`, so an equipped creature that is not an artifact
    (Grizzly Bears) sacrifices itself for three mana; by Oracle that
    cost cannot be paid unless the creature is an artifact. Found by
    the sweep-fault agent; not fixed.

- **Wave of 2026-12-10, forms that gate and mean something else** (from
  the agents' notes, less what w28-bugs, w28-bugs2 and later agents
  fixed or made the compiler refuse; the cards named were written
  another way or left out):
  - "This way" and "the exiled/revealed card" in a reflexive ability
    that resolves later read nothing: `count where ... revealed this
    way` is 0 (Invasion of Tarkir // Defiant Thundermaw), the exiled
    card's mana value is 0 (Cemetery Desecrator), and "the revealed
    card" after `reveals top card` reads a reveal cost's card (Cerebral
    Eruption); a bound in a reflexive or cost-X target ("mana value of
    the discarded card", Argentum Masticore; "power of amassed Army",
    Grishnákh, Brash Instigator; "less than X" from a sacrifice cost,
    Scrap Welder) is 0. Any accepted card reading "this way" in a
    reflexive ability should be checked.
  - Back-references that name nothing or the wrong object: `return that
    card ...` in `whenever equipped creature dies` returns nothing
    (`return triggering card` works; Oathkeeper, Takeno's Daisho);
    `counter that creature` in a filtered `becomes targeted by opponent`
    trigger has no spell (Diffusion Sliver); "that created token" in a
    reflexive ability after a return is the returned card (`ctx.created`
    overwritten; Ratonhnhaké꞉ton); `exile it` after `if the discarded
    card was ...` exiles the source (`exile it from graveyard` is the
    form, Leonardo da Vinci; accepted cards not swept);
    `Recipient::TriggerSpellCreatures` keeps creature targets only
    (Vesuvan Duplimancy's "artifact or creature"); `becomes a copy of
    that target 1` after the target was returned to hand copies nothing
    (it should use last known information, CR 707.4; Absorb Identity).
  - Players: `target player owns` (`that_owns`, Hurkyl's Recall) is
    judged in an effect's group and a count only; other readers
    (greatest-power counts, chosen acts) compare controllers.
  - Filters: `with disturb` in `Spirit or creature with disturb or
    enchantment` seems to bind to the whole union (Thraben Exorcism); a
    status quality on an `or` alternative of a library card ("land or
    double-faced card", Overgrown Pest) isn't judged; `exiled with this
    has same` inside a granted `ability { }` compiles to the unrelated
    `ExiledWithShareType`; an `otherwise` after an `if ... revealed this
    way` check isn't the negated check.
  - Effects that gate and do nothing: `spell { choose one { ... } then
    return ... chosen }` skips the chosen mode and computes the return's
    options first (Blood on the Snow); `replace you draw ...: effects {
    draw 2 ... }` applies to its own draws and overflows the stack (CR
    614.5; Blood Scrivener); a granted `when this dies or is put into
    exile from battlefield: return it to hand` returns nothing from
    exile (Ashnod's Intervention); a Saga chapter's `exile 1 creature
    ... target opponent controls chosen` is removed for want of a target
    (Fall of the Impostor); `put 1 +1/+1 counter on 1 chosen creature
    ...` inside a nested effect list may compile without its choice
    (refused in `cumulative upkeep:`, not elsewhere); still open from
    w28-bugs's notes: Hofri Ghostforge, Thief of Existence (section 2,
    2026-12-08), Mindclaw Shaman's cast from a revealed hand, Nightshade
    Assassin's "reveal X", Selective Snare's type chosen on resolution
    rather than on cast, Thunderblade Charge's `cast free it` from the
    graveyard.
  - Wording only: `put exiled card into your hand` (Ugin, the Ineffable)
    puts it into its owner's hand; Hum of the Radix's wording is made
    from the plural cost-change text, and Distant Memories' from two
    narrow `have you` rules, so other bodies may print oddly; Plague
    Boiler's "or remove a plague counter from it" is chosen by counter
    kind in the `OneOf` renderer.
  - Simplifications the agents were unsure of, which change meaning in
    some games: mutate leaves out a merged permanent's components
    becoming separate permanents when an effect finds it after it
    leaves, the owner ordering its cards in a library or graveyard,
    face-down and flip or double-faced components, a token component's
    kind, a copy of a mutating spell (untested), and a token copy's
    enters triggers from under the top card (CR 730.2-730.3); a Clone a
    mutating spell goes over becomes the spell's card, its copy effect
    gone (CR 730.2c keeps it); spend-only-from spells (Imperiosaur, Myr
    Superion, Security Rhox) can't use mana already in the pool, even
    from a matching source, nor mana abilities payment can't plan; "the
    next time ... enter this turn" (Storyweave, Mystic Reflection) is
    used up at the next priority, so two enters events in one resolution
    both get it; Gideon, Champion of Justice's base P/T is fixed as the
    ability resolves; engine picks made for the player: Elspeth Conquers
    Death puts a +1/+1 counter on a creature planeswalker without asking
    which, and a chosen act with one candidate takes it (section 1).

## 3. Missing features, by cards reported

From the third wave's card batches (Standard). Counts are cards that
named the feature; a card may need more than one.

- **Wording near-misses, about 50 cards.** The DSL expresses the card
  and the renderer is a few words off. Listed with the differing words
  in the batch reports (`RENDER:` lines).
- **Targets only a bargained spell has** (Brave the Wilds: "If this
  spell was bargained, target land you control becomes ..."): the target
  is required unbargained too (kicker targets are handled; bargain isn't).
- **Durations still missing** (the sentence forms are in): a delayed
  trigger lasting "until your next turn" (Garruk, Jace Architect of
  Thought, Vraska the Unseen), "becomes a copy of ... until your next
  turn", cost changes and "can't cast" rules until your next turn,
  "for as long as it has a flood counter on it", "for as long as this
  Equipment remains attached to it".
- **Free casts still missing** (`cast free` from the hand or a target
  card is in): cards exiled by the effect or "with this" (Ugin's -11,
  Maralen, Collector's Cage's hideaway),
  "equal to" or "lesser" mana-value bounds (Brain in a Jar, Press the
  Enemy), and "once each turn" permissions (Zaffai, One with the
  Multiverse).
- **Graveyard keyword grants still missing** (`gains harmonize` and the
  spells-you-cast grants are in): static grants to graveyard cards
  (Iroh's flashback, Green Goblin's mayhem) and embalm until end of turn
  (Cursecloth Wrappings).
- **Tapped and attacking, what is left:** "It enters tapped and
  attacking that player" as its own sentence (Shark Shredder), a card
  with mana value X or less (Kinscaer Sentry), token copies tapped and
  attacking (Grub, Sauron), one token per opponent attacking that player
  (Adeline), "that many" attacking tokens (Basri Ket).
- **Triggers, what is left:** "a loyalty ability
  of a Chandra planeswalker" (a source filter on `activates`); "whenever
  you attack with one or more creatures, ... that many" (the attackers'
  number); "If you gaining life (drawing a card, ...) causes a triggered
  ability to trigger" (other `TriggerCause`s); "whenever you
  give a gift" (a permanent's gift is given by its own enters trigger);
  "whenever you discover" and "discover again for the same value".
- **Counts:** a count per player ("Each player loses 1 life for each
  creature they control", Stronghold Discipline: `they control` there is
  an error, since it compiled to "an opponent controls"); counters of
  every kind on the triggering object or a target ("counters on it" in a
  trigger); total power or toughness in a static ability; cards in
  exile and graveyard together (Huskburster Swarm); the difference
  between power and toughness (Doran); "add X mana of any one color"
  with a count (Mona Lisa, Accomplished Alchemist).
- **Conditions:** a target check joined by "or if" ("if that creature's
  power is 2 or less or if you control another Lizard", Reptilian
  Recruiter; "If you do or if you control another Dinosaur", Armored
  Kincaller); "it had no counters on it" (any kind, Unstoppable
  Slasher).
- **Costs:** a mana ability with exert, "discard your hand", or another
  cost automatic payment doesn't use (Diamond Lion; Oasis Ritualist is
  in, its exert ability activated by hand before the spell is cast).
- **Replacement effects:** doubling counters of any kind (Doubling
  Season, Vorinclex, Loading Zone: loyalty paid as a cost isn't put by
  an effect, and a planeswalker's entering loyalty is added outside the
  replacement pipeline); "that much damage plus N" from a filter the
  renderer can't name as a source ("a red or artifact source", "a
  Lizard, Mouse, Otter, or Raccoon you control": `replace damage from a
  Lizard, ...` doesn't parse the list); "that much damage minus 1" from a
  spell (Benevolent Unicorn: no "a spell" damage source); "except the
  first one you draw in each of your draw steps"
  (Bard, King of Dale); "an additional Food token" (Peregrin Took);
  replacing a token with another (Divine Visitation). Progenitus needs
  protection from everything.
- **Targets:** one target per opponent ("for each opponent, ... target
  ... that player controls": Lich's Relic, the Primordials); targets with
  a total mana value; "up to X targets" in a reflexive trigger; mixed
  battlefield and graveyard targets; targets that share a card type or
  compare with another target (Shifting Loyalties, Puca's Mischief,
  Daring Thief); a filter with three alternatives ("attacking,
  blocking, or tapped creature", Sonar Strike; a parse error now).
- **Other effects:** return all land cards from your graveyard to the
  battlefield tapped; put a card from among milled cards onto the
  battlefield; pile splitting (Fact or Fiction); choose a card name / a
  number / odd or even; win-the-game effects with a condition; "must be
  blocked"; "unless they sacrifice another ..." (Torment of Venom).
- **Most often named in the fourth wave** (299 unsupported of 400):
  wording near-misses (about 45); legendary named tokens ("create Mowu,
  a legendary ... token"); "transforms into" triggers; token-creation
  replacement; trigger doubling ("triggers an additional time"); cards
  exiled and linked to their source for later casting; giving control
  of a permanent to an opponent; "cards you own in exile"; a choice
  among three keywords or counter kinds printed with commas; void;
  tiered; "X is your speed"; non-mana kicker; teamwork "choose both
  instead".
- **Most often named in the fifth wave** (363 unsupported or failed of
  480; nearly every card names a different gap): wording near-misses
  (about 60); a ward cost that is collect evidence (Axebane Ferox) or
  another act besides mana, life, a discard, or one sacrifice; a kicker cost that isn't mana (four cards); "assigns
  combat damage equal to its toughness" (five); "Otherwise" after a
  conditional static (four); "Choose target X and target Y" as one
  sentence with "those creatures fight each other" (four); "enchant player" Curses; "exile this, then return
  it to the battlefield transformed"; a combined subject ("you and other Heroes you control have
  hexproof"); "flash if you pay {2} more"; copying a card and casting
  the copy; choose a number, a card name, odd or even; piles.
- **Most often named in the sixth wave** (356 unsupported or failed of
  480): wording near-misses (about 55); "exile this, then return it to
  the battlefield transformed" and other returns transformed (eight
  cards); "a spell that's both white and black" (the four Mimics);
  "Enchanted land is a 6/4 creature. It's still a land." (four); "Any
  player may activate this ability" (three); "Remove X ki counters" as
  a cost (three); reveal cards until N of a kind (three); counter kinds
  impostor, bait, growth, fire, dread, invasion, devotion; ward with an
  alternative ("or pay {2}") or mana plus life; "only one recipient
  returns to the battlefield" (Sandman, Push // Pull); base power alone
  or base toughness alone (Withercrown, Maha); "would die" replaced by
  the top or bottom of the library; reveal X cards from a hand and
  choose one to discard (Thieving Sprite, Mire's Toll).
- **Left by the sixth wave's counts branch:** "half their library", "half the cards in their hand", "half the
  permanents they control" (no count of a player's library; Cut Your
  Losses, Curse of the Cabal, Lord Xander); "deals twice that much damage
  instead" (Chocobo Kick) and "it deals 3 damage to another target"
  (Magma Burst) after kicker, wording only; "Then if it has no oil
  counters on it" (Evolved Spinoderm, which the `otherwise` form
  otherwise covers).
- **Most often named in the eighth wave** (194 unsupported or failed of
  253 Pauper cards, and the eight branches' notes; the full lists are in
  the wave's reports; the ninth wave built the combat durations, "any
  player may", "becomes blocked", attack and block taxes, non-targeting
  "choose a creature you control", "pay any amount of {E}", the storage
  lands, variable target counts, partial hand reveals, counted
  searches, opening-hand reveals, changing a target, and "target spell,
  activated ability, or triggered ability"): wording near-misses (about 45: "your team
  controls", "defending player may pay", "that player or that
  planeswalker's controller", "you may have enchanted creature fight",
  "gains flying and toxic 1", trailing "also ... if" clauses, "Choose
  target creature. You gain life equal to its power" for one sentence);
  "until end of combat" and "this combat" durations (five cards); an
  effect that makes an attacker blocked, and "cast only during the
  declare blockers step" (five); "any player may pay / sacrifice / have
  it deal damage to them" (six); a granted ability that sacrifices the
  granting Equipment (Blazing Torch, Ninja's Kunai, Deconstruction
  Hammer); non-targeting "choose a creature you control" as a recipient
  (five); a payment window before a future step (Quenchable Fire, Nafs
  Asp, Sabertooth Cobra); "pay any amount of {E}"; attack or block taxes
  on an enchanted creature (Brainwash, Oppressive Rays, Cowed by
  Wisdom); a mana ability whose cost has X or a counter removal (the
  storage lands, Petalmane Baku); a conditional "this spell can't be
  countered" (four); variable target counts ("up to X target creatures",
  "with total mana value 4 or less"); partial hand reveals; older
  multi-sentence search splits; the Flagbearer targeting rule; "that
  spell's controller" as a recipient; changing a spell's target; "pay {0} for
  the first equip or exile cast each turn"; "if a Rat is attacking";
  opening-hand reveals; searches for up to X cards; two static abilities
  on one Oracle line; setting a life total; Phyrexian-hybrid activation
  costs; "target spell, activated ability, or triggered ability";
  total-mana-value target groups.
- **Most often named in the ninth wave** (338 unsupported of 360
  Standard cards retried; the full lists are in the reports): one-off
  conditions and counts ("half their library", "if X is 10 or more",
  "the number of times you descended", a spell's number of colors,
  "three different kinds of counters", "cards put into exile this
  turn"); bare "if you cast it" on a permanent other than the source;
  temporary or static permissions to cast or play (Omniscience, free
  casts from exile with a mana-value cap, "look at the top card any
  time", flashback or warp granted to cards in a hand or graveyard);
  face-down exile with "look at and play"; static grants of other
  cards' activated abilities; ward costs other than mana and life
  (sacrifice, poison, life equal to power, collect evidence); cost
  reductions by a power or other count on one spell; piles; "choose a
  number", "choose a card name" as a spell effect; plural and personal
  pronouns for legends ("him", "she", "they"); searches for several
  differently-filtered cards or "with different names"; controlling
  another player's turn; "can't be sacrificed"; a payment window before
  a future step; "target opponent chooses a creature they control";
  "two target creatures controlled by the same player"; the Flagbearer
  rule.
- **Left by the twelfth wave's branches** (the eleventh's list is
  built; each of these is named by several cards): "as this enters, exile
  cards" with a copy of them (The Mimeoplasm, Dermotaxi) and imprint
  forms (Mimic Vat, Soul Foundry, Prototype Portal); "If damage is
  prevented this way, <source> deals that much damage to ..." and "that
  source's controller" (Deflecting Palm, Vengeful Archon, Refraction
  Trap, about nine cards); "becomes a Treasure artifact and loses all other card
  types and abilities" (Vraska, Kitesail Larcenist); "you win the
  game" on an empty library (Jace, Wielder of Mysteries); "Skip your
  draw step"; a cost filter and trigger for "spells you cast but don't
  own" (Gonti, Canny Acquisitor); gaining the activated abilities
  of opponents' permanents (Drana and Linvala, Sharkey); a cost change
  by a count for a player static (Agatha of the Vile Cauldron,
  Dragonkin Berserker); "the first activated ability you activate each
  turn"; "Only you may activate this ability"; choosing one card among
  those exiled with a permanent (Bane Alley Broker, Lazav, Wearer of
  Faces); "all other cards exiled with this"; a delayed ability with
  targets of its own (Fatal Fissure) and one naming its granter; a
  trigger on a time counter removed in exile; a free cast from the top
  of the library and a filter on lands played from it; per-player
  splits into three piles (Whims of the Fates); exactly one target per
  player (Vaevictis Asmadi); companion (Zirda); "assign combat damage
  as though it weren't blocked"; the amount of life gained in a
  "whenever you gain life" trigger; "Equipped creatures you control".
- **Left by the fourteenth wave's branches** (merged from the thirteenth
  and fourteenth waves' notes, less the cards now in the corpus; each
  card is listed once, under the form that blocks it):
  - Triggers: "when you next activate
    an exhaust ability", copying it, and "Spend this mana only to
    activate abilities" (Pit Automaton); filtered reflexive
    triggers of other verbs: "When you put one or more Equipment onto the
    battlefield this way", attaching one to a Samurai (Gilgamesh,
    Master-at-Arms),
    "When you exile a nonland card this way" (Hidetsugu, Devouring
    Chaos); "deals damage to one or more creatures" (Briarbridge Patrol,
    whose condition is in); "At the beginning of enchanted player's
    first upkeep each turn" (Paradox Haze) and "each of enchanted
    player's postcombat main phases" (Shadow of the Second Sun: the
    engine has the extra phase, no DSL form); a delayed trigger at "that
    turn's end step" for an extra turn (Chance for Glory, Alchemist's
    Gambit); a single-card event: Tomik (attackers counted at you and
    your planeswalkers).
  - Counts: a group's total power (The Skullspore Nexus, also "double
    target creature's power"); the
    difference between two chosen creatures' powers (Spry and Mighty);
    base power as a characteristic (Sovereign Okinec Ahau; Kutzil,
    Malamet Exemplar); the sacrificed object's mana value
    (Repurposing Bay, Sidisi); the enchanted creature's last-known power
    in a dies trigger (Avatar Destiny, also "put up to one creature card
    milled this way onto the battlefield"); blue symbols in the
    triggering spell's cost (Namor the Sub-Mariner); the web-slinging
    cost's returned creature (Scarlet Spider, Ben Reilly).
  - Conditions: "if its controller has three or more poison counters"
    of a target's controller (Anoint with Affliction, Bring the Ending);
    a trailing "or if {G}{W} was spent to cast this spell" (Mythos of
    Nethroi: `either` has only the leading form); "Then if it has no oil
    counters on it" (Archfiend of the Dross: renders "there are no oil
    counters on this creature"); a condition on the created token
    (Yenna, Redtooth Regent); comparisons with other creatures (Getaway
    Glamer); excess noncombat damage (Magmatic
    Galleon).
  - Costs: "Tap X untapped artifacts" (Secluded Starforge); a -X loyalty
    cost (Chandra, Chill of Compliance); warp with a life cost and warp
    from a graveyard (Timeline Culler); a colored reduction that may
    reduce generic instead, counted per land (Eluge, the Shoreless Sea).
  - Mana: mana replacement and keeping or recoloring unspent mana, and
    counts on it (Omnath, Locus of All; Omnath, Locus of Mana; Upwelling); "it
    produces {U} instead of any other type" (Deep Water, Harvest Mage,
    Damping Sphere: `Replaces::TappedForMana` only multiplies); "If that
    mana is spent on a creature spell, it gains haste" with no duration,
    or "it gains riot" (Hall of the Bandit Lord, Domri, Chaos Bringer,
    Arena of Glory); "Spend only mana produced by basic lands /
    creatures to cast this spell" (Imperiosaur, Myr Superion).
  - Digs: a per-card `instead` on a target group's return (Back for
    Seconds).
  - Casting from exile and graveyards: casting from among cards looked
    at or exiled (Cosmic Cube; Kotis, the Fangkeeper, also "where X is
    the amount of damage dealt"; Black Cat, Cunning Thief, with "exile
    two of them face down"; The Key to the Vault); "the exiled card's owner may cast it" (Spell Queller);
    one-card or turn-long permissions (Raphael, Most Attitude; Superior
    Foes of Spider-Man; Maralen, Fae Ascendant); an until-end-of-turn
    Omniscience (Chandra,
    Flame's Catalyst); a spell cast from the graveyard gaining a quoted
    ability (Rivaz of the Claw); "by sacrificing a creature in addition
    to paying its other costs" on a once-each-turn graveyard permission
    (Maestros Ascendancy: `GraveRider` has life and forage only); one
    target per card type (Uldaros Theorix).
  - Linked exile: putting the creature cards exiled with this onto the
    battlefield
    with a flying counter, "Each of them is a 1/1 Spirit in addition to
    its other types" (Ghost Vacuum); exiled creature cards' activated
    abilities granted (Agatha's Soul Cauldron).
  - Copies, types and names: "becomes a copy of target creature card
    exiled with it, except it's 0/0 and has this ability" with an
    as-enters exile from a graveyard (Mimeoplasm, Revered One; its
    target exists); token copies of exiled cards (Foggy Swamp Visions);
    a chosen type in other zones (Leyline of Transformation); "a copy of
    the blighted creature" (Grub, Storied Matriarch); "those spells gain
    wither" for a spell and its copy (Spinerock Tyrant).
  - Targets and filters: one target across zones ("target permanent or
    suspended card": Fury Charm, Shivan Sand-Mage, Timebender,
    Timecrafting, Venser's Diffusion, Dust of Moments; battlefield and
    graveyards: Angel of
    Serenity, Aurelia's Vindicator); `target permanent of chosen color`
    (Pentarch Paladin); "has a basic land type" works now, other
    sentences not retried (Slimefoot's Survey); a `renowned` qualifier
    (Enshrouding Mist); "if it shares a color with a creature you
    control" (Jaded Response); "each permanent you control that's a
    creature or Vehicle" (Ao, the Dawn Sky: `or` is read as a second
    effect); all opponents' spells and abilities countered and a count
    of them (Glen Elendra's Answer); a filter compared with life gained
    this turn (Enlightened Confidant); "greatest power" in a dies
    trigger (Kraven the Hunter); a group as the damage source (Case of
    the Gateway Express).
  - Players and turns: controlling another player (Construct a Cosmic
    Cube, The Dominion Bracelet, Secret of Bloodbending, Mindslaver,
    Sorin Markov, Worst Fears); other "lose the game" forms (Immortal
    Coil, Phage the Untouchable, Lich's Mastery) and "all damage is
    dealt to you as though its source had infect" (Phyrexian Unlife);
    "The next time a source of your choice would deal damage to you this
    turn, prevent that damage" (Intervention Pact); an `eon` counter
    (Magosi, the Waterveil: `CounterKind::NAMED` is fixed-length); "the
    attacking player gains control of this artifact and untaps it"
    (Contested Game Ball, whose trigger and point counters are in);
    "Starting with you, each player chooses up
    to one permanent" and airbend (The Legend of Yangchen).
  - Put and return: "one that hasn't been chosen" and a return under an
    opponent's control (Zuko, Conflicted); "exile all cards from" a
    target player's hand and graveyard and a count of them (Identity
    Crisis; Ashiok, Nightmare Weaver; Worldfire; Bottled Cloister),
    "return all cards named ~" (Demigod of Revenge); "Choose a permanent
    type." before a mass return (Creeping Renaissance); Wrenn and Seven's
    +1 and Treefolk token.
  - Other effects: "For each creature your opponents control, create a
    Cursed Role token attached to that creature" (Asinine Antics, whose
    "flash if you pay {2} more" is in); the discovered card's
    mana value and another player discovering (Hit the Mother Lode,
    Zoyowa's Justice); a variable mode count (Riku of Many Paths); transform
    returns held by other parts: exile and put onto the battlefield
    transformed if cast from a graveyard (Esper Origins).
  - Wording: a filter on `those targets` (Lost in the Maze); "you may
    have <face> deal that much damage" with "Do this only once each
    turn" (Jennifer Walters); "this artifact" as the self-noun of
    "{0}: This creature gets +3/+3" (Chronatog Totem); "another target"
    for `another target any` (Magma Burst), "where X is this creature's
    power" after the source is named (Nested Shambler), "If a creature
    enters this way" for `if creature` (Recommission); "Tap ... and it
    doesn't untap during its controller's next untap step" without a
    semicolon (Quiet Contemplation) or with a comma before "and"
    (Winterthorn Blessing); creature lands' "until end of turn ... It's
    still a land." with a quoted trigger (Hall of Storm Giants, Lair of
    the Hydra, Cave of the Frost Dragon, Hive of the Eye Tyrant, Den of
    the Bugbear: their enters-tapped sentence is templated now);
    Unexpected Request, Torch the Tower (other forms, as before). Not
    attempted: Rat King, Repulsive Mutation, End-Blaze Epiphany, Saw,
    Archaic's Agony, about 40 more Pauper and 69 Modern `RENDER:` lines.
  - Sentences that don't parse (249 cards over the three pools, grouped
    by phrase in the template branch's notes): relative clauses on a
    target or group: "that dealt damage to you this turn" (Spear of
    Heliod, Giltspire Avenger, Reciprocate, Retaliate), "that convoked
    it" (Venerated Loxodon, Zephyr Singer), "that targets you or a
    creature you control" (Siren Stormtamer, Not of This World), "that
    wasn't cast from its owner's hand" (Wash Away), "that blocked or was
    blocked by" (Time to Reflect, You Cannot Pass!), "that entered since
    your last turn ended" (Premature Burial), "that doesn't have a +1/+1
    counter on it" (Coiling Stalker), "that aren't legendary" (Urza's
    Ruinous Blast), "that has an activated ability with {T} in its cost"
    (Magewright's Stone), "that shares a card type with it" (Daring
    Thief), "is snow or could produce {C}" (Break the Ice), "that was
    activated this turn" (Cut Short); "that's ...": attacking you or a
    planeswalker you control (Soul Snare), blocking it (Arc Spitter),
    the second spell cast this turn (Second Guess), a Wolf or a Werewolf
    (Pallid Mycoderm), attacking alone (Crowd of True Believers); return
    and search filters ("card with awaken", cycling, a kicker ability,
    flashback or disturb, a mana ability, "of an opponent's choice", one
    target per card type: Reconstruct History; 21 cards); spells by
    controller (Drown in the Loch); divided X with a "where X is"
    (Monstrous Onslaught, Magmatic Core, Undercity Upheaval, Quirion
    Beastcaller) and three targets with three amounts (Incremental
    Blight); target lists of kinds (Tale's End, Spider-Sense, Consign to
    Memory, Thraben Exorcism); "if it ..." checks on a countered target
    (Hisoka, Minamo Sensei, Equinox, Wretched Banquet, Corrupted
    Resolve, Nix, Unified Will); "unless its controller" does something
    other than pay (Grip of Amnesia, Perplex, Protect the Negotiators,
    Concerted Defense, Thassa's Intervention) or "has ~ deal N damage to
    them" (Blazing Salvo, Combustion Man, Dwarven Scorcher); "except
    for" in a group (Flame Sweep, Elspeth Tirel, Scourglass); "who"
    clauses on players (Creeping Dread, Bonder's Ornament, Rix Maadi
    Guildmage); "whose" clauses (Gilt-Leaf Winnower, Lullmage's
    Domination); "with the same controller / mana value as" (Fear, Fire,
    Foes!, Sanguine Praetor, Culling Scales); "1 plus the sacrificed
    ...'s mana value" (Enigmatic Incarnation, Prime Speaker Vannifar);
    the power of the creature that entered or died as a count (Kresh the
    Bloodbraided, Hamletback Goliath); the rest are single cards.
  - Flavor-word cards still skipped for their other sentences (each
    names its own feature in `aky-cards author --verbose`): "if at least
    four mana was spent to cast it" (The Emperor of Palamecia, Prompto
    Argentum); "When you discard this
    card" (Edgar's Awakening); "the fourth time this ability has
    resolved this turn" (Sephiroth); "up to one enchantment card milled
    this way" (Terra, Magical Adept, also lore counters on a token copy
    and two-mana adds); one subject with three verbs (Malboro); a
    legendary token with a quoted ability (Falcon); a token and a
    bloodline counter, transform (Edgar, Charmed Groom); coin flips come
    up heads (Edgar, King of Figaro).
  - Not in the Scryfall snapshot: Ultron, Nick Fury, Tony Stark,
    Seasoned Cryomancer, Master's Guide-Mural, Seek Thrills, Gleam of
    Death.
- **Modern, from the fifteenth wave's card batches** (the 576 cards
  reported unsupported without a `RENDER:` line that had no card file,
  of about 1,230 tried, less the 74 the sixteenth wave added and the 24
  whose form its branches built, now under "Left by the sixteenth wave's
  branches": 478 cards; mostly Modern, some Pauper and Standard; each
  card is listed once, under the form that blocks it, commonest forms
  first with their count; the agents' full lines are in the wave's
  reports):
  - Triggers: keyword actions and other events with no trigger (12):
    "whenever you proliferate" (Ezuri, Stalker of Spheres), "whenever
    you investigate" (Erdwal Illuminator), "whenever you create a token"
    (Rosie Cotton of South Lane), "trains" (Savior of Ollenbock),
    "complete a dungeon" (Varis, Silverymoon Ranger), "the Ring tempts
    you" (Sméagol, Helpful Guide), "phases in" (King of the
    Oathbreakers), "becomes unattached" (Captain's Hook), "whenever you
    pay its cumulative upkeep" (Hibernation's End, Balduvian Fallen),
    "mutates" (Essence Symbiote), "players finish voting" (Grudge
    Keeper); damage sources: "a source an opponent controls" as a
    prevention or replacement source (Guardian Seraph, Channel Harm), a
    spell (Flame Channeler), "a noncreature source you control"
    (Tamanoa), "to one or more blocking creatures" (Arashin War Beast),
    "to a player or planeswalker" (Vraska, Swarm's Eminence); becoming a
    target: an opponent's creature targeted by your spell or ability
    (Shay Cormac, also "loses hexproof, indestructible, protection,
    shroud, and ward"), "a spell" without abilities and "if it entered
    from your library" (Fblthp, the Lost); attacks and blocks: "an
    opponent attacks a planeswalker you control" (Oath of Kaya), "two or
    more creatures attack a player" (Horn of the Mark), "this and
    another creature attack different players" (Canal Courier), "one or
    more creatures you control become blocked" (Hezrou), "blocks two or
    more creatures" (Lairwatch Giant); casts: "the fourth spell of a
    turn" by any player (Erayo, Soratami Ascendant), "a spell they
    don't own" (Gonti, Night Minister), "with the same name as a card in
    their graveyard" (Dragonlord Kolaghan), "a Dragon creature spell
    from your graveyard" (Rivaz of the Claw), "enchanted player casts a
    spell other than the first each turn or copies a spell" (Curse of
    Shaken Faith); zones: "into an opponent's graveyard from the
    battlefield" (Magus of the Bridge), "into your graveyard from your
    library" (Grolnok, the Omnivore, also croak counters on exiled
    cards), "into a graveyard or exile from the battlefield" (Slagstone
    Refinery; granted, Ashnod's Intervention), "a player other than its
    owner controls it" (Bronze Bombshell); "one or more opponents each
    lose exactly 1 life" (Ob Nixilis, Captive Kingpin); a counter kind
    on any creature (Flourishing Defenses); "two or fewer loyalty
    counters" (Garruk Relentless); "When you cast this spell and
    whenever this creature attacks" (Titans' Vanguard); activations: an
    ability of the enchanted artifact without {T} (Artifact Possession),
    an opponent's non-mana ability of an artifact, creature, or land
    (Immolation Shaman), a loyalty ability of a Chandra (Keral Keep
    Disciples); "a spell or ability an opponent controls causes you to
    discard this" (Quagnoth); from the battlefield or the graveyard with
    a condition (Quakebringer); from exile while suspended (Nihilith)
    and "the last time counter is removed" (Riftmarked Knight); "until
    your next turn, whenever either of those creatures deals combat
    damage" (Tamiyo, Field Researcher); "when you next cast an instant,
    cast a sorcery, or activate a loyalty ability this turn" (Repeated
    Reverberation); a spell as the source of "triggers an additional
    time" (Echoes of Eternity); an opening-hand reveal with a delayed
    trigger on an opponent's first spell of the game (Chancellor of the
    Annex).
  - Counts: another player's zones (3): cards a target opponent
    discarded this turn (Dream Salvage), cards opponents drew this turn
    (Heliod, the Radiant Dawn), Curses attached to a player (Curse of
    Surveillance); "1 plus the number of counters" in a mana-value bound
    (Obscura Ascendancy); things done this way (5): creatures tapped
    (Urge to Feed, Siege Striker), cards looked at while scrying
    (Celeborn the Wise), the milled card's mana value (Mindshrieker),
    the colors of the sacrificed creature (Bound // Determined); a
    mana-value bound from a count (Brain in a Jar, Nissa of Shadowed
    Boughs, Sisay, Weatherlight Captain, "less than Sisay's power"); a
    power bound from a count (Ensnaring Bridge); a sacrifice count from
    a count (Din of the Fireherd); the mana value of the sacrificed
    creature plus one in a search (Neoform, Evolving Door); poison
    counters (Mycosynth Fiend; "fewer than nine ... equal to the
    difference", Vraska, Betrayal's Sting); "the number of times this
    ability has resolved this turn" (Bronze Cudgels); green symbols
    among revealed cards (Phosphorescent Feast) and in each creature's
    own cost (Light from Within); creatures that convoked it (Ancient
    Imperiosaur); opponents who control an artifact (Kellan, Daring
    Traveler); each player's own destroyed artifacts (Builder's Bane);
    the greatest number a player discarded (Whispering Madness); cards
    in your library (Enter the Infinite); a count as its own sentence
    with "that number" (Rumbling Ruin); differently named dungeons
    completed (Ellywick Tumblestrum); variable keyword amounts:
    soulshift X (Kodama of the Center Tree), bloodthirst X (Petrified
    Wood-Kin), "an additional creature for each Equipment" (Kemba's
    Legion); "+X/+1" (Cranial Ram); an X/1 token (Urabrask's Forge); a
    variable prevention amount (Cover of Winter, Shield of the Avatar);
    "distribute X counters, where X is" (Undercity Upheaval).
  - Turn tallies: life lost or damage dealt by all players or to a
    player (3): all players' life lost (Tainted Sigil), damage dealt to
    a player this turn (Final Punishment), noncombat damage dealt to
    opponents as a cost reduction (Chandra's Incinerator); another
    player's entered permanents: an artifact (Baloth Cage Trap), another
    land (Confounding Conundrum); "you played a land" (River of Tears);
    "you didn't play a card from exile" (Visions of Phyrexia); "you
    didn't attack with a creature" (See Red); a named creature attacked
    (Insubordination); "dealt damage by two or more creatures" (Inferno
    Trap); spells cast by name (Sift Through Sands); "an opponent has
    cast a spell" with flash for your spells (Captain Mar-Vell,
    Space-Born); "an opponent lost life" on a play permission (Theater
    of Horrors); "a turn you attacked with a Rogue" (Robber of the
    Rich); "for each opponent who was dealt damage" and "each creature
    blocks this turn" (You've Been Caught Stealing); cards "cycled or
    discarded this turn" (Shadow of the Grave).
  - Conditions: exact and upper bounds (3): "If X is 1 / 2 / 3" and "do
    all of the above" (Multiple Choice), "library 200 or more" (Battle
    of Wits), half the starting life total (Cecil, Dark Knight); a
    graveyard with twenty cards (Jace, the Perfected Mind); a full party
    (Coveted Prize); two conditions on one static (Grond, the
    Gatebreaker); "enchanted or equipped" (Warchanter Skald, Koll, the
    Forgemaster); "isn't a creature or Vehicle" (Lifecraft Awakening); a
    triggering or dying object's characteristics in an "instead":
    last-known power (Anax, Hardened in the Forge), legendary (Andúril,
    Flame of the West), a Mountain (Akoum Hellkite); the greatest toughness
    among all creatures (Abzan Beastmaster); graveyard order (Death
    Spark); "{U}{B} was spent" as a first sentence (Mythos of Brokkos);
    "madness cost was paid" (From Under the Floorboards); "if you lose
    the flip" (Goblin Kaboomist); raid on "enters as a copy" (Protean
    Raider); extra turns
    (Medomai the Ageless); a target spell's controller poisoned
    (Corrupted Resolve); four historic cards in your graveyard (Havi,
    the All-Father); "seven or more lands with different names" with
    dredge granted to lands (The Necrobloom); the triggering player or
    target controller's poison (Anoint with Affliction).
  - Costs: "pay any amount of mana, life, or {E}" (7: Power Leak, Karn,
    Living Legacy, Plunge into Darkness, Chorus of the Conclave, Plague
    of Vermin, Suppression Ray, Chthonian Nightmare); "tap any number"
    with a total power (Mossbridge Troll); several sacrifices or exiles
    in one cost (3): named creatures (Urborg Panther), this and four
    other artifacts (Mechtitan Core), "two creature cards from a single
    graveyard" (Night Soil); "as this enters, sacrifice any
    number" (Shimatsu the Bloodcloaked, Devouring Hellion); "exile any number
    of <color> cards, {2} less for each" (March of Otherworldly Light,
    March of Reckless Joy: a second announced number beside the spell's
    X); counters removed from among several permanents (Light Up the
    Night, Galloping Lizrog); echo {X} (Volcano Hellion) and a non-mana
    evoke (Endurance); other cost kinds: "discard two artifact cards"
    (Psychic Overload), a spell from the stack (Nivmagus Elemental), a
    card exiled with this to a graveyard (Void Maw), crew by loyalty
    (Heart of Kiran), an attack cost of two Islands (Leviathan), a block
    tax by power (Hipparion), the green card of mana value X
    (Nourishing Shoal), an as-enters return with a counter (Rescuer
    Sphinx); a target per kick (Comet Storm); "unless" with something
    other than mana: "discards two cards or sacrifices" with a repeat
    (Remorseless Punishment), "has it deal N damage to them" (Blazing
    Salvo, Risk Factor), "unless that player pays {3}" for each object
    of a group (Cut the Tethers); cost changes: face-down spells
    (Obscuring Aether), "spells they cast this turn cost {2} more" with
    "that player may draw" (Academy Loremaster).
  - Mana: {S} spent (3: Boreal Outrider, Tundra Fumarole, Blessing of
    Frost); a two-kind restricted ability (The Emperor of Palamecia) and
    a cumulative-upkeep restriction (Adarkar Unicorn); the commander
    rider (Study Hall); colors among cards in a graveyard (The Grey
    Havens) and the source's colors (Katilda, Dawnhart Prime); "that
    player adds" (Magus of the Vineyard); keeping green mana (Fangorn,
    Tree Shepherd); "produces {C} instead" (Damping Sphere); "spend only
    mana produced by Treasures" (Security Rhox); mana at the next main
    phase (Scattering Stroke); "spend mana as though any
    color" for activations (Drana and Linvala).
  - Digs: searching or digging another player's library (7: Sadistic
    Sacrament, Praetor's Grasp, Haunting Echoes, Surgical Extraction,
    Gonti, Lord of Luxury, Black Cat, Cunning Thief, Nashi, Moon Sage's
    Scion); reveal-until forms (7): "or X cards" (Thought Dissector), a
    mana-value filter (Treasure Keeper), "until X land cards" (Mind
    Grind), "lesser mana value" than the cast spell (Jodah, the
    Unifier), for each player (Plargg and Nassari), in place of a cast
    (Possibility Storm), by another player (Spellshift); takes: all
    lands onto the battlefield (Animist's Awakening), any number onto
    the battlefield and the rest into the hand (Genesis Ultimatum), from
    among exiled cards (Tezzeret, Master of the Bridge), an "and/or"
    filter (Kamahl's Druidic Vow), a double-faced filter (Overgrown
    Pest), "{X} in its mana cost" (Paradox Surveyor), the looked-at
    cards to the bottom with "if you do" (Petals of Insight), one exiled
    and played (Florian, Voldaren Scion), an opponent's choice among
    them (Dubious Challenge, Allure of the Unknown), each player's own
    dig with two takes (Wandering Archaic); fateseal (Mesmeric Sliver);
    "exile the top X cards" with a leading "for each" (Culmination of
    Studies); any number with the same name in your library (Secret
    Salvage).
  - Casting from exile and graveyards: flash granted for one spell or
    one turn (3: Scout's Warning, Quicken, Emergence Zone); "you may
    cast spells from your graveyard this turn" (Walk-In Closet); one per
    opponent's graveyard (Diluvian Primordial); an untargeted graveyard
    card cast free (Sword of Once and Future); type-limited permissions:
    "an instant or sorcery spell from among them" (Chandra, Hope's
    Beacon), until your next turn (Nivix, Aerie of the Firemind),
    Equipment free (Nahiri, Forged in Fury); a quoted static granted to an exiled card (Monk
    Class); a revealed card cast for {1} (Jadzi, Oracle of Arcavios); a
    random or exiled card cast by its owner (Wild Evocation, Omen
    Machine); "when you next cast a spell this turn" with an exile-until
    (Codie, Vociferous Codex); abilities used from exile (Greater
    Gargadon, Torrent Elemental) and statics from the graveyard (Valor);
    splice onto instant or sorcery (Splicer's Skill).
  - Linked exile: copies of cards exiled with this cast free (3: Arcane
    Bombardment, Isochron Scepter, Elite Arcanist); counters on exiled
    cards (Kianne, Dean of Substance; Altaïr Ibn-La'Ahad); a copy while
    attached
    (Assimilation Aegis); "until this leaves" for any number (Lumbering
    Battlement); total power of the exiled cards (Sutured Ghoul);
    different mana values among them (Azor's Gateway); a name match
    against them (Mindreaver, Extraplanar Lens, Godsend); protection
    from their card types (Mirror Golem); a token's leaves trigger
    returning one (Ugin, the Ineffable); the cast replacement
    (Quintorius, Loremaster); "each player may play cards exiled with
    this" (Uba Mask).
  - Copies, types and names: "choose a card type" (5: Cloud Key, Alrund,
    God of the Cosmos, Serra's Emissary, Stenn, Paranoid Partisan,
    Vigean Intuition); manifest (5): from looked-at cards (Write into
    Being), from hands (Kozilek, the Broken Reality), by another player
    (Reality Shift), plain (Jeskai Infiltrator), of exiled cards
    (Ghastly Conscription); chosen-name checks (5): "if a card with the
    chosen name is revealed" (Isperia the Inscrutable, Magus of the
    Scroll, Dementia Sliver), a count of them (Mindblaze), "nonartifact,
    nonland card name" (Lost Legacy); a copy for each other creature it
    could target (3: Zada, Hedron Grinder, Mirrorwing Dragon,
    Ink-Treader Nephilim); base power and toughness from another
    creature (3: Shape Stealer, Exuberant Wolfbear, Eldrazi Mimic); a
    group becoming copies (Deceiver of Form, Augmenter Pugilist); a
    chosen opponent and name with a draw trigger (Booby Trap); a search
    of three zones by name (Kassandra, Eagle Bearer); "named this" in
    each graveyard (Myr Servitor) and inside a token (Sound the Call); a
    cast check by name in the graveyard (Pyromancer Ascension); a copy
    of a chosen enchantment (Calix, Guided by Fate); a conditional
    counter in a copy exception (Undercover Operative); "When you do,
    exile that card" after entering as a copy of a graveyard card
    (Superior Spider-Man); this card's other abilities granted (Symbiote
    Spider-Man); an X/X becomes with "X can't be 0" (Lair of the Hydra);
    noting a creature type (Long List of the Ents); a copy made by the
    spell's controller (Meletis Charlatan); partner with and copying an
    exiled card (Jacob Frye); "are the chosen type", replacing types
    (Conspiracy); "isn't legendary if it's a token" (Aeve, Progenitor
    Ooze); a two-color land creature (Emergent Sequence); "ward" inside
    a becomes and "isn't an Equipment" (Dancing Sword); becoming an Aura
    (Cloudform; Bronzehide Lion, returned as one); "an enchantment in
    addition" with a counter (Arbiter of the Ideal); equipping a
    planeswalker that becomes a creature (Luxior, Giada's Gift);
    awakening counters and "8/8 for as long as" (Liege of the Tangle);
    characteristics by coin flip (Molten Sentry); a face-down return and
    "+1/-1 or -1/+1" (Shorecrasher Elemental); face-down 5/5 artifact
    creatures (Tezzeret, Cruel Machinist); the meld partner's static
    "can't cast spells with mana value 3 or less" (Gisela, the Broken
    Blade; Brisela, Voice of Nightmares).
  - Targets and filters: relative clauses (6): "attacking one of your
    opponents" (Martial Impetus), "that was activated this turn" (Cut
    Short), "entered since your last turn ended" (Premature Burial), a
    player dealt damage by this creature (Wicked Akuba), "blocking
    enchanted creature" (Coils of the Medusa), "that targets only this
    creature" (Torchling); keyword filters (3): eternalize or embalm
    (Vizier of the Anointed), "a card with flash" (Check for Traps); comparisons
    between targets or with a sacrificed card (5): "shares a card type"
    (Daring Thief, Fatal Grudge, Spirit-Sister's Call), "mana value
    equal or lesser" (Puca's Mischief), "share no creature types"
    (Rivals' Duel); superlatives: lowest mana value (Culling Scales),
    greatest power in a graveyard (Desecrator Hag); "nonhistoric"
    (Desynchronization); "enchant creature with another Aura attached"
    (Daybreak Coronet); target kinds: the countered ability's source
    (Ouphe Vandals), an opponent as a counter target (Etched Slith),
    opponent, creature or planeswalker, with player counters (All Will
    Be One); changing a target to this (Muck Drubb); a counter on one of
    several targets (Aerith Rescue Mission, Wicked Slumber); cards in
    several graveyards (Turn the Earth); one target per player
    (Vaevictis Asmadi, the Dire); "as this enters,
    choose another creature you control" (Dauntless Bodyguard); "each
    creature except for creatures you control with flying" (Flame
    Sweep); ignoring hexproof (Kaya, Bane of the Dead) and "can't have
    or gain hexproof" (Archetype of Endurance); "hexproof from that
    color" granted (Skrelv, Defector Mite); "can't be countered by" and
    "can't be the target of" colored spells (Autumn's Veil); "can't be
    prevented or dealt instead" (Lava Burst).
  - Players and turns: "your life total becomes N", built for the others
    (Eternity Vessel, Enduring Angel); cards from outside the game (7:
    Turtles Forever, Extrapolate the Impossible, Wish, The Raven's
    Warning, Fae of Wishes, Vivien, Arkbow Ranger, Karn, the Great
    Creator); "you win the game" when the chosen player loses (Zenos yae
    Galvus); player statics (8): a graveyard lock (Ashes of the
    Abhorrent), "players can't search libraries" with a payment (Leonin
    Arbiter), "can't pay life or sacrifice creatures to cast" (Angel of
    Jubilation), "you can't cast noncreature spells" (Nullhide Ferox),
    the defending player can't cast spells (Wardscale Dragon), one
    artifact untapped (Imi Statue), "Counters can't be put" and "Players
    can't get counters" (Solemnity), lands' activated abilities
    (Sharkey, Tyrant of the Shire); other players acting (10): "you and
    target opponent each create" (Oath of the Grey Host), "each player
    who controls" (Shatter the Sky, Depopulate), "chooses a card and
    discards the rest" (Monomania), two chosen discards (Gruesome
    Discovery), each player exiles permanents and hand cards (Descent
    into Madness), a chosen order of sacrifices (Rite of Ruin), "each
    creature deals 1 damage to its controller" (Rakdos Charm), the
    triggering creature's controller choosing the damage (Pandemonium),
    reveal and exile by name from a hand and graveyard (Legion's End);
    controlling another player (Worst Fears, Emrakul, the Promised End);
    day and night (Tovolar, Dire Overlord, Unnatural Moonrise); skipping
    steps (Dragon Appeasement, Gibbering Descent); piles of permanents
    (Liliana of the Veil); exchanging control of all creatures (Twist
    Allegiance); random choices (6): among targets (Capricious Efreet),
    a graveyard card by type (Deadbridge Chant), a returned card (Kheru
    Lich Lord), a sacrifice with a repeat (Tyrant of Discord), a counter
    kind (Crystalline Giant), coin flips until both win (Mana Clash);
    repeats: "repeat this process" (Professor Onyx, Sphinx's Tutelage),
    "X times" (Exponential Growth); a guess (Gollum, Scheming Guide);
    extra turns by mana value (Timesifter); team play (Azra
    Bladeseeker); the command zone (Campfire); a mulligan action (Serum
    Powder); loyalty abilities twice (The Chain Veil, Urza Assembles the
    Titans) or shared (Kasmina, Enigma Sage); a dynamic cast ban by the
    triggering spell's mana value (Inventive Iteration); "each opponent
    who attacked you" (Unstable Glyphbridge); for each 1 life lost, a
    choice across zones (Lich's Mastery); comparing card types discarded
    by different players (Creeping Dread); an extra turn ending in a
    loss (Alchemist's Gambit); time travel (Wibbly-wobbly, Timey-wimey).
  - Put and return: from every graveyard (Infernal Caretaker; Pyrrhic
    Revival; untargeted, Liliana, the Necromancer; another player's,
    Realmbreaker, the Invasion Tree); "under an opponent's control"
    (Sol'Kanar the Tainted); search onto the battlefield under a target
    player's control (Yavimaya Dryad); Auras attached: from the
    graveyard (Storm Herald), from the hand (Academy Researchers),
    exiled and returned with the creature (Flickerform); onto the
    battlefield blocking (Aetherplasm); "any number of cards from your
    hand on the bottom" (Valakut Awakening); a player's permanents
    shuffled (Teferi, Temporal Pilgrim); Warp World; exchanging zones
    (Harness Infinity, Mordenkainen); the sacrificed card in a delayed
    return (Rescue from the Underworld); "you may put it on top instead"
    (Pulmonic Sliver); a counter on an untargeted creature (Choking
    Miasma); an "and/or" return "each with" mana value X and "If X is 6
    or more, those permanents are 4/4 creatures" (Dance of the Manse); a
    countered spell to its owner's hand (Remand).
  - Other effects: new counter kinds (12: unity, Call for Unity; prey,
    Tetzimoc, Primal Death; mannequin, Makeshift Mannequin; doom,
    Imminent Doom; rejection, Tolarian Contempt; eon, Magosi, the
    Waterveil; ember, Smoldering Egg; study, Grimoire of the Dead;
    enlightened, The Book of Exalted Deeds; influence, Palantír of
    Orthanc; ice, Rimescale Dragon); counters of any kind moved, copied
    or removed (7): moving (Leech Bonder, Goldberry, River-Daughter),
    "for each kind of counter" (Maulfist Revolutionary, Exotic Pets),
    all of one kind (Hapatra's Mark), doubling on players and halving
    (Vorinclex, Monstrous Raider), "that many minus one" -1/-1 counters
    (Vizier of Remedies); keyword grants (7): madness (Falkenrath
    Gorger), scavenge (Varolz, the Scar-Striped), ripple (Thrumming
    Stone), bloodthirst to a spell (Bloodlord of Vaasgoth), battle cry
    (Reckless Pyrosurfer), riot (Rhythm of the Wild), shared keywords
    (Concerted Effort); replacements: an entering creature that wasn't
    cast (Mistcaller, Hallowed Moonlight), life gained becoming life
    lost (Rain of Gore, Tainted Remedy), "this turn, ... enters with an
    additional counter" (Zameck Guildmage), double damage to a player
    and their permanents (Lightning, Army of One), "instant or sorcery
    source" (Pyromancer's Swath), coin flips (Edgar, King of Figaro); combat:
    "as though it weren't blocked" (Tornado Elemental), "as though it
    had reach" (Dragon Hunter), "attack <a player> each combat" (Public
    Enemy), "this combat" (Boros Battleshaper), blocked by the monarch's
    creatures (Azure Fleet Admiral); groups dealt damage this way
    (Aurelia's Fury); a group phasing out and "they can't phase in"
    (Teferi, Timeless Voyager); "can't be enchanted by other Auras"
    (Consecrate Land); you and your permanents as one subject gaining
    protection (Faith's Shield); untapping the chosen permanents you
    control and tapping the others (Teferi, Who Slows the Sunset); "the
    next time target creature adapts" (Biomancer's Familiar); "Exile
    this with three time counters" as an effect (Arc Blade, Reality
    Strobe; see Cyclical Evolution in section 2); "that player
    sacrifices" on a destroyed creature's controller with toughness
    (Shriveling Rot); "for as long as this remains tapped" (Giant Oyster).
  - Not in the Scryfall snapshot: Summon, Sidequest (name ambiguous).
- **Modern, from the sixteenth wave's card batches** (the 574 cards of
  1,280 tried that were reported unsupported without a `RENDER:`,
  `MEANING:` or `ENGINE BUG:` line and still have no card file; each
  card is listed once, under the form that blocks it, commonest forms
  first with their count; the agents' lines are in `w18/left-all.tsv`
  and the batch reports):
  - Triggers: "becomes renowned / crewed / exerted / championed" (7):
    renowned (Relic Seeker, Valeron Wardens), crewed (Mobilizer Mech),
    exerted, with "you may exert this creature as it attacks" and no
    effect (Resolute Survivors, Vizier of the True, Battlefield
    Scavenger), championed (Mistbind Clique); "the Ring tempts you" and
    the Ring-bearer (6): the trigger (Sauron, the Dark Lord;
    Ringwraiths, from the graveyard; Gandalf, Friend of the Shire, also
    "cast sorcery spells as though they had flash"), "as long as this is
    your Ring-bearer" (Frodo Baggins), "if you don't control a
    Ring-bearer" (Dúnedain Rangers), "unless Sauron is your Ring-bearer"
    (Sauron, the Necromancer); an opponent activating an ability that
    isn't a mana ability (3: Harsh Mentor; Flamescroll Celebrant //
    Revel in Silence; of an artifact or creature you control, Crackdown
    Construct); from exile while suspended, "if this card is suspended"
    (3: Pardic Dragon, Deep-Sea Kraken; "a time counter is removed from
    this card while it's exiled" with suspend X, Fungal Behemoth); the
    monstrosity X in a "becomes monstrous" trigger, which is in now (2:
    Hydra Broodmaster, also X/X tokens; Polukranos, World Eater);
    reflexive triggers on a card put or exiled "this way" (2: Vivien's
    Invocation; "When you exile a nonland card this way", Hidetsugu,
    Devouring Chaos); attacks: "this and at least N other <subtype>
    attack" (Paired Tactician), "this and another legendary creature"
    (Merry, Esquire of Rohan), "exactly two creatures" (Alluring Suitor
    // Deadly Dancer); damage: excess damage dealt to an opponent's
    creature (Aegar, the Freezing Flame), "an opponent is dealt 3 or
    more damage by a single source" (Pain Magnification), "deals combat
    damage to an opponent" and a battle filter (Rampaging Raptor), "one
    or more Dragons deal combat damage to a player or battle" (Zurgo and
    Ojutai), "a source of the chosen color deals damage to you" (Circle
    of Affliction), "combat damage is dealt to you or a planeswalker you
    control" from the graveyard (Vengeful Pharaoh); casts: "a spell that
    has flash" (Slitherwisp), "power 4, 5, or 6" (Sarkhan's Unsealing),
    "cast from anywhere other than their hand" (Ghostly Pilferer), "a
    player plays a land or casts a spell from exile" (Rocco, Street
    Chef), "choose one; if kicked, choose both" in a cast trigger (Depth
    Defiler); zones: "put into an opponent's graveyard from anywhere"
    (Lazav, Dimir Mastermind), "put into a graveyard from a library" or
    dies (Dreadhound), "put into exile from your graveyard" (Rakshasa
    Vizier), "put into exile from the battlefield" (Urza's Sylex), "a
    permanent owned by another player" put into a graveyard (Kothophed,
    Soul Hoarder), "one or more noncreature permanents are returned to
    hand" (Tameshi, Reality Architect), "in your graveyard or on the
    battlefield" (Firemane Angel); targets: "enters or becomes the
    target of an Aura spell" (Brine Comber // Brinebound Gift), you as
    the target (Amulet of Safekeeping), "the target of an ability of a
    land named Labyrinth of Skophos" (Skophos Maze-Warden); activations:
    "of an Elemental" (Ceaseless Searblades), "a loyalty ability of a
    Chandra planeswalker" and copying it (Chandra's Regulator), "a mana
    ability of this creature resolves" with the mana produced (Tyvar the
    Bellicose); draws: "except the first one they draw in each of their
    draw steps" (Orcish Bowmasters), "your first card during each of
    your draw steps" (Wiretapping), "your third card in a turn" (Tamiyo,
    Inquisitive Student // Tamiyo, Seasoned Scholar, not attempted);
    delayed: "when you next cast", gaining rebound (Narset
    Transcendent), "that turn's end step" (Chance for Glory), the
    declare attackers step on your next turn (Meandering Towershell);
    one-card events: "transforms into ... or dies" (Blightreaper Thallid
    // Blightsower Thallid), "a permanent you control transforms into a
    non-Human creature" (Cult of the Waxing Moon), "when this has
    flying" (Student of Elements // Tobita, Master of Winds), "a spell
    or ability you control counters a spell" (Lullmage Mentor), "at the
    beginning of each of your main phases" (Frontier Siege), "enlists a
    creature" (Guardian of New Benalia), "when you sacrifice this while
    casting a spell with emerge" (Foul Emissary), "whenever you get one
    or more {E}" and a revolt condition on a replacement (Aether
    Revolt), "an equipped creature you control other than this attacks
    or dies" (Rhuk, Hexgold Nabber), "this creature's echo cost is paid"
    (Shah of Naar Isle), "a player loses the game" (Elbrus, the Binding
    Blade // Withengar Unbound), "you clash and win" (Sylvan Echoes), a
    dungeon room ability triggering an additional time (Hama Pashar,
    Ruin Seeker), "each of enchanted player's postcombat main phases"
    (Shadow of the Second Sun), "you discard one or more artifact cards"
    (Mishra, Excavation Prodigy).
  - Counts: a mana-value bound from a count or another object (7): in a
    search, from the sacrificed creature (Eldritch Evolution,
    Fleshwrither), the discarded card (Disciple of Deceit) or a count
    (Beseech the Queen, Mausoleum Secrets); on a put from the hand (Covert
    Technician); counters removed this way (4: Hex Parasite, Cemetery
    Desecrator, Lightning Coils, Coalition Relic); the greatest mana
    value among exiled or milled cards (3: The Kenriths' Royal Funeral,
    Heretic's Punishment; in all of exile, with annihilator X, Ulamog,
    the Defiler); poison counters a player has (3: Phyrexian Swarmlord,
    Whispering Specter; as a player filter, Feed the Infection); total
    power of the sacrificed creatures (2: Soulblast, Corpse Cobble); a
    per-creature shared-type count (2: Coat of Arms, Shared Animosity);
    cards looked at while scrying (2: Elrond, Master of Healing; Elvish
    Mariner); connive X (2: Spymaster's Vault; Raffine, Scheming Seer);
    the creatures that convoked it (2: Knight-Errant of Eos, Zephyr
    Singer); creatures tapped this way by an effect (2: Jaddi
    Lifestrider, Devout Invocation); a token sized from another creature
    (2: Gemini Engine; Kalitas, Bloodchief of Ghet); independent X and Y
    in "+X/+Y" (2: Bioplasm; a token, Ritual of the Returned); "that
    many minus one" (Eiganjo Uprising: "X minus one"); a difference
    between two players' land counts (Waking the Trolls) or against
    another player's hand (Nezumi Shortfang // Stabwhisker the Odious);
    life: each opponent's life lost this turn (Wound Reflection), the
    highest life total among all players (Sorin, Grim Nemesis); other
    players and groups: the number of opponents (Silverwing Squadron),
    cards in the target's controller's graveyard (Drown in the Loch),
    distinct keyword abilities among creatures you control (Odric,
    Blood-Cursed), the group that became creatures this way (Rise and
    Shine), a sum of two counts in a characteristic-defining ability
    (Dauntless Dourbark), power and toughness equal to loyalty on an
    animated planeswalker (Gideon, Champion of Justice); one object's
    values: the attached creature's mana value (Hedron Matrix), the
    Ring-bearer's power (One Ring to Rule Them All), a creature's total
    toxic value (Goliath Hatchery), red symbols in the sacrificed
    creature's cost (Fiery Bombardment), counters of all kinds on a
    target (Flay Essence), an amount from a target named in the same
    effect (Soul's Majesty); things done: +1/+1 counters put on your
    creatures this turn (Iridescent Hornbeetle), times it has attacked
    this turn (Moraug, Fury of Akoum), total mana value of the discarded
    cards (Nahiri's Wrath), cards exiled from a hand by a same-name
    search (Test of Talents), permanents returned this way as a
    condition (Flood of Tears); zones and pools: cards in your library
    (Body of Research), foretold cards you own in exile (Niko Defies
    Destiny), unspent mana you have (Glissa Sunseeker); energy: "you get
    X {E}" with the energy paid as a bound (Wrath of the Skies), {E}
    equal to a count (Peema Aether-Seer).
  - Turn tallies: another player's casts, draws or life gained this
    turn, mostly as a Trap's alternative cost (4: Ricochet Trap,
    Runeflare Trap, Needlebite Trap, Sandstalker Moloch); damage dealt
    this turn with an amount (3): to it (Rushing-Tide Zubera), by this
    source to that player (Hidetsugu Consumes All // Vessel of the
    All-Consuming), to you, with "creatures attacking you" (Boarded
    Window); excess damage dealt this turn (Rith, Liberated Primeval);
    life lost this turn compared in a trigger (Lolth, Spider Queen);
    "the second creature
    spell you cast this turn" (Vengevine); "put into your graveyard from
    the battlefield this turn" by owner (Kami of Transience); "a
    noncreature permanent you control was destroyed this turn by a spell
    or ability an opponent controlled" (Cobra Trap); "cycled a card
    named X N or more times this game" (Yidaro, Wandering Monster).
  - Conditions: exact, upper and relative bounds (7): "fewer than N"
    (Shadowborn Demon), "the only creature card in your graveyard"
    (Nether Spirit), "exactly zero or seven cards in hand" (The
    Biblioplex), "exactly three or exactly four cards in hand"
    (Skullcage), "at least four more creatures" (Avatar of Might), "less
    life than an opponent" and "fewer creatures than an opponent"
    (Timely Reinforcements), "more creatures than that spell's
    controller" (Unified Will); combat conditions (7): "blocking or
    blocked by a Goblin or Orc" (Sting, the Glinting Dagger), "as long
    as this isn't attacking" on a characteristic-defining ability
    (Gaea's Liege), "if it isn't being declared as an attacker" (Verity
    Circle), "attacked or blocked this turn" (Inferno Hellion), "didn't
    attack this turn" (Civilized Scholar // Homicidal Brute), "if you're
    the defending player" (Kazuul, Tyrant of the Cliffs), "if it's
    attacking a battle" (Rampaging Geoderm); a check on the card or
    creature just put, returned, searched or dying (6): its power in an
    enters trigger (Tribute to the World Tree), "if that land is a
    Plains" before an "instead" (Emeria Shepherd), "if it entered under
    your control" in a delayed return (Phelia, Exuberant Shepherd), "if
    it is <type>" after a search (Oriq Loremage), "if it's a Samurai
    card" with the last attached creature (Oathkeeper, Takeno's Daisho),
    "if it's a Wolf or Werewolf" (Howlpack Piper // Wildsong Howler);
    permanents with the same or different names (3: Chrome Replicator,
    Mechanized Production; "nine or more lands with different names",
    Monument to Perfection); mana spent (3): no colored mana (Void
    Mirror), no mana (Roiling Vortex), three of one color (Clockwork
    Servant); "you control the creature with the greatest power or tied
    for the greatest power" (2: Triumph of Cruelty, Triumph of
    Ferocity); "as long as this creature is renowned" (2: Goblin Glory
    Chaser, Honored Hierarch); one card each: "Otherwise" after "if a
    land card was milled this way" (Lorehold Excavation), a payment only
    while this is attached and "if you didn't create a token this way"
    (Springheart Nantuko), "if this creature has defender" (Guardian of
    the Ages; its per-creature attack trigger is in), "if this spell was
    foretold" (Starnheim Unleashed), "an opponent owns a card in exile"
    (Warden of the Beyond), a spell's mana value against a revealed
    card's (Counterbalance), "it also gains first strike" after "if you
    control three or more artifacts" (Toolcraft Exemplar), "if you
    haven't completed Tomb of Annihilation" (Acererak the Archlich), "if
    it devoured a creature" (Hellkite Hatchling), "if you reveal a
    Dragon or if you control a Dragon" (Dragon's Disciple), "unless
    defending player has seven or more cards in their graveyard"
    (Vantress Gargoyle), "unless they control two or more basic lands"
    of the triggering player (Furnace Punisher), "if X is 5 or more" on
    enters-with counters (Apocalypse Hydra).
  - Costs: cumulative upkeep, echo, evoke or recover with a non-mana
    cost: cumulative upkeep (Sheltering Ancient; a coin flip, Karplusan
    Minotaur), recover (Garza's Assassin); a cost change on spells
    that target a Merfolk you control (Kopala, Warden of Waves); cost changes
    until your next turn (2: Tax Collector, Elspeth Conquers Death);
    "remove a counter" of any kind from a permanent you control (Ion
    Storm); cost reductions: by the gap to the starting life total
    (Shadow of Mortality), per same-name card in your graveyard (Locket
    of Yesterdays), for abilities of graveyard cards (Embalmer's
    Tools); cost parts: "Discard X cards" (Gix, Yawgmoth Praetor), {E}
    equal to a count (Confiscation Coup), {X} bounded by the trigger's
    amount (Well of Lost Dreams), two revealed cards that share a color
    (Illuminated Folio), a three-way additional cost (Dusk Mangler),
    escape exiling cards with four or more card types among them
    (Nethergoyf), an extra life on this land's mana abilities (Thran
    Portal), a ninjutsu-like activation from the hand (Zareth San, the
    Trickster); "unless" forms: "unless you sacrifice a creature" on a
    counter (Blood Funnel); an optional as-enters action gating "enters with"
    (Ulamog's Despoiler).
  - Mana: "that player adds" for another player (2: Shizuko, Caller of
    Autumn; Valleymaker); "that spell can't be countered" as a mana
    rider (Boseiju, Who Shelters All); a granted mana ability of the
    creature's own colors with restrictions (Tazri, Stalwart Survivor);
    keeping green mana and a count of mana in the pool (Omnath, Locus of
    Mana); "spend only mana produced by creatures" (Myr Superion); a
    restriction naming "gain a Class level" (Sorcerer Class); any color
    among a group (Mox Amber); a color chosen from cards in a graveyard
    (Corrupted Grafstone).
  - Digs: reveal-until forms (11): with a mana-value bound, then cast
    free (Plargg, Dean of Chaos // Augusta, Dean of Order), with greater
    mana value than the exiled creature (Lukka, Coppercoat Outcast),
    sharing a card type with the sacrificed permanent (Reweave) or with
    each exiled permanent (Chaotic Transformation), until the chosen
    name (Tunnel Vision), until three nonland cards (Fathom Trawl), per
    destroyed permanent's controller (Indomitable Creativity), after the
    target's controller sacrifices it (Shape Anew), the rest shuffled in
    (Polymorph), the rest exiled with life lost per card (Spoils of the
    Vault), "double that damage instead" on the card found (Goblin
    Charbelcher); searching, revealing or casting from another player's
    library (6: Knowledge Exploitation, Talent of the Telepath, Jester's
    Cap, Jace, Architect of Thought; with a name the opponent chooses,
    Sphinx Ambassador; impulse with a counted N, Dead Man's Chest);
    library-and-graveyard searches for cards with different names (2:
    Ecological Appreciation; monocolored, Emergent Ultimatum); same-name
    searches per chosen permanent or exiled card (3: Clarion Ultimatum,
    Dichotomancy; of three zones, Reap Intellect); a search put onto the
    battlefield attached to this or to a target (2: Boonweaver Giant,
    Arachnus Spinner); shared-type takes: "with enchanted creature"
    (Call to the Kindred), "with it" (Tajuru Paragon), "doesn't share a
    land type with a land you control" (Hiveheart Shaman); other takes:
    a destination conditional on a land you control (Ruin in Their
    Wake), "a card named X or an Equipment card" (Forging the Tyrite
    Sword), several searched cards on top in any order (Congregation at
    Dawn), "any number" with life lost per card (Blex, Vexing Pest //
    Search for Blex), a per-card-type pick (Hurkyl, Master Wizard),
    tapped and attacking (Winota, Joiner of Forces), exiled with mana
    value X or less and cast free (Keldon Flamesage); each player
    revealing: N cards, all permanent cards onto the battlefield (Over
    the Top), the top card into the graveyard with "if you don't" (Dakra
    Mystic).
  - Casting from exile and graveyards: flash granted for one spell, one
    turn or a spell type (5: Complete the Circuit, Borne Upon a Wind;
    until your next turn, Arlinn, the Pack's Hope // Arlinn, the Moon's
    Fury; Dinosaurs this turn with a granted fight, Cherished Hatchling;
    as a static, Gandalf the White); turn-long permissions for every
    graveyard card of a kind (4: creature spells, Chainer, Nightmare
    Adept; from any graveyard, Urabrask // The Great Work; play, Kethis,
    the Hidden Hand; flashback, Past in Flames); a graveyard alternative
    cost of mana and exiling other graveyard cards (2: Squee, Dubious
    Monarch; Demilich); this card from other zones: "from exile"
    (Misthollow Griffin), "from your graveyard or from exile" (Squee,
    the Immortal), from the graveyard with its blitz (Tenacious
    Underdog), from the library while searching (Panglacial Wurm); other
    permissions: a graveyard cast with a per-card added cost (Risen
    Executioner), "during your next turn, you may play that card"
    (Galvanic Relay), an exiled top card cast at once if it's nonland
    (Mind's Dilation), several exiled cards played free this turn
    (Golos, Tireless Pilgrim), a graveyard card named as the triggering
    spell (Harness the Storm), an exiled card granted a land-drop
    trigger with voyage counters (Cosima, God of the Voyage // The
    Omenkeel).
  - Linked exile: a name match against the exiled card (6): in a filter
    (Invader Parasite, Strata Scythe), a cast ban (Exclusion Ritual), a
    cast trigger (Circle of Confinement), a play trigger (Search the
    City), a counter (Jester's Scepter); copies of exiled cards cast or
    kept (3): cast free (Eye of the Storm), imprinting two and copying
    the other (Spellweaver Helix), by -X from a graveyard (Tamiyo,
    Compleated Sage, not attempted in depth); an intervening "if there
    are cards exiled with this" (Valakut Exploration); a play-from-top
    filter sharing a card type with an exiled card (Cemetery
    Illuminator); each player returning what they exiled (Magus of the
    Jar); refine counters and granted triggers on an exiled card
    (Uvilda, Dean of Perfection // Nassari, Dean of Expression); a token
    with the exiled artifacts' triggered abilities (The Book of Vile
    Darkness); play "until you exile another card with this" (Unstable
    Amulet); keywords of the exiled cards (Death-Mask Duplicant); "all
    other cards you own exiled with this" (Moonring Mirror); counters on
    exiled cards as a cast source (The Dragon-Kami Reborn //
    Dragon-Kami's Egg).
  - Copies, types and names: "becomes an X/X" with a variable X (4:
    Jolrael, Voice of Zhalfir; Chimeric Coils; Destiny Spinner; Chimeric
    Staff); chosen-name checks on a revealed card (3: Diviner's Lockbox;
    same name as a card in your graveyard, Candles of Leng; a name
    chosen from a revealed hand, Alhammarret, High Arbiter); copy
    exceptions: "its name is <name>" (Sakashima the Impostor), this
    creature's power and toughness (Hulking Metamorph), snow and added
    counters (Moritte of the Frost), a Food that loses other card types
    (Shelob, Child of Ungoliant); copies: temporary "enters as a copy"
    (Cursed Mirror), an Aura's chosen creature (Metamorphic Alteration),
    a group entering as copies of a chosen creature (Mystic Reflection),
    an exiled card as it transforms (Ludevic, Necrogenius // Olag,
    Ludevic's Hubris), casualty on a planeswalker (Ob Nixilis, the
    Adversary), all loyalty abilities of other planeswalkers (Nicol
    Bolas, Dragon-God); colors: "<color> in addition to its other
    colors" (Indigo Faerie), a chosen color in every zone (Painter's
    Servant), "choose two colors" (Tablet of the Guilds); types: "isn't
    an artifact" (Neurok Transmuter), "loses all land types and
    abilities" (Lithoform Blight), lands of a chosen name losing them
    (Alpine Moon), "choose a card type" (Creeping Renaissance),
    returning as an Aura with a granted ability (Old-Growth Troll),
    "becomes your choice of" two forms on a target (Mercurial
    Transformation); turning a group face down (Ixidron).
  - Targets and filters: a target or card "of an opponent's choice" (7:
    Magus of the Abyss, Arena, Evangelize, Mausoleum Turnkey; from their
    graveyard, Scrounge; from your graveyard, The Kami War // O-Kagachi
    Made Manifest, Drana, the Last Bloodchief); an untargeted chosen
    permanent as the recipient of attach or counters (5: Aura Graft,
    Armed and Armored, Find // Finality, Humiliate; removing a counter,
    Sanctuary Warden); keyword and ability filters (4): "with a kicker
    ability" (Murasa Sproutling), "artifact card with a mana ability"
    (Moonsilver Key), "has an activated ability with {T} in its cost"
    (Magewright's Stone), "spell with {X} in its mana cost" (Frontline
    Medic); targets with different mana values (2: Long Rest, Seasons
    Past); keyword lists: several negated keywords (Path of Mettle //
    Metzali, Tower of Triumph), "with flying, deathtouch, and/or
    lifelink" (Henrika Domnathi // Henrika, Infernal Seer); comparisons:
    "creature with greater power" than the source (Éowyn, Fearless
    Knight), "power equal to its toughness" (Symmetry Matrix), "with
    power X" (Ent-Draught Basin), the greatest power among all creatures
    (Éomer of the Riddermark), sharing a card type with the entering
    permanent, chosen by its controller (Confusion in the Ranks); counts
    of targets: "up to twice X" (Erebos's Intervention), one per color
    (Rogues' Gallery), one per player (Lagrella, the Magpie), untargeted
    distribution among any number (Vastwood Hydra), a counter on one of
    several returned cards (Call of the Death-Dweller); stack targets:
    "spell or ability that targets ..." (Not of This World), "the second
    spell cast this turn" (Second Guess), a loyalty ability (Verdant
    Command); other kinds: one target across zones (Endless Detour),
    "player, planeswalker, or Sliver creature" (Cautery Sliver), one
    card each from a revealed hand and a graveyard (Dreams of Steel and
    Oil), "target player who lost life this turn" (Rix Maadi Guildmage),
    "blocked or was blocked by a Zombie this turn" (Time to Reflect),
    "without a blaze counter
    on it" (Obsidian Fireheart), "equipped creatures you control" as a
    group (Dalakos, Crafter of Wonders); restrictions: "can't choose an
    untapped creature" as this spell's target (Enthralling Hold), a
    group that "can't be the targets of blue or black spells this turn"
    (Display of Dominance).
  - Players and turns: "repeat this process" and other repeats (7:
    Zimone and Dina, Grist, the Hunger Tide, Countryside Crusher; X
    times, Torment of Hailfire; any number of times, Ad Nauseam; after a
    clash, Hoarder's Greed; while exiled cards share a name,
    Scalpelexis); "your life total becomes N" (5): the starting life
    total (Resolute Archangel), half of it for a target player (Torgaar,
    Famine Incarnate), total toughness (Loxodon Lifechanter), a count
    (Invincible Hymn), each player's, with every permanent shuffled away
    (Sway of the Stars); another player putting a card from their hand
    onto the battlefield (5: Fold into Aether, Braids, Conjurer Adept,
    Divine Gambit, Wumpus Aberration; and putting a revealed card, "that
    player may put it", Gate to the Aether); player statics (4): "only
    during their own turns" (Dosan the Falling Leaf), "can't cast
    noncreature spells this turn" (Calamity's Wake), "of the chosen
    color" (Iona, Shield of Emeria), "from anywhere other than their
    hands" (Drannith Magistrate); "you win the game" or "loses the game"
    as an effect (3: Atemsis, All-Seeing; Liliana's Contract; Approach
    of the Second Sun); random choices (3): any target (Goblin Test
    Pilot), one of the targets (Wild Swing), a number, with protection
    from mana values (Haktos the Unscarred); "skip your draw step" (2:
    Necrodominance, Solitary Confinement); cards from outside the game
    (2: Spawnsire of Ulamog, Research // Development); timed cast bans
    and attacks: "can't cast" during that player's next turn (Azor, the
    Lawbringer), a name ban on a bounced object's name (Reflector Mage),
    a ban bounded by a count (Lavinia, Azorius Renegade), forced attacks
    on this planeswalker (Gideon Jura), during the next combat (Sizzling
    Soloist), "a player other than you" until your next turn (Kardur,
    Doomscourge), "creatures that player controls can't attack this
    turn" (Oriss, Samite Guardian), "no more than one creature can
    attack each combat" (Silent Arbiter), "you choose how those
    creatures block" (Brutal Hordechief); control: of another player
    (Mindslaver), "that creature's controller gains control of this"
    (Contested War Zone), "the player with the lowest life total"
    (Loxodon Peacekeeper), entering under an opponent's control (Captive
    Audience); life: exchanging it with a toughness (Tree of
    Redemption), "can't change" (Platinum Emperion), "you can't win the
    game and your opponents can't lose the game" (Abyssal Persecutor);
    turns: extra-turn replacements (Ugin's Nexus), a counted number of
    extra turns (Ral Zarek), an additional combat after the second main
    phase (World at War), day and night (Into the Night), an untap-step
    choice limiting untaps (Storage Matrix), restarting the game (Karn
    Liberated), loyalty abilities twice (Oath of Teferi), team play
    (Imperial Mask); other players' choices and actions: a guess (Liar's
    Pendulum), an opponent's choice over your revealed card (Sin
    Prodder), an opponent's number and "all but that many" (Choice of
    Damnations), piles (Whims of the Fates), "half the permanents they
    control" (Curse of the Cabal), another player investigating for each
    card (Declaration in Stone), "you and target opponent each create"
    (Thran Spider), "for each of those permanents, its controller
    creates" (Soul of Emancipation), two hand cards put on top
    (Agonizing Memories), a reveal from the hand or the top of the
    library (Eladamri, Korvecdal).
  - Put and return: from every graveyard or under their owners' control
    (2: Open the Vaults, Underworld Cerberus); one exile of a
    battlefield group and graveyard cards with a filter (2: Sphere of
    Annihilation, Shadows' Verdict); returns: "each player returns N
    cards from their graveyard" (Fall of the Thran), each card put into
    a graveyard this way (Sorin, Lord of Innistrad), "half the creatures
    target player controls" (Split the Party), an untargeted card with
    lesser mana value than the dying creature (Death's Oasis), "a land
    card from a graveyard" (Soul of Windgrace), "an exiled card named X"
    from a token's ability (Sengir Nosferatu); exiles: every card and
    permanent with the same name (Moratorium Stone), "from that player's
    hand and graveyard" (Thought Distortion), "put there from the
    battlefield this turn" (Cry of the Carnarium); libraries: this and up to
    three targets shuffled in (Serene Remembrance), an untargeted
    creature on top (Nulltread Gargantuan); tokens: tapped and attacking
    with a count (Kessig Cagebreakers), attacking but untapped (Sigiled
    Sword of Valeron), blocking (Flash Foliage), with several named
    Equipment attached (Helm of Kaldra); all Auras moved to another
    permanent with the same controller (Glamer Spinners).
  - Other effects: new counter kinds (14: corruption, Geyadrone Dihada;
    phyresis, Weatherlight Compleated; ghostform, Kaya the Inexorable;
    task, Heliod's Punishment; exalted, Emissary of Soulfire; muster,
    Assemble the Legion; velocity, Daredevil Dragster; training, Sensei
    Golden-Tail; theft, Night Dealings, whose trigger is in; foreshadow,
    Ominous Seas; corpse, Isareth the Awakener; book, Spell Satchel;
    gorgon, Xathrid Gorgon; gem, Briber's Purse); replacements of their
    own (11): draws (a target player's this turn, Plagiarize; each
    player's, Possessed Portal; an opponent's, Notion Thief; one
    replaced by a reveal-until, Abundance), "surveil an additional two"
    (Enhanced Surveillance), "proliferate twice" (Tekuthal, Inquiry
    Dominus), "that many plus one" energy (Izzet Generatorium), Treasure
    tokens (Xorn), combat damage replaced by counters and a mill
    (Szadek, Lord of Secrets), owner-based "would die or be put into an
    opponent's graveyard" (Anafenza, the Foremost), "a source an
    opponent controls" to you or a permanent you control (Reidane, God
    of the Worthy // Valkmira, Protector's Shield); "If damage is
    prevented this way" with the prevented amount (5: Ria Ivor, Bane of
    Bladehold, Honorable Passage, Hostility; prevent the next X, Divine
    Deflection; that source's controller, Deflecting Palm); coin flips
    (3: "if both coins
    come up heads", Two-Headed Giant; "if you lose the flip", Volatile
    Rig; "flip that many coins", Yusri, Fortune's Flame); "protection
    from each color" (3: Spectra Ward, Favor of the Mighty; among
    permanents you control, Empty-Shrine Kannushi); "can't have or gain
    <keyword>" (3: Archetype of Courage, Archetype of Aggression,
    Archetype of Imagination); a choice of counter kind put by an effect
    (3: Dismantle, Elspeth Resplendent, Vivien, Monsters' Advocate);
    triple damage (2: City on Fire, Fiery Emancipation); "enters (is
    created) under your control instead" (2: Gather Specimens, Crafty
    Cutpurse); a discard by an opponent's spell or ability replaced (2:
    Obstinate Baloth, Dodecapod); "assign combat damage as though it
    weren't blocked" (2: Proud Wildbonder, Predatory Focus); "damage
    can't be prevented" for this or your creatures (2: Excruciator,
    Questing Beast); shared keywords, "the same is true for ..." (2:
    Odric, Lunarch Marshal; Majestic Myriarch); a keyword the spell has
    on the stack by a condition (2: cascade, Bloodbraid Marauder; split
    second if kicked, Molten Disaster); keyword grants the static
    doesn't take (2: extort, Pontiff of Blight; freerunning to spells,
    Ezio Auditore da Firenze); mechanics of their own (2: aura swap,
    Arcanum Wings; partner with, Evie Frye); protection: from colored
    spells (Emrakul, the Aeons Torn), from spells and permanents cast
    this turn, with madness for a non-mana cost (Emrakul, the World
    Anew), from a card type of your choice (Pippin, Guard of the
    Citadel); prevention and damage: a shield on a group sharing a color
    (Wojek Apothecary), on each creature and each player (Kitsune
    Palliator), "prevent all but 1" (Temple Altisaur), a this-turn
    doubling for a target source (Overblaze), a redirection until your
    next turn (Ascent of the Worthy), "reduce your life total to less
    than 1" (Fortune Thief), "choose any number" modes with a this-turn
    "plus 2" (Rankle and Torbran); spells and modes: "target spell can't
    be countered" (Vexing Shusher), "counter all other spells" with a
    count (Swift Silence), countering to the top or bottom of the
    library (Hinder), "choose one or more" with five modes (Casualties
    of War), modes that are token descriptions (Genku, Future Shaper),
    "the first spell you cast each turn has cascade" (Maelstrom Nexus),
    exile with N time counters and granted suspend (Suspend); creatures:
    "+2/-2 or -2/+2" (Multiform Wonder) and "+X/+X or -X/-X" (Liliana of
    the Dark Realms) as choices, keywords granted in one clause by color
    (Aurelia, Exemplar of Justice), "can't be blocked except by three or
    more creatures" with a counter replacement (Guile), "must be blocked
    by an Eldrazi if able" (Slayer's Cleaver), removing an attacker from
    combat on a revealed card (Lost in the Woods; its attacks-you
    trigger is in), "each creature that was blocked by one of those
    creatures" (Triton Tactics), abilities "as though they had haste"
    (Thousand-Year Elixir), equip at instant speed (Forge Anew), an
    attach restriction by power (O-Naginata), "can't phase in for as
    long as" (The Phasing of Zhalfir), a one-shot "next time ... enter
    this turn" with counters (Storyweave), an optional, two-outcome
    token replacement (Jinnie Fay, Jetmir's Second); counters: copying a
    chosen counter (Animation Module), a planeswalker type and a
    loyalty-damage replacement (Deification); one-offs: "you and
    permanents you control" as one subject (Surge of Salvation),
    targeting as though they lacked hexproof (Detection Tower), boasting
    twice and mana kept through steps (Birgi, God of Storytelling //
    Harnfel, Horn of Bounty), milling the bottom card (Cellar Door),
    reordering a graveyard (Fossil Find), artifact landcycling
    (Sojourner's Companion), text-changing effects (Spectral Shift).
- **Left by the sixteenth wave's branches** (from the branches' notes,
  less cards with files and cards in the entry above; each card is
  listed once; what a branch did not reach is still in the fifteenth
  wave's entry):
  - Triggers (the surveil and monstrous triggers, "a creature deals
    combat damage to you", the damage-source triggers and "a creature
    attacks you or a planeswalker you control" are in): an intervening
    "if this card is in your graveyard" (Blood Operative) and "for the
    first time each turn" (Whispering Snitch) on the surveil trigger; a
    per-opponent count of cards in hand (Stormbreath Dragon); "becomes
    an Island in addition to its other types" with no duration (Sealock
    Monster); "for as long as you control this creature" on a
    don't-untap (Shipbreaker Kraken); "each Dragon you control deals 1
    damage to that creature" and planeswalkers becoming Dragons (Sarkhan
    the Masterless); "if Hixus entered this turn, exile that creature
    until Hixus leaves" (Hixus, Prison Warden); other effects after a
    damage-source trigger: "unless they pay {1}" for that source's
    controller, double damage, "to another player" (Elesh Norn // The
    Argent Etchings, Witch-king of Angmar, Quest for Pure Flame);
    "attacks or becomes the target of a spell" as one trigger (Goldspan
    Dragon, Tectonic Giant, Bonecrusher Giant // Stomp). "Whenever you
    pay this enchantment's cumulative upkeep" was built and taken out
    for want of a card (Hibernation's End also needs the count-bounded
    search, section 1; Balduvian Fallen "for each {B} or {R} spent this
    way").
  - Counts (the `difference <a> minus <b>` count and the effect `remove
    all <kind> counters` are in): conditions the difference cards need:
    "if target opponent has more cards in hand than you" declaring the
    target (Balance of Power), "if you've drawn more than one card this
    turn" (Proft's Eidetic Memory), "if its controller has more than
    four cards in hand" (Isildur's Fateful Strike), "if the discovered
    card's mana value is less than 10" (Hit the Mother Lode); a counted
    number of extra turns, with a "remove all" cost (Sage of Hours);
    counters removed this way by an effect (Give // Take); a granted
    ability's cost removing counters from the Equipment (Hankyu);
    "remove one or more +1/+1 counters from among creatures you control"
    with X (Ooze Flux); subsystems: suspend X (Roiling Horror), the
    chosen player's upkeep (The Rack), an ability activated while the
    spell is on the stack (Lightning Storm).
  - Conditions: "if you would lose unspent mana, that mana becomes
    colorless instead" (Kruphix, God of Horizons); putting a red or
    artifact creature card from the hand with a delayed sacrifice
    (Purphoros, Bronze-Blooded); a branch on the exiled card's type
    (Klothys, God of Destiny); "return it to your hand", which prints
    "its owner's hand" (Athreos, God of Passage); coin counters and a
    "dies or is put into exile" return (Athreos, Shroud-Veiled);
    revealing the first card drawn each turn (Keranos, God of Storms);
    "if you had another creature enter the battlefield under your
    control last turn" (Ephara, God of the Polis); "whenever a card is
    put into an opponent's graveyard from anywhere" (Bloodchief
    Ascension); `return them` after a multi-target `choose` (Brought
    Back); counts (Fresh Meat, Structural Assault);
    its other abilities (Sorin of House Markov // Sorin, Ravenous
    Neonate); a static on the one creature of "as long as you control
    exactly one creature" (Deadly Wanderings).
  - Costs ("Sacrifice X", "Tap X untapped", "pay any number of times",
    colored reductions, "{2} less for each" sacrificed and "pay half
    your life" as an activation cost are in): valor counters (Intrepid Adversary); exiling and copying
    graveyard cards to cast (Bloodthirsty Adversary); blight counters
    (Rottenmouth Viper); the rest of the text (Extus, Oriq Overlord //
    Awaken the Blood Avatar); "an opponent has drawn four or more cards
    this turn" (Even the Score) and "an opponent cast two or more spells
    this turn" (Ertai's Scorn); "pay any amount of life" (Vizkopa
    Confessor).
  - Players: "damage that would reduce your life total to less than 1
    reduces it to 1 instead" (Angel of Grace, Elderscale Wurm); "exile
    all cards from all hands and graveyards" (Worldfire); "a land of
    each basic land type and a creature of each color" (Coalition
    Victory); "that creature deals damage equal to its power to you" after
    damage to a target creature (Form of the Dinosaur); "noncreature
    spells with {X} in their mana costs can't be cast" (Gaddock Teeg);
    "each creature deals 1 damage to its controller" (Aura Barbs, not
    reached).
  - Targets ("target permanent or suspended card" is in): "each
    permanent and each suspended card" as a group (Dust of Moments); a
    chosen counter on a permanent or suspended card (Clockspinning,
    Jhoira's Timebug); suspended-card costs and conditions (Rift
    Elemental); `each opponent exiles 1 creature with greatest power per
    player`, which prints "they control" before the comparison, and
    damage equal to the exiled creature's power (Olórin's Searing
    Light); a group untargetable by blue or black spells this turn
    (Veilstone Amulet); the total mana value of historic permanents
    (Excalibur, Sword of Eden); a rider after countering an ability
    (Trickbind).
  - Template: 185 Modern cards still fail `sentence: parse`, regrouped
    by phrase in the template branch's notes, mostly under the forms
    listed above for the fourteenth wave; the regular "Reveal the top
    card of your library. If it's a <type> card, put it ..." cards each
    have another line the templates don't write (Nissa, Vastwood Seer //
    Nissa, Sage Animist; Garruk, Savage Herald; Killer Instinct).
  - Wording branches (their near-misses are in `w18/render-left.tsv`;
    these need a rule, not words): a filter on lands played from the top
    (Crystal Skull, Isu Spyglass); "if you cast this card this way ...
    exile it instead" (Glimpse the Cosmos); a conditional static that
    prevents 1 damage (Thunderstaff); the exploited creature's toughness
    (Profaner of the Dead); the source's current name in a copy's
    ability (Evil Twin); `controlled X as cast` with two filters (Soul
    Transfer); "you may choose two instead" if you control a Wizard as
    you cast it (Flame of Anor); "another target player" (Biomantic
    Mastery); an optional tap of a chosen permanent as an effect
    (Saheeli, Filigree Master); copies of a chosen exiled card (Chandra,
    Pyromaster); an `instead` amount that keeps divided targets
    (Shatterskull Smashing // Shatterskull, the Hammer Pass); "for the
    first time each turn" on a graveyard trigger (Crawling Sensation);
    conspire granted to each spell (Wort, the Raidmother); a replacement
    over spells and cards in other zones (Sanctifier en-Vec); a static
    amount replaced for a quality (Relic Axe); an intervening "if it's a
    creature" when turned face up (Trail of Mystery); permanents tapped
    this way (Guild Summit); a per-opponent amount after the recipient
    (Mjölnir, Storm Hammer); an "except for" list (Cyclone Summoner);
    `and you create` after an imperative (Sleep with the Fishes); a
    conditional "enters with" on a return (Vigor Mortis); casting the
    exiled top card if it's an instant or sorcery (Hidetsugu and Kairi);
    another player's cards drawn this turn (Cerebral Vortex); the
    greatest mana value among all artifacts (Padeem, Consul of
    Innovation); the creatures a destroyed blocker blocked (Ride Down);
    "then repeats this process for an artifact, an enchantment, and a
    land" (Linessa, Zephyr Mage); a token copy for each of any number of
    targets (Twinflame); another player putting a counter (Jinxed
    Choker); reveal-until onto the battlefield under your control
    (Telemin Performance); "return that card ... if <condition>.
    Otherwise, ..." (Bortuk Bonerattle); "if it wasn't an Aura" and a
    copy exception replacing colors (Kaya, Intangible Slayer); a delayed
    return of a group exiled by the same spell (Ghostway, Sudden
    Disappearance); "if that creature is 1/1" on an enters trigger
    (Sigil Captain); you choosing the greatest-power creature a target
    opponent controls (Fall of the Impostor); a search for each exiled
    creature's controller (Winds of Abandon); "you may choose a creature
    card in your graveyard. If you do, return it" (Cauldron's Gift); a
    modal trigger with a common effect and "can't be blocked by more
    than one creature" (Glorfindel, Dauntless Rescuer); "dies or is put
    into exile" and a creature put from the hand (Ilharg, the
    Raze-Boar); every player's spells this turn (Storm Entity); "two or
    more creatures you control attack a player" (Landroval, Horizon
    Witness); damage to a player and each creature they control with a
    revealed-land return (Cerebral Eruption); "each have a basic land
    type" and "put up to one of them on top" (Slimefoot's Survey).
- **Modern, from the seventeenth wave's card batches** (twelve batches,
  467 never-tried cards, 158 accepted; not yet grouped by form: the 309
  open lines are in `w19/left-all.tsv` and the `report-q*.tsv` files,
  218 of them without a `RENDER:`, `MEANING:` or `ENGINE BUG:` mark).
  Named by more than one card: energy as a payment or a counted gain
  (Lathnu Hellion, Scurry of Gremlins, Rush of Inspiration // Crackling
  Falls, Aetherwind Basker, Volatile Stormdrake); "the Ring tempts you"
  (Aragorn, Company Leader; Nazgûl); devotion to a chosen color (Nyx
  Lotus; Nykthos, Shrine to Nyx); counters on a chosen, not targeted,
  permanent (Settle the Score, Liliana's Scrounger, Reckoner Shakedown);
  searching another player's library (Mimeofacture, Nightmare Incursion,
  Hide // Seek); "kicker {A} and/or {B}" (Temporal Firestorm, Stronghold
  Arena); a mana tax for targeting (Icefall Regent, Jubilant Skybonder);
  "shares a permanent type" (Cloudstone Curio, Role Reversal); conditions
  on mana spent ("{C} was spent", "for each {U}{U} spent", mana from
  creatures or Treasures: Drowner of Truth // Drowned Jungle, Bladecoil
  Serpent, Inga and Esika, Jetmir's Fixer, Forsworn Paladin); counter
  kinds missing: night, hope, acorn, palliation, hit; "activate
  abilities of creatures you control as though they had haste" (Tyvar,
  Jubilant Brawler); a life floor (Elderscale Wurm); "had another
  creature enter last turn" (Ephara, God of the Polis); "reveal the
  first card you draw each turn" (Keranos, God of Storms).
- **Left by the seventeenth wave's wording branches** (need a rule, not
  words): a wording flag for "Goblins you control and Elementals you
  control" (Caterwauling Boggart), for "this creature's power" against
  "its power" in a dies trigger's count (Nested Shambler), for "their
  other creature types" (Hivestone) and for "put on it instead"
  (Corpsejack Menace); "each of those creatures you don't control" (Lost
  in the Maze); an Aura attached to a creature you control (Miracle
  Worker); "+2/-2 or -2/+2" (Shaper Parasite); a delayed return of an
  untargeted exiled group (Ghostway); `unless` on a granted
  attack requirement (Marauding Maulhorn); "a creature dealt damage this
  way dies" as a delayed trigger (Skeletonize); the permanent
  remembering its cast order (Codespell Cleric). The three branches
  reached about 50 of 270 lines.
- **Wording near-misses left after the seventeenth wave: 327 cards**
  (`w19/render-left.tsv`; 88 are new from this wave's batches). The
  list is regenerated from the batch reports' `RENDER:` lines each wave.
- **Wave of 2026-12-02: 594 Modern cards reported by 24 batches**
  (`report-y00.tsv` to `report-y23.tsv`, filed with the earlier
  reports): 206 `RENDER:` near-misses, 12 `MEANING:` lines (section 2),
  the rest one rule a card. Forms named more than once: a "crews a
  Vehicle" trigger alone (Gearshift Ace, Veteran Motorist, Speedway
  Fanatic); two separate kickers (Thornscape Battlemage, Wastescape
  Battlemage); a search of an opponent's library (Bribery, Inevitable
  Betrayal, Life's Finale, Thada Adel, Lonis); the Defilers' optional
  life cost that reduces one color (Flesh, Vigor, Instinct); a tax on
  spells that target this or your permanents (Kasmina, Syr Elenora,
  Charix, Monastery Siege); a draw replacement whose outcome is an
  effect (Underrealm Lich, Tomorrow, Eruth, Zur's Weirding); "can't
  untap more than N" (Stoic Angel, Dovin Baan, Winter Moon); a player
  who can't gain life for the rest of the game (Screaming Nemesis,
  Stigma Lasher); suspend X with a counter-removed trigger (Aeon
  Chronicler, Detritivore); opponents limited to sorcery timing
  (Teferi, Mage of Zhalfir; Teferi, Time Raveler); activation costs
  joined with "or" (Heartwood Shard, Skeleton Shard); "It's still a
  land." after animating a target land (Koth, Siege of Towers, Awakener
  Druid); the March cycle's exile-from-hand cost reduction; counter
  kinds bounty, hatchling, harmony, isolation, gold, bribery. The two
  wording agents took 59 of the 282 older near-miss lines and left the
  rest as one wording a card (their notes: "two times X", "When you
  cast your next", "their other creature types", "Return it to your
  hand" after a put, a card filter with two nouns in a cost).
- **Wave of 2026-12-06: 1,162 cards reported unsupported without a
  `RENDER:` line** (78 batches, `report-m*`, `report-a*`, `report-l*`
  and `report-r*.tsv` in the wave's state directory, see section 4;
  Modern, the Arena pool and Legacy, mostly old Legacy cards and
  Commander-product cards). None has a card file on the branch.
  Grouped by the first form each card names, commonest groups first,
  with a few examples; counts are approximate (a note naming several
  forms counts once). About 350 notes name a form no other card shares
  and are left in the reports.
  - Commander and multiplayer (about 60): no commanders or command zone
    (about 30: "can be your commander", Quintorius, History Chaser;
    times you've cast your commander, Jyoti, Moag Ancient, The
    Swarmlord, Hatut Zeraze Strike Force; eminence, The Ur-Sphinx,
    Inalla, Archmage Ritualist; color identity, Commander's Plate, War
    Room; "if you control a commander", Will of the Abzan, Szat's Will;
    Command Beacon, Netherborn Altar, Jeweled Lotus, Cloudkill, Visions
    of Ruin); the number of opponents you have (9: Goblin Goliath,
    Tyranid Invasion, Glory to the Empire!, Inspired Sphinx, Rasputin,
    the Oneiromancer, Arterial Alchemy, Embereth Skyblazer, Heidegger,
    Shinra Executive, Wolfcaller's Howl); "unless you have two or more
    opponents" (Rejuvenating Springs, Spire Garden, Bountiful
    Promenade, Luxury Suite) and attacking two or more opponents
    (Nemesis Phoenix); "each other opponent" relative to a damaged one
    (Human Torch, Grenzo's Ruffians, Super State, Parapet Thrasher);
    villainous choice (Genesis of the Daleks, Damocles Base, Sword of
    Kang, Sycorax Commander, Dr. Eggman); tempting offer (Tempt with
    Immortality, Tempt with Reflections, Tempt with Mayhem); seats to the
    left or right (Inniaz, the Gale Force; Aminatou, the Fateshifter;
    Barroom Brawl); join forces (Mana-Charged Dragon); "your team"
    (Nimbus Champion).
  - Counter kinds the DSL lacks (about 48; `CounterKind` is a closed
    list): story, rope, slumber, everything, shadow, burden, feeding,
    saurian, reprieve, hourglass, bounty (Bounty Board, Mathas, Fiend
    Seeker, Bounty Hunter), eon, doom, fury, cell, elixir, takeover,
    winch, vortex, pain, strife, music, descent, cage, vitality, rally,
    kick, wind, vow, contested, petal, bloodline, eyeball, pressure,
    hoofprint, plague, ritual, tower, filibuster, invitation, knowledge,
    study, pin, blessing, magnet, scream (Staff of the Storyteller, The
    One Ring, Armageddon Clock, Lotus Blossom, Helix Pinnacle, Voodoo
    Doll, Edgar, Charmed Groom // Edgar Markov's Coffin, Wedding
    Announcement // Wedding Festivity, ...).
  - Player counters (19): experience (8: Ezuri, Claw of Progress; Aang,
    Katara, Zuko and Toph, the "Master" cycle; Azula, Ruthless
    Firebender; Azlask, the Swelling Scourge; Kelsien, the Plague) and
    rad with its mill trigger (10: The Master, Transcendent; Mariposa
    Military Base; Nuclear Fallout; Vault 12: The Necropolis; Feral
    Ghoul; Tato Farmer; ...); "each opponent loses all counters" (Final
    Act).
  - Triggers (about 130): a player attacking, or a creature attacking
    one of your opponents (19: "whenever a player attacks you", Lulu,
    Stern Guardian, Mirkwood Trapper, Suppressor Skyguard; "attacks one
    of your opponents", Genestealer Locus, Calculating Lich, Skyboon
    Evangelist, Mazzy, Truesword Paladin; "attacks enchanted player",
    Curse of Chaos, Curse of Verbosity, Archnemesis; "attacks a player
    who has more life than you", Namor, Atlantean King, Guild Artisan,
    Agent of the Shadow Thieves; Coveted Jewel, Avatar Roku, Firebender,
    Cunning Rhetoric, Mila, Crafty Companion, Combat Calligrapher,
    Shredder, Shadow Master); keyword actions and
    events with no trigger (about 27: any player cycling or the first
    cycle each turn, Astral Slide, Stoic Champion, Invigorating Boon,
    Valiant Rescuer; connives, Iron Monger, Sadistic Tycoon, Ultron,
    Unlimited; fights, Neyith of the Dire Hunt, Foe-Razer Regent;
    clash, Marvo, Deep Operative, Entangling Trap; becomes crewed, Ghost
    Ark, Mighty Servant of Leuk-o; the Ring-bearer chosen, Call of the
    Ring, Galadriel of Lothlórien; creating tokens, Staff of the
    Storyteller, Akim, the Soaring Wind; exert, Rohirrim Chargers;
    mentor, Aegis of the Legion; exploits, Henry Wu, InGen Geneticist;
    mills, Lo and Li, Royal Advisors; shuffles, Psychic Surgery; scry to
    the bottom, The Temporal Anchor; an opponent commits a crime,
    Patrolling Peacemaker; copying an instant, Kalamax, the Stormsire;
    a spell you control countering, Baral, Chief of Compliance,
    Multani's Presence; a player losing, Blood Tyrant); zone moves (12:
    "put into an opponent's graveyard from the battlefield", Bridge from
    Below; "from anywhere other than the battlefield", Ultron's
    Auxiliary, Ultron the Annihilator, Disa the Restless, Desert
    Warfare; any graveyard, Planar Void, Dennick, Pious Apprentice;
    "exiled from the battlefield", Captain Marvel, Shooting Star,
    Soulherder, The War Doctor; "put into a library from anywhere", Wan
    Shi Tong, All-Knowing, Dutiful Knowledge Seeker); activating an
    ability of an artifact, a graveyard card, the equipped creature or
    any player's non-mana ability (7: Kurkesh, Onakke Ancient,
    Burning-Tree Shaman, Illusionist's Bracers, Neerdiv, Devious Diver;
    power-up, Marvel Boy, Noh-Varr; boast, Frenzied Raider; {X} in the
    cost, Magus Lucea Kane); phasing in or out as an event or effect (7:
    Warping Wurm, Teferi's Imp, Shimmering Efreet, Ertai's Familiar,
    Spatial Binding, Time and Tide, Out of Time); filtered cast triggers
    (8: the first {X} spell each turn, Zimone, Infinite Analyst, Owlin
    Spiralmancer; from your graveyard or library, Sevinne, the
    Chronoclasm, Melek, Izzet Paragon; "with {H} in its mana cost", Rage
    Extractor; sharing a creature type, Folk Hero; "with one or more
    targets", Voracious Bibliophile; mana spent above a power,
    Liberator, Urza's Battlethopter); damage events (8: noncombat,
    Smaug the Impenetrable; by a creature or by a spell, Tephraderm; to
    a planeswalker, Zagras, Thief of Heartbeats; first time each turn,
    Raphael, Tag Team Tough; a red source batched, The Red Terror; a
    creature dealt damage by equipped creature dies, Unscythe, Killer of
    Kings; "those creatures" after combat damage, Heroes in a Half
    Shell; Spiritualize); batched discards and life loss with a filter
    (6: Doctor Doom, King of Latveria, Veronica, Dissident Scribe, Pure
    Intentions, Mangara's Blessing, Emet-Selch of the Third Seat,
    Valgavoth, Harrower of Souls); two events in one trigger (6:
    "enters or attacks", Kindred Discovery; "enters or dies", Daxos,
    Blessed by the Sun; "enters or becomes monstrous", Protector of the
    Wastes; "attacks or enters attacking", Arni Metalbrow; "cast a blue
    spell or an Island enters", Staff of the Mind Magus; "attacks or
    becomes the target of a spell", Goldspan Dragon); land plays and
    puts with a filter (5: Hidden Herd, Jokulmorder, Tourach's Chant,
    Nature's Wrath, The Lost and the Damned); another permanent
    transforming (Norn's Inquisitor, Neglected Heirloom // Ashmouth
    Blade, Corruption of Towashi); state triggers (Floodgate, Opal
    Avenger, Phyrexian Devourer, Porphyry Nodes); "that turn's end
    step" for an extra turn (Warrior's Oath, Final Fortune, Last
    Chance); other delayed triggers on an object (Reckless Blaze,
    T'Pring, Never Parted, Coffin Queen, Tatsumasa, the Dragon's Fang,
    Havengul Lich, Infinite Authority).
  - Counts (about 70): this turn's tallies (about 15: damage dealt to
    opponents, Notorious Throng, Knollspine Dragon, Gnoll War Band,
    Estinien Varlineau; spells your opponents cast, Delightful
    Discovery; tokens you created, Thalisse, Reverent Medium; cards put
    into graveyards, Fraying Sanity, Asmira, Holy Avenger; players who
    lost life, Reaper's Scythe; total mana value of spells you cast,
    Call Forth the Tempest, Rootha, Mastering the Moment; cards an
    opponent drew, Thought Sponge; energy paid or lost, Blaster Hulk;
    creatures that dealt combat damage, Indulge // Excess); all players'
    or another player's zones (about 10: cards in all hands, Realm
    Seekers, Multani, Maro-Sorcerer, Sage of Ancient Lore; in all
    graveyards, Avatar of Woe; per player, Stormbreath Dragon, Nature's
    Resurgence, Corpse Augur, Kaya, Orzhov Usurper, Collapsing
    Borders); totals of things done this way (about 10: the milled
    cards' mana value, Combustible Gearhulk; the exiled cards' power,
    Stitcher Geralf; counters removed, Catti-brie of Mithral Hall,
    Sensational Spider-Man, Sage of Hours; creatures or lands sacrificed
    as this enters, Wood Elemental, Dracoplasm, Gluttonous Hellkite;
    life paid as this enters, Phyrexian Processor, Nameless Race);
    variable power and toughness (11: an X/1 token, Purphoros's
    Intervention; power and toughness from an exiled card, Soul
    Separator; "+X/+Y" with two counts, Aspect of Wolf; "becomes an X/X"
    with a count, Veiled Sentry, Obuun, Mul Daya Ancestor, Testament of
    Faith, Karn, Silver Golem; base toughness alone, Wall of
    Tombstones, Sentinel; base power and toughness from another
    creature, Halfdane, Tanazir Quandrix); mana: {C}{C} or {B}{B} per
    count (Metalworker, Belbe, Corrupted Observer), "that much mana of
    any one color" (Photon, Mighty Marvel), an object's mana cost as
    mana (Elemental Resonance, Charmed Pendant), snow or Desert mana
    spent (Blood on the Snow, Graven Lore, Search for Glory,
    Cataclysmic Prospecting); one object's values: its colors
    (Blessing of the Nephilim, Knight of New Alara), its base power
    (Curie, Emergent Intelligence), different mana costs (Embodiment of
    Agonies), counter kinds among permanents (Storm of Forms),
    "greatest power and/or toughness" (Freelance Muscle), the greater
    of two counts (Willowdusk, Essence Seer), poison counters (Vishgraz,
    the Doomhive; "that many", Etali, Primal Conqueror).
  - Costs (about 60): cumulative upkeep, evoke, replicate, entwine,
    escalate, buyback or freerunning with a non-mana cost (15: Fury,
    Grief; Decomposition, Aboroth, Glacial Chasm, Psychic Vortex,
    Herald of Leshrac, Morinfen, Polar Kraken; Psionic Ritual; Solar
    Tide; Collective Brutality; Flowstone Flood; Escape Detection;
    Heart of Bogardan's unpaid trigger), and echo replaced (Thick-Skinned
    Goblin); cost changes by a count or a target (about 14: the
    greatest number of artifacts an opponent controls, Cavern-Hoard
    Dragon; card types among permanents sacrificed this turn, Korvold,
    Gleeful Glutton; opponents attacked this turn, Own the Day; per
    target, Hinata, Dawn-Crowned, Battlefield Thaumaturge; "that target
    enchanted creature", Strong Back; a target's controller's
    graveyard, Lullmage's Domination; a cap, Valiant Changeling; card
    types shared with exiled cards, Cemetery Prowler; per chosen color,
    Seal of the Guildpact; any player at half life, Game Over; cycling,
    Fluctuator; per card in hand on an activation, Loreseeker's Stone;
    sharing a creature type, Mistform Warchief); colored increases (4:
    Andradite Leech, Alabaster Leech, Jade Leech, Derelor: "a cost
    increase may not have colored mana"); life or mana scaled by a
    count (9: Tornado, Hand of Vecna, Skeleton Scavengers, Extravagant
    Spirit, Phyrexian Purge, Overencumbered, Magnetic Mountain; the
    permanent's own mana cost, Essence Leak, Disruption Aura); cost parts
    with no form (about 19: exile the top N, Seasoned Tactician; untap
    two creatures, Crackleburr; unattach an Equipment, Captain America,
    First Avenger; a hand card on top, Hidden Retreat; "2 life or {2}",
    Tidal Control; two sacrifice filters, Sandstone Deadfall, Mount
    Doom; "up to three", Baba Lysaga, Night Witch; "all permanents you
    control", Kaervek's Spite; half your lands, Tectonic Split; X
    counters of any kind, Moxite Refinery; a card exiled with this,
    Shelob, Dread Weaver; choose a creature type, Caller of the Hunt;
    two same-name cards, Sphinx of the Chimes; X at random, Devastating
    Dreams; optional exiles from the graveyard, Gorex, the Tombshell,
    Redemptor Dreadnought); alternative costs (about 14: life equal to
    mana value, Bismuth Mindrender, Marshland Bloodcaster; a pitched card
    of mana value X, Sickening Shoal, Disrupting Shoal; a Plains,
    Abolish; energy, Amped Raptor; mana and sacrifices from the
    graveyard, Scourge of Nel Toth; for every spell, Dream Halls; 2 life
    per {B}, K'rrik, Son of Yawgmoth; {0} cycling, New Perspectives;
    Trap conditions, Archive Trap, Summoning Trap, Permafrost Trap,
    Ravenous Trap).
  - Conditions (about 55): turn history of one creature (about 13:
    "if this creature attacked this turn", Taigam, Ojutai Master;
    "didn't attack", Air Nomad Student, Aggression, Angel's Trumpet;
    "dealt damage to another creature / to an opponent", Wolverine, Best
    There Is, Whirling Dervish; blocked or was blocked, Sea Troll, Heat
    Stroke; alone, Thijarian Witness; during combat, Mongrel Pack;
    fought, Boxing Ring; since your last upkeep, Shape of the Wiitigo;
    "isn't attacking or blocking", Intrepid Ace); things that left or
    entered this turn by type (7: That's Rough Buddy, Tale of Momo,
    Brimaz, Blight of Oreskos, White Glove Gourmand, The Lady of
    Otaria, Cleaving Reaper, Tunnel Ignus); comparisons with every other
    player (about 12: Advice from the Fae, Wild Mammoth, Thoughtbound
    Primoc, Teachings of the Archaics, Monstrous Hound; opponents
    controlling none, Kezzerdrix, Kavu Runner; the active player's life
    or permanents, Razor Pendulum, Urborg Stalker; Keeper of the Light,
    Oath of Lieges, Selvala, Heart of the Wilds); colors, names and
    types on the battlefield (about 10: a permanent of each color,
    Spirit of Resistance; most common color, Tsabo's Assassin, Sulam
    Djinn; same name, Winnow, Brothers Yamazaki, Sceptre of Eternal
    Glory; six card types, Happily Ever After; all colors, Jenson
    Carthalion, Druid Exile; {W}{U} spent, Mythos of Vadrok); a full
    party (6: Nalia de'Arnise, The Destined Black Mage, Multiclass
    Baldric, Archpriest of Iona, Linvala, Shield of Sea Gate, Ravager's
    Mace); Auras attached (Timber Paladin, Kitsune Mystic, Dawn Evangel,
    Hateful Eidolon); the starting player (Forsaken Crossroads).
  - Players and turns (about 75): combat restrictions (about 25: no
    more than one or two attackers, Crawlspace, Caverns of Despair,
    Dueling Grounds; "a player it has already attacked this turn", Port
    Razer, Bloodthirster; at least one attacker, Seeker of Slaanesh,
    Trove of Temptation; attacks a given player, Silver Surfer,
    Galactus's Herald, The Brothers' War, Galactus, Devourer of Worlds;
    changing what a creature attacks, Portal Manipulator, Windshaper
    Planetar, Capricopian, Portal Mage; taxes for a turn or with a
    filter, War Tax, War Cadence, Forbidding Spirit, Nils, Discipline
    Enforcer, Elephant Grass, Norn's Annex, Reclamation, Flooded
    Woodlands, Onakke Oathkeeper); random choices (16: a random mode,
    Umaro, Raging Yeti, Cult of Skaro; a random opponent, The Ruinous
    Powers, Ruhan of the Fomori, Ursine Monstrosity, Explosion of
    Riches; a random creature or card, The Nipton Lottery, Infectious
    Rage, Tomb Tyrant, Storm of Memories, Mysterious Stranger,
    Capricious Hellraiser, Ore-Rich Stalactite, Signal the Clans; Grip
    of Chaos, Tibalt's Trickery); a chosen or secretly chosen player
    (about 12: Stalking Leonin, Emissary of Grudges, Guardian Archon,
    Sewer Nemesis, Lost Order of Jarkeld, Stuffy Doll, Nyxathid, Triarch
    Stalker, Gluntch, the Bestower; "choose an opponent. You and that
    player each create", Sylvan Offering, Benevolent Offering) and each
    player choosing in secret or for themselves (about 10: a number,
    Wheel of Misfortune, Menacing Ogre; a card, Stronghold Gambit; a
    creature type, Patriarch's Bidding, Grave Sifter; a color, Selective
    Obliteration; war or peace, Archangel of Strife; fame or fortune,
    Seize the Spotlight; friend or foe, Zndrsplt's Judgment; Master of
    Ceremonies); an opponent choosing for you (10: a target, Diaochan,
    Artful Beauty, Nova Pentacle, Erithizon; a sacrifice, Demonic
    Hordes; a mode, Library of Lat-Nam, Fatal Lore; among targets or
    revealed cards, Deliver Unto Evil, Animal Magnetism, Covenant of
    Minds; Infernal Denizen); cast bans and limits (10: until your next
    turn, Innocuous Researcher, Hope of Ghirapur; during that player's
    next turn, Sphinx's Decree; filtered this turn, Ranger-Captain of
    Eos, Hand to Hand; one more spell, Irencrag Feat; two a turn, Fires
    of Invention; sharing a color with the last spell, Mana Maze; the
    enchanted creature's controller, Brand of Ill Omen; no life or
    sacrifice payments, Yasharn, Implacable Earth); life totals (8:
    "can't change", Teferi's Protection, Flare of Fortitude, Perch
    Protection; a floor of 1, Ali from Cairo, Worship; "would lose the
    game" replaced, Lich's Mirror, Exquisite Archangel; highest life
    wins, Celestial Convergence); "skip your draw step" (4: Infernal
    Sovereign, Null Profusion, Damia, Sage of Stone, Island Sanctuary);
    untap limits (Mungha Wurm, Winter Orb, Rhonas's Last Stand);
    text-changing effects (6: Crystal Spray, Magical Hack, Alter
    Reality, Glamerdye, Mind Bend, Swirl the Mists); targeting bans on
    groups (6: Dense Foliage, Spellbane Centaur, Bartel Runeaxe, Lurker,
    Autumn Willow, Dream Leash); controlling another player or the turn
    order (Opposition Agent, Word of Command, Cruel Entertainment, Aeon
    Engine); cards from outside the game with a filter (Living Wish,
    Legion Angel, Burning Wish, Coax from the Blind Eternities).
  - Keyword grants (about 45): to spells as they are cast or to the
    next spell (about 18: cascade, Sloppity Bilepiper, Yidris,
    Maelstrom Wielder, TARDIS; convoke, Flockchaser Phantom; improvise,
    Archway of Innovation; storm, Storm, Force of Nature; sunburst,
    Solar Array, Lux Artillery; undaunted, Võx, Child of the
    Collective; casualty to the first spell, Anhelo, the Painter;
    rebound, Cast Through Time; replicate, Hugh, First of Many; emerge,
    Herigast, Erupting Nullkite; blitz, Henzie "Toolbox" Torre; evoke,
    Ashling, the Limitless; split second by mana spent, Shadow the
    Hedgehog; cascade by Treasure mana, Rain of Riches; flash to the
    next spell, Ride the Avalanche); to graveyard cards (11: escape,
    Underworld Breach, The Grim Captain's Locker, The Master of Keys,
    Desdemona, Freedom's Edge; encore, Sliver Gravemother, Wire
    Surgeons, Graywater's Fixer; jump-start to a target, Filigree Racer;
    flashback to all until end of turn, Backdraft Hellkite, Will of the
    Jeskai; a reduced miracle cost, Aminatou, Veil Piercer); keywords
    `has` and `gains` don't take (11: myriad, Legion Loyalty, Cybermen
    Squadron, Corporeal Projection, Firbolg Flutist, Duke Ulder
    Ravengard; dethrone, Marchesa, the Black Rose; melee, Adriana,
    Captain of the Guard; riot, Uncivil Unrest; annihilator, Hideous
    Taskmaster; afterlife, Indebted Spirit; "bands with other",
    Adventurers' Guildhouse); keywords inherited from exiled or
    graveyard cards (5: Urborg Scavengers, Eater of Virtue, Cairn
    Wanderer, Altar of the Wretched // Wretched Bonemass, Thunderous
    Orator).
  - Names and shared types (about 35): "the same name as" an object
    that isn't the source (about 20: in a search, Pack Hunt, Verdant
    Succession, Infernal Tutor, Captain Kirk, Boldly Going; in a count,
    Aven Shrine, Cephalid Shrine, Mirror Box; in a return, Bloodbond
    March, Ozox, the Clattering King, Deathpact Angel; in a ban, Circu,
    Dimir Lobotomist, Ashiok's Erasure; in a filter, Callidus Assassin,
    The Curse of Fenric, Hour of Glory, Bride's Gown; Guardian Project,
    Tainted Pact, Sphinx of the Chimes); sharing a creature type, color
    or card type with a non-target object (about 15: the sacrificed
    creature, Endemic Plague; the dying creature, Heirloom Blade, Faces
    of the Past; the entering creature, Spreading Plague; the equipped
    creature, Stoneforge Masterwork; the attacking creature, Conjurer's
    Mantle; this, Haunted One, Folk Hero, Mistform Warchief; tapped
    creatures, Cryptic Gateway; a creature you control, Descendants'
    Path, Radagast the Brown; a cost-exiled card, Holistic Wisdom; the
    countered spell, Counterlash; two milled cards, Grindstone).
  - Digs, searches and reveals (about 30): another player's library (9:
    Denying Wind, Earwig Squad, Acquire, Grinning Totem, Jester's Mask,
    Ransack, Dimir Machinations, Ashnod's Cylix, Guild Feud); one card
    per kind or several destinations (10: Bounty of Skemfar, Wakanda
    Forever!, Harper Recruiter, Kaalia, Zenith Seeker, Niv-Mizzet
    Reborn, Gaea's Balance, Viewpoint Synchronization, Verdant Mastery,
    The Five Doctors, Doomsday); reveal until N matches (5: Mind Funeral,
    Mirko Vosk, Mind Drinker, Old Stickfingers, Mass Polymorph, Helm of
    Obedience); the rest exiled (Eye of Yawgmoth, Devourer of Destiny);
    onto the battlefield tapped and attacking (Jet, Rebel Leader;
    Arthur, Marigold Knight); a reveal-until bounded by a sacrificed
    creature (Kethek, Crucible Goliath).
  - Casting and playing from other zones (about 25): permissions for
    cards put into a graveyard this turn (Kagha, Shadow Archdruid,
    Coram, the Undertaker, Raul, Trouble Shooter, Banon, the Returners'
    Leader, Eye of Duskmantle); every graveyard card (Yawgmoth's
    Agenda, Magus of the Will, Bösium Strip); other players' cards
    (Ian Malcolm, Chaotician, Share the Spoils, Whispersteel Dagger,
    Mindleech Mass, Mindclaw Shaman, Locke, Treasure Hunter, Cmdr. Troi,
    Outgoing Empath); turn-long free casts (Chandra, Flame's Catalyst;
    Chandra Ablaze; Temporal Aperture); suspend and time counters put by
    an effect (8: Sibylline Soothsayer, Kang Prime, Delay, Doom's Time
    Platform, Suspended Sentence, Alaundo the Seer; suspend X, Benalish
    Commander; delay counters, Ertai's Meddling).
  - Returns from every graveyard or by each player (about 11: Planar
    Birth, Twilight's Call, Roar of Reclamation, Myojin of Grim
    Betrayal, Thrilling Encore, Saprazzan Bailiff, Extract from
    Darkness, Sudden Salvation; each opponent may return, Enslaved
    Horror, Reincarnation); per-player "they own" control (Alicia
    Masters, Skilled Sculptor).
  - Replacements (about 30): draws replaced by an effect (10: Ormos,
    Archive Keeper, Words of Wilding, Words of Worship, Sages of the
    Anima, Forbidden Crypt; an opponent's draw,
    Hullbreacher, Alms Collector; Reed Richards, Smartest Man, River
    Song, Unpredictable Cyclone); prevention with a variable amount or
    a branch on the source (9: Comeuppance, Shadowbane, Swans of Bryn
    Argoll, Battletide Alchemist, Silhouette, Scars of the Veteran,
    Captain's Maneuver; redirected to the source's controller, Harsh
    Judgment, Reverberation); "prevent half" or "all but 1" (Hyperion,
    Supreme Hero, Gisela, Blade of Goldnight, Dark Sphere); mana of
    another type (Ritual of Subdual, Pale Moon, Naked Singularity,
    Quarum Trench Gnomes); a named token replaced (Bilbo, Fellow
    Conspirator, Fisher's Talent) and any player's tokens (Primal
    Vigor); life gained becoming life lost (Plague Drone).
  - Copies (about 15): a copy for each other object it could target
    (Radiate, Radiant Performer, Precursor Golem, Beamsplitter Mage,
    Feather, Radiant Arbiter); a copy whose target is a given object
    (Ivy, Gleeful Spellthief, Frontline Heroism, Exterminator Magmarch,
    Orvar, the All-Form); copies made by other players (Hive Mind);
    conditional copy exceptions (Flesh Duplicate, Vizier of Many Faces,
    Spark Double); restricted or forced "enter as a copy" (Ezri Dax,
    Newly Joined, Infinite Reflection, Cytoshape).
  - Targets and filters (about 40): ability and keyword filters (11:
    "with a mana ability", Raggadragga, Goreguts Boss, Midnight
    Arsonist, Ravager Wurm; "with cycling", Herald of the Forgotten,
    Zenith Flare, Rooting Moloch; "with flashback", Tombfire; "if it
    has madness", Anje Falkenrath; "with enchant creature", Rootwater
    Shaman; double-faced, Tetzin, Gnome Champion; goaded, Serene
    Sleuth); stat bounds (about 10: base power, Primo, the Unbounded,
    Sword of the Squeak; even or odd mana value, Desecrate Reality, Void
    Winnower; "greater than <count>", Fell the Mighty; below 0, Wasp,
    Shrinking Savior; equal or lesser, Body Launderer; power only,
    Ensign Harry Kim; another target's power, Spawnbroker, Earthshape);
    counter-target filters by source (6: Emerald Dragon // Dissonant
    Wave, Interdict, Siren Stormtamer; copy-ability sources, Abstruse
    Archaic, Weaver of Harmony, The Peregrine Dynamo); variable target
    counts (6: Agility Bobblehead, Reap, Vile Requiem, Recantation,
    Strength of the Tajuru, Sylvan Paradise); a negated counter kind
    (Hindervines, Arcus Acolyte, Oblivion Stone); changing a target to a
    given object (Captured by the Consulate, Hydroelectric Specimen //
    Hydroelectric Laboratory, Reflecting Mirror, Rebound); player
    targets (another target player, Cybernetica Datasmith; each player
    but the target, Death by Dragons; Admiral Beckett Brass).
  - Counters of any kind moved, chosen or copied (11: Rikku,
    Resourceful Guardian, Tidus, Yuna's Guardian, Nesting Grounds,
    Forgotten Ancient, Black Panther, Wakandan King, Spike Cannibal,
    Resourceful Defense; a chosen kind, Contractual Safeguard, The Caves
    of Androzani, Bribe Taker; "the same number and kind", Captain
    Marvel, Apex Avenger).
  - Assign combat damage as though it weren't blocked, or to a
    creature (9: Wolverine, Claws Out, Wolf Pack, Imaryll, Elfhame
    Elite, Siege Behemoth, Deathcoil Wurm, Spinebiter, Garruk, Savage
    Herald, Cunning Giant, Butcher Orgg).
  - Licids (6: Transmogrifying Licid, Nurturing Licid, Calming Licid,
    Convulsing Licid, Tempting Licid, Gliding Licid): "becomes an Aura
    enchantment ... You may pay {X} to end this effect".
  - Graveyard order and the top card of a graveyard (6: Krovikan
    Horror, Nether Shadow, Shallow Grave, Corpse Dance, Bone Dancer,
    Guiding Spirit); statics that work only from the graveyard
    (Riftstone Portal, Brawn, Wonder).
  - Energy as a variable payment or gain (9: Pia Nalaar, Chief
    Mechanic, Satya, Aetherflux Genius, HELIOS One, Aurora Shifter,
    Sphinx of the Revelation, Empyreal Voyager, Electrosiphon, Vault
    112: Sadistic Simulation, Wheel of Potential; with Amped Raptor and
    Blaster Hulk under costs).
  - From the bug branches' notes (not card reports): a delayed ability
    acting on the creating ability's target (Jaya, Fiery Negotiator's
    -2; `delayed this: ... that target 1` is a compile error since
    c54409543); a reflexive trigger with targets created by a
    prevention (Phyrexian Vindicator; a replacement's `{ ... }` with
    targets is refused at parse time since df4428a8d); a link from one
    Saga chapter's exile to the next chapters' "the exiled card" (The
    Aesir Escape Valhalla, II and III; chapter I's `it` is fixed); a
    flashback cost "Discard X cards" (Conflagrate: refused by the
    compiler, no longer a panic since 99dce24d3). Krile Baldesion
    reported Skyfire Kirin's target bound, fixed since by ee52a10c7:
    retry it.
- **Wave of 2026-12-06: 638 wording near-misses** (`RENDER:` lines,
  626 starting the note and about 12 inside a note; none has a card
  file). Grouped by the kind of difference, for the next wave's wording
  agents; counts are approximate, and about 200 lines are one-card
  wordings or need a form rather than words:
  - Back-references naming the wrong object (about 45): "that creature"
    for "that land's controller" (Ankh of Mishra, Dingus Egg, Zo-Zu the
    Punisher), "that spell" (Mana Drain), "that planeswalker" (Hooded
    Blightfang), "that spell or ability" (Diffusion Sliver), "that
    artifact" (Replication Specialist), "that Hero" (Captain America,
    Team Leader; She-Hulk, Wallbreaker); "the sacrificed creature" not
    printable (The Ever-Changing 'Dane, Cleaver Skaab) or printed where
    Oracle says "its power" (Felothar the Steadfast, Minsc & Boo,
    Timeless Heroes); "it" for "that card" or "the copy" (Wondrous
    Crucible, Spellbinder, Puresight Merrow); "that creature" for "the
    creature" or "the token" (Sneak Attack, Gyrus, Waker of Corpses);
    "those creatures" for a single target (Loki, God of Lies, Energy
    Arc).
  - Self-reference and pronouns (about 40): the name where Oracle says
    "it" or "this creature" and the reverse (Ivora, Insatiable Heir,
    Eshki, Temur's Roar, Evereth, Viceroy of Plunder, Shagrat, Loot
    Bearer, Valduk, Keeper of the Flame, Vulshok Factory, Akuta, Born of
    Ash, Chaos Harlequin, Hecatomb, Skizzik, Magmasaur, Bellowing Fiend,
    Time Bomb, Electric Seaweed, Riders of the Mark, Tribble Cluster);
    full name against short name (Aisha of Sparks and Smoke, Gregor,
    Shrewd Magistrate, Hansk, Slayer Zealot, Liliana, Heretical Healer);
    "he"/"she" not reaching possessives and counts (Bob, Reluctant HYDRA
    Agent "his owner's", Toph, Greatest Earthbender "cast her", Kes,
    Evolving Telepath "on her", Fang, Roku's Companion); the source noun
    on a non-creature (Chronatog Totem, Quicksmith Rebel, Serpent
    Generator "this token", Progenitor Mimic, Inspired Skypainter //
    Maestro's Gift).
  - Owners and plurals (about 30): "their owners'" against "its owner's"
    after a group (Mirror of Life Trapping, Petradon, Helvault,
    Worldgorger Dragon, Planar Guide, Temporal Tribulation; and the
    reverse, Cephalid Constable, Wormfang Behemoth, Bag of Holding);
    "each player returns ... all cards they own exiled with it"
    (Parallax Wave, Parallax Tide, Parallax Nexus); "Put all creatures on
    the bottom of their owners' libraries" for "each creature ... its
    owner's library" (Hallowed Burial, Terminus, Harmonic Convergence,
    Plow Under); "they own" per player printing "you own" (Brooding
    Saurian, The Fall of Lord Konda // Fragment of Konda); "to your
    hand" (Phenomenon Investigators, Endless Horizons); "their next
    upkeep" (Phytotitan).
  - Sentences Oracle joins or splits (about 40): two statics or
    effects printed as two sentences (Spectral Shield, Tribal Golem,
    Tek, Vow of Flight, Varchild, Betrayer of Kjeldor, Nahiri, Storm of
    Stone, Tsagan, Raider Warlord, Unnerving Assault, Dawnglow
    Infusion, Enter the God-Eternals, Form of the Dinosaur, Anthem of
    Rakdos, Persistent Constrictor, Doors of Durin, Ultimate
    Nullification, Elixir of Immortality, Geistlight Snare); "attacks or
    blocks each combat if able" (Iron Golem, Relentless Raptor); "cast
    X or Y enters" as one trigger (Staff of the Death Magus, Staff of
    the Wild Magus, Faldorn, Dread Wolf Herald, Jerren, Corrupted
    Bishop); "Any player may activate this ability but only as a
    sorcery" (Endbringer's Revel, Detention Vortex); "and" for ", then"
    (RMS Titanic, Narset's Reversal, Sword of Light and Shadow); a
    token's abilities as a separate "It has" sentence in Oracle
    (Brood Keeper, Triskelavus, Cloudseeder, Drudge Spell).
  - "For each" placement and counts (about 40): a leading "For each X,
    <effect>" (Captain America, Liberator, Release to Memory, Canoptek
    Scarab Swarm, Murmuration, Woodvine Elemental; reversed, Big Apple,
    3 a.m.); "counters among" (Ferrafor, Young Yew, Chong and Lily,
    Nomads, Moira Brown, Guide Author, Ascendant Acolyte); "the amount
    of life you gained" without "this turn" (Hurska Sweet-Tooth,
    Field-Tested Frying Pan) and "the life you've lost" (Betor,
    Ancestor's Voice, Astarion, the Decadent); "the amount of excess
    damage" (Overwhelming Victory, Windswift Slice); "damage equal to"
    against "where X is" and its placement (Jack of Hearts, Volatile
    Hero, Karma, Weight of Spires, Superior Numbers, Pyromancy, Arwen,
    Weaver of Hope); "an additional {B}" or "additional cards"
    (Black Mana Battery, Red Mana Battery, Curse of Obsession,
    Malignant Growth); "historic permanents" (Alistair, the Brigadier,
    Arbaaz Mir, Curator's Ward); "X is fixed as you cast" (Monstrous
    Onslaught, Lukka, Bound to Ruin, Volcanic Wind).
  - Copies and free casts (about 22): "cast it" against "cast the
    copy" or "cast that spell" (Mizzix's Mastery, Once Upon a Time,
    Spellbinder, Spell Queller, Leaf-Crowned Elder "play"); "an instant
    or sorcery spell from among them" (Gandalf, Party Guest, Summons of
    Saruman, Lieutenant Nyota Uhura, Epistolary Librarian, Narset,
    Enlightened Master); copy riders in Oracle's order (Nalfeshnee,
    Malicious Affliction, Howl of the Horde "an additional time");
    copy exceptions' order and wording (Irenicus's Vile Duplication,
    Nightmare Shepherd, Anikthea, Hand of Erebos, Double Major, Splinter
    Twin); "exile it instead" into "their graveyard" (Arcane Heist, Jace,
    Vryn's Prodigy).
  - Digs and searches (about 28): "Then put all revealed cards not
    cast this way on the bottom" (Neera, Wild Mage, Knickknack Ouphe,
    Chaos Warp); "reveal them, put them" and the order of reveal,
    shuffle and discard (Corpse Harvester, Krosan Verge, Scouting Trek,
    Wild Research, Gamble, Worldly Tutor); "Then each player who
    searched" (From the Ashes, Hired Giant, Noble Benefactor); "Mill
    five cards, then return" (Monster Manual // Zoological Study); "from
    among them" and "the nonland card" (Muxus, Goblin Grandee,
    Explosive Revelation, Trepanation Blade, Intuition, Duelist's Flame,
    Ao, the Dawn Sky, Aethermage's Touch, Munda, Ambush Leader, Nael,
    Avizoa Aeronaut, Cream of the Crop, Mitotic Manipulation); "under
    your control" after an opponent's library (Lord of the Void).
  - Filter word order (about 20): the quality after "you cast" or
    "you control" ("Creature spells you cast of the chosen type",
    Herald's Horn, Imoti, Celebrant of Bounty, Spellbreaker Behemoth,
    Anointed Peacekeeper, Archon of Valor's Reach, Vanquisher's Banner,
    Psychic Allergy, Lavinia of the Tenth, Teferi's Moat, Renewed
    Solidarity, Dauthi Warlord); "creatures you control that are
    equipped" or "enchanted or equipped" (Long-Lost Lances, Hexgold
    Hoverwings, Reyav, Master Smith, Dogmeat, Ever Loyal, Halvar, God of
    Battle); a leading or trailing duration or timing (Elspeth,
    Undaunted Hero, Vorpal Sword, Kry Shield, Barbed Wire, Basandra,
    Battle Seraph).
  - Lists of types (about 18): "X, Y, or Z" printed "X or Y or Z" or
    split (Thurid, Mare of Destiny, Fíli and Kíli, Joyous, Mary Read and
    Anne Bonny, Gallifrey Council Chamber, Vision, Spectral Synthezoid,
    Swarmyard Massacre); "and/or" lists (Relic of Sauron, Unfinished
    Business, Samut, the Tested, Eivor, Wolf-Kissed); one "card" per
    alternative or none (Haven of the Spirit Dragon, Tezzeret's
    Gatebreaker, Archangel Elspeth, Staff of Eden, Vault's Key); "power
    or toughness 6 or greater" (Rootless Yew); "instant and sorcery
    cards" in a count (Academy Elite).
  - Players and subjects (about 30): "you and that player each draw"
    (Black Widow, Intel Expert; "another target player", Splinter, Aging
    Champion); "each of that player's opponents" (Standstill); "that
    opponent" (Zhang Liao, Hero of Hefei); "their graveyard" for "that
    player's" (Eldritch Pact, Origin of Black Widow); "each player who
    drew a card this way" (Kwain, Itinerant Meddler, Snort); "you each"
    (Keen Duelist); "you may have <player> <verb>" (Faerie Tauntings,
    Najeela, the Blade-Blossom, Vrondiss, Rage of Ancients, Elektra,
    Femme Fatale); a dropped "you" (Mu Yanling, Grab the Reins, Curse of
    Clinging Webs); "of their choice" added (Shattergang Brothers) or
    missing (The Abyss); "your opponents control" in total (Turbulent
    Crater, Call the Coppercoats); "one of their opponents"
    (Antagonism); "if it isn't that player's turn" (Tataru Taru,
    Vision, Synthezoid Avenger, Price of Glory, Breath of the
    Sleepless).
  - Attacks (about 20): "opponents you attacked this turn" printed
    "you're attacking" (Worf, Defiant Commander, Korok, Liberated Rage,
    Rose, Cutthroat Raider, Militant Angel, Custodi Soulcaller, Martok,
    Hero of the Empire, Apothecary White); a bare "Whenever you attack a
    player" (Horizon Explorer, Ordruun Mentor, Soaring Lightbringer,
    Long-Range Sensor, Rigo, Streetwise Mentor); "if no opponent has more
    life than that player" (Hardy Outlander, Sword Coast Sailor);
    "tapped and attacking that player" or "attacking" alone (Seraphic
    Greatsword, Adeline, Resplendent Cathar, Kari Zev, Skyship Raider,
    Nick Fury, Spymaster, Parhelion II).
  - Commander wording (about 15): "If you control a commander as you
    cast this spell" (Jeska's Will, Akroma's Will, Klauth's Will, Will
    of the Mardu, Nexus Mentality); "your commander" (Loyal Subordinate,
    Loyal Drake, Vivi's Persistence, Ancestral Communion); "or a
    commander you control" (Ironsoul Enforcer, Jocasta, Automaton
    Avenger); Cultist of the Absolute, Sanctum of Eternity.
  - Damage sources (about 12): "a white source" printed "a white
    permanent" (Sphere of Reason, Sphere of Truth, Sphere of Duty,
    Protection of the Hekma, Circle of Protection: Artifacts, Martyrs of
    Korlis); spell sources (Energy Storm, Plated Pegasus, Fire Servant,
    Chandra's Phoenix); "a red or artifact source" (Mechanized Warfare);
    "creature sources" (Absorbing Man and Titania).
  - Times and tenses (about 25): "each of your postcombat main phases"
    for "your second main phase" (Brazen Cannonade, Sorin of House
    Markov // Sorin, Ravenous Neonate, Kirri, Talented Sprout); "the
    first combat phase of your turn" (Tifa, Martial Artist, Zariel,
    Archduke of Avernus); "for the first time each turn" on a trigger
    (Tale of Katara and Toph, Axgard Artisan, Danny Pink, Botanical
    Brawler); present against past tense ("you gained", Aerith, Last
    Ancient; "are discarded", Rowdy Crew; "is put into exile", Corpse
    Appraiser, Mysterious Limousine; "if it was enchanted", Gunner
    Conscript; "if you sacrifice", Serendib Djinn; "you had two or more
    creatures enter", Park Heights Pegasus; "put into your hand",
    Barrin, Tolarian Archmage).
  - Untap steps and animated lands (about 16): "Those creatures don't
    untap during their controller's next untap step" in Oracle's
    variants (Juvenile Mist Dragon, Mana Vapors, Exhaustion, Icebreaker
    Kraken, Sleep, Pollen Lullaby, Spectral Bears); "that's still a
    land" against "It's still a land." and plural lands (Spike Tiller,
    Nissa, Worldwaker, Woodwraith Corrupter, Living Lands, Nature's
    Revolt, Ambush Commander, Sylvan Awakening, Life // Death).
  - "All" against "each" and plural groups (about 12): Bedlam and Song
    of Serenity ("All creatures" for "Creatures"), Alms Beast,
    Galadriel's Dismissal, Hemlock Vial, Warriors' Lesson ("each gain"),
    Vulture, Feathered Fiend ("on each of those creatures"), Jorn, God
    of Winter, Kaya's Guile ("all opponents' graveyards"), Glistening
    Deluge, Allosaurus Shepherd.
  - Tokens (about 12): a named token printed by its stats (T'Challa, the
    Black Panther "Vibranium token", Hansk, Slayer Zealot "Walker
    tokens", Tarmogoyf Nest, Lita, Mechanical Engineer "named
    Zeppelin"); "creature token named Minor Demon" order (Boris
    Devilboon); a snow token (Svella, Ice Shaper); colors before the
    type (Sand Scout); Aura tokens (Scriv, the Obligator, Smoke Spirits'
    Aid).
  - Keywords printed in quotes (8): myriad, dethrone, fabricate,
    afterlife, renown and annihilator granted or in an `except` block
    print as quoted abilities (Muddle, the Ever-Changing, Auton Soldier,
    Dack's Duplicate, Cayth, Famed Mechanist, Afterlife Insurance,
    Aragorn, Hornburg Hero, Flayer of Loyalties); "Flying, soulbond" on
    one line (Breathkeeper Seraph).
  - Numbers and spelling (about 10): numbers above twenty as words
    (Fire Nation Turret "fifty", Knuckles the Echidna "thirty"); "1
    plus" and "minus one" (Food Chain, Proft's Eidetic Memory);
    irregular plurals (Thurid "Pegasi", Serpent of Yawning Depths
    "Octopuses"); capitals after a comma (Elvish Dreadlord "non-Elf",
    Captain America, Unbowed "Soldiers"); stray words ("a historic",
    Curator's Ward; "the attacking player", Souls of the Faultless; "you
    may may", Gandalf, Party Guest; "Cumulative upkeep {U} or {B}",
    Krovikan Whispers).
- **Wave of 2026-12-08: what the wording and feature agents left.** The
  wave gave 2,057 uncovered Modern cards to 16 wording agents (`RENDER:`
  near-misses, 12 kinds), 15 feature agents (three of them with a second
  pass) and three card batches (`report-u00`, `report-u01`, and
  `report-r00` for 52 retries); 1,053 are in the corpus and 1,004 are
  left. The 722 Modern cards no agent was given (`groups/rest.tsv`) are
  in the reports of earlier waves, already folded above. Grouped by the
  rule each card still needs, from the agents' `Missing` notes and the
  batch reports; counts are cards named, and about 450 of the left cards
  are named in no note (not attempted for budget; their notes in the
  wave's `groups/*.tsv` still apply).
  - Combat (about 50): "creatures attacking you" without planeswalkers
    (Blessed Reversal, Boarded Window, Curse of Hospitality, Flash
    Foliage); battalion with a filter (Paired Tactician, Merry, Esquire
    of Rohan, Kytheon, Hero of Akros, Odric, Master Tactician, Creepy
    Puppeteer); forced attacks at a player or planeswalker (Alluring
    Siren, Public Enemy, Gideon Jura, Kardur, Doomscourge, Trove of
    Temptation); the controller choosing blocks or attacks (Brutal
    Hordechief, Master Warcraft); non-mana attack costs (Floodtide
    Serpent, Norn's Annex, Leviathan); excess-damage triggers (Aegar,
    the Freezing Flame; Fall of Cair Andros; Toralf, God of Fury);
    spell-damage-source triggers (Bloodfeather Phoenix, Flame
    Channeler); targets by combat history (Time to Reflect, You Cannot
    Pass!, Gaze of the Gorgon, Trial // Error, Triton Tactics); "this
    combat" durations and one duration per clause (Boros Battleshaper,
    Sizzling Soloist, Legion Warboss); "each creature it blocked" and
    "dies during combat" (Cathedral Membrane, Defiant Vanguard, Ride
    Down); attack-count triggers (Argent Dais, Landroval, Horizon
    Witness; Akiri, Fearless Voyager; a player or planeswalker attacked
    but not a battle, Rigo, Streetwise Mentor); each a rule of its own
    (Silent Arbiter, Masako the Humorless, Okk, Ensnaring Bridge, Nacatl
    War-Pride, Slayer's Cleaver, Tromokratis, Guile, Master of
    Cruelties, Lairwatch Giant, Kemba's Legion, Hundred-Handed One,
    War's Toll, Kessig Cagebreakers' `tapped and attacking` count).
  - Wording left by the wording agents (about 50): "becomes an X/X ...
    where X is" against "with base power and toughness each equal to X"
    (Chimeric Coils, Chimeric Staff, Elvish Branchbender, Vastwood
    Animist, Lair of the Hydra, Jolrael, Voice of Zhalfir, Exuberant
    Wolfbear, Tanazir Quandrix, Zur, Eternal Schemer, Slumbering Tora,
    Woodcaller Automaton, Destiny Spinner); "during that player's next
    turn" (Mindslaver, Sorin Markov, Worst Fears, Emrakul, the Promised
    End); "with the greatest power among creatures on the battlefield"
    (Might Makes Right, Primal Empathy, Éomer of the Riddermark); two
    statics or effects in one sentence (Lightning Runner's "If you pay";
    Doors of Durin; Glorfindel, Dauntless Rescuer's "choose one and";
    Rankle, Master of Pranks' "choose any number"; Wild Shape;
    Colfenor's Urn; Unexpected Results; Arlinn, the Pack's Hope); "the
    exiled card" against "it" (The Creation of Avacyn, Return Upon the
    Tide, Void); "each" for a group (Goblin Diplomats; Deadly
    Wanderings); "each creature that entered the battlefield under your
    control this turn" (Shaile, Dean of Radiance); a token named Keimi
    and a joined subject (Tatsunari, Toad Rider); "as long as it's a
    creature" per object (Depala, Pilot Exemplar); filters ("with lesser
    mana value" placement, Scrap Trawler; Kozilek, the Great Distortion's discard; Brisela, Voice of
    Nightmares; Velomachus Lorehold); possessives and pronouns (Aberrant
    Mind Sorcerer, Roshan, Hidden Magister, Edward Kenway, Mishra, Claimed by Gix, Titania, Voice of Gaea,
    Loathsome Troll, Increasing Confusion).
  - Conditions (about 45): a condition that declares a target or reads a
    target's controller or owner (Balance of Power, Waking
    the Trolls, Unified Will, Skulking Killer, Nezumi Graverobber, Pulse
    of the Forge); the triggering object compared with the source or a
    revealed card (Drizzt Do'Urden; Pelt
    Collector; Counterbalance; Powerbalance; Skyfire Kirin; "lesser mana
    value", Rashmi, Eternities Crafter, Press the Enemy, Saruman of Many
    Colors, Kiora, Sovereign of the Deep); attachments ("an Equipment
    named X is attached", Bride's Gown, Groom's Finery; Face of
    Divinity; Predator's Gambit; "if it was enchanted or equipped",
    Koll, the Forgemaster; Kitsune Mystic; Halvar, God of Battle;
    Murderous Spoils); last turn and per-owner zone history (Ephara, God
    of the Polis; Kami of Transience; Fresh Meat); this turn's history
    of an object ("attacked or blocked this turn", Vizier of Deferment; the
    second spell cast, Codespell Cleric; "no cards in hand at the
    beginning of this turn", Mindstorm Crown; another creature than the
    target died, Chain Assassination); "if this creature is on the
    battlefield" (Stalking Yeti, Durkwood Tracker); the party count in a
    characteristic-defining ability (Archpriest of Iona); designations
    (renowned target, Enshrouding Mist; devoured, Hellkite Hatchling;
    exploited, Silumgar Scavenger; embalmed, Vizier of Many Faces;
    foretold, Poison the Cup, Haunting Voyage); a spell kicked into
    split second (Molten Disaster); Kroxa's "unless it escaped".
  - Counters (about 35): player counters as targets or recipients and
    "players can't get counters" (Animation Module, Etched Slith, Price
    of Betrayal, Solemnity, Suncleanser, Vorinclex, Monstrous Raider);
    suspended cards as targets (Clockspinning, Dust of Moments, Jhoira's
    Timebug, Rift Elemental); a variable number of counters of any kind
    removed and "for each counter removed" (Cemetery Desecrator, Sage of
    Hours); a counter removed from a chosen
    permanent as a cast cost (Falco Spara, Pactweaver); per-kind
    operations and a choice of kind as an effect (Exotic Pets,
    Goldberry, Elspeth Resplendent, Grimdancer, Aragorn, Company
    Leader); counter durations not yet done (Liege of the Tangle, Woolly
    Razorback); counters on exiled cards and a target's counters as last
    known (Darigaaz Reincarnated, Draugr Necromancer, Kianne, Dean of
    Substance // Imbraham, Dean of Theory, The Animus, Flay Essence,
    Lost Isle Calling, Dismantle); put-or-remove one counter (Plague
    Boiler, Jinxed Choker, Sigurd, Jarl of Ravensthorpe); one-offs: an additional loyalty counter (Dark Intimations), an
    as-enters counter on another artifact (Phylactery Lich), a target
    count per counter (Quarantine Field), enters with X more counters if
    X is 5 or more (Apocalypse Hydra), counter kinds theft and judgment
    (Night Dealings, Faithbound Judge // Sinner's Judgment).
  - Costs and payments (about 30): spend only mana from some sources
    (Imperiosaur, Myr Superion, Security Rhox, Inga and Esika); spent
    mana by pairs, colors or amount (Bladecoil Serpent, Clay Champion,
    Boreal Outrider, Paragon of Modernity, Liberator, Urza's
    Battlethopter, Steel Exemplar, Wumpus Aberration) and {S} counts
    after a modal spell (Blood on the Snow, Blessing of Frost); mana
    spent to activate (Forsworn Paladin, Jetmir's Fixer); cumulative
    upkeep whose cost is an effect that chooses, flips or gains control
    (Sheltering Ancient, Jötun Grunt, Herald of Leshrac, Karplusan
    Minotaur); keyword costs that are mana only (recover, bestow with
    evidence; entwine, escalate, evoke, freerunning, buyback with a
    discard, replicate with energy and eternalize with a discard are in
    since the wave of 2026-12-10); variable payments (pay any amount of
    life, Necrodominance; the Shoals' pitch cost with mana value X;
    "Sacrifice an artifact with mana value X" bounding
    "less than X", Scrap Welder); players who can't pay life or
    sacrifice as a cost (Karn's Sylex, Angel of Jubilation, Yasharn,
    Implacable Earth); Chandra's Regulator's discard.
  - Counts and variable amounts (about 30): independent X and Y
    (Bioplasm, Soul Separator, Ritual of the Returned, Phyrexian
    Ingester; a sized token holds one number); targets counted by an
    amount (Elrond, Master of Healing; Elvish Mariner; Froghemoth; "for
    each time this spell was kicked", Comet Storm, Strength of the
    Tajuru, Voyager Drake, Marshal's Anthem, Temporal Firestorm);
    per-turn tallies (Iridescent Hornbeetle, Fraying Sanity, Moraug,
    Bronze Cudgels; damage dealt to opponents, Chandra's Incinerator);
    convoked creatures (Ancient Imperiosaur, Knight-Errant of Eos);
    counts over a target named inside the count (Weight of Spires,
    Fateful Handoff, Cerebral Eruption); X chosen on resolution (Myr
    Battlesphere, Nightshade Assassin); soulshift X and "for each point
    of bushido" (Kodama of the Center Tree, Takeno, Samurai General); a
    mill per kick as the permanent enters (Urborg Lhurgoyf, Monstrous
    War-Leech); Cerebral Vortex, Soul Foundry, Unleash the Inferno,
    Reckless Crew, Righteous Authority.
  - Same name and shared types relative to another object (about 30):
    the exiled or imprinted card's name, types or colors (Strata Scythe,
    Mirror Golem, Semblance Anvil, the Cemetery cycle, Resplendent
    Marshal, Mourner's Shield, Thought Prison); the triggering spell's
    name (Mishra, Artificer Prodigy; Harness the Storm; Bloodbond
    March); a revealed or chosen hand card's name, or a search over hand
    and graveyard (Infernal Tutor, Pick the Brain, Reap Intellect,
    Shimian Specter, Haunting Echoes, Legion's End, Hour of Glory,
    Moratorium Stone, Extirpate, Dichotomancy); "shares a card type with
    the sacrificed permanent" (Fatal Grudge, Braids, Arisen Nightmare,
    Reweave, Pyre of Heroes, Spirit-Sister's Call); same-name counts and
    conditions (Chrome Replicator, Mirror Box, Guardian Project, Candles
    of Leng, Pattern Matcher, Cylian Sunsinger); Grimoire Thief's
    "counter all spells with those names".
  - Choices and names (about 30): "choose land or nonland" (Abundant
    Harvest); a name chosen from an opponent's revealed hand
    (Alhammarret, High Arbiter); lands with the chosen name losing their
    types (Alpine Moon); a chosen player's revealed draws (Booby Trap);
    prevention, protection and statics keyed to a chosen name, card type
    or creature (Gideon's Intervention, Runed Halo, Serra's Emissary,
    Tyrannical Pitlord); an as-enters choice feeding a copy or an
    attachment (Metamorphic Alteration, Grifter's Blade, Scheming
    Fence); distributing a counted number of counters among untargeted
    creatures (Feast of the Victorious Dead, Vastwood Hydra, Undercity
    Upheaval, Invoke Justice); a choice of two excluded card types
    (Stenn, Paranoid Partisan); one-offs (Aura Graft, Calix, Guided by
    Fate, Deification, Eerie Ultimatum, Haktos the Unscarred, Liar's
    Pendulum, Medomai's Prophecy, Mindblaze, Painter's Servant,
    Realmbreaker, the Invasion Tree, Sarpadian Empires, Tablet of the
    Guilds, Teferi, Who Slows the Sunset, The Three Seasons).
  - Trigger events (about 28): the first time each turn (Erdwal
    Illuminator, Valiant Rescuer, Whispering Snitch; per-player batch,
    Rielle, the Everwise, Crawling Sensation); becomes crewed (Mobilizer
    Mech, Mindlink Mech); activating outlast (Herald of Anafenza); a
    player losing (Blood Tyrant; Elbrus, the Binding Blade); playing a
    card (Null Profusion); "becomes the target of a spell" with the
    spell as its object (Diffusion Sliver, Bonecrusher Giant, Fractured
    Loyalty); completing a dungeon (Dungeon Crawler); creating a Blood
    token (Voldaren Bloodcaster); an opponent dealt damage by anything
    (War Elemental); a passive "is dealt damage by ... or by ..." head
    (Chandra's Phoenix); `during your turn` on the first of two events (Voice of
    Resurgence); the source put into your graveyard (Enigma Sphinx); a
    land's mana of the chosen color (Caged Sun); any player's first
    noncreature spell (Nullstone Gargoyle); a non-mana ability copied
    (Rings of Brighthearth); "trigger again" for leaves and an `or`
    filter (Gandalf the White); a damage trigger with the damage source
    as a recipient (Greatbow Doyen; Arcbond).
  - Casting and play permissions (about 28): play windows that start
    next turn or end at the next upkeep (Galvanic Relay, Grinning
    Totem); "play one of those cards" (Flameskull, Unlucky Witness);
    typed permissions over exiled cards (Narset, Enlightened Master;
    Chandra, Dressed to Kill; Chandra, Hope's Beacon; Nivix, Aerie of
    the Firemind; Vivien, Champion of the Wilds); free plays from a
    library (Leaf-Crowned Elder, Djinn of Wishes, Knowledge
    Exploitation); the owner casting an exiled card (Spell Queller);
    copy an exiled card and cast it (Spellbinder, Panoptic Mirror,
    Wizard's Spellbook); casts from a revealed hand (Mindclaw Shaman,
    Mindleech Mass); free casts by "mana value equal to" (Brain in a
    Jar, In Search of Greatness, Kaho, Minamo Historian); casting itself
    from the graveyard in its own trigger (Thunderblade Charge, Skyclave
    Shade); a cast of lesser mana value sharing a type (Baral and Kari
    Zev); the first or next spell given cascade or improvise (Maelstrom
    Nexus, Archway of Innovation); a play permission whose card enters
    tapped (Jorn, God of Winter); Muse Vessel, Crystal Skull.
  - Replacements and prevention (about 25, and about 30 more): draw
    replacements for a target or triggering player, optional or
    conditional ones, and search or exile instead (Plagiarize, Urabrask,
    Abundance, Enduring Renewal, Uba Mask, Archmage Ascension, Asmodeus
    the Archfiend, Shared Fate); a prevention with a follow-up that
    targets or reads the prevented source (Divine Deflection, Channel
    Harm, Refraction Trap, Swans of Bryn Argoll, Honorable Passage,
    Cover of Winter); double and half damage wordings (Gisela, Blade of
    Goldnight; Anthem of Rakdos; Insult // Injury); token replacements
    by subtype or with a choice (Xorn, Academy Manufactor, Jinnie Fay);
    Wheel of Sun and Moon; a static "instead" for a
    condition (Relic Axe); spells that can't be countered this turn
    (Veil of Summer; Domri, Anarch of Bolas); protection that keeps
    Auras (Spectra Ward); the about 30 more replacement cards named in
    w27-feature-13's notes each need an event or outcome of their own.
  - Choices made by another player (about 25): an opponent or the
    triggering player choosing the permanent to tap, untap, return or
    put a counter on (`ChooseAct` is always the controller's: Hokori,
    Dust Drinker; Reservoir Kraken; Hunted Nightmare; Jinxed Choker;
    Confounding Conundrum; Devastating Mastery; Fervent Mastery);
    targets chosen by an opponent (Arena, Magus of the Arena,
    Evangelize, Mausoleum Turnkey, Magus of the Abyss); an opponent
    choosing a card from a graveyard (Tasigur, the Golden Fang;
    Scrounge; Shrouded Lore; Drana, the Last Bloodchief; The Kami War);
    another player copying a spell (Meletis Charlatan, Hive Mind, String
    of Disappearances); "choose a player. That player adds" in a mana
    ability (Valleymaker, Spectral Searchlight); "target opponent may
    have this spell deal 4 damage to them" (Risk Factor); a chosen,
    untargeted opponent (Sauron's Ransom); "you choose for each player"
    (Mythos of Snapdax); per-player zone actions (exile then return per
    player, Living End; "exile all cards from target player's library,
    then that player shuffles their hand", Jace, the Mind Sculptor).
  - Cost modifiers (about 25): taxes granted to creatures (Jubilant
    Skybonder); an ability tax by target
    (Kopala, Warden of Waves); "until your next turn" for opponents (Tax
    Collector, Elspeth Conquers Death); kicked spells (Vine Gecko); a
    conditional activation-cost increase joined to a spell increase
    (Tithe Taker); equip reductions joined to other statics (Éowyn, Lady
    of Rohan; Nahiri, Storm of Stone); a cap on a self reduction
    (Valiant Changeling); colored-only reductions (Bard Class); counts
    (Hum of the Radix, Hollow One, The Balrog, Durin's Bane, Locket of
    Yesterdays, Shadow of Mortality, Obsidian Charmaw, Embalmer's
    Tools); the March cycle's exile count; Thick-Skinned Goblin, Carth
    the Lion, Tezzeret, Betrayer of Flesh, Kentaro, the Smiling Cat,
    Damping Sphere, Chorus of the Conclave, Academy Loremaster.
  - Keywords (about 25): granting extort or afterlife N (Pontiff of
    Blight, Indebted Spirit) and ripple (Thrumming Stone); "the same is
    true for" with landwalk, protection or other conditions (Concerted
    Effort, Majestic Myriarch, Cairn Wanderer, Death-Mask Duplicant,
    Eater of Virtue, Urborg Scavengers, Soulflayer, Bleeding Effect);
    protection from a mana value or from the chosen quality (Mistmeadow
    Skulk, Lavabrink Venturer); a choice of hexproof or indestructible
    (Linvala, Shield of Sea Gate); "hexproof from blue and from black"
    for you (Veil of Summer); vanishing granted (Maelstrom Djinn);
    mutate (Pollywog Symbiote); the greatest mana value among all
    creatures (Favor of the Mighty); the qualifier of a three-way target
    list (Thraben Exorcism); "each battle they protect" (Joyful
    Stormsculptor); granted abilities naming the Aura or Equipment
    (Heliod's Punishment, Hankyu); Xathrid Gorgon; The Book of Exalted
    Deeds.
  - Back-references and recipients (about 20): lands a search or target
    put down becoming creatures (Nissa, Worldwaker; Nissa, Vastwood
    Seer; Liege of the Tangle); a conditional type added to a returned
    card or a target land (Lim-Dûl the Necromancer, Captain's Hook,
    Voldaren Bloodcaster); an untargeted creature chosen on resolution
    as a recipient (Wicked Guardian, Call of the Death-Dweller, Wicked
    Slumber, Kitsune Mystic's back face); the target named by its full
    filter after "that" (Emeria Shepherd; "return that creature" for the
    card an attack trigger put down, Ilharg, the Raze-Boar); "another
    target player" (Biomantic Mastery); player groups ("each of that
    player's opponents", Heartwood Storyteller; "each opponent who has
    three or more poison counters", Phyrexian Atlas); "at the beginning
    of their next upkeep" (Phytotitan); one shuffle of the source and
    the graveyard (Elixir of Immortality); "you own" on an exiled-with
    choice (Bottled Cloister); the discarded batch (Toluz, Clever
    Conductor); an ability granted by a cast trigger kept by the
    permanent (Thief of Existence); "each other creature that player
    controls" in a spell (Flames of the Raze-Boar); the Hofri Ghostforge
    link (section 2).
  - Reveals, digs and searches (about 20): reveal until N cards (Fathom
    Trawl, Mind Funeral, Mind Grind, Mirko Vosk, Mind Drinker, Old
    Stickfingers, Mass Polymorph); reveal-until outcomes (Spoils of the
    Vault, Tunnel Vision, Abundant Harvest, Sméagol, Helpful Guide);
    revealed hand destinations (Vendilion Clique, Agonizing Memories,
    Psychotic Episode); a reflexive trigger on revealed cards
    (Calibrated Blast); a wish with a filter
    (Glittering Wish); "the revealed card" wordings (Lost in the Woods,
    Underrealm Lich); one card each from an exiled or revealed set at
    random (Dementia Sliver); an impulse dig of an opponent's library
    (Thief of Sanity).
  - Coin flips, dice and repeats (about 20): "If you lose the flip" as a
    condition (Goblin Archaeologist, Tide of War, Scoria Wurm, Invert
    Polarity, Goblin Bangchuckers, Wirefly Hive, Frenetic Sliver, Ral,
    Monsoon Mage // Ral, Leyline Prodigy); heads or tails (Odds //
    Ends); flipping until a loss (Fiery Gambit, Mirror March); a flip
    per creature (Rakdos, the Showstopper); "you may roll again" and a
    modified roll (Delina, Wild Mage; The Deck of Many Things); "repeat
    this process any number of times" (Ad Nauseam, Kindle the Carnage);
    a negated condition on the last exiled card (Rally the Horde); "two
    nonland cards that share a color" (Sphinx's Tutelage); "repeat this
    process for an enchantment and a planeswalker" (Invoke Despair,
    Linessa, Zephyr Mage); "proliferate twice" (Ezuri, Stalker of
    Spheres).
  - Win, loss and life (about 20): a land of each basic type and a
    creature of each color (Coalition Victory); devotion against library
    size (Thassa's Oracle); cards named this in four zones (Hedron
    Alignment); eight artifacts with one name (Mechanized Production);
    six mana values revealed (Atemsis, All-Seeing); another spell of
    this name cast this game (Approach of the Second Sun); exactly 13
    life (Triskaidekaphobia); each player this creature attacked this
    turn loses (Angel of Destiny); shuffling hand, graveyard and
    permanents into the library (Sway of the Stars, Lich's Mirror); an
    extra turn with "during that turn" effects (Alchemist's Gambit); an
    emblem with a damage trigger (Chandra, Awakened Inferno); Enduring
    Angel, Sigarda's Splendor, Lolth, Spider Queen ("the difference"),
    Vraska, Betrayal's Sting, Pain's Reward, Plague of Vermin, Reverse
    the Sands, Torgaar, Famine Incarnate, Tamiyo, Collector of Tales.
  - Single cards: Sinuous Striker (the snapshot's Oracle text lacks its
    eternalize line); Sanctifier
    en-Vec's black or red cards; Profaner of the Dead's exploited
    creature's toughness; Alms Beast's grant to blocking or blocked
    creatures; Sage's Reverie (section 2); Thieving Skydiver's "Kicker
    {X}. X can't be 0."; Angrath, Minotaur Pirate's last-known total
    power; Ogre Marauder's quoted "can't be blocked" with an
    unless-sacrifice; Nix's target spell with no mana spent; Cauldron's
    Gift's choose-then-return; Kaya's Guile (entwine on "choose two");
    Urza, Lord Protector's meld with a noncreature; Instrument of the
    Bards ("if that card is legendary" after a search by harmony
    counters); Weatherlight Compleated ("Then draw a card if it has
    seven or more phyresis counters on it. If it doesn't, scry 1.");
    Tolarian Contempt ("for each opponent, choose up to one target
    creature they control"); Pious Kitsune ("if a creature named X is on
    the battlefield"); Imminent Doom ("deals that much damage" in a cast
    trigger with a mana value bound); Keen-Eared Sentry (one venture
    each turn for opponents); Cosmos Charger (foretell cheaper and at
    any time); Colfenor's Plans ("Skip your draw step"); Inspired Idea
    (hand size as an effect); Whisperwood Elemental ("face-up");
    Lightform and Rageform (becoming an Aura); Deathmist Raptor and
    Ashcloud Phoenix (face down to the battlefield); Vesuvan
    Shapeshifter (a copy until turned face down); Living Lore (an
    as-enters exile setting its power); Borborygmos and Fblthp ("twice
    that much"); Extinction Event (exile each creature of the chosen
    quality); Saffi Eriksdotter (a delayed "put into your graveyard" on
    a target); Polukranos, World Eater and Sarkhan the Masterless ("each
    of those creatures deals" / "each Dragon you control deals"); "You
    may look at that card for as long as it remains exiled" after a
    face-down exile (Jacob Hauken, Inspector; Rogue Class; Intet, the
    Dreamer); Apple of Eden, Isu Relic; Siphon Insight's face-down
    split; Pyxis of Pandemonium's per-player put; The Mightstone and
    Weakstone's two-mana restriction; Treasure Chest (labeled d20 rows);
    Guardian of the Ages ("if this creature has defender").
- **Wave of 2026-12-10: what is left in Modern.** The wave's 49 card
  batches (`report-c00` to `report-c48`) reported 1,465 Modern cards (82
  accepted, 1,383 left); the left were split into 17 missing-rule groups
  (each with a second pass) and six `RENDER:` wording lists, and the
  2026-12-08 lists got second feature passes (feature-04b to 14b). 679
  of the reported cards are still not in `cards/`, and 170 cards the
  second feature passes left are named only in their notes: 849 in all,
  every one named below. Grouped by the rule each still needs, from the
  build agents' `Missing` notes where one names the card, else the batch
  report; a card may need more than one rule, and counts are
  approximate. The older entries above were trimmed only of what the
  agents' `Fixed` notes name: the wave of 2026-12-08's entry alone still
  names about 250 cards that are in `cards/` now.
  - Combat (about 55): forced attacks at a player or planeswalker
    (Alluring Siren, Public Enemy, Gideon Jura, Trove of Temptation);
    the controller choosing blocks or attacks (Brutal Hordechief, Master
    Warcraft); non-mana attack costs (Floodtide Serpent, Norn's Annex,
    Leviathan); "creatures attacking enchanted player" (Curse of
    Hospitality); excess-damage and damage-recipient triggers (Fall of
    Cair Andros, Arashin War Beast, Briarbridge Patrol, Circle of
    Affliction, Elesh Norn // The Argent Etchings, Rampaging Raptor,
    Vengeful Pharaoh, Zurgo and Ojutai); spell-damage source triggers
    (Bloodfeather Phoenix, Flame Channeler // Embodiment of Flame);
    targets by combat history (Time to Reflect, You Cannot Pass!, Gaze
    of the Gorgon, Trial // Error, Triton Tactics); blocked-by memory
    and re-blocks (Ride Down, Balduvian Warlord); "attacked or blocked
    since your last upkeep" (Shape of the Wiitigo); a conditional attack
    requirement on a whole declaration (War's Toll); an additional
    beginning phase (Shadow of the Second Sun); per-turn damage records
    (Admiral Beckett Brass's three Pirates, Grisly Sigil's noncombat
    damage, Shelob, Child of Ungoliant's "dealt damage by a Spider");
    "with a legendary Equipment attached" (Kassandra, Eagle Bearer); a
    joint subject "this and target Frog" (Tatsunari, Toad Rider); one
    rule each: Nacatl War-Pride, Slayer's Cleaver, Tromokratis, Guile,
    Master of Cruelties, Kemba's Legion (a counted "can block an
    additional"), Ensnaring Bridge, Flowering Lumberknot, Savage Punch
    (a labeled pump before the fight), Lolth, Spider Queen (an emblem's
    wording).
  - Turn history and casting bans (about 10): two spells a turn and only
    on your turn (Fires of Invention); "can't be countered by blue or
    black spells this turn" and creature spells uncounterable this turn
    (Autumn's Veil; Domri, Anarch of Bolas; Veil of Summer); an oil
    counter removed this turn (Churning Reservoir); a modal head with a
    shared sentence (Genku, Future Shaper); abilities of a permanent
    whose ability was countered (Trickbind); per-name cycles this game
    (Yidaro, Wandering Monster).
  - Mutate leftovers, face-down and multi-face cards (about 30): mutate
    is in (w28-rules-01); its cards need one more rule each: a target
    count from "times this creature has mutated" (Archipelagore), exile
    until N permanent cards (Auspicious Starrix), until a nonland
    permanent card, to the battlefield or hand (Illuna, Apex of Wishes),
    targets with total power 10 or less (Nethroi, Apex of Death), a "has
    mutate" spell quality (Pollywog Symbiote); Essence Symbiote,
    Mysterious Egg and Zagoth Mamba should now be writable (not tried).
    Face down: exiles with a look permission, a counter or a pile (Apple
    of Eden, Isu Relic; Intet, the Dreamer; Vivien, Champion of the
    Wilds; The Dragon-Kami Reborn // Dragon-Kami's Egg; Shared Fate's
    draw replacement), from the hand as 5/5 artifacts (Tezzeret, Cruel
    Machinist), choices "as this is turned face up" (Aquamorph Entity,
    Vesuvan Shapeshifter), a manifestation counter (Arbiter of the
    Ideal), choosing face-up exiled cards (Mirror of Fate). Other faces:
    meld with an attacking or a land partner (Mishra, Claimed by Gix;
    Titania, Voice of Gaea), a flip card returned flipped (Homura, Human
    Ascendant // Homura's Essence), transform as a lose-the-game
    replacement (Enduring Angel // Angelic Enforcer), a "double-faced
    card" filter (Overgrown Pest), "opponent or battle" targets (Ayara,
    Widow of the Realm // Ayara, Furnace Queen), "since your last turn"
    damage (Invasion of Fiora // Marchesa, Resolute Monarch), a copy
    exception with the source's P/T (Hulking Metamorph), a processor
    bound to the target player (Memory Theft), X fixed by the imprinted
    card (Soul Foundry), an imprint of a filtered hand card
    (Spellbinder).
  - Exile records, suspend and linked cards (about 30): "suspended card"
    in choices, costs and groups (Clockspinning, Jhoira's Timebug, Rift
    Elemental, Dust of Moments); suspending a card a cost exiled and
    granting exiled cards abilities (Jhoira of the Ghitu; Uvilda, Dean
    of Perfection // Nassari, Dean of Expression; Cosima, God of the
    Voyage // The Omenkeel); a dies replacement with egg counters and
    its trigger from exile (Darigaaz Reincarnated); keywords copied from
    linked cards as families (Death-Mask Duplicant, Eater of Virtue,
    Soulflayer); the last exiled creature's P/T and types (Duplicant);
    turning exiled cards face up, counters by name, copies of linked
    cards (Grimoire Thief, Jester's Scepter, Pyxis of Pandemonium, Uba
    Mask, Eye of the Storm, Panoptic Mirror, Wizard's Spellbook);
    exile-until variants (Quarantine Field's target count from counters,
    Out of Time's phasing, Idol of Endurance from a graveyard); foretold
    counts and "card with foretell" (Niko Defies Destiny); one form
    each: Ashiok, Nightmare Weaver (a placement with mana value X),
    Azor's Gateway // Sanctum of the Sun (five different mana values
    exiled), Brothers Yamazaki (the legend rule suspended), Corrupted
    Grafstone (a color among graveyard cards), King Narfi's Betrayal
    (one exile per graveyard).
  - Mana (about 20): spend-as-though variants (Abstruse Appropriation,
    Celestial Dawn, Draugr Necromancer, Kotose, the Silent Spider);
    restriction and filter wordings ("a spell that has freerunning",
    Brotherhood Headquarters; "could produce {C}" in an `or`, Break the
    Ice; colored symbols in a mana cost, Omnath, Locus of All); devotion
    and chroma (Altar of the Pantheon's modifier, Mogis's Marauder's
    up-to-X targets, Sanity Grinding over revealed cards); adding an
    object's mana cost (Elemental Resonance); mana-ability rules
    (Damping Sphere; Tazri, Stalwart Survivor; Rings of Brighthearth's
    "whenever you activate an ability"; Domri, Chaos Bringer's riot
    rider); "players can't pay life" to cast (Karn's Sylex); {C} spent
    (Wumpus Aberration); Academy Manufactor (one of each token),
    Acolyte's Reward (a prevention with damage to a target), Blessing of
    Frost (an untargeted distribution by a count), Ingenious Mastery
    ("an opponent creates ... and they scry").
  - Power and toughness (13): a base P/T set to twice a revealed card's
    (Amplifire); per-artifact equip {X} (Bludgeon Brawl); conditional or
    new-count characteristic-defining P/T (Gaea's Liege; Gutter Grime;
    Spark Rupture's loyalty counters); separate amounts in a create or
    becomes (Soul Separator, Woodcaller Automaton); an X chosen by an
    effect (Myr Battlesphere); modes as parameters of one sentence (Wild
    Shape); lethal damage by power (Zilortha, Strength Incarnate); "for
    as long as you control this Saga" and free casts from hand
    (Jin-Gitaxias // The Great Synthesis); hand size at the start of the
    turn (Mindstorm Crown); attacks this turn per creature (Moraug, Fury
    of Akoum).
  - Randomness (about 15): a mode, target or pile at random (Outlaws'
    Merriment, Chef's Kiss, Whims of the Fates); a filtered pick among
    random exiles, then a copy (Capricious Hellraiser); a random
    creature to the battlefield (Kheru Lich Lord); roll again and die
    modifiers (Delina, Wild Mage; The Deck of Many Things); "flip that
    many coins" (Yusri, Fortune's Flame); "if this permanent is on the
    battlefield" (Frenetic Sliver); emerge from an artifact
    (Crabomination); a put creature as a reflexive source (Vivien's
    Invocation); "that player discards it" after a random reveal
    (Dementia Sliver); a random number and protection from the other
    mana values (Haktos the Unscarred).
  - Player rules (about 30): loyalty abilities of other planeswalkers
    (Nicol Bolas, Dragon-God; Kasmina, Enigma Sage); twice this turn
    with a choice among a damage batch (Kaito, Dancing Shadow); bans on
    paying life or sacrificing as a cost (Angel of Jubilation; Yasharn,
    Implacable Earth); bans keyed to what a player did this turn or to a
    count (Angelic Arbiter, Lavinia, Azorius Renegade, Inventive
    Iteration // Living Breakthrough, Sen Triplets); a paid exemption
    from a static (Leonin Arbiter); untap-step choices (Storage Matrix);
    per-player sacrifices and choices (Catch // Release, Rite of Ruin,
    Restore Balance, Descent into Madness, Vaevictis Asmadi, the Dire,
    Thieves' Auction, Wheel of Potential, Conundrum Sphinx, Patriarch's
    Bidding); each player paying life in turn (Plague of Vermin); "each
    player this creature attacked this turn" (Angel of Destiny); the
    player with the most cards (Sokenzan Renegade); a chosen opponent
    and "the difference" (Slithermuse); poison by an amount (Etali,
    Primal Conqueror // Etali, Primal Sickness); as-enters sacrifice any
    number (Devouring Hellion); a reflexive "when you play a card this
    way" (Fires of Mount Doom); next-event alternatives (Repeated
    Reverberation); a mana ability resolving as a trigger (Tyvar the
    Bellicose); an eternalize or embalm activation trigger (Vizier of
    the Anointed).
  - Keywords (about 55): offering (Patron of the Orochi); aura swap
    (Arcanum Wings); recover with a life cost (Garza's Assassin); valor
    counters (Intrepid Adversary); keywords granted to spells or cards
    (Ezio Auditore da Firenze's freerunning, Falkenrath Gorger's
    madness, Varolz, the Scar-Striped's scavenge, Pontiff of Blight's
    extort, Skrelv, Defector Mite's toxic); `same has for` with landwalk
    and protection families or a graveyard condition (Concerted Effort,
    Bleeding Effect); protection or hexproof from new qualities (Riders
    of Gavony's chosen type, Spectra Ward's "doesn't remove Auras",
    Volatile Stormdrake's "activated and triggered abilities", Geyadrone
    Dihada's corruption counters); variable echo, evoke, kicker and
    casualty (Volcano Hellion, Thick-Skinned Goblin, Endurance, Thieving
    Skydiver, Ob Nixilis, the Adversary); kick counts as target counts
    (Strength of the Tajuru, Temporal Firestorm, Voyager Drake); entwine
    on "choose two" (Kaya's Guile); convoked creatures as a dig bound
    (Knight-Errant of Eos); filters "with unearth", "Aura card with
    enchant creature", "if it exploited" (Meticulous Excavation,
    Tallowisp, Silumgar Scavenger); attach restrictions (Konda's Banner,
    Consecrate Land; Luxior, Giada's Gift's equip planeswalker); statics
    with a combat relation (Alms Beast); per-color grants in one pump
    (Aurelia, Exemplar of Justice); "both gain your choice" (Ballroom
    Brawlers); one rule each: Ashes of the Abhorrent (a graveyard
    activation ban), Avacyn's Judgment (madness-paid damage over the
    same targets), Drizzt Do'Urden (power greater than the source's),
    Everlasting Torment (all damage as wither), Goliath Hatchery (total
    toxic value), Hellkite Hatchling (devoured), Jacob Frye (copy an
    exiled card to cast), Joint Assault (the soulbond partner), Joyful
    Stormsculptor ("each battle they protect"), Lightning Storm (an
    ability of a spell on the stack), Mirror-Shield Hoplite (backup
    targeting), Monument to Perfection (toxic 9 in a becomes), Odric,
    Blood-Cursed (distinct keywords among a group), Shah of Naar Isle
    (echo paid), Student of Elements // Tobita, Master of Winds ("when
    this has flying"), Takeno, Samurai General (bushido points), Walk
    the Aeons (buyback sacrificing three), Zabaz, the Glimmerwasp
    (counters put by modular), Zareth San, the Trickster (a
    ninjutsu-like activation), Sinuous Striker (the snapshot's Oracle
    text lacks eternalize).
  - Entering (14): as-enters exiles from graveyards with links (Living
    Lore, Sutured Ghoul, Dermotaxi), imprint then copy with X its mana
    value (Elite Arcanist); noted values (Long List of the Ents,
    Sigarda's Splendor); copy exceptions (Moritte of the Frost, Vizier
    of Many Faces' embalm); Infinite Reflection (only "When this Aura
    enters attached to a creature" is missing); a type granted by an
    entering replacement (Master Biomancer); riders on the next creature
    spell (Savage Summoning); "when an exiled card enters this way"
    (Lagrella, the Magpie); token copies of graveyard cards (Grist,
    Voracious Larva // Grist, the Plague Swarm); half a library and a
    variable annihilator (Ulamog, the Defiler).
  - Delayed triggers and durations (about 20): paying "before that step"
    (Quenchable Fire, Glass Asp); delayed returns of several or other
    players' objects (Endless Whispers, Magus of the Jar, Rescue from
    the Underworld, Flickerform, Glimpse the Impossible); "for as long
    as this remains tapped" (Giant Oyster); one each: World at War
    (after the second main phase), Chancellor of the Annex (an
    opening-hand trigger on each opponent's first spell), Glorfindel,
    Dauntless Rescuer ("choose one and"), Suncleanser (player counters),
    Biomancer's Familiar (next-time adapt), Hurkyl, Master Wizard (a dig
    per card type cast), Monk Class (a granted cast ability), Conduit of
    Worlds ("you can't cast additional spells this turn"), Havengul Lich
    and Quicksilver Elemental (gaining another card's activated
    abilities), Cherished Hatchling (a spell gaining a quoted trigger),
    Chandra, Fire of Kaladesh // Chandra, Roaring Flame (its own damage
    this turn).
  - Casting from new places and cost changes (about 95): another
    player's library, hand or graveyard (Knowledge Exploitation,
    Grinning Totem, Xanathar, Guild Kingpin, Mindleech Mass, Reversal of
    Fortune, Diluvian Primordial, Ashiok, Nightmare Muse, Spellshift,
    Plargg and Nassari, Omen Machine); outside the game (Research //
    Development, Spawnsire of Ulamog, Invasion of Arcavios // Invocation
    of the Founders); free or {1} casts with filters (Invoke Calamity,
    Finale of Promise, Kaya the Inexorable, Jadzi, Oracle of Arcavios //
    Journey to the Oracle, Ziatora's Envoy, Serra Paragon, One with the
    Multiverse, Chandra, Pyromaster, Garth One-Eye, Master of
    Predicaments, Spark of Creativity, Panglacial Wurm, Kethis, the
    Hidden Hand, Viral Spawning, Mavinda, Students' Advocate); "you may
    play up to two of those cards" and "mana value less than X" (March
    of Reckless Joy, March of Burgeoning Life); cast only from the
    graveyard (Haakon, Stromgald Scourge); a played card entering tapped
    (Jorn, God of Winter // Kaldring, the Rimestaff); cost changes by
    target, kick, first activation, starting life or spell mana value
    (Kopala, Warden of Waves, Vine Gecko, Tezzeret, Betrayer of Flesh,
    Shadow of Mortality, Kentaro, the Smiling Cat, Chorus of the
    Conclave, Qasali Ambusher, Ward of Bones); new cost parts (Mechtitan
    Core, The Book of Vile Darkness, Hankyu, Rakdos Riteknife, Weight of
    Conscience, Falco Spara, Pactweaver, Bloodthirsty Adversary's
    repeated payment); X fixed by an exiled card (Prototype Portal);
    counts over targets or discards (Command the Dreadhorde, Nahiri's
    Wrath, Comet Storm's target per kick); one each: Hedron Alignment
    (reveal your hand as an effect), Hunting Wilds (lands put this way
    become creatures), Magewright's Stone ({T} in an activated cost),
    Sasaya, Orochi Ascendant // Sasaya's Essence (seven land cards in
    hand). From feature-04b's costs list (not attempted for budget
    unless noted): cumulative upkeep that chooses, flips or gains
    control (Sheltering Ancient, Jötun Grunt, Herald of Leshrac,
    Karplusan Minotaur); "activate only as an instant" on a mana ability
    (Diamond Lion); variable energy payments (Confiscation Coup, Jolted
    Awake, Die Young, Suppression Ray // Orderly Plaza, Chthonian
    Nightmare, Primal Prayers); pay any amount of life (Karn, Living
    Legacy; Leyline Tyrant; Plunge into Darkness; Vizkopa Confessor;
    Mask of Griselbrand); X capped by life gained (Well of Lost Dreams);
    sacrifice-all costs (Soulblast, Tomb of Urami); other cost kinds
    (Mossbridge Troll, Psychic Overload, Nivmagus Elemental, Dusk
    Mangler, Thelon of Havenwood, Void Maw, Back from the Brink, Sphinx
    of the Chimes, Illuminated Folio, Ion Storm, Corpseweft, Emrakul's
    Evangel, Nethergoyf, Detective's Phoenix, Light Up the Night, Heart
    of Kiran, Hand of Vecna, Thran Portal, Nimble Hobbit, Remorseless
    Punishment, Killing Wave, Disruption Aura, Emrakul, the World Anew,
    Blood Funnel, Devouring Greed).
  - Replacements and prevention (about 45): optional replacements on a
    static or a group (Pulmonic Sliver, Abundance, Jinnie Fay, Jetmir's
    Second's choice of two tokens); new events: energy (Izzet
    Generatorium), poison (Melira, the Living Cure), learn from the
    graveyard (Retriever Phoenix), surveil count (Enhanced
    Surveillance), searches (Aven Mindcensor), losing the game (Lich's
    Mirror), a draw for any player or with effects (Zur's Weirding,
    Urabrask, Heretic Praetor), a discard by an opponent's effect
    (Nephalia Academy); prevention groups and targets (Kitsune
    Palliator's "each creature and each player", Wojek Apothecary's
    radiance group, Cautery Sliver's "player, planeswalker, or Sliver
    creature", Cover of Winter, Honorable Passage's source color, Ria
    Ivor, Bane of Bladehold's one-shot shields for players); graveyard
    destination replacements with new filters or outcomes (Abandoned
    Sarcophagus, Anafenza, the Foremost, Sanctifier en-Vec, Dauthi
    Voidwalker's void counter, Kumano Faces Kakkazan // Etching of
    Kumano, Dearly Departed from the graveyard); damage replaced by
    effects or redirected (Ascent of the Worthy, Sokrates, Athenian
    Teacher, Flames of the Blood Hand's life-gain lock); "instead" over
    divided targets or a revolt (Shatterskull Smashing // Shatterskull,
    the Hammer Pass, Fatal Push), after a clash (Whirlpool Whelm), with
    an attacked battle (Rampaging Geoderm); one each: Alchemist's Gambit
    (riders on the extra turn), Armament of Nyx (an "otherwise"
    prevention), Bewitching Leechcraft (an untap replacement), Crafty
    Cutpurse (tokens created under your control), Elemental
    Expressionist (a granted leave replacement), Fatespinner (an
    opponent chooses a step to skip), Feather, the Redeemed (exile a
    spell as it resolves), Gemstone Caverns (opening hand), Rankle and
    Torbran ("choose any number"), Soulfire Grand Master (a next-time
    spell to hand), Urabrask // The Great Work (casting from any
    graveyard).
  - Digs, searches and reveals (about 80): another player's digs,
    searches and reveal sequences (Guild Feud; Lonis, Cryptozoologist;
    Talent of the Telepath; Dimir Machinations; Psychotic Episode;
    Allure of the Unknown; Covenant of Minds; Dubious Challenge; Deliver
    Unto Evil; Wake to Slaughter; Dreams of Steel and Oil; Rakdos
    Augermage; Sin Prodder; Vexing Arcanix; Pandemonium; Kozilek, the
    Broken Reality; Yavimaya Dryad; Dichotomancy; Jace, Architect of
    Thought; Sphinx Ambassador; Head Games; Karn, Scion of Urza; Gollum,
    Scheming Guide; Timesifter); reveal-until with a chosen name or
    kind, a count or a bound (Abundant Harvest, Spoils of the Vault,
    Tunnel Vision, Thought Dissector, Mind Grind, Invasion of Alara //
    Awaken the Maelstrom, Codie, Vociferous Codex); per-player digs and
    shuffles (Over the Top, Wandering Archaic // Explore the Vastlands,
    Glimpse of Tomorrow, Warp World, The Great Aurora, Worldpurge,
    Evelyn, the Covetous); dig take shapes (Niv-Mizzet Reborn, Green
    Sun's Twilight, Eivor, Wolf-Kissed, Birthing Ritual, Eladamri,
    Korvecdal, Stomping Slabs, Petals of Insight, Alrund, God of the
    Cosmos // Hakka, Whispering Raven); search filters and destinations
    (Protean Hulk's total mana value, Threats Undetected's different
    powers, Ecological Appreciation, Emergent Ultimatum, Hiveheart
    Shaman, Clarion Ultimatum, Verdant Mastery's three-way split,
    Chandra, Heart of Fire's two zones, Sword of Hearth and Home, Anchor
    to Reality); Auras put attached with a filter (Sovereigns of Lost
    Alara, Auratouched Mage, Light-Paws, Emperor's Voice, Curse of
    Misfortunes); mill then choose (Saruman of Many Colors, Gyruda, Doom
    of Depths' even mana value); one each: Ashiok, Dream Render (an
    opponents-only search lock), Fblthp, the Lost (entered from your
    library), Florian, Voldaren Scion (an impulse count), Fraying Sanity
    (enchanted player and an owner's count), God-Eternal Kefnet and
    Keranos, God of Storms (reveal as drawn), Kianne, Dean of Substance
    // Imbraham, Dean of Theory (study counters on exiled cards),
    Mordenkainen (exchange hand and library), Serene Remembrance
    (targets from a single graveyard), Sunbird's Invocation (a reveal by
    the spell's mana value), The Temporal Anchor (a scry-bottom
    trigger).
  - Graveyards (about 40): returns of new shapes (Long Rest's different
    mana values, Gruesome Menagerie, Breach the Multiverse, Storm
    Herald, Bruna, Light of Alabaster, Danitha, Benalia's Hope,
    Retether, Cosmic Rebirth, Bound // Determined, Mission Briefing,
    Watchers of the Dead, Lich's Mastery); an opponent choosing a card
    from a graveyard (Scrounge, Shrouded Lore, The Kami War // O-Kagachi
    Made Manifest); statics and grants for graveyard cards (Yixlid
    Jailer, Embalmer's Tools, Ashes of the Fallen, Cairn Wanderer,
    Tomik, Distinguished Advokist, Maestros Ascendancy, Spellweaver
    Volute's enchant card in a graveyard); an ability usable from the
    battlefield or the graveyard (Skyblade's Boon); filters and
    conditions ("wasn't put there this combat", Storrev, Devkarin Lich;
    cycled or discarded this turn, Shadow of the Grave; first time each
    turn, Crawling Sensation; a targeted card's owner's empty graveyard,
    Nezumi Graverobber // Nighteyes the Desecrator; a controller's
    graveyard size, Lullmage's Domination and Drown in the Loch; six
    card types, Happily Ever After; memory counters, Altaïr Ibn-La'Ahad;
    the source dying or another artifact, Scrap Trawler; a mixed target,
    Endless Detour; total mana value exiled as a cost, The Capitoline
    Triad; same-name count per spell, Locket of Yesterdays; Nissa of
    Shadowed Boughs' one counter); Chandra's Phoenix's source filter;
    Moonlight Bargain's per-card choice.
  - Counts and "this way" references (about 35): per-created-token
    attach (Reckless Crew); a choice per basic land type (Sundering
    Titan); the group affected this way under overload (Fangs of
    Kalonia, Rise and Shine); per-object "unless that player pays" (Cut
    the Tethers, Sword-Point Diplomacy); losing protection, shroud and
    ward (Shay Cormac); permanent-or-opponent targets and counters on
    players (Price of Betrayal, Etched Slith); a count across repeat
    passes (Demonlord Belzenlok); a sacrifice counted by a filter (Din
    of the Fireherd: the form doesn't parse); a copy per other creature
    it could target (Ink-Treader Nephilim); "can't cause you to discard"
    (Tamiyo, Collector of Tales); a count as the spell was cast (Lethal
    Exploit); counter-kind moves and choices (Goldberry, River-Daughter,
    Dismantle, Exotic Pets); copies of destroyed artifacts made by the
    caster (Red Sun's Twilight); alternating exile (Struggle for
    Sanity); targets with different mana values (Agadeem's Awakening //
    Agadeem, the Undercrypt); `loyalty X` (Nissa, Steward of Elements);
    per-mana-value choices (Queen Kayla bin-Kroog); "spell or ability
    that targets you" (Siren Stormtamer); split dig destinations (Hew
    the Entwood); one exile over three sources (Sphere of Annihilation);
    different mana values revealed (Atemsis, All-Seeing); copies of
    tokens with different names (Battle for Bretagard); the lowest life
    total (Loxodon Peacekeeper); an untargeted choice of four and a
    random destroy (Haphazard Bombardment); damage from a tapped group
    (Master of the Wild Hunt); "other than that player" (Curse of
    Surveillance); an earlier group as a source (Alpha Brawl); lands a
    player owns from exile (Oblivion Sower).
  - Trigger events and conditions (about 55): characteristics outside
    the battlefield (Grist, the Hunger Tide); control by a non-owner
    (Bronze Bombshell); "or becomes the target of an Aura spell" (Brine
    Comber // Brinebound Gift); a final chapter resolving (Tom
    Bombadil); doubling X on the stack (Unbound Flourishing); the
    creature a destroyed Equipment was attached to (Unforge); trigger
    doubling or countering by source or event (Echoes of Eternity,
    Gandalf the White, Strict Proctor); a counter threshold and half the
    counters (Ochre Jelly); counters on exiled cards (Etrata, the
    Silencer); pay any amount of life (Necrodominance); a lesser free
    cast sharing a type (Baral and Kari Zev); the triggering spell as a
    source (Sorcerer Class); a targeting source's name (Skophos
    Maze-Warden); creatures tapped this way (Urge to Feed); counters
    removed from among creatures (Galloping Lizrog); the least power
    (Porphyry Nodes); returning as an Aura (Old-Growth Troll); one each:
    Shuriken, Isildur's Fateful Strike, Evershrike, The Creation of
    Avacyn, Orvar, the All-Form, Ob Nixilis, Captive Kingpin,
    Borborygmos and Fblthp, Heliod's Punishment, Akiri, Fearless
    Voyager, Dog Umbra, Mishra, Lost to Phyrexia ("choose three" of
    six), Helm of Kaldra, Kitsune Mystic // Autumn-Tail, Kitsune Sage,
    Dancing Sword, Voldaren Bloodcaster // Bloodbat Summoner, Knowledge
    Pool, Inferno of the Star Mounts, Quicksilver Fountain, Multiple
    Choice, Firesong and Sunspeaker, Springheart Nantuko (each as
    w28-rules-16b's notes say). From feature-06b's list (not attempted
    for budget unless noted): a counter put on any creature or of a kind
    (Bloodcrazed Hoplite, Flourishing Defenses); "put into a graveyard
    from a library" with dies (Dreadhound); "casts or copies" (Mage
    Hunter); from anywhere other than the hand (Ghostly Pilferer); exile
    batches from libraries and graveyards (Rakshasa Vizier,
    Stonebinder's Familiar); the first time each turn (Erdwal
    Illuminator, Valiant Rescuer); a creature you control exploits
    (Skull Skaab); evolves and trains (Renegade Krasis, Savior of
    Ollenbock); a power comparison (Pelt Collector); "or enters
    transformed" (Corruption of Towashi); the exile half of a granted
    "dies or is put into exile" return (Ashnod's Intervention, section
    2).
  - Targets, subjects and choices (about 75): targets chosen by an
    opponent (Arena, Magus of the Arena, Evangelize, Mausoleum Turnkey,
    Magus of the Abyss, Necrotic Plague); "choose a player. That player
    adds" (Valleymaker, Spectral Searchlight); another player choosing a
    number or permanent (Choice of Damnations, Teferi, Temporal Pilgrim,
    Torment of Venom); change a spell's target to a given object
    (Perplexing Chimera's exchange, Twist Allegiance's mass exchange);
    the exiled card's name, types or colors and shared types (Thought
    Prison, Mirror Golem, Cemetery Illuminator, Cemetery Prowler,
    Resplendent Marshal, Harness the Storm, Fatal Grudge, Cloudstone
    Curio, Mirror Box, Chrome Replicator, Pyre of Heroes, Tajuru
    Paragon); enter as a copy with an ability (Evil Twin); statics and
    protection keyed to a chosen name, type or player (Alpine Moon,
    Booby Trap, Gideon's Intervention, Runed Halo, Serra's Emissary,
    Conspiracy); an as-enters choice feeding a copy or abilities
    (Metamorphic Alteration, Scheming Fence); untargeted "different
    names" from a graveyard (Eerie Ultimatum); two chosen colors (Tablet
    of the Guilds); piles (Liliana of the Veil); reveal-and-choose forms
    (Distended Mindbender, Talara's Bane); Aura and Equipment
    attachments (Academy Researchers, Artificer's Hex, Bronzehide Lion,
    Daybreak Coronet, Glamer Spinners, Simic Guildmage, Nettlevine
    Blight, Umbra Mystic, Murderous Spoils, Halvar, God of Battle //
    Sword of the Realms); modal heads over the limit (Planewide
    Celebration, Shadrix Silverquill); new target filters ("with greater
    power", Éowyn, Fearless Knight; "spell or ability that targets", Not
    of This World; battle or opponent, Invasion of Regatha // Disciples
    of the Inferno; "except for creatures you control with flying",
    Flame Sweep; non-Zombie "other", In Oketra's Name); one each: Curse
    of the Pierced Heart, Detection Tower, Linessa, Zephyr Mage, Ral and
    the Implicit Maze, Sengir Nosferatu, Xathrid Gorgon, and from
    feature-14b's list (not attempted): Aura Graft, Deification, Liar's
    Pendulum, Mindblaze, Painter's Servant, The Three Seasons.
  - Whole mechanics (19): text changing (Mind Bend, Swirl the Mists,
    Trait Doctoring, Spectral Shift, Glamerdye); another player's turn
    (Mindslaver; Emrakul, the Promised End); restarting the game (Karn
    Liberated); bidding (Pain's Reward); Contraptions (Steamflogger
    Boss); teammates (Imperial Mask); the Ring (Frodo, Sauron's Bane;
    One Ring to Rule Them All); dungeons (Acererak the Archlich,
    Ellywick Tumblestrum, Hama Pashar, Ruin Seeker, Keen-Eared Sentry);
    your commander (Tome of Legends); a mulligan action (Serum Powder).
  - Forms that gate with the wrong meaning (9, section 2): Argentum
    Masticore, Grishnákh, Brash Instigator and Scrap Welder (a bound in
    a reflexive or cost-X target), Hofri Ghostforge, Thief of Existence,
    Mindclaw Shaman, Nightshade Assassin, Selective Snare (the type
    chosen as the spell is cast), Thunderblade Charge (casting itself
    from the graveyard in its own trigger).
  - Wording left by the wording agents (138): the wording lists' cards
    not written, each needing a renderer rule or a form that prints the
    Oracle text. Copies and pronouns: Absorb Identity, Augmenter
    Pugilist // Echoing Equation, Blade of Shared Souls, Polymorphous
    Rush, Mercurial Transformation, Jace, Mirror Mage (starting loyalty
    in a copy), Ludevic, Necrogenius // Olag, Ludevic's Hubris, Arna
    Kennerüd, Skycaptain, Ajani's Chosen, Mythos of Illuna, Vesuvan
    Duplimancy; "that spell's controller" and other recipients
    (Bonecrusher Giant // Stomp, Diffusion Sliver, Swans of Bryn Argoll,
    Righteous Authority, Biomantic Mastery's "another target player",
    Bottled Cloister's owner filter, Kaya, Orzhov Usurper's exile count,
    Nissa, Worldwaker's searched lands, Winds of Abandon's overload
    batch); conditions ("if this creature is on the battlefield",
    Durkwood Tracker; "another creature died", Chain Assassination;
    hasn't been exerted, Combat Celebrant; "it entered under your
    control", Hallowed Respite; "if that card is legendary", Instrument
    of the Bards; "if its mana value is equal to", Obscura Ascendancy;
    last-known verse counters, Lost Isle Calling; "if it was enchanted
    or equipped", Koll, the Forgemaster; "attacked or blocked this
    turn", Vizier of Deferment; a double-faced card, Invasion of Pyrulea
    // Gargantuan Slabhorn; three or more cards exiled with this,
    Colfenor's Urn; Bortuk Bonerattle's "Otherwise, put it into your
    hand" for a graveyard target); triggers and statics ("each of your
    postcombat main phases", Sorin of House Markov // Sorin, Ravenous
    Neonate; two events with "during your turn" on the first, Voice of
    Resurgence; no cards in your graveyard, Immortal Coil; put into your
    graveyard from the battlefield, Enigma Sphinx; tapped for mana of
    the chosen color, Caged Sun; first time each turn, Rielle, the
    Everwise; dies "if during combat", Cathedral Membrane; "with the
    greatest mana value" in a static's subject, Favor of the Mighty;
    loyalty abilities only, The Immortal Sun; dredge granted, The
    Necrobloom; a conditional prevention, Thunderstaff, Woolly
    Razorback, Undead Alchemist, Aether Revolt, Winding Constrictor,
    Hostility, Dralnu, Lich Lord; granted emerge, Herigast, Erupting
    Nullkite; Cursed Wombat's once-each-turn grant); two effects or
    durations in one sentence (Legion Warboss, Doors of Durin, Lightning
    Runner, Nahiri, Storm of Stone, Arlinn, the Pack's Hope // Arlinn,
    the Moon's Fury, Liliana of the Dark Realms, Life and Limb, Grand
    Master of Flowers); reflexive and "this way" references (Calibrated
    Blast, Serum-Core Chimera, Invasion of Tarkir // Defiant Thundermaw,
    Cemetery Desecrator, Cerebral Eruption, Unleash the Inferno, Rally
    the Horde, Plumb the Forbidden, Pharika's Spawn, Dragon's Fire,
    Shilgengar, Sire of Famine, Profaner of the Dead's exploited
    toughness); digs, reveals and impulses (Aethermage's Touch,
    Animist's Awakening, Culmination of Studies, Dead Man's Chest, Mass
    Polymorph, Mirror-Mad Phantasm, Mnemonic Betrayal, Nashi, Moon
    Sage's Scion, Unlucky Witness, Spell Queller (its owner casting the
    exiled card), Quintorius, Loremaster, Skyclave Shade, Rashmi,
    Eternities Crafter, Plargg, Dean of Chaos // Augusta, Dean of Order,
    Proteus Staff, Runo Stromkirk // Krothuss, Lord of the Deep,
    Kamahl's Druidic Vow, Kayla's Reconstruction, Kiora, Sovereign of
    the Deep, Search for Glory, Elspeth Resplendent, Emergent Sequence,
    Invasive Surgery, Sauron's Ransom, Goblin Charbelcher); targets and
    groups (Nicol Bolas, God-Pharaoh's player-or-permanent target,
    Thraben Exorcism, Path of Mettle // Metzali, Tower of Triumph,
    Living Inferno's divided bite, Fulgent Distraction, Declaration in
    Stone, Dance of the Manse, Invasion of New Capenna // Holy
    Frazzle-Cannon, Fateful Handoff, Devastating Mastery, Fall of the
    Impostor, Depala, Pilot Exemplar, Face of Divinity, Animation
    Module's player counters, The Animus's memory counters, Kozilek, the
    Great Distortion's discard with mana value X); one each: Aberrant
    Mind Sorcerer (d20 rows), Aurelia's Fury, Banish into Fable, Blood
    on the Snow and Blood Scrivener (and section 2), Cauldron's Gift,
    Curse of Leeches // Leeching Lurker, Defiant Vanguard, Forsworn
    Paladin (mana spent to activate), Imminent Doom, Kogla and Yidaro,
    Liege of the Tangle, Loathsome Troll, Mythos of Nethroi, Mythos of
    Snapdax, Mythos of Vadrok, Paladin of Prahv (forecast),
    Ratonhnhaké꞉ton, Refraction Trap, Roar of Jukai (a splice cost paid
    by an opponent), Sanctum of All, Sensei Golden-Tail, Tamiyo, Field
    Researcher (a delayed "whenever" over several targets), The Aesir
    Escape Valhalla, Urza, Lord Protector (meld), Vraska, Betrayal's
    Sting.
- **Standard is complete** (5,164 of 5,164, twenty-second wave; 5,460
  of 5,460 on the snapshot of 2026-12-01, which added Star Trek). Left
  out by the template author on that snapshot: Graven Abomination
  (its "exile target card from defending player's graveyard" round-trips
  since w28-bugs; the card is not yet written). Near
  the last cards: Angel of Serenity (not Standard) needs only `until
  this leaves` after Aurelia's Vindicator's target group.
- **Mechanics not yet in:** harness, the Everywhere land token (epic,
  offering and mutate are in since the wave of 2026-12-10, companion
  per SYNTAX.md);
  "Each Sliver card in each player's hand has slivercycling {3}" (an
  ability granted to cards in hands, Homing Sliver); "has flying and
  trample if it devoured a creature" (Hellkite Hatchling).
- **"This creature or equipped creature" as a leaves or dies trigger's
  subject** still sees only the equipped creature, not the source (the
  attack, block, and damage forms see both). No card known.
- **Scenario runner, eighteenth wave:** `choose done` doesn't decline a
  library search; `choose decline` does, and SYNTAX names neither
  (`scenarios/m5/bugs18-search-decline.scn`); declining Etrata, Deadly
  Fugitive's "you may cast the exiled card" can't be scripted (`decline`
  and `choose done` don't reach `cast_among`'s offer), so that case is
  untested; an `illegal ... cast "X"` of a card exiled with a permanent
  is found only while the card is in exile, and a line at the same step
  as the spell that exiles it fires while that spell is still on the
  stack (write the `illegal` line at a later step); a permanent set up
  `tapped` untaps in the untap step unless the scenario starts later
  (`start turn 1 A precombat_main`).
- **Scenario runner, fifteenth wave:** `illegal turn 1 A: cast "Choose
  Your Weapon" mode 2 targeting "Hill Giant"` passes as legal though the
  mode's target must have flying and the plain cast is refused: with a
  `mode`, `illegal` doesn't test that mode's targets.
- **Scenario runner, twelfth wave:** `illegal ... choose "X"` never
  fires at a library search's decision; `illegal activate ... x N
  targeting` passes when X has no legal target; a "cast from exile"
  offer is always accepted; a bare token name takes the first token of
  that name ("Spirit" is the 0/0).
- **Scenario runner:** a mana ability can't be scripted as an action
  (the engine offers none at priority; it taps for mana while paying);
  `x N` on a spell cast by a trigger isn't passed on (no corpus card
  pays X for such a cast: the free ones have X 0); a "you may cast the copy", a "you may choose a card from it" or an
  optional take (Pulsar Squadron Ace) can't be declined; `illegal cast
  ... targeting` with two "up to one" targets passes an illegal first
  target as declined (Pull from the Deep); `illegal ... cast "X" mode
  N` doesn't check that mode N is offered (it judges the cast and its
  targets: Call Damage Control's artifact mode with only a creature card
  in the graveyard counts as legal), and `illegal turn N A: trigger "X"
  mode M` fails the scenario ("mode M is not available") instead of
  passing, so `scenarios/m5/modal-choices18.scn` relies on the
  unscripted first option (with X 0 the first set offered is "no
  mode"); `activate` can't tell two
  permanents of one name apart; a fused or aftermath spell's targets
  can't be scripted (`cast_needs` reads the split card's root
  definition; `crates/antikythera-cli/tests/split_cards.rs` drives those).

## 4. Process

- **Wave of 2026-12-10 and 11 (Modern; started 65 minutes before the
  weekly reset at 73.6%, then ran on into the new week to about 43%).**
  Opus agents only. Thirty-six went out at once: six feature agents on
  second passes of the 2026-12-08 groups, and thirty card agents (then
  nineteen more) that each retried 30 of the 1,465 open Modern cards no
  feature agent owned against the forms added since. The card agents
  build nothing, so the machine's limit of six builders does not bound
  them; their reports (82 accepted, 48 wrong-meaning or engine faults,
  271 wording near-misses, 1,066 notes naming the rule missing) became
  the lists for everything after: six wording agents, two bug agents,
  a partition agent, seventeen rule-group agents and eleven second
  passes over what those left, a notes agent and a sweep-fault agent.
  Modern 91.9% -> 95.7% (21,145 -> 22,028 of 23,010), Pioneer 93.2% ->
  96.5%, Timeless 85.7% -> 88.8%, Legacy 75.9% -> 78.6%, Pauper 97.2%
  -> 97.8%; 883 Modern cards. Cards an agent: card batches 0 to 4 of 30
  (1.7 on average); feature second passes 11 to 21; wording 19 to 24;
  first-pass rule groups 15 to 34 (mutate with its face-down cards the
  34); second-pass rule groups 10 to 20; the first bug agent 45. What to
  keep:
  - Last week's budget was mostly lost to the late start: about 10 of
    26 points were spent before the reset. A build agent takes one to
    two hours, so points left with an hour to go can only be spent on
    agents that do not build. The unattended wave now starts as early
    as the points left need (`auto-wave.sh`).
  - About fifty card agents at once each start a 640 MB gate process;
    the swap filled. The frozen binaries now sit behind a wrapper that
    runs at most twelve at a time.
  - New agents branch from a marker (`w28-good`) that moves only after
    a merge has built, gated and passed the scenarios, so none started
    from a broken tip, though four merges did not build as first
    committed. Each of the four was one branch adding a field to every
    triggered ability, delayed trigger or replacement while another
    branch added a new one of those, or two branches defining the same
    variant (`SourceOnBattlefield`, `RemoveSupertype`).
  - Three engine faults were each fixed twice by agents working in
    parallel (the +1/+1 counter cache read, Samite Censer-Bearer's
    shared shield, copying a card in a library). One bug agent at a
    time, started early, would have saved the duplicates.
  - Debug frames of the parser grew past the 8 MB main-thread stack and
    a debug `aky` could not load the cards at all; every agent's own
    debug run had passed on its smaller branch. The corpus now loads on
    a larger stack in debug builds. Build and run the debug CLI on the
    merged tree every few merges, not only at the end.
  - Final verification: gate 25,506 Match, none mismatched; workspace
    tests pass in release; 26,779 scenarios pass in release and in
    debug. The first 400-pair debug sweep (seeds 300 to 699, 16 games)
    found three stale-cache faults: Sting, the Glinting Dagger's
    conditional first strike (this wave's; blocks were announced before
    the combat bump), Malignus (`reads_life` did not look through
    `Divided`) and Throatseeker (entering declare blockers did not
    bump), the last two older than the wave. All three are fixed, with
    scenarios in `scenarios/m5/w28-sweep-cache.scn`. On the final tree
    399 of the 400 pairs are clean.
  - Open: pair 697 (game seed 698) does not finish in a debug build.
    It is not a loop: Horn of Gondor doubles its Human Soldier tokens
    to 5,579. The per-permanent battlefield scan for player-level
    statics is now cached, and a release build plays the pair in 39 s,
    but in debug each token entering still costs a whole layer pass
    when the trigger check reads characteristics, quadratic in the
    token count. Batching the passes of one effect's token creations,
    or an incremental pass for a plain token, would fix it.
- **Wave of 2026-12-08 (Modern; meter 33% at launch, capped at 70%).**
  Every Modern card had been tried once, so the wave ran on Opus
  agents, six building at a time: two partition agents first (the 692
  `RENDER:` near-misses into twelve lists by kind of difference, the
  2,087 other reports into ten missing-rule groups, later fifteen),
  then 16 wording agents (twelve lists, then four on what those left),
  18 feature agents (fifteen groups, then three second passes), a
  bug-fix agent, a sweep-fault agent and a notes agent, with three
  Sonnet batches on the 96 never-tried cards and 52 stale notes.
  Modern 87.2% -> 91.9% (20,065 -> 21,145 of 23,010), Pioneer 89.3% ->
  93.2%, Timeless 82.2% -> 85.7%, Legacy 72.5% -> 75.9%, Pauper 96.7%
  -> 97.2%; 1,080 cards. Cards an agent: first-pass wording 21 to 47
  (418 of 692 lines), second-pass wording 15 to 27, first-pass feature
  15 to 51 (495), second-pass feature 21 to 25, Sonnet batches 11 to
  14 (38 of 148); 310 to 565k tokens an Opus agent, about 0.8 points
  of the week each all-in. What to keep:
  - Two partition agents wrote scripts of the same name into one
    scratch directory and the second deleted the first's lists while
    six agents were starting: give each helper agent its own
    directory, and back the lists up as soon as they exist.
  - Merging each branch as it reported (build, gate, scenarios; about
    twelve minutes) kept conflicts to a hunk or two: a syntax-table
    row, a field added to the same struct, an arm added to the same
    match. Three merges changed another branch's cards and were fixed
    by narrowing a rule or renaming a form (two branches read `life
    opponents lost this turn`; the bug agent refused two forms that
    two wording branches had meanwhile made work).
  - The merge script committed a clean merge before building it, and
    twice an agent branched from a wave tip that did not compile or
    had a card that did not: build before committing the merge.
  - The gate counted a card that parsed and failed to compile as
    Match until the bug agent's branch; it now fails them.
  - Throughput against the wave's start (pinned, best of five):
    mono-red mirror 3,226 games/s against 3,148, layers v triggers
    1,224 against 1,209 (both under some load), mono-green v mono-blue
    2,656 against 2,684 (quieter machine; the first reading under
    load said 2,352 against 2,500). No perf agent ran.
  - Final verification on the finished tree: gate 24,622 Match, none
    mismatched; workspace tests pass; 24,834 scenarios pass in release
    and debug; the 400-pair debug sweep (seeds 300 to 699, 16 games)
    is clean. The first sweep had two faults, both older than the
    wave and reached because the random decks change with the pool
    (an Aura token copy asking what to enchant with no snapshot; a
    tap-a-creature cost tapping the creature whose granted mana
    ability paid for the spell); both are fixed with scenarios in
    `scenarios/m5/sweep-w27.scn`.
- **Wave of 2026-12-06.** 78 Sonnet card batches (24 Modern, 13 of the
  Arena pool without Alchemy, 41 Legacy counting six regrouped after a
  tool outage) tried 2,886 never-tried cards and 1,060 are on the
  branch; two Opus bug-fix branches (bugs26, bugs26b) took the
  batches' `ENGINE BUG:` lines. Acceptance: Modern 40%, Arena pool
  47%, Legacy 31%. The reports (638 `RENDER:` lines among 1,788
  unsupported) are folded into section 3 (the two "Wave of 2026-12-06"
  entries there); they are in
  `~/.local/state/coverage-wave/wave-2026-12-06/reports/`, with the
  bug agents' notes beside them. About 2,350 never-tried Legacy cards
  are left; no never-tried Modern or Arena-pool card is.
  Throughput against main at 55604e415 (pinned, best of five,
  2026-12-08): mono-red mirror 3,401 games/s against 3,373,
  mono-green v mono-blue 2,782 against 2,834, layers v triggers 1,297
  against 1,319. No perf agent ran.
- **Wave of 2026-12-02 (sized to 15% of a week's allowance).** 24
  Sonnet batches of 40 never-tried Modern cards accepted 366 (38%, 11
  to 21 a batch, 185 to 275k tokens each, 5.5M in all); 359 reached
  main. Two Opus wording agents (141 old near-miss lines each, 423k
  and 445k tokens) added 59 cards. One Opus bug-fix agent (393k),
  started when fifteen batches were in, fixed the engine behind 14
  accepted cards whose agents had dropped a scenario and wrote six
  cards rejected for meaning. 938 never-tried Modern cards are left.
  Batches sharing `agents/` overwrote each other's helper scripts and
  one appended junk lines to another's report: tell every batch to keep
  helpers in its own draft directory. An accepted card with an `ENGINE
  BUG:` line is a card that misbehaves: give those lines to a bug-fix
  agent in the same wave.
- **Twenty build-running agents exhausted memory.** On 2026-11-27
  twenty agents building and testing at once on this 28 GB machine got
  the lead's process killed twice by the kernel's OOM killer (one debug
  test binary held 9.3 GB). Run about six at once; agents do not run
  the debug `cargo test`, the lead runs it once after merging. Because
  agents skipped `cargo test`, twelve cards failed the format round
  trip after the merges, and one agent fixed them (dbf133f7): have each
  agent run `cargo test --release -p antikythera-dsl` at least.
- **Branches built the same form twice.** Five pairs of eighteenth-wave
  branches built the same form, each found at merge: "During your turn,
  as long as ..." (tallies and cost-changes); Deadly Brew's "another
  permanent card" and `ThisWayLog::paid` (this-way-conds and bugs); an
  attack trigger's "that many" (bugs and this-way-counts); "counters on
  it" with no triggering object (bugs and players); "exile cards equal
  to a count" (dig-cast and any-mana-play). In the nineteenth wave a19
  and c19 both built `put that card from graveyard into hand`; the two
  were joined at merge, keeping `PutMilledThatCardToHand`. No form was
  built twice in the twentieth wave, nor in the twenty-first.
- **A game with thousands of tokens is still slow in debug (twenty-second
  wave).** The nineteenth wave's slow game (`file:` decks saved then,
  seed 330; 3,065 tokens made, 2,296 on turn 39) was slow in release
  because `too_many_blockers` was quadratic per trial block; that is
  fixed (feature-w22, 13.5 s of play to 0.8 s; test
  `crates/antikythera-scenario/tests/many_blockers.rs`). A debug build still
  takes over 600 s on it: a profile puts the time in the layer pass
  (`layers::depends`, `dependency_order`) over about 2,300 tokens, 10%
  of the game in release. Possibly quadratic in modifications; not
  traced. `aky sim` takes a saved deck as `file:<path>`.
- **Throughput after the eighteenth wave.** Measured merge by merge as
  before (game-only instructions, `perf stat -e instructions:u` of
  `--games N+1` less `--games 1`; mono-red mirror, 2,000 games, seed 11;
  the frozen `perf/r3.deck` v `perf/r4.deck`, 100 games, seed 5, 654.75
  decisions a game for every binary), the merges from perf16 (afd5623d)
  to main before the wave (898ebb69) cost the mirror 14.3k instructions
  a game (+0.67%) and random games 62.7k (+0.59%), nearly all in two
  merges: targets16 (mirror +6.3k, random +47k: `TargetSpec::eq` called
  out of line from `spec_matches` for `spec ==
  TargetSpec::CreatureCardInYourGraveyard` on every object judged; a
  `matches!` took back 4.9k and 45k, 73ae9a6e) and the cost picks
  (75685316, mirror +6.3k: `picks_many_cost` for every object created,
  +3.6k, removed by 625b480c, and `may_need_mid_decision`, +2.8k, left).
  Every other merge moved the mirror by under 1k; random moves of
  about 10k between card-only merges are codegen and pool jitter. The
  perf18 branch took the mirror from 2,143,517 instructions a game to
  2,120,593 (-1.07%, below perf16's 2,129,917 again) and random games
  from 10,653,230 to 9,873,135 (-7.3%; 16,271 to 15,079 a decision).
  The large changes: a mid-event snapshot cloned the whole state twice
  when a question came up (once to restore, once to keep) and `step`
  restored the kept copy, about 230 of the 709 clones in 20 random games
  at about 26k instructions each (c230154e keeps one copy);
  `DerivedCache::clone` gave an empty cache, so each restored state paid
  a layer pass of about 50k on its next lookup (252bd619); and
  `flash_granted` collected `cost_changers` per hand card per listing
  (a0efd806: once per cversion). Wins lines and fuzz output were
  identical to 898ebb69 for every commit. On a quiet machine after all
  the wave's merges (pinned, best of five): mirror 3,901 games/s against
  3,938 for the pre-wave binary; random:3 v random:4 on the frozen decks
  711 games/s a core against 684. Left: the layer pass is about 33% of a
  random game (about 157 passes a game at 20-25k, 1.2k in the mirror);
  every move to or from a graveyard `cbump`s for characteristic-defining
  abilities with nothing gating it on a graveyard reader in play (that
  needs a reliable per-definition "a static reads graveyards" fact, a
  `hand_static`-like walk), and `matching`'s inlined `ObjFilter::matches`
  (about 190 instructions an object) and `static_masks` are the pass's
  own hot spots; snapshots are about 9% (478 of 709 meet no question;
  narrowing `may_need_mid_decision`'s stack check to `stack.last()`
  looks right but was not tried; `GameObject` is still 136 bytes, and
  boxing `ability` touches about 130 sites, a merge hazard);
  `may_need_mid_decision`'s +2.8k from the cost picks (the stack-top
  `picks_many` check on every advance, and `pick_cost_cards` counting
  every object ever created); `GameRecord::from_engine` clones every
  deck card's name per game, about 3% of a mirror game (harness: keep
  `CardRef`s, or build the record only for saved games); `Engine::new`
  is about 5% of a mirror game; the priority listing is 40% of a random
  game inclusive, with nothing large alone (`card_grant_options` at 17k
  a call while a grant is in force, `cheapest_target_mana`, `castable`'s
  `ability_plan`).
- **A token's bare name in a scenario picks the first definition in
  file order.** A new token named like an old one changes what earlier
  scenarios set up (the seventeenth wave's 0/0 blue Zombie took the
  place of the 2/2 black one in four scenarios): name the token by its
  description (`"2/2 black Zombie creature"`).
- **Scenario runner, nineteenth wave (feature-f19): a token's
  description works in setup lines but not in `assert battlefield A
  contains`**, which matches the token's name ("Merfolk"): a
  description there ("1/1 blue Merfolk creature") fails with "copies
  ... is 0" even when the token is there.
- **Scenario runner, nineteenth wave (feature-f19): an object made
  earlier in the same resolution is named "?"** in a choice asked in the
  middle of that resolution (Another Round's second pass offers
  `sacrifice "?"` for the creature the first pass returned), so `choose
  "Elvish Visionary"` can't pick it; the Another Round scenario relies
  on the unscripted first option there.
- **Scenario runner, nineteenth wave (feature-b19): a back face set up
  directly** (`battlefield A: "Esper Terra"`) is not a real double-faced
  card: "Exile Esper Terra, then return it to the battlefield (front
  face up)" returns it as Esper Terra. Transforming it in the scenario
  (Terra's Trance) works. A setup limit, not a card bug, but it can make
  a scenario look like an engine failure.
- **Scenario runner, twentieth wave (feature-j20): no emblem setup.**
  The Masamune's "or an emblem you own" (`TriggerAgain::emblems`) has no
  scenario: the runner can't set up an emblem, and no corpus card makes
  an emblem with a death trigger. The creature half is tested.
- **Scenario runner, twenty-first wave (feature-o21): a token's
  description still fails in `assert` lines** (`assert battlefield A
  contains "2/2 red Soldier creature with firebending 1"`; the runner
  sees "Soldier"), as the nineteenth wave's entry above; it works in
  `battlefield A:` setup lines.
- **Short wording branches reach few lines.** In the seventeenth wave
  three wording agents with 90 lines and about 280k tokens or 70 minutes
  each added 33 cards and reached about 50 lines: each renderer change
  costs a release rebuild and a full gate (about 2.5 minutes). The
  twelve card batches of the same wave added 158 cards for about the
  same tokens.
- **Throughput after the sixteenth wave.** Measured merge by merge as
  before (game-only instructions, `perf stat -e instructions:u` of
  `--games N+1` less `--games 1`; mono-red mirror, 2,000 games, seed 11;
  random:3 v random:4 on the frozen deck files, 100 games, seed 5), the
  fifteenth wave cost the mirror 0.46% on top of its own perf branch
  (2,118,791 instructions a game after perf15 to 2,128,475 at 18f9631a),
  all of it in bugs15 (+9.7k; every other merge moved it by under 1k),
  and left random games flat (11,164,573 to 11,165,557). bugs15's
  shield-counter arm made `GameState::replaceable` too big to inline
  into `propose` (31.8k calls in 200 games, about 26 instructions each):
  codegen, not work. A sticky "a shield counter was ever placed" gate
  gained nothing and the arm out of line with `#[inline(always)]` on
  `replaceable` 0.2k, so neither was kept. The sixteenth wave's perf
  branch made four changes: `ObjFilter::matches` keeps its "or" side out
  of line (inlined into itself, LLVM had made the chain a loop and
  hoisted about 70 instructions of characteristics loads before the
  first check of every call; random 11,165,262 to 10,950,443 a game);
  `card_grant_options` settles with one scan that no grant is in force,
  instead of querying every graveyard and hand card for seven granted
  ways, each a battlefield scan (10,770,455); `CharMap` keeps the pass's
  vectors instead of zipping ids and characteristics into a new one each
  pass (about 2.6k a pass; 10,682,823); the layer pass computes static
  masks a second time only after a layer-6 change to abilities
  (10,594,587). On the frozen random decks that is 5.1% fewer
  instructions a decision (17,046 to 16,175); the mirror is flat
  (2,128,888 to 2,129,917, +0.05%, within codegen jitter). Wins lines
  and fuzz output were identical to main for every commit. Tried and not
  kept: `Choice::Trigger` as a `stack_stays` action (no snapshots saved:
  the ones counted were mana abilities asking for a color, judged by
  `ability_asks`), and passing the priority listing's `changers` to
  `has_flash` (random 0.7% fewer, mirror 0.16% more from codegen in
  `priority_options`). Of about 710 snapshots in 20 random games about
  560 are a Pass that resolves ("you may" abilities, `has_mid_choice`
  spells, enters-choice cards), 113 two replacements sharing an event
  kind, about 105 a mana ability asking for a color (Scuttlemutt alone
  109; choosing the color as a decision before activation would remove
  them) and 11 land plays. Left for later: the layer pass is about 25%
  of a random game (about 160 passes a game at 17k each, reached mostly
  through `watchers` and `characteristics` in `detect_triggers` after a
  `cbump`; fewer invalidations would be the big win, and risky);
  snapshots are about 10% (`GameObject` is still 136 bytes; boxing
  `ability`, 32 bytes, is the obvious cut); `flash_granted` collects
  `cost_changers` per hand card (1.2% of a random game; a pool-level
  "grants flash" list or a per-listing answer would do); `targets_life`
  per offered target (about 2.5k a mirror game; a game-level gate needs
  a per-def bit or a pool list); `ManaCost::requirements` per hand card
  per listing and the 80-byte `ManaRequirement` copied out of `cost_of`
  (a cached x=0 requirement on `CardDef` would cut both); bugs15's
  +9.7k, for which nothing was found; `next_may_not_untap` at 3.9% of a
  random game, which is the turn's first layer pass landing there.
  Games/s at load 20 meant nothing; the last quiet-machine figures are
  after the fifteenth wave's merges (pinned, best of five: mirror 4,120,
  random:3 v random:4 594 a core). Re-bench on a quiet machine.
- **Card batches on never-tried cards.** The fifteenth wave's 32 Sonnet
  batches tried about 1,230 cards no agent had tried (127 Pauper and
  Standard, the rest Modern) against frozen binaries: 385 accepted
  (31%), from 1 of 32 (3%) to 19 of 40 (48%) a batch. 6 were held back
  at integration (3 no longer matched the gate, 3 failed the format
  round trip; wording-e fixed the three and they are in). 249 were
  wording near-misses (`RENDER:`), a fifth of all tried and about a
  quarter of each batch's unaccepted cards; 135 of them are in now. 20
  failed (19 wrong-meaning forms or engine bugs, sections 1 and 2; one
  name not in the snapshot), and the rest were unsupported (section 3).
  The sixteenth wave's 32 batches tried 1,280 never-tried Modern cards:
  400 accepted (31%), from 6 to 18 a batch. 4 were held back at
  integration (2 wrong-meaning forms, 2 failing the format round trip;
  the bugs branch fixed Chandra, the Firebrand, which is in), and 4 files
  were renamed to the slug rule. About a fifth of the cards tried were
  wording near-misses; four wording branches then added 111 of them and
  found nine engine bugs behind forms that gated Match.
- **Throughput after the twelfth wave.** The eleventh period (two
  refactorings and fourteen branches) added 6.4% instructions to a
  mono-red mirror game; measured merge by merge, the largest parts were
  a state-based mark at the start of every turn, the shared cast check
  on the priority listing, and player-level statics checked on casts
  and draws. The twelfth wave's perf branch took back 8.2% on the
  mirror and 36% on random decks (a linked exile had made every action
  snapshot the whole state: `GameState::clone` was 41% of a random
  game). The hazard stays: `may_need_mid_decision` reads global counts,
  so one card anywhere can make every action snapshot. Left:
  `priority_options` is 29% of a mirror game (`mana_sources` copies its
  cached list on every hit, `castable` builds a whole `CostBasis` per
  hand card: a per-card "plain cast" bit would skip most); in random
  games snapshots are still about 20%, layer passes and trigger
  detection 20% each; `eot_grants` still counts activated-ability
  grants for trigger detection.
- **Throughput after the tenth wave.** Waves seven to nine cost 5% on
  the mono-red mirror without adding instructions (callgrind counts in
  `antikythera_sim::play` were flat from 9dfb5c71 to c537ba2b): the loss was
  instruction-cache and data-cache misses and branch mispredicts, from
  hot functions carrying more rarely used code, and a start-up heap of
  434 MB against 179 MB. The tenth wave's perf branch cut allocations
  and instructions on the paths every game runs (17% fewer on the
  mirror, 8% fewer for random:3 v random:4), which put the mirror above
  the pre-first-wave binary. Left: random-deck games spend a third of
  their instructions in layer passes, most of it trigger detection
  asking for every permanent's characteristics while abilities are
  granted, right after a `cbump`; mid-event snapshots are another 10%
  there; `characteristics` is 13% of a mirror game (an 80-byte copy per
  hit); the state-based-action pass scans each permanent's abilities
  twice (`CardDef::enchant()`); `mana_sources` misses its cache a third
  of the time. Start-up is 0.70 s (0.36 s before the first wave): a
  quarter page faults, a quarter malloc; the fix is a lower peak
  (compile each card as it is parsed), which `compile_order` and the
  by-name map stand in the way of.
- **Throughput: the five-wave drop is recovered; what is left.** Binaries
  built at each wave boundary had lost about 2% a wave (mono-red mirror;
  callgrind: 731.7M instructions in `antikythera_sim::play` for 300 games at
  9dfb5c71, 775.5M at 27cbd09a). The growth was spread thin: a
  priority listing that checked fourteen alternative casts per hand card
  and called `castable` for off-timing cards, cached mana sources cloned
  entry by entry, an options vector regrown push by push, a large frame
  on every cached `characteristics` call, an `IdMap` probe per battlefield
  hit, and the derived `Flow::clone` per loop step. After the perf branch
  the mirror is 712.2M (below the oldest wave) and random:3 v random:4
  (100 games) 1,768.0M -> 1,241.1M: `KeywordSet::iter` tested all 72
  keywords for every trigger watcher, the layer pass collected a vector
  per object per layer, and snapshots cloned objects' small vectors
  element by element. Start-up (`aky sim --games 0`): 2,013M -> 1,745M
  instructions (lexer and `at_word` allocation). Left, by size: in
  effect-heavy games the layer pass (21% of a game: any `cbump` makes
  the next `characteristics` call recompute every object), trigger
  watchers (`watchers` copies characteristics for every permanent whose
  printed abilities might see the event), and state snapshots before
  actions that may ask midway (`Engine::advance` clones the whole state,
  and twice when the question comes). In the mirror: `characteristics`
  still returns an 88-byte copy (9%), `mana_sources` misses its cache on
  37% of calls, malloc and free about 15%. At start-up, rendering every
  card's Oracle text for `CardDef::oracle_text` is 14% (lazy rendering
  would need the AST kept; `link_exiles` reads the text), and dropping
  the pool at exit 2.5%. The "30 ms fixed cost inside the timed region"
  did not reproduce in instruction counts: the first game costs about
  2M more instructions than later ones (malloc working through the heap
  the corpus load left), about 1 ms; the rest is cold caches or noise on
  a loaded machine. Wall-clock A/B on this machine was unreliable at load
  20+; use callgrind.
  Measured after the sixth wave's merges with nothing else running
  (mono-red mirror, pinned best of five): 3,770 games/s before the first
  wave, 3,488 after the fifth, 3,685 after the sixth, so the wall-clock
  figure is still 2.3% under the first; the sixth wave's own features
  were not measured apart from the perf branch.
- **The optional additional cost was built twice:** behold's "you may
  behold" and the path for collect evidence and blight are separate.
- **Cost reductions on a prepared spell copy** have no scenario.
- **Merges can collide silently** on free bits (`DefFlags`,
  `GameObject::marks`; `CastInfo` has a test) and on the lengths of
  `Keyword::ALL`, `TurnEvent::COUNT` and `CounterKind::NAMED`. Only
  `CastInfo` is checked automatically.
  The twelfth wave had one collision (two branches took `DefFlags` bit
  29). Both words have since been widened: `DefFlags` is a u64 and
  `GameObject::marks` a u16. After the fourteenth wave `DefFlags` bits
  32, 33, 38, 42, 50 and 51 are taken, `GameObject::marks` bits 0-8, 10
  and 12, and `SpendWays` bit 17. No sixteenth-wave branch reported
  taking a bit; `CastInfo::CAST_MASK`'s last unused combination is now
  `FROM_BATTLEFIELD`. After the eighteenth wave `TurnEvent::COUNT` is 45
  and `Keyword::ALL` has 83 entries; the `DefFlags` bits are unchanged
  (no eighteenth-wave branch took one), and `GameObject::marks` bit 14
  is taken (`OBJ_REBOUND`, transform). After the nineteenth wave
  `TurnEvent::COUNT` is 46 and `GameObject::marks` bit 11 is taken
  (`OBJ_WARPED`). Two nineteenth-wave branches named an effect `Repeat`;
  since the merge core `Effect::Repeat { extra, effects }` is f19's
  "repeat this process X more times" and core/AST `Effect::RepeatEach {
  times, .. }` is a19's "for each ..., <sentence>" (renamed at merge).
  After the twentieth wave `TurnEvent::COUNT` is 49 (three branches each
  added one event and each set it to 47), `DefFlags` bit 40 is taken
  (`COUNTER_PLAY`, h20) and `GameObject::marks` bit 9 (`OBJ_SECRET_CHOICE`,
  l20). Signatures and shared walks collide the same way:
  `GameState::bend_cap` takes a fourth argument `alt: AltCast` (h20);
  the nested-effects walk in card.rs is now the module-level `walk` /
  `Effect::with_nested` (i20), and a new effect that nests effects must
  be added there (l20's `FixAmount` was added at merge). `Effect::Delayed`
  gives a delayed trigger the creating ability's `trigger_amount` (l20)
  unless the ability counts a remembered exile group (h20), in which case
  it holds that group's index plus one.
  After the twenty-first wave `TurnEvent::COUNT` is 54 (p21 added
  five, the bending events and tallies) and `Keyword::ALL` has 84
  entries (`CantBeAttacked`, r21). `DefFlags` bit 44 was already
  `UNDERPAID_WATCH` on main when the lead handed it to p21 as free (the
  free-bit list was stale; grep for a bit before assigning it); p21
  keyed its static through `TOP_STATIC` instead. o21's watch bit
  `WATCH_TRIGGERED` is `1 << 19`. r21 and o21 each added a field to
  core `ThisWayCond` (`at_least`, `shared_type`) and a `ThisWayWording`
  variant; both were joined at merge. Every life payment now goes
  through `GameState::pay_life` (p21, for Ashiok, Wicked Manipulator's
  replacement): a new life cost must call it.
- **The template author copies statements from corpus cards whose
  rendered line matches**, so a wrong-meaning card (section 2) spreads
  its form to every card with the same line: when a section-2 entry is
  fixed, rerun `aky-cards author` for the cards written from it. Since
  the fourteenth wave the corpus line index also substitutes colors,
  card types, subtypes, keywords and counter kinds one to one, so a
  wrong-meaning form spreads across its word shape, not only its number
  shape: rerun the author for cards written from the same line with
  other words too.
  Legendary sorceries had no legend check until the thirteenth wave;
  other per-type casting rules may be missing the same way.
- **The census scripts** (`scripts/coverage/census/`) still name Pauper
  and have not been run over the union of the three pools.
- **A new set (Star Trek, 2026-12-01).** Refresh the snapshot
  (`aky-cards ingest`, then `aky-cards legality`), run the gate (one
  old card's Oracle text had changed), run `author --write` for every
  format (168 cards, 130 of the set's 294), then partition what is left
  by mechanic for feature agents: six Opus agents took 156 of 162 in
  one round (22 to 32 cards each, 300 to 465k tokens), two more took
  the last six. A new set's cards come in groups by mechanic, unlike a
  format's tail, so one round does most of it. Two branches still
  built the same form ("no maximum hand size until your next turn"),
  each for one card on its own list. Do not share the main checkout's
  `target/` with a scratch worktree: a build script left pointing at a
  deleted worktree embeds an empty card pool until `cargo clean -p
  antikythera-dsl`.
