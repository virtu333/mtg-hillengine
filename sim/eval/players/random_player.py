#!/usr/bin/env python3
"""The smallest external player: picks an option at random.

    hillsim eval --player "ext:python3 eval/players/random_player.py"

It shows the whole protocol (eval/README.md): read a JSON line, answer
{"choice": index} for a decision, stop at "over" or the end of input.
"""
import json
import random
import sys

rng = None
for line in sys.stdin:
    msg = json.loads(line)
    if msg["type"] == "over":
        break
    if rng is None:
        # The game's name seeds the choices, so a game replays.
        rng = random.Random(msg["game"])
    print(json.dumps({"choice": rng.randrange(len(msg["options"]))}), flush=True)
