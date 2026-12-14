#!/bin/sh
# Puts the web client behind HTTP basic auth when TEAM_PASSWORD is set.
# Username "team", password TEAM_PASSWORD.
#
# With PHASE_WORKSPACE_URL (the workspace's private address, e.g.
# http://mtg-hillengine.railway.internal:8787) it also serves the team's decks at
# /team/decks.json from the workspace. The browser's basic-auth header goes
# along, and the workspace accepts the team password in it, so no secret is
# written here. PHASE_TEAM_DECKS_URL (set in the image) points the client there.
set -eu
mkdir -p /tmp/phase-web
if [ -n "${TEAM_PASSWORD:-}" ]; then
  # nginx accepts {PLAIN} entries; the file never leaves the container.
  printf 'team:{PLAIN}%s\n' "$TEAM_PASSWORD" > /tmp/phase-web/htpasswd
  printf 'auth_basic "Phase";\nauth_basic_user_file /tmp/phase-web/htpasswd;\n' > /tmp/phase-web/auth.conf
  echo "30-team-auth.sh: basic auth on (user: team)"
else
  : > /tmp/phase-web/auth.conf
  echo "30-team-auth.sh: TEAM_PASSWORD not set, client is open" >&2
fi

workspace=${PHASE_WORKSPACE_URL:-}
workspace=${workspace%/}
case $workspace in
  http://* | https://*) ;;
  *) workspace= ;;
esac
if [ -n "$workspace" ] && [ -n "${TEAM_PASSWORD:-}" ]; then
  # A variable in proxy_pass makes nginx resolve the workspace per request, so
  # nginx starts even while the workspace is down. That needs a resolver: the
  # container's own (Railway's private DNS), bracketed when it is IPv6.
  ns=$(awk '$1 == "nameserver" { print $2; exit }' /etc/resolv.conf)
  case $ns in *:*) ns="[$ns]" ;; esac
  {
    printf 'resolver %s valid=30s;\n' "${ns:-127.0.0.11}"
    printf 'location = /team/decks.json {\n'
    printf '  set $team_feed "%s/api/phase/feed?format=standard";\n' "$workspace"
    printf '  proxy_pass $team_feed;\n'
    printf '  proxy_set_header Cookie "";\n'
    printf '  add_header Cache-Control "no-store" always;\n'
    printf '}\n'
  } >> /tmp/phase-web/auth.conf
  echo "30-team-auth.sh: team decks at /team/decks.json from $workspace"
else
  printf 'location = /team/decks.json { return 404; }\n' >> /tmp/phase-web/auth.conf
fi
