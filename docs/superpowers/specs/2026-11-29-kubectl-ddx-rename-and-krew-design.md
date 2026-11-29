# `kubectl-ddx` Rename & Krew Packaging Design

## Intent & Why
Rebrand `kubectl-why` to **`kubectl-ddx`** (`kubectl ddx ...` — differential diagnosis for Kubernetes workloads) and structure the repository, licensing, archives, and manifests to match Kubernetes/Krew ecosystem standards so releases can be installed via Krew immediately and submitted to `kubernetes-sigs/krew-index` later without rework.

## Goals, Non-Goals, and Anti-Goals
- **Goals:**
  - Rename crate, binary, CLI metadata, environment variables, config path, and kind playground from `why`/`kubectl-why` to `ddx`/`kubectl-ddx`.
  - Migrate the existing local `~/.config/kubectl-why` directory to `~/.config/kubectl-ddx`.
  - Add an MIT `LICENSE` (bundled in every release archive per Krew policy) and `README.md`.
  - Add Krew plumbing: `.krew.yaml` template, local/CI packaging & manifest-rendering helper (`scripts/package-krew.sh`), and `.github/workflows/release.yml` building `(linux, darwin) × (amd64, arm64)` plus `windows/amd64`.
  - Verify end-to-end local installation against installed Krew (`v0.5.0`, `linux/amd64`).
- **Non-Goals:**
  - Opening a pull request to `kubernetes-sigs/krew-index`.
  - Renaming the `/home/acohea/Documents/Code/kubernetes-why` workspace directory (handled out-of-band by the user).
  - Changing workload diagnostic or LLM-handoff behavior.
- **Anti-Goals:**
  - Enabling an un-gated `krew-release-bot` CI job that fails tag builds prior to manual `krew-index` onboarding.
  - Shipping release archives without `LICENSE` at archive root.

## Constraints
- **Naming chain:** Repo `AdrienneCohea/kubectl-ddx`, Cargo package & binary `kubectl-ddx` (`kubectl-ddx.exe` on Windows), CLI command `kubectl ddx`, Krew plugin name `ddx`.
- **Environment variables:** `KDDX_CONFIG`, `KDDX_LLM_CMD`, `KDDX_DISABLE_LLM` (replacing `KWHY_*`).
- **Config path:** `$XDG_CONFIG_HOME/kubectl-ddx/config.toml`, falling back to `$HOME/.config/kubectl-ddx/config.toml` (and `%APPDATA%\kubectl-ddx\config.toml` on Windows when `XDG_CONFIG_HOME` and `HOME` are unset).
- **Playground identifiers:** Cluster/namespace `ddx-playground`, quota namespace `ddx-playground-quota`, webhook `ddx-playground-broken-webhook`, trap label `ddx-webhook-trap`.
- **License:** MIT (`LICENSE` at repo root, copyright Adrienne Cohea).

## Approaches Considered
- **Approach A — Shared packaging script + rendered `ddx.yaml` release asset + gated `.krew.yaml` (Chosen):** Use `scripts/package-krew.sh` locally and in GitHub Actions to package archives, compute SHA256s, and attach a ready-to-install `ddx.yaml` to GitHub Releases alongside `.krew.yaml` (with `krew-release-bot` gated behind `vars.ENABLE_KREW_BOT == 'true'`). Chosen so Krew installs work directly from GitHub Releases and locally without failing CI before upstream submission.
- **Approach B — `.krew.yaml` template + tarball-only CI (Rejected):** Simpler CI, but produces no usable `ddx.yaml` with real SHA256s until upstream `krew-index` submission.

## Decisions Made
- **User decisions:** Host on GitHub (`AdrienneCohea/kubectl-ddx`); MIT license; Approach A; migrate local `~/.config/kubectl-why` → `~/.config/kubectl-ddx` and leave workspace folder untouched; build `(linux, darwin) × (amd64, arm64)` with Windows as an optional stretch goal.
- **Builder calls (proposing for confirmation):**
  - **Windows stretch goal — include `windows/amd64`, skip `windows/arm64`:** Your dependency tree uses pure-Rust `rustls` + `ring` (no OpenSSL/CMake toolchain hurdles), so `x86_64-pc-windows-msvc` on `windows-latest` packaged as `.zip` with `kubectl-ddx.exe` is clean and completes Krew's standard 5-platform matrix (`linux/amd64`, `linux/arm64`, `darwin/amd64`, `darwin/arm64`, `windows/amd64`), while `windows/arm64` is skipped to avoid cross-linking friction.
  - **GitHub remote via `gh`:** Create public repo `AdrienneCohea/kubectl-ddx` via `gh repo create` and set `origin` (without pushing a release tag yet), so URLs in `Cargo.toml`, `README.md`, and `.krew.yaml` resolve to a real repo.

## Left to the Builder
- Archive filename convention (`kubectl-ddx-<version>-<os>-<arch>.tar.gz` / `.zip`).
- GitHub Actions runner/target mapping (native Linux `ubuntu-latest` + `ubuntu-24.04-arm`, macOS `macos-latest` building `aarch64-apple-darwin` and `x86_64-apple-darwin`, Windows `windows-latest` building `x86_64-pc-windows-msvc`).
- `README.md` layout and CLI/Krew install examples.
