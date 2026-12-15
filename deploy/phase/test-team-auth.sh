#!/bin/sh
# Checks 30-team-auth.sh: sign-in that is asked for but can't be set up must
# stop the container, never start the client open. Run: sh deploy/phase/test-team-auth.sh
set -u
dir=$(dirname "$0")
fails=0
run() { env -i PATH="$PATH" "$@" sh "$dir/30-team-auth.sh" >/dev/null 2>&1; }
expect() { # expect <want-exit> <label> env...
  want=$1 label=$2; shift 2
  run "$@"; got=$?
  if [ "$want" = 0 ] && [ "$got" != 0 ] || [ "$want" != 0 ] && [ "$got" = 0 ]; then
    echo "FAIL: $label (exit $got)"; fails=$((fails + 1))
  else
    echo "ok: $label"
  fi
}
conf=/tmp/phase-web/auth.conf
expect 1 "profiles without a workspace URL stops" TEAM_SIGN_IN=profiles TEAM_PASSWORD=x
expect 1 "profiles with a malformed workspace URL stops" TEAM_SIGN_IN=profiles PHASE_WORKSPACE_URL=mtg-hillengine.railway.internal:8080
expect 1 "unknown TEAM_SIGN_IN stops" TEAM_SIGN_IN=profile PHASE_WORKSPACE_URL=http://ws:8080
expect 0 "profiles with a workspace URL starts" TEAM_SIGN_IN=profiles PHASE_WORKSPACE_URL=http://ws:8080
grep -q 'auth_request /_cw/check;' "$conf" || { echo "FAIL: profiles config has no auth_request"; fails=$((fails + 1)); }
for f in team.json:standard team-modern.json:modern team-pioneer.json:pioneer; do
  grep -q "location = /feeds/${f%%:*} {" "$conf" && grep -q "/api/phase/feed?format=${f#*:}\";" "$conf" \
    || { echo "FAIL: no ${f%%:*} feed route to format=${f#*:}"; fails=$((fails + 1)); }
done
expect 0 "basic auth starts" TEAM_PASSWORD=secret
grep -q 'auth_basic "Phase";' "$conf" || { echo "FAIL: basic auth config missing"; fails=$((fails + 1)); }
expect 0 "nothing set starts open, as documented" 
grep -q 'location = /feeds/team-modern.json { return 404; }' "$conf" || { echo "FAIL: without a workspace the Modern feed should 404"; fails=$((fails + 1)); }
[ "$fails" = 0 ] && echo "all passed" || exit 1
