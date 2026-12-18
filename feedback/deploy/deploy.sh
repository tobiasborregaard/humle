#!/bin/sh
# Build humle-feedback (static musl, in rust:1-alpine like xtask's release builds),
# copy it to the server and (re)start the service.
#   feedback/deploy/deploy.sh [ssh-host]       (default: goon)
# One-time setup on the server: the nginx location in website/deploy/humle.brbb.dk.conf
# (redeploy that conf: sudo install -m 644 humle.brbb.dk.conf /etc/nginx/conf.d/ && sudo nginx -t && sudo systemctl reload nginx).
set -eu
HOST="${1:-goon}"
RUNTIME="${XTASK_CONTAINER_RUNTIME:-$(command -v podman >/dev/null && echo podman || echo docker)}"
cd "$(dirname "$0")/../.."
"$RUNTIME" run --rm -v "$PWD:/src:Z" -w /src -e CARGO_TARGET_DIR=/src/target/feedback-musl "${XTASK_RUST_IMAGE:-rust:1-alpine}" \
  sh -c 'apk add --no-cache musl-dev >/dev/null && cargo build --release --locked -p humle-feedback'
BIN=target/feedback-musl/release/humle-feedback
scp "$BIN" feedback/deploy/humle-feedback.service "$HOST:/tmp/"
ssh "$HOST" 'sudo install -m 755 /tmp/humle-feedback /usr/local/bin/humle-feedback \
  && sudo install -m 644 /tmp/humle-feedback.service /etc/systemd/system/humle-feedback.service \
  && rm /tmp/humle-feedback /tmp/humle-feedback.service \
  && sudo systemctl daemon-reload && sudo systemctl enable --now humle-feedback && sudo systemctl restart humle-feedback \
  && sleep 1 && curl -fsS http://127.0.0.1:6010/api/feedback/health'
echo "deployed humle-feedback to $HOST"
