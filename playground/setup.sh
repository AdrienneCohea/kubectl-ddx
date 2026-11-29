#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
CLUSTER_NAME="ddx-playground"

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
  kubectl ddx deploy/crashloop -n ddx-playground
  kubectl ddx deploy/oom-137 -n ddx-playground
  kubectl ddx deploy/unready -n ddx-playground
  kubectl ddx deploy/unschedulable -n ddx-playground
  kubectl ddx deploy/scaled-zero -n ddx-playground
  kubectl ddx deploy/failed-create-webhook -n ddx-playground
  kubectl ddx deploy/failed-create-quota -n ddx-playground-quota

(Or during development: `cargo run -- deploy/crashloop -n ddx-playground`)
EOF
