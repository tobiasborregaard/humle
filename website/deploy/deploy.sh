#!/bin/sh
# Build the site and copy it to the web root on the server (no container).
#   website/deploy/deploy.sh [ssh-host]       (default: goon)
# One-time setup on the server (see humle.brbb.dk.conf):
#   sudo install -d -o "$USER" -g "$USER" /var/www/humle.brbb.dk
#   sudo install -m 644 humle.brbb.dk.conf /etc/nginx/conf.d/ && sudo nginx -t && sudo systemctl reload nginx
set -eu
HOST="${1:-goon}"
DEST="${HUMLE_SITE_DEST:-/var/www/humle.brbb.dk}"
cd "$(dirname "$0")/.."
npm run build
# New files first, then delete what's gone, so pages never point at missing assets.
rsync -rlz --chmod=D755,F644 dist/ "$HOST:$DEST/"
rsync -rlz --delete --chmod=D755,F644 dist/ "$HOST:$DEST/"
echo "deployed to $HOST:$DEST"
