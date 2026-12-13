#!/bin/sh
# Puts the web client behind HTTP basic auth when TEAM_PASSWORD is set.
# Username "team", password TEAM_PASSWORD.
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
