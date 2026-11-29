#!/usr/bin/env bash
set -euo pipefail

CLUSTER_NAME="why-playground"

if command -v kind >/dev/null 2>&1 && kind get clusters | grep -qx "$CLUSTER_NAME"; then
  kind delete cluster --name "$CLUSTER_NAME"
else
  echo "kind cluster '$CLUSTER_NAME' not found (nothing to delete)"
fi
