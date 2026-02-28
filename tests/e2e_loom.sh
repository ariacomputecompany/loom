#!/usr/bin/env bash
set -euo pipefail

BASE_URL="${LOOM_BASE_URL:-http://127.0.0.1:18090}"
DATA_DIR="${LOOM_TEST_DATA_DIR:-/tmp/loom-e2e}"
LOG_FILE="${LOOM_TEST_LOG:-/tmp/loom-e2e.log}"

cleanup() {
  if [[ -n "${SERVER_PID:-}" ]]; then
    kill "$SERVER_PID" >/dev/null 2>&1 || true
  fi
}
trap cleanup EXIT

rm -rf "$DATA_DIR"
mkdir -p "$DATA_DIR/fixture/rootfs"
echo "hello" > "$DATA_DIR/fixture/rootfs/hello.txt"

echo "[e2e] starting loom server"
cargo build >/dev/null 2>&1
LOOM_HTTP_ADDR=127.0.0.1:18090 LOOM_DATA_DIR="$DATA_DIR" cargo run >/tmp/loom-e2e.log 2>&1 &
SERVER_PID=$!

for _ in $(seq 1 120); do
  if curl -fsS "$BASE_URL/health" >/dev/null 2>&1; then
    break
  fi
  sleep 0.5
done

if ! curl -fsS "$BASE_URL/health" >/dev/null 2>&1; then
  echo "[e2e] server did not start" >&2
  cat "$LOG_FILE" >&2 || true
  exit 1
fi

echo "[e2e] create container"
create_resp=$(curl -fsS -X POST "$BASE_URL/api/containers" \
  -H 'content-type: application/json' \
  -d "{\"name\":\"src\",\"rootfs_path\":\"$DATA_DIR/fixture/rootfs\",\"command\":[\"/bin/sh\",\"-lc\",\"sleep 60\"],\"start_immediately\":true}")
container_id=$(echo "$create_resp" | jq -r '.container.container_id')
[[ -n "$container_id" && "$container_id" != "null" ]]

echo "[e2e] snapshot"
snap_op=$(curl -fsS -X POST "$BASE_URL/api/containers/$container_id/snapshot" \
  -H 'content-type: application/json' \
  -d '{"consistency_mode":"crash-consistent"}')
snapshot_id=$(echo "$snap_op" | jq -r '.snapshot_id')
[[ -n "$snapshot_id" && "$snapshot_id" != "null" ]]

echo "[e2e] clone immediate"
clone_op=$(curl -fsS -X POST "$BASE_URL/api/snapshots/$snapshot_id/clone" \
  -H 'content-type: application/json' \
  -d '{"resume_policy":"immediate"}')
clone_result_id=$(echo "$clone_op" | jq -r '.result_container_id')
[[ -n "$clone_result_id" && "$clone_result_id" != "null" ]]

echo "[e2e] fork immediate"
fork_op=$(curl -fsS -X POST "$BASE_URL/api/containers/$container_id/fork" \
  -H 'content-type: application/json' \
  -d '{"resume_policy":"immediate"}')
fork_result_id=$(echo "$fork_op" | jq -r '.result_container_id')
[[ -n "$fork_result_id" && "$fork_result_id" != "null" ]]

echo "[e2e] pin/unpin/delete snapshot"
curl -fsS -X POST "$BASE_URL/api/snapshots/$snapshot_id/pin" -H 'content-type: application/json' -d '{}' >/dev/null
pinned_delete_code=$(curl -s -o /dev/null -w '%{http_code}' -X DELETE "$BASE_URL/api/snapshots/$snapshot_id")
[[ "$pinned_delete_code" == "409" ]]
curl -fsS -X POST "$BASE_URL/api/snapshots/$snapshot_id/unpin" -H 'content-type: application/json' -d '{}' >/dev/null
curl -fsS -X DELETE "$BASE_URL/api/snapshots/$snapshot_id" >/dev/null

echo "[e2e] cleanup containers"
for cid in "$fork_result_id" "$clone_result_id" "$container_id"; do
  curl -s -X POST "$BASE_URL/api/containers/$cid/kill" -H 'content-type: application/json' -d '{}' >/dev/null || true
  curl -s -X DELETE "$BASE_URL/api/containers/$cid" >/dev/null || true
done

echo "[e2e] PASS"
