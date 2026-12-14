#!/bin/sh
# Puts the web client behind the team's sign-in.
#
# With WORKSPACE_URL (the workspace's private URL, e.g. http://host:8787):
# nginx asks the workspace on every request whether the visitor is signed in,
# and sends anyone who is not to the workspace to sign in (the workspace needs
# PUBLIC_URL and GAME_URL for that). /api/auth/* is passed through to the
# workspace, which hands the sign-in back to this domain and serves the
# player's profile (name, stops) to the client.
#
# Otherwise, with TEAM_PASSWORD: HTTP basic auth, user "team".
#
# PHASE_SERVER_UPSTREAM (the game server's private URL, e.g. http://host:9374)
# also serves the game socket at /ws on this domain, behind the same sign-in.
# Point PHASE_MULTIPLAYER_SERVER_URL at wss://<this domain>/ws to use it.
set -eu
mkdir -p /tmp/phase-web
conf=/tmp/phase-web/auth.conf
strip() { printf '%s' "$1" | sed 's#/*$##'; }

if [ -n "${WORKSPACE_URL:-}" ]; then
  ws=$(strip "$WORKSPACE_URL")
  cat > "$conf" <<EOF
auth_request /_cw/check;
error_page 401 = @cw_signin;
location = /_cw/check {
  internal;
  proxy_pass $ws/api/auth/check;
  proxy_pass_request_body off;
  proxy_set_header Content-Length "";
  proxy_set_header Host \$http_host;
}
# The workspace builds the redirect, so the original URI is never written
# into a header here.
location @cw_signin {
  auth_request off;
  rewrite ^ /api/auth/sso/start break;
  proxy_pass $ws;
  proxy_pass_request_body off;
  proxy_set_header Content-Length "";
  proxy_set_header Host \$http_host;
  proxy_set_header X-Original-URI \$request_uri;
}
location /api/auth/ {
  auth_request off;
  proxy_pass $ws;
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
  echo "30-team-auth.sh: team sign-in through the workspace"
elif [ -n "${TEAM_PASSWORD:-}" ]; then
  # nginx accepts {PLAIN} entries; the file never leaves the container.
  printf 'team:{PLAIN}%s\n' "$TEAM_PASSWORD" > /tmp/phase-web/htpasswd
  printf 'auth_basic "Phase";\nauth_basic_user_file /tmp/phase-web/htpasswd;\n' > "$conf"
  echo "30-team-auth.sh: basic auth on (user: team)"
else
  : > "$conf"
  echo "30-team-auth.sh: no WORKSPACE_URL or TEAM_PASSWORD, client is open" >&2
fi

if [ -n "${PHASE_SERVER_UPSTREAM:-}" ]; then
  cat >> "$conf" <<EOF
location = /ws {
  proxy_pass $(strip "$PHASE_SERVER_UPSTREAM")/ws;
  proxy_http_version 1.1;
  proxy_set_header Upgrade \$http_upgrade;
  proxy_set_header Connection "upgrade";
  proxy_read_timeout 1h;
  proxy_send_timeout 1h;
}
EOF
  echo "30-team-auth.sh: game socket at /ws"
fi
