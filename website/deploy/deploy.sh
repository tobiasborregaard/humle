#!/bin/sh
# Deploy humle.brbb.dk: the static site plus the humle-feedback collector, as the
# serverhandler app in /srv/serverhandler/humle-site on goon (docker compose, no sudo).
#   website/deploy/deploy.sh [ssh-host]       (default: goon)
#   SKIP_FEEDBACK=1 ...                        only the site
set -eu
HOST="${1:-goon}"
APP="${HUMLE_SITE_APP:-/srv/serverhandler/humle-site}"
cd "$(dirname "$0")/../.."
ROOT="$PWD"

# 1. The site.
(cd website && npm run build)

# 2. humle-feedback: a static musl binary, built in rust:1-alpine like xtask's release builds.
if [ -z "${SKIP_FEEDBACK:-}" ]; then
  RUNTIME="${XTASK_CONTAINER_RUNTIME:-$(command -v podman >/dev/null && echo podman || echo docker)}"
  "$RUNTIME" run --rm -v "$ROOT:/src:Z" -w /src -e CARGO_TARGET_DIR=/src/target/feedback-musl \
    -u "$(id -u):$(id -g)" -e CARGO_HOME=/src/target/feedback-musl/cargo \
    "${XTASK_RUST_IMAGE:-rust:1-alpine}" cargo build --release --locked -p humle-feedback
  ssh "$HOST" "mkdir -p $APP/bin $APP/feedback-data"
  rsync -z target/feedback-musl/release/humle-feedback "$HOST:$APP/bin/humle-feedback.new"
  ssh "$HOST" "mv $APP/bin/humle-feedback.new $APP/bin/humle-feedback && chmod 755 $APP/bin/humle-feedback"
fi

# 3. Config, then the site (new files first, then delete what's gone, so pages never point at missing assets).
rsync -z website/deploy/app.toml website/deploy/compose.yaml website/deploy/site.conf "$HOST:$APP/"
rsync -rlz --chmod=D755,F644 website/dist/ "$HOST:$APP/dist/"
rsync -rlz --delete --chmod=D755,F644 website/dist/ "$HOST:$APP/dist/"

# 4. (Re)start: nginx re-reads site.conf, feedback picks up a new binary.
ssh "$HOST" "cd $APP && docker compose up -d --remove-orphans && docker compose restart && sleep 1 && curl -fsS http://127.0.0.1:8091/api/feedback/health"
echo "deployed to $HOST:$APP"
