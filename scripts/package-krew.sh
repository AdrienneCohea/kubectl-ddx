#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"

usage() {
  cat >&2 <<'EOF'
Usage:
  scripts/package-krew.sh archive --version <ver> --os <linux|darwin|windows> --arch <amd64|arm64> --bin <path> --out-dir <dir>
  scripts/package-krew.sh manifest --version <ver> --repo <owner/name> --dist-dir <dir> --out <manifest.yaml> [--base-uri <prefix>]
EOF
  exit 1
}

normalize_version() {
  local raw="$1"
  if [[ -z "$raw" ]]; then
    echo "error: --version cannot be empty" >&2
    exit 1
  fi
  echo "v${raw#v}"
}

compute_sha256() {
  local file="$1"
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$file" | awk '{print $1}'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$file" | awk '{print $1}'
  else
    echo "error: neither sha256sum nor shasum found on PATH" >&2
    exit 1
  fi
}

cmd_archive() {
  local raw_version="" os="" arch="" bin_path="" out_dir=""
  while [[ $# -gt 0 ]]; do
    case "$1" in
      --version) raw_version="${2:-}"; shift 2 ;;
      --os) os="${2:-}"; shift 2 ;;
      --arch) arch="${2:-}"; shift 2 ;;
      --bin) bin_path="${2:-}"; shift 2 ;;
      --out-dir) out_dir="${2:-}"; shift 2 ;;
      *) echo "error: unknown flag '$1'" >&2; usage ;;
    esac
  done

  if [[ -z "$raw_version" || -z "$os" || -z "$arch" || -z "$bin_path" || -z "$out_dir" ]]; then
    usage
  fi
  case "$os" in
    linux|darwin|windows) ;;
    *) echo "error: unsupported --os '$os' (expected linux, darwin, or windows)" >&2; exit 1 ;;
  esac
  case "$arch" in
    amd64|arm64) ;;
    *) echo "error: unsupported --arch '$arch' (expected amd64 or arm64)" >&2; exit 1 ;;
  esac
  if [[ ! -f "$bin_path" ]]; then
    echo "error: binary not found at '$bin_path'" >&2
    exit 1
  fi
  if [[ ! -f "${REPO_ROOT}/LICENSE" ]]; then
    echo "error: LICENSE not found at '${REPO_ROOT}/LICENSE'" >&2
    exit 1
  fi

  local version
  version="$(normalize_version "$raw_version")"
  mkdir -p "$out_dir"
  local abs_out_dir
  abs_out_dir="$(cd "$out_dir" && pwd)"

  local stage_dir
  stage_dir="$(mktemp -d)"
  trap "rm -rf '${stage_dir}'" RETURN

  cp "${REPO_ROOT}/LICENSE" "${stage_dir}/LICENSE"
  chmod 0644 "${stage_dir}/LICENSE"

  if [[ "$os" == "windows" ]]; then
    local archive_path="${abs_out_dir}/kubectl-ddx-${version}-${os}-${arch}.zip"
    cp "$bin_path" "${stage_dir}/kubectl-ddx.exe"
    local py_bin="" cand
    for cand in python3 python; do
      if command -v "$cand" >/dev/null 2>&1 && "$cand" -c "import sys, zipfile; sys.exit(0)" >/dev/null 2>&1; then
        py_bin="$cand"
        break
      fi
    done
    if [[ -n "$py_bin" ]]; then
      (
        cd "$stage_dir"
        "$py_bin" - <<'PY'
import zipfile
with zipfile.ZipFile("out.zip", "w", compression=zipfile.ZIP_DEFLATED) as zf:
    zf.write("kubectl-ddx.exe", arcname="kubectl-ddx.exe")
    zf.write("LICENSE", arcname="LICENSE")
PY
      )
      mv "${stage_dir}/out.zip" "$archive_path"
    elif command -v powershell.exe >/dev/null 2>&1; then
      (
        cd "$stage_dir"
        powershell.exe -NoProfile -Command "Compress-Archive -Force -Path 'kubectl-ddx.exe','LICENSE' -DestinationPath 'out.zip'"
      )
      mv "${stage_dir}/out.zip" "$archive_path"
    elif command -v zip >/dev/null 2>&1; then
      rm -f "$archive_path"
      (cd "$stage_dir" && zip -q "$archive_path" kubectl-ddx.exe LICENSE)
    else
      echo "error: python3/python, powershell.exe, or zip is required to create .zip archives" >&2
      exit 1
    fi
    echo "$archive_path"
  else
    local archive_path="${abs_out_dir}/kubectl-ddx-${version}-${os}-${arch}.tar.gz"
    cp "$bin_path" "${stage_dir}/kubectl-ddx"
    chmod 0755 "${stage_dir}/kubectl-ddx"
    tar -C "$stage_dir" -czf "$archive_path" kubectl-ddx LICENSE
    echo "$archive_path"
  fi
}

cmd_manifest() {
  local raw_version="" repo="" dist_dir="" out_file="" base_uri=""
  while [[ $# -gt 0 ]]; do
    case "$1" in
      --version) raw_version="${2:-}"; shift 2 ;;
      --repo) repo="${2:-}"; shift 2 ;;
      --dist-dir) dist_dir="${2:-}"; shift 2 ;;
      --out) out_file="${2:-}"; shift 2 ;;
      --base-uri) base_uri="${2:-}"; shift 2 ;;
      *) echo "error: unknown flag '$1'" >&2; usage ;;
    esac
  done

  if [[ -z "$raw_version" || -z "$repo" || -z "$dist_dir" || -z "$out_file" ]]; then
    usage
  fi
  if [[ ! -d "$dist_dir" ]]; then
    echo "error: --dist-dir '$dist_dir' does not exist" >&2
    exit 1
  fi

  local version
  version="$(normalize_version "$raw_version")"
  if [[ -z "$base_uri" ]]; then
    base_uri="https://github.com/${repo}/releases/download/${version}"
  fi
  base_uri="${base_uri%/}"

  mkdir -p "$(dirname "$out_file")"
  local tmp_manifest
  tmp_manifest="$(mktemp)"
  trap "rm -f '${tmp_manifest}'" RETURN

  cat > "$tmp_manifest" <<EOF
apiVersion: krew.googlecontainertools.github.com/v1alpha2
kind: Plugin
metadata:
  name: ddx
spec:
  version: "${version}"
  homepage: https://github.com/${repo}
  shortDescription: Differential diagnosis for unhealthy Kubernetes workloads
  description: |
    kubectl-ddx inspects unhealthy Pods, ReplicaSets, and Deployments to surface
    deterministic root-cause evidence in one command—including FailedCreate
    admission/quota/webhook blocks, scheduling failures, probe-triggered kills
    versus OOMKills, container crash logs, and optional handoff to a local LLM CLI.
  platforms:
EOF

  local count=0
  local pair os arch ext bin_name filename filepath sha
  for pair in linux:amd64 linux:arm64 darwin:amd64 darwin:arm64 windows:amd64; do
    os="${pair%%:*}"
    arch="${pair##*:}"
    if [[ "$os" == "windows" ]]; then
      ext="zip"
      bin_name="kubectl-ddx.exe"
    else
      ext="tar.gz"
      bin_name="kubectl-ddx"
    fi
    filename="kubectl-ddx-${version}-${os}-${arch}.${ext}"
    filepath="${dist_dir}/${filename}"
    if [[ -f "$filepath" ]]; then
      sha="$(compute_sha256 "$filepath")"
      cat >> "$tmp_manifest" <<EOF
    - selector:
        matchLabels:
          os: ${os}
          arch: ${arch}
      uri: ${base_uri}/${filename}
      sha256: "${sha}"
      files:
        - from: ${bin_name}
          to: .
        - from: LICENSE
          to: .
      bin: ${bin_name}
EOF
      count=$((count + 1))
    fi
  done

  if [[ "$count" -eq 0 ]]; then
    echo "error: no matching kubectl-ddx-${version}-* archives found in '$dist_dir'" >&2
    exit 1
  fi

  mv "$tmp_manifest" "$out_file"
}

subcmd="${1:-}"
if [[ -z "$subcmd" ]]; then
  usage
fi
shift

case "$subcmd" in
  archive) cmd_archive "$@" ;;
  manifest) cmd_manifest "$@" ;;
  *) echo "error: unknown subcommand '$subcmd'" >&2; usage ;;
esac
