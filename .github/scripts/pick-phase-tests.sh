#!/usr/bin/env bash
# Picks the Phase Rust tests a change can break, for phase-engine-tests.yml.
#
#   pick-phase-tests.sh BASE HEAD   tests for the files changed from BASE to HEAD
#   pick-phase-tests.sh --full      the full set
#
# Prints one line per cargo-nextest invocation: its package and target
# arguments, a tab, and an optional filterset. No lines: nothing to test.
# Run from the repository root.
set -euo pipefail

PHASE=engine/phase
CRATES=$PHASE/crates
INTEGRATION=$CRATES/engine/tests/integration
# One invocation per crate keeps the build's peak memory down.
FULL_PACKAGES="phase-engine phase-parser phase-server server-core"

emit() { printf '%s\t%s\n' "$1" "$2"; }
finish() { exit 0; }
full() {
  for p in $FULL_PACKAGES; do emit "-p $p" ""; done
  finish
}

if [ "${1:-}" = "--full" ]; then full; fi

base=$1 head=$2
mapfile -t changed < <(git diff --name-only "$base...$head")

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
      "$PHASE"/Cargo.toml | "$PHASE"/Cargo.lock | "$PHASE"/.cargo/* | \
      "$PHASE"/.config/nextest.toml | "$PHASE"/rust-toolchain.toml)
      full ;;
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
  emit "-p phase-engine" ""
elif $engine_lib || [ ${#targets[@]} -gt 0 ]; then
  args="-p phase-engine"
  $engine_lib && args="$args --lib"
  for t in $(printf '%s\n' "${!targets[@]}" | sort); do args="$args --test $t"; done
  filter=""
  if [ ${#modules[@]} -gt 0 ]; then
    alternatives=$(printf '%s\n' "${!modules[@]}" | sort | paste -sd'|')
    filter="test(/^($alternatives)::/)"
    $engine_lib && filter="kind(lib) | $filter"
  fi
  emit "$args" "$filter"
fi

if [ ${#packages[@]} -gt 0 ]; then
  args=""
  for p in $(printf '%s\n' "${!packages[@]}" | sort); do args="$args -p $p"; done
  emit "${args# }" ""
fi

finish
