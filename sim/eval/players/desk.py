#!/usr/bin/env python3
"""A desk between hillsim and a player that answers by hand or by agent.

The seat side (hillsim starts one a game):

    HILLSIM_EXT_TIMEOUT=3600 hillsim eval --player "ext:python3 eval/players/desk.py seat DIR" ...

puts each decision in DIR as a question and waits for its answer. The
player side, in another shell:

    desk.py next DIR [--shard I/N] [--wait SECONDS]     the open questions, as text
    desk.py answer DIR GAME=CHOICE [GAME=CHOICE ...]    answer them, then print what is open next

A language model with a shell can play this way with no API key: it reads
the questions `next` prints and answers them. `--shard I/N` gives each of
N answerers its own games, and `--game NAME` one game. Every question and answer is kept in
DIR/transcript.jsonl.
"""
import hashlib
import json
import os
import select
import sys
import time


def write_atomic(path, text):
    tmp = path + ".tmp"
    with open(tmp, "w") as f:
        f.write(text)
    os.replace(tmp, path)


def seat(d):
    os.makedirs(os.path.join(d, "open"), exist_ok=True)
    os.makedirs(os.path.join(d, "answers"), exist_ok=True)
    def forget(game):
        for folder in ("open", "answers"):
            try:
                os.remove(os.path.join(d, folder, game + ".json"))
            except OSError:
                pass

    fresh = True
    while True:
        line = sys.stdin.readline()
        if not line:
            break
        msg = json.loads(line)
        game = msg["game"]
        q = os.path.join(d, "open", game + ".json")
        a = os.path.join(d, "answers", game + ".json")
        if msg["type"] == "over":
            break
        if fresh:
            # Nothing an earlier run left under this game's name is ours.
            forget(game)
            fresh = False
        write_atomic(q, json.dumps(msg))
        answer = None
        while answer is None:
            # hillsim says nothing more until it is answered, unless it
            # gave up on this seat: then its line, or the end of input.
            if select.select([sys.stdin], [], [], 0.05)[0]:
                forget(game)
                return
            if os.path.exists(a):
                try:
                    with open(a) as f:
                        got = json.load(f)
                except (OSError, ValueError):
                    continue
                if got.get("n") == msg["n"]:
                    answer = got
                else:
                    os.remove(a)
        os.remove(q)
        os.remove(a)
        with open(os.path.join(d, "transcript.jsonl"), "a") as f:
            f.write(json.dumps({"question": msg, "answer": answer}) + "\n")
        print(json.dumps({"choice": answer["choice"]}), flush=True)


def mine(game, shard):
    if not shard:
        return True
    if "/" not in shard:
        # One game by name.
        return game == shard
    i, n = (int(x) for x in shard.split("/"))
    # Games are named g0x..., g1x..., in the order they began.
    digits = game[1:].split("x")[0]
    number = int(digits) if digits.isdigit() else int(hashlib.sha256(game.encode()).hexdigest(), 16)
    return number % n == i


def show(msg):
    out = ["=== game %s, decision %d: %s (you are %s)" % (msg["game"], msg["n"], msg["kind"] + (": " + msg["about"] if msg.get("about") else ""), msg["you"])]
    if msg.get("deck"):
        out.append("Your deck (every card you own in this game): " + ", ".join(msg["deck"]))
    if msg["cards"]:
        out.append("New cards:")
        out += ["  " + c for c in msg["cards"]]
    if msg["log"]:
        out.append("Since your last decision:")
        out += ["  " + e for e in msg["log"]]
    out.append(msg["view"].rstrip())
    out.append("Options:")
    out += ["  %d. %s" % (i, o) for i, o in enumerate(msg["options"])]
    return "\n".join(out)


def open_questions(d, shard):
    qs = []
    folder = os.path.join(d, "open")
    for name in sorted(os.listdir(folder)) if os.path.isdir(folder) else []:
        if not name.endswith(".json"):
            continue
        game = name[:-5]
        if not mine(game, shard) or os.path.exists(os.path.join(d, "answers", name)):
            continue
        try:
            with open(os.path.join(folder, name)) as f:
                qs.append(json.load(f))
        except (OSError, ValueError):
            pass
    return qs


def next_(d, shard, wait, limit):
    end = time.time() + wait
    while True:
        qs = open_questions(d, shard)
        if qs or time.time() >= end:
            break
        time.sleep(0.2)
    if not qs:
        print("No open questions (the run may be over, or still working).")
        return
    for msg in qs[:limit]:
        print(show(msg))
        print()
    if len(qs) > limit:
        print("(%d more open)" % (len(qs) - limit))
    print('Answer with: desk.py answer DIR GAME=CHOICE ...  (CHOICE is the option\'s number)')


def flag(args, name, default):
    if name in args:
        i = args.index(name)
        value = args[i + 1]
        del args[i : i + 2]
        return value
    return default


def main():
    args = sys.argv[1:]
    if len(args) < 2:
        sys.exit(__doc__)
    shard = flag(args, "--game", "") or flag(args, "--shard", "")
    wait = float(flag(args, "--wait", "20"))
    limit = int(flag(args, "--limit", "8"))
    cmd, d = args[0], args[1]
    if cmd == "seat":
        seat(d)
    elif cmd == "next":
        next_(d, shard, wait, limit)
    elif cmd == "answer":
        for pair in args[2:]:
            game, choice = pair.split("=")
            q = os.path.join(d, "open", game + ".json")
            if not os.path.exists(q):
                print("no open question for game %s" % game)
                continue
            with open(q) as f:
                question = json.load(f)
            options = len(question["options"])
            if not 0 <= int(choice) < options:
                print("game %s has options 0 to %d" % (game, options - 1))
                continue
            write_atomic(os.path.join(d, "answers", game + ".json"), json.dumps({"choice": int(choice), "n": question["n"]}))
        time.sleep(0.5)
        next_(d, shard, wait, limit)
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
