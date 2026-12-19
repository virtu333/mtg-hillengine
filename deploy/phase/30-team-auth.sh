#!/bin/sh
# Puts the web client behind the team's sign-in, and serves the team's decks.
#
# PHASE_WORKSPACE_URL is the workspace's private address, e.g.
# http://mtg-hillengine.railway.internal:8080 (the workspace's PORT on Railway).
#
# With TEAM_SIGN_IN=profiles and PHASE_WORKSPACE_URL: nginx asks the workspace
# on every request whether the visitor is signed in, and sends anyone who is
# not to the workspace to sign in (the workspace needs PUBLIC_URL and GAME_URL
# for that). /api/auth/* is passed through to the workspace, which hands the
# sign-in back to this domain and serves the player's profile (name, stops).
#
# TEAM_SIGN_IN=profiles without a usable PHASE_WORKSPACE_URL, or any other
# TEAM_SIGN_IN value, stops the container instead of starting open.
#
# Otherwise, with TEAM_PASSWORD: HTTP basic auth, user "team".
#
# With PHASE_WORKSPACE_URL it also serves the team's decks at /feeds/team.json
# (Standard), /feeds/team-modern.json and /feeds/team-pioneer.json from the
# workspace. The player's cookie or basic-auth header goes along, so
# no secret is written here. PHASE_TEAM_DECKS_URL (set in the image) points the
# client there.
#
# PHASE_SERVER_UPSTREAM (the game server's private URL, e.g. http://host:9374)
# also serves the game socket at /ws on this domain, behind the same sign-in.
# Point PHASE_MULTIPLAYER_SERVER_URL at wss://<this domain>/ws to use it.
set -eu
mkdir -p /tmp/phase-web
conf=/tmp/phase-web/auth.conf
strip() { printf '%s' "$1" | sed 's#/*$##'; }

workspace=$(strip "${PHASE_WORKSPACE_URL:-}")
case $workspace in
  http://* | https://*) ;;
  *) workspace= ;;
esac
upstream=$(strip "${PHASE_SERVER_UPSTREAM:-}")

# A variable in proxy_pass makes nginx resolve the upstream per request, so
# nginx starts even while the workspace is down. That needs a resolver: the
# container's own (Railway's private DNS), bracketed when it is IPv6.
ns=$(awk '$1 == "nameserver" { print $2; exit }' /etc/resolv.conf 2>/dev/null || true)
case $ns in *:*) ns="[$ns]" ;; esac
printf 'resolver %s valid=30s;\n' "${ns:-127.0.0.11}" > "$conf"

# A sign-in that is asked for but can't be set up stops the container rather
# than serving the client open.
case ${TEAM_SIGN_IN:-} in
  '' | profiles) ;;
  *)
    echo "30-team-auth.sh: unknown TEAM_SIGN_IN '${TEAM_SIGN_IN}' (use profiles, or leave it unset)" >&2
    exit 1
    ;;
esac
if [ "${TEAM_SIGN_IN:-}" = profiles ] && [ -z "$workspace" ]; then
  echo "30-team-auth.sh: TEAM_SIGN_IN=profiles needs PHASE_WORKSPACE_URL (http:// or https://); refusing to start without sign-in" >&2
  exit 1
fi

profiles=
if [ "${TEAM_SIGN_IN:-}" = profiles ]; then
  profiles=1
  cat >> "$conf" <<EOF
auth_request /_cw/check;
error_page 401 = @cw_signin;
location = /_cw/check {
  internal;
  set \$cw_ws "$workspace";
  proxy_pass \$cw_ws/api/auth/check;
  proxy_pass_request_body off;
  proxy_set_header Content-Length "";
  proxy_set_header Host \$http_host;
}
# The workspace builds the redirect, so the original URI is never written
# into a header here.
location @cw_signin {
  auth_request off;
  set \$cw_ws "$workspace";
  proxy_pass \$cw_ws/api/auth/sso/start;
  proxy_method GET;
  proxy_pass_request_body off;
  proxy_set_header Content-Length "";
  proxy_set_header Host \$http_host;
  proxy_set_header X-Original-URI \$request_uri;
}
location /api/auth/ {
  auth_request off;
  # Decision logs of games against the bot are posted here (gzipped, usually well under 1 MB).
  client_max_body_size 64m;
  set \$cw_ws "$workspace";
  proxy_pass \$cw_ws;
  proxy_set_header Host \$http_host;
  proxy_set_header X-Forwarded-Host \$http_host;
  proxy_set_header X-Forwarded-Proto \$http_x_forwarded_proto;
}
# Browsers fetch the manifest without cookies.
location = /manifest.webmanifest {
  auth_request off;
  try_files \$uri =404;
}
EOF
  echo "30-team-auth.sh: team sign-in through $workspace"
elif [ -n "${TEAM_PASSWORD:-}" ]; then
  # nginx accepts {PLAIN} entries; the file never leaves the container.
  printf 'team:{PLAIN}%s\n' "$TEAM_PASSWORD" > /tmp/phase-web/htpasswd
  printf 'auth_basic "Phase";\nauth_basic_user_file /tmp/phase-web/htpasswd;\n' >> "$conf"
  echo "30-team-auth.sh: basic auth on (user: team)"
else
  echo "30-team-auth.sh: no TEAM_SIGN_IN or TEAM_PASSWORD, client is open" >&2
fi

# One feed per format: Standard at /feeds/team.json, the others beside it
# (/feeds/team-modern.json), where the client's feed registry looks for them.
team_feeds="team.json:standard team-modern.json:modern team-pioneer.json:pioneer"
if [ -n "$workspace" ] && { [ -n "$profiles" ] || [ -n "${TEAM_PASSWORD:-}" ]; }; then
  for feed in $team_feeds; do
    {
      printf 'location = /feeds/%s {\n' "${feed%%:*}"
      printf '  set $team_feed "%s/api/phase/feed?format=%s";\n' "$workspace" "${feed#*:}"
      printf '  proxy_pass $team_feed;\n'
      # Signed in with a profile, the session cookie is what the workspace checks.
      [ -n "$profiles" ] || printf '  proxy_set_header Cookie "";\n'
      printf '  add_header Cache-Control "no-store" always;\n'
      printf '}\n'
    } >> "$conf"
  done
  echo "30-team-auth.sh: team decks at /feeds/team.json (and team-modern.json, team-pioneer.json) from $workspace"
else
  for feed in $team_feeds; do
    printf 'location = /feeds/%s { return 404; }\n' "${feed%%:*}" >> "$conf"
  done
fi

if [ -n "$upstream" ]; then
  cat >> "$conf" <<EOF
location = /ws {
  set \$cw_game "$upstream";
  proxy_pass \$cw_game/ws;
  proxy_http_version 1.1;
  proxy_set_header Upgrade \$http_upgrade;
  proxy_set_header Connection "upgrade";
  proxy_read_timeout 1h;
  proxy_send_timeout 1h;
}
EOF
  echo "30-team-auth.sh: game socket at /ws"
fi
