# Engine problems reported by the model-played games, checked

The 40 games Opus 5.6 played on Antikythera (`2026-12-25-opus-playtester.md`, "What the players said about the engine") listed seven suspected problems. Each was reproduced on Antikythera, checked against the Comprehensive Rules (`engine/antikythera/data/cr/MagicCompRules-20260925.txt`) and the card's Oracle text, and tried on Phase.

| Report | Rules | Antikythera | Phase |
| --- | --- | --- | --- |
| Consult the Star Charts cast with Flashback isn't offered its kicker | CR 118.9d: an additional cost is applied to an alternative cost | Bug: every flashback cast refused kicker, multikicker and replicate. Fixed | Already right |
| Earthbender Ascension asks for a target below four counters | CR 603.4, 603.12: "When you do, if ..." doesn't trigger while the condition is false | Bug: the ability went on the stack with a target and did nothing. Fixed for the three cards with this wording | Already right |
| Great Hall's {5} was paid with the Hall being animated | Legal (CR 605.3a), the player chooses what to tap | Poor automatic choice when colours were being kept for the hand. The own source is now left untapped where the rest pays by tapping alone | Already leaves the Hall untapped |
| Automatic payment used the only black source and stranded Inevitable Defeat | Player's choice | The colour sparing ignored a card that needs a Tablet's {R}{R} to be affordable. Fixed | Not checked: the table pays by hand |
| Crewing doesn't ask which creatures to tap | CR 702.122a: the player taps "any number of other untapped creatures" | The engine picked. It now asks, one creature at a time until the power suffices; the first option is the pick it made before | Already asks |
| Elven Passage offers to behold an Elf when there is none | CR 701.4a: nothing to choose or reveal, so it can't be done | Needless question, the answer changed nothing. No longer asked | Still asks; the answer changes nothing. Left as it is |
| Cori Mountain Monastery's exiled card isn't named until it can be played | CR 406.3: exile is face up | The rules side was right; the text board showed only a count of exiled cards. It now lists them | Not applicable |

"Lands with one mana ability can't be tapped by hand" is how the simulator pays, not a rules problem: payment is automatic, and the fixes above are to what it chooses.

## Limits left

- Crew stops asking once the power suffices, so a player can't tap more creatures than needed or a 0-power creature (matters for Luxurious Locomotive). The engine never could.
- Seen by the reviewer, outside this change: Sigil of Myrkul's "when you do" fires with an empty library; Pit Automaton's ability-only mana isn't counted toward an activation.
- The independent review found two problems in the first version (sparing the Hall could cost a life or a Treasure; the unasked crew pick had changed). Both are fixed and kept as scenarios.

## Checks

- `engine/antikythera/scenarios/m5/playtester-reports.scn`: 16 scenarios. Whole corpus: 26,934 passed.
- Phase: seven tests at the end of `team_matchup_dimir_control.rs`, no Phase behavior change.
