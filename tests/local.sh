#!/usr/bin/env bash
# Starts only a disposable local container with a new volume.
set -euo pipefail
name=orca-workspace-test-$$
port="${ORCA_TEST_PORT:-18297}"
base=http://localhost:$port
other=http://127.0.0.1:$port
docker build -t "$name" .
docker volume create "$name" >/dev/null
cleanup() {
  docker rm -f "$name" >/dev/null 2>&1 || true
  docker volume rm "$name" >/dev/null
  docker image rm "$name" >/dev/null
}
trap cleanup EXIT
export ORCA_ADMIN_PASSWORD="$(openssl rand -hex 32)"
docker run --name "$name" -d -e ORCA_ADMIN_PASSWORD -e PORT="$port" \
  -e ORCA_ALLOWED_URLS="$other" -p "127.0.0.1:$port:$port" -v "$name:/data" "$name"
wait_ready() {
  for ((i=0;i<90;i++)); do
    if curl -fs "$base/healthz" >/dev/null; then return; fi
    sleep 1
  done
  echo "Runtime not ready" >&2
  exit 1
}
wait_ready
node tests/edge.mjs "$base"
printf '%s' "$ORCA_ADMIN_PASSWORD" | node tests/browser.mjs "$base" "$other"
if [ -x "${ORCA_BIN:-/Applications/Orca.app/Contents/Resources/bin/orca}" ]; then
  printf '%s' "$ORCA_ADMIN_PASSWORD" | node tests/native.mjs "$base" "$other"
fi
docker exec --user orca "$name" sh -c 'test ! -r /proc/1/environ && test ! -r /data/control && echo ready > /data/home/.volume-test'
docker restart "$name" >/dev/null
wait_ready
docker exec --user orca "$name" grep -qx ready /data/home/.volume-test
docker exec --user gateway "$name" grep -qF "$base" /data/control/selection.json
echo "PASS: volume, isolation and restart"
