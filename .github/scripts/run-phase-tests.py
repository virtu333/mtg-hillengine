#!/usr/bin/env python3
"""Runs Phase Rust tests in batches, for phase-engine-tests.yml.

    run-phase-tests.py RUNS.tsv        run from engine/phase

RUNS.tsv is pick-phase-tests.sh's output: cargo-nextest package and target
arguments, a tab, and an optional filterset.

cargo-nextest starts a new process for every test. An engine test process
spends about as long setting up (the token catalog, the card fixture) as
testing, so 41,000 processes took an hour. This runs the same tests a batch at
a time in one process, one test after another, with one batch per CPU core.

A test that doesn't pass in its batch (failed, crashed, ran past the time
limit, or never got its turn because an earlier one crashed) is run again by
cargo-nextest, in its own process with the `ci` profile's time limits, and that
result counts. The one thing this can miss is a test that passes only because
of something an earlier test in its process left behind.
"""

import json
import os
import re
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor

BATCH = 100
# A batch normally takes seconds. One that hits this has a stuck test; its
# unfinished tests go to cargo-nextest, whose limits name the culprit.
BATCH_SECONDS = 600
# The `ci` profile's limit for one test.
TEST_SECONDS = 240
# These need the whole machine or most of the time limit to themselves; the
# `ci` profile in .config/nextest.toml has their settings.
ALONE = re.compile(
    r"^mandatory_loop_draws::a_coin_flip_no_player_can_stop_is_a_draw_on_seed_(9|12)$"
)
RESULT = re.compile(r"^test (\S+)(?: - should panic)? \.\.\. (.*)$")
OK = re.compile(r"(?:^|.*\s|.*[^a-z])ok <([0-9.]+)s>$")


def nextest_list(args, filterset):
    cmd = ["cargo", "nextest", "list", "--message-format", "json", *args]
    if filterset:
        cmd += ["-E", filterset]
    out = subprocess.run(cmd, stdout=subprocess.PIPE, check=True).stdout
    return json.loads(out)["rust-suites"].values()


def run_batch(suite, names):
    """Runs the named tests in one process. Returns {name: seconds} for those that passed."""
    env = dict(os.environ)
    # What cargo sets for a test process, and the engine's stack size from .cargo/config.toml.
    env["CARGO_MANIFEST_DIR"] = suite["cwd"]
    env.setdefault("RUST_MIN_STACK", "16777216")
    env.setdefault("CARGO", "cargo")
    cmd = [suite["binary-path"], "--exact", "--test-threads=1",
           "-Zunstable-options", "--report-time", *names]
    try:
        run = subprocess.run(cmd, cwd=suite["cwd"], env=env, stdin=subprocess.DEVNULL,
                             stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                             timeout=BATCH_SECONDS)
        out, clean = run.stdout, run.returncode == 0
    except subprocess.TimeoutExpired as stuck:
        out, clean = stuck.stdout or b"", False
    passed, current = {}, None
    # A test that writes straight to stdout can push its "ok" to a later line.
    for line in out.decode(errors="replace").splitlines():
        if line == "failures:":  # what follows repeats the failed tests' output
            break
        started = RESULT.match(line)
        if started:
            current, line = started.groups()
        done = OK.match(line)
        if current and done:
            passed[current] = float(done.group(1))
            current = None
        elif re.match(r"(?:.*\s)?FAILED\b", line):
            current = None
    if not clean and len(passed) == len(names):
        return {}  # every test passed but the process didn't: trust none of them
    return {name: seconds for name, seconds in passed.items() if seconds < TEST_SECONDS}


def main():
    rows = [line.rstrip("\n").split("\t") for line in open(sys.argv[1])]
    status = 0
    for args, filterset in rows:
        args = args.split()
        started = time.time()
        batches, again, expected = [], [], 0
        for suite in nextest_list(args, filterset):
            names = [name for name, case in suite["testcases"].items()
                     if case["filter-match"]["status"] == "matches" and not case["ignored"]]
            expected += len(names)
            again += [(suite, name) for name in names if ALONE.match(name)]
            names = [name for name in names if not ALONE.match(name)]
            # Neighbours in a file often take equally long: deal them out like cards.
            count = -(-len(names) // BATCH)
            batches += [(suite, names[i::count]) for i in range(count)]
        times = {}
        with ThreadPoolExecutor(os.cpu_count()) as pool:
            for (suite, names), passed in zip(batches, pool.map(lambda b: run_batch(*b), batches)):
                for name in names:
                    if name in passed:
                        times[suite["binary-id"], name] = passed[name]
                    else:
                        again.append((suite, name))
        print(f"{' '.join(args)}: {len(times)} of {expected} tests passed in batches "
              f"({time.time() - started:.0f} s). Slowest:", flush=True)
        for (binary, name), seconds in sorted(times.items(), key=lambda t: -t[1])[:15]:
            print(f"  {seconds:7.1f} s  {binary} {name}")
        if not expected and not filterset:
            sys.exit(f"no tests found for {' '.join(args)}")
        if len(times) + len(again) != expected:
            sys.exit(f"counted {len(times)} + {len(again)} tests, expected {expected}")
        if again:
            print(f"Running the other {len(again)} on their own:", flush=True)
            # A few hundred at a time keeps the filter expression short.
            for i in range(0, len(again), 300):
                part = " | ".join(f"(binary_id(={s['binary-id']}) & test(={n}))" for s, n in again[i:i + 300])
                run = subprocess.run(["cargo", "nextest", "run", "--profile", "ci", "--no-fail-fast",
                                      "--status-level", "pass", "--final-status-level", "fail", *args, "-E", part])
                status = status or run.returncode
    sys.exit(status)


if __name__ == "__main__":
    main()
