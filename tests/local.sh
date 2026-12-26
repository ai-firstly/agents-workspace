#!/usr/bin/env bash
# Starts only a disposable local container with a new volume.
set -euo pipefail
name=agents-workspace-test-$$
port="${ORCA_TEST_PORT:-18297}"
base=http://localhost:$port
other=http://127.0.0.1:$port
t3base=http://t3.localhost:$port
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
  -e ORCA_ALLOWED_URLS="$other" -e ENABLE_T3CODE=1 -e T3CODE_PUBLIC_URL="$t3base" \
  -p "127.0.0.1:$port:$port" -v "$name:/data" "$name"
wait_ready() {
  local url="$1"
  for ((i=0;i<120;i++)); do
    if curl -fs "$url" >/dev/null; then return; fi
    sleep 1
  done
  echo "Runtime not ready: $url" >&2
  exit 1
}
wait_ready "$base/healthz"
wait_ready "$t3base/healthz"
node tests/edge.mjs "$base"
printf '%s' "$ORCA_ADMIN_PASSWORD" | node tests/browser.mjs "$base" "$other"
printf '%s' "$ORCA_ADMIN_PASSWORD" | node tests/t3.mjs "$base" "$t3base"
if [ -x "${ORCA_BIN:-/Applications/Orca.app/Contents/Resources/bin/orca}" ]; then
  printf '%s' "$ORCA_ADMIN_PASSWORD" | node tests/native.mjs "$base" "$other"
fi
docker exec --user orca "$name" sh -c 'test ! -r /proc/1/environ && test ! -r /data/control && echo ready > /data/home/.volume-test'
# Verify T3 Code crash does not interrupt Orca and recovers automatically.
orca_pid_before="$(docker exec "$name" pgrep -f 'node /opt/host/runtime.mjs')"
docker exec "$name" pkill -TERM -f '/opt/t3/t3 serve'
sleep 2
curl -fs "$base/healthz" >/dev/null
orca_pid_after="$(docker exec "$name" pgrep -f 'node /opt/host/runtime.mjs')"
test "$orca_pid_before" = "$orca_pid_after"
wait_ready "$t3base/healthz"
echo "PASS: T3 Code crash isolation and recovery"
docker restart "$name" >/dev/null
wait_ready "$base/healthz"
wait_ready "$t3base/healthz"
docker exec --user orca "$name" grep -qx ready /data/home/.volume-test
docker exec --user gateway "$name" grep -qF "$base" /data/control/selection.json
echo "PASS: volume, isolation and restart"
