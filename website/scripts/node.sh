#!/bin/sh
# Run Node.js >= 22.23.4 (Astro 7's minimum). Order: `node-24` (Fedora's nodejs24 package),
# then the system `node` when it is new enough, then Node 24 through npx (downloaded once
# into the npm cache).
#   sh scripts/node.sh node_modules/astro/bin/astro.mjs build
set -eu
if command -v node-24 >/dev/null 2>&1; then exec node-24 "$@"; fi
need_major=22; need_minor=23; need_patch=4
v="$(node --version 2>/dev/null | sed 's/^v//')" || v=""
ok=0
if [ -n "$v" ]; then
  IFS=. read -r ma mi pa <<EOV
$v
EOV
  if [ "$ma" -gt "$need_major" ] || { [ "$ma" -eq "$need_major" ] && { [ "$mi" -gt "$need_minor" ] || { [ "$mi" -eq "$need_minor" ] && [ "${pa%%[!0-9]*}" -ge "$need_patch" ]; }; }; }; then
    ok=1
  fi
fi
if [ "$ok" = 1 ]; then
  exec node "$@"
fi
[ -n "${HUMLE_SITE_QUIET:-}" ] || echo "node ${v:-missing} is older than 22.23.4: using node@24 via npx (install nodejs24 to skip this)" >&2
exec npx -y -p node@24 node "$@"
