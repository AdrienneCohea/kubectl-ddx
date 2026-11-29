#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
CLUSTER_NAME="why-playground"

if ! command -v kind >/dev/null 2>&1; then
  echo "error: 'kind' is not installed or not on PATH" >&2
  exit 1
fi

if ! kind get clusters | grep -qx "$CLUSTER_NAME"; then
  kind create cluster --config "$SCRIPT_DIR/kind-config.yaml"
fi

kubectl --context "kind-$CLUSTER_NAME" apply -f "$SCRIPT_DIR/broken-workloads.yaml"

cat <<'EOF'

Playground ready! Give pods ~10s to hit their failure states, then try:
  cargo run -- deploy/crashloop -n why-playground
  cargo run -- deploy/oom-137 -n why-playground
  cargo run -- deploy/unready -n why-playground
  cargo run -- deploy/unschedulable -n why-playground
  cargo run -- deploy/scaled-zero -n why-playground
  cargo run -- deploy/failed-create-webhook -n why-playground
  cargo run -- deploy/failed-create-quota -n why-playground-quota
EOF
