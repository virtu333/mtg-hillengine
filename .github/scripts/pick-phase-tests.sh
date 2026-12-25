#!/usr/bin/env bash
# Picks the Phase Rust tests a change can break, for phase-engine-tests.yml.
#
#   pick-phase-tests.sh BASE HEAD   tests for the files changed from BASE to HEAD
#   pick-phase-tests.sh --full      the full set
#
# Pull request picks leave out tests for formats the team doesn't play
# (Commander and its variants, two-headed giant and other multiplayer games,
# Planechase, Archenemy, Horde, Conspiracy), matched by test name, unless the
# PR changes that test's own file. The --full set keeps them; main runs it.
#
# Prints one line per group of tests, which the workflow runs on a runner of
# its own: cargo-nextest package and target arguments, a tab, and an optional
# filterset. No lines: nothing to test.
# Run from the repository root.
set -euo pipefail

PHASE=engine/phase
CRATES=$PHASE/crates
INTEGRATION=$CRATES/engine/tests/integration

# Test names (module path included) for formats the team doesn't play. We play
# 1v1 Standard, Modern and Pioneer, Limited later. Monarch and initiative stay
# in: Modern has monarch cards. Horde and Conspiracy match only as a module
# name, so card tests such as Unbreathing Horde still run.
UNPLAYED='(?i)commander|brawl|oathbreaker|tiny_leader|cedh|bracket|two_headed|2hg|teammate|multiplayer|free_for_all|three_player|four_player|_3p|_4p|planechase|archenemy|(^|::)(horde|conspiracy)'
PLAYED="not test(/$UNPLAYED/)"

emit() { printf '%s\t%s\n' "$1" "$2"; }
finish() { exit 0; }
# Every engine test: the unit tests, the `integration` target in three parts
# (it holds the infinite-loop tests, more than half of the suite's time), then
# the shard targets in pairs. Each group builds and runs in about 15 minutes.
engine_groups() {
  local root part list="" n=0
  emit "-p phase-engine --lib --bins" "$1"
  for part in 1 2 3; do
    emit "-p phase-engine --test integration --partition hash:$part/3" "$1"
  done
  for root in "$INTEGRATION"/shard_*.rs; do
    root=${root##*/shard_}
    list="$list --test integration_${root%.rs}"
    n=$((n + 1))
    if [ $((n % 2)) -eq 0 ]; then emit "-p phase-engine$list" "$1"; list=""; fi
  done
  if [ -n "$list" ]; then emit "-p phase-engine$list" "$1"; fi
}
# Every test of the full package set; on a pull request, only played formats.
full() {
  engine_groups "${1:-}"
  emit "-p phase-parser -p phase-server -p server-core" "${1:-}"
  finish
}

if [ "${1:-}" = "--full" ]; then full; fi

base=$1 head=$2
# Read into a variable first, so a failed diff stops the script instead of
# picking nothing. Without rename detection git needs no file contents, which
# the workflow's checkout leaves out.
diff=$(git diff --name-only --no-renames "$base...$head")
mapfile -t changed <<< "$diff"

engine_lib=false
engine_all=false
declare -A targets=() modules=() packages=()

# The test target (main.rs -> integration, shard_N.rs -> integration_N) whose
# root declares `mod <module>;`.
target_of() {
  local root
  root=$(grep -lE "^[[:space:]]*(pub[[:space:]]+)?mod[[:space:]]+$1[[:space:]]*;" \
    "$INTEGRATION"/main.rs "$INTEGRATION"/shard_*.rs 2>/dev/null | head -n1) || true
  case "$root" in
    */main.rs) echo integration ;;
    */shard_*.rs) root=${root##*/shard_}; echo "integration_${root%.rs}" ;;
    *) ;;
  esac
}

for f in "${changed[@]}"; do
  case "$f" in
    .github/workflows/phase-engine-tests.yml | .github/scripts/pick-phase-tests.sh | \
      .github/scripts/run-phase-tests.py | \
      "$PHASE"/Cargo.toml | "$PHASE"/Cargo.lock | "$PHASE"/.cargo/* | \
      "$PHASE"/.config/nextest.toml | "$PHASE"/rust-toolchain.toml)
      full "$PLAYED" ;;
    # A shard root changes when a module is added or removed; an added module
    # is a changed file of its own, so the root itself picks nothing.
    "$INTEGRATION"/main.rs | "$INTEGRATION"/shard_*.rs) ;;
    "$INTEGRATION"/support/*)
      engine_all=true ;;
    # (In a case pattern `*` also matches `/`, so subfolders land here too.)
    "$INTEGRATION"/*.rs)
      [ -f "$f" ] || continue
      module=${f##*/}; module=${module%.rs}
      target=$(target_of "$module")
      if [ -n "$target" ]; then
        targets[$target]=1
        modules[$module]=1
      else
        engine_all=true
      fi ;;
    "$CRATES"/engine/tests/*)
      engine_all=true ;;
    "$CRATES"/engine/*)
      engine_lib=true ;;
    "$CRATES"/*/*)
      dir=${f#"$CRATES"/}; dir=${dir%%/*}
      manifest=$CRATES/$dir/Cargo.toml
      [ -f "$manifest" ] || continue
      pkg=$(sed -n 's/^name[[:space:]]*=[[:space:]]*"\(.*\)"/\1/p' "$manifest" | head -n1)
      [ -n "$pkg" ] && packages[$pkg]=1 ;;
  esac
done

if $engine_all; then
  engine_groups "$PLAYED"
elif $engine_lib || [ ${#targets[@]} -gt 0 ]; then
  args="-p phase-engine"
  $engine_lib && args="$args --lib"
  for t in $(printf '%s\n' "${!targets[@]}" | sort); do args="$args --test $t"; done
  # A changed integration module runs in full, whatever format it tests.
  if [ ${#modules[@]} -gt 0 ]; then
    alternatives=$(printf '%s\n' "${!modules[@]}" | sort | paste -sd'|')
    filter="test(/^($alternatives)::/)"
    $engine_lib && filter="(kind(lib) & $PLAYED) | $filter"
  else
    filter="$PLAYED"
  fi
  emit "$args" "$filter"
fi

if [ ${#packages[@]} -gt 0 ]; then
  args=""
  for p in $(printf '%s\n' "${!packages[@]}" | sort); do args="$args -p $p"; done
  emit "${args# }" "$PLAYED"
fi

finish
