# `kubectl-ddx` Rename & Krew Packaging Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Rename `kubectl-why` to `kubectl-ddx` (`kubectl ddx`) across code, config, and playground, add MIT licensing and 5-platform Krew release automation, migrate local XDG config, and create the `AdrienneCohea/kubectl-ddx` GitHub repository.

**Architecture:** Update the Rust crate/binary (`kubectl-ddx`), CLI metadata (`kubectl ddx`), config directory (`kubectl-ddx` with Windows `APPDATA` fallback), and `KDDX_*` environment variables. Add a shared bash helper (`scripts/package-krew.sh`) used by both local Krew testing and `.github/workflows/release.yml` to bundle `kubectl-ddx(.exe)` + `LICENSE` into release archives and render a SHA256-verified `ddx.yaml` manifest alongside a gated `.krew.yaml` template.

**Tech Stack:** Rust (Edition 2024, `clap`, `kube` w/ `rustls-tls`, `serde`, `toml`), Bash, Krew (`krew.googlecontainertools.github.com/v1alpha2`), GitHub Actions, GitHub CLI (`gh`).

**Spec:** `docs/superpowers/specs/2026-11-29-kubectl-ddx-rename-and-krew-design.md`

## Global Constraints

- Naming chain: Repo `AdrienneCohea/kubectl-ddx`, Cargo package & binary `kubectl-ddx` (`kubectl-ddx.exe` on Windows), CLI command `kubectl ddx`, Krew plugin name `ddx`.
- Environment variables: `KDDX_CONFIG`, `KDDX_LLM_CMD`, `KDDX_DISABLE_LLM` (replacing `KWHY_*`).
- Config path: `$XDG_CONFIG_HOME/kubectl-ddx/config.toml`, falling back to `$HOME/.config/kubectl-ddx/config.toml` (and `%APPDATA%\kubectl-ddx\config.toml` on Windows when `XDG_CONFIG_HOME` and `HOME` are unset).
- Playground identifiers: Cluster/namespace `ddx-playground`, quota namespace `ddx-playground-quota`, webhook `ddx-playground-broken-webhook`, trap label `ddx-webhook-trap`.
- License: MIT (`LICENSE` at repo root, copyright Adrienne Cohea, bundled at root of every release archive).
- Supported release platforms: `linux/amd64`, `linux/arm64`, `darwin/amd64`, `darwin/arm64` (`.tar.gz`), and `windows/amd64` (`.zip`).
- Do NOT rename the `/home/acohea/Documents/Code/kubernetes-why` workspace directory and do NOT submit a PR to `kubernetes-sigs/krew-index`.

## Review Focus

1. **Empty/whitespace `XDG_CONFIG_HOME` and `HOME` when `APPDATA` is set:** `config::resolve_default_config_path` must skip blank values and fall back to `<APPDATA>/kubectl-ddx/config.toml` instead of producing a relative path or `None`. (Pinned in Task 1)
2. **Stale `KWHY_*` env vars or help strings leaking into CLI/errors:** `KDDX_CONFIG`, `KDDX_LLM_CMD`, and `KDDX_DISABLE_LLM` (case-insensitive `1`/`true`/`yes`) must drive behavior and error text, and `--help` must show `Usage: kubectl ddx` with zero `why`/`KWHY_` strings. (Pinned in Task 1)
3. **Unprefixed version string (`0.1.0` vs `v0.1.0`) passed to packaging script:** Krew requires `spec.version` to start with `v`; `scripts/package-krew.sh` must normalize `0.1.0` → `v0.1.0`. (Pinned in Task 2)
4. **Release archive missing `LICENSE` at archive root or mismatched Windows binary extension:** Every `.tar.gz`/`.zip` must contain `LICENSE` and `kubectl-ddx` (`kubectl-ddx.exe` for `windows/amd64`) at archive root matching `bin:` in `ddx.yaml`. (Pinned in Task 2)
5. **Webhook selector drift during playground rename:** `ValidatingWebhookConfiguration` `objectSelector.matchLabels` and the `failed-create-webhook` pod template must both use `ddx-webhook-trap: "true"` with zero leftover `why-` identifiers. (Pinned in Task 3)

---

### Task 1: Rename Crate, CLI, Config Path Resolution, and `KDDX_*` Env Vars

**Files:**
- Modify: `Cargo.toml:1-5`
- Modify: `src/cli.rs:45-91,127-171`
- Modify: `src/config.rs:56-91,110-151`
- Modify: `src/main.rs:55-83`
- Modify: `src/prompt.rs:103-152`

**Interfaces:**
- Consumes: Existing `Cli`, `Config`, `LlmConfig` types.
- Produces:
  - Binary `target/{debug,release}/kubectl-ddx` with `bin_name = "kubectl ddx"`
  - `config::resolve_default_config_path(xdg: Option<&str>, home: Option<&str>, appdata: Option<&str>) -> Option<PathBuf>` called by `config::default_config_path() -> Option<PathBuf>`
  - Env var lookups for `KDDX_CONFIG`, `KDDX_LLM_CMD`, and `KDDX_DISABLE_LLM`

- [ ] **Step 1: Write failing unit tests across `src/cli.rs`, `src/config.rs`, `src/main.rs`, and `src/prompt.rs`**

Add tests asserting the renamed interfaces and Review Focus #1 & #2:
```rust
// In src/cli.rs tests:
#[test]
fn help_renders_kubectl_ddx_and_no_legacy_names() {
    use clap::CommandFactory;
    let help = Cli::command().render_long_help().to_string();
    assert!(help.contains("Usage: kubectl ddx"));
    assert!(help.contains("kubectl-ddx/config.toml"));
    assert!(help.contains("KDDX_DISABLE_LLM=1"));
    assert!(!help.contains("kubectl-why"));
    assert!(!help.contains("KWHY_"));
}

// In src/config.rs tests:
#[test]
fn resolves_config_path_across_xdg_home_and_appdata() {
    assert_eq!(
        resolve_default_config_path(Some("/xdg"), Some("/home/u"), Some("C:\\AppData")),
        Some(PathBuf::from("/xdg/kubectl-ddx/config.toml"))
    );
    assert_eq!(
        resolve_default_config_path(Some("  "), Some("/home/u"), Some("C:\\AppData")),
        Some(PathBuf::from("/home/u/.config/kubectl-ddx/config.toml"))
    );
    assert_eq!(
        resolve_default_config_path(Some(""), Some(" "), Some("/appdata")),
        Some(PathBuf::from("/appdata").join("kubectl-ddx").join("config.toml"))
    );
    assert_eq!(resolve_default_config_path(None, None, Some("")), None);
}

// In src/main.rs tests:
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resolve_llm_command_mentions_kddx_llm_cmd_on_empty_ask() {
        let err = resolve_llm_command_with_env(Some(""), None, None).unwrap_err().to_string();
        assert!(err.contains("KDDX_LLM_CMD"));
        assert!(!err.contains("KWHY_"));
        assert_eq!(
            resolve_llm_command_with_env(Some(""), Some("claude -p"), None).unwrap(),
            Some("claude -p".to_string())
        );
    }
}

// In src/prompt.rs tests:
#[test]
fn parses_disable_llm_flag_values() {
    assert!(parse_bool_env(Some("1")));
    assert!(parse_bool_env(Some(" TRUE ")));
    assert!(parse_bool_env(Some("yes")));
    assert!(!parse_bool_env(Some("0")));
    assert!(!parse_bool_env(None));
}
```

- [ ] **Step 2: Run `cargo test` to verify compilation/tests fail**

Run: `cargo test`
Expected: FAIL (missing `resolve_default_config_path`, `resolve_llm_command_with_env`, `parse_bool_env`, and legacy `kubectl-why`/`KWHY_` strings in `Cli`).

- [ ] **Step 3: Update `Cargo.toml`, `src/cli.rs`, `src/config.rs`, `src/main.rs`, and `src/prompt.rs`**

- `Cargo.toml`: Set `name = "kubectl-ddx"`, `description = "Differential diagnosis for unhealthy Kubernetes workloads"`, `license = "MIT"`, `repository = "https://github.com/AdrienneCohea/kubectl-ddx"`, `homepage = "https://github.com/AdrienneCohea/kubectl-ddx"`.
- `src/cli.rs`: Set `#[command(name = "kubectl-ddx", bin_name = "kubectl ddx", version, about = "Differential diagnosis for unhealthy Kubernetes pods, replicasets, and deployments")]`; update `--config` doc comment to `$XDG_CONFIG_HOME/kubectl-ddx/config.toml` and `--ask` doc comment to `KDDX_DISABLE_LLM=1`; update existing `try_parse_from` calls in tests to `"kubectl-ddx"`.
- `src/config.rs`: Extract pure helper `pub(crate) fn resolve_default_config_path(xdg: Option<&str>, home: Option<&str>, appdata: Option<&str>) -> Option<PathBuf>` checking non-empty `xdg` (`<xdg>/kubectl-ddx/config.toml`), then `home` (`<home>/.config/kubectl-ddx/config.toml`), then `appdata` (`<appdata>/kubectl-ddx/config.toml`); wire `default_config_path()` to `XDG_CONFIG_HOME`, `HOME`, `APPDATA`; change `KWHY_CONFIG` → `KDDX_CONFIG` in `load_config`.
- `src/main.rs`: Extract `resolve_llm_command_with_env(ask_flag: Option<&str>, env_cmd: Option<&str>, cfg_llm: Option<&config::LlmConfig>) -> Result<Option<String>>` reading `KDDX_LLM_CMD` in `resolve_llm_command`, with error text citing `KDDX_LLM_CMD`.
- `src/prompt.rs`: Extract `pub(crate) fn parse_bool_env(val: Option<&str>) -> bool`, read `KDDX_DISABLE_LLM` in `is_llm_disabled()`, and update error message in `run_llm_command` to `"LLM handoff is disabled via KDDX_DISABLE_LLM"`.

- [ ] **Step 4: Run `cargo test` to verify all unit tests pass**

Run: `cargo test`
Expected: PASS (all unit tests in `cli`, `config`, `failed_create`, `prompt`, and `main` pass; `Cargo.lock` updates package name to `kubectl-ddx`).

- [ ] **Step 5: Commit Task 1**

```bash
git add Cargo.toml Cargo.lock src/
git commit -m "refactor: rename crate, CLI, config dir, and env vars to kubectl-ddx"
```

---

### Task 2: Add MIT `LICENSE`, Krew Packaging Script, `.krew.yaml`, and Release Workflow

**Files:**
- Modify: `.gitignore`
- Create: `LICENSE`
- Create: `.krew.yaml`
- Create: `scripts/package-krew.sh`
- Create: `.github/workflows/release.yml`
- Create: `tests/krew_packaging.rs`

**Interfaces:**
- Consumes: Compiled binary `kubectl-ddx` from Task 1.
- Produces:
  - `LICENSE` (MIT, Copyright (c) 2026 Adrienne Cohea)
  - `scripts/package-krew.sh` supporting two subcommands:
    - `scripts/package-krew.sh archive --version <ver> --os <linux|darwin|windows> --arch <amd64|arm64> --bin <path> --out-dir <dir>` → writes `<out-dir>/kubectl-ddx-<vVer>-<os>-<arch>.tar.gz` (or `.zip` when `--os windows`) containing `kubectl-ddx` (`kubectl-ddx.exe` on Windows) and `LICENSE` at archive root.
    - `scripts/package-krew.sh manifest --version <ver> --repo <owner/name> --dist-dir <dir> --out <manifest.yaml> [--base-uri <url-or-file-prefix>]` → scans archives present in `<dist-dir>`, computes SHA256s, and writes a valid `krew.googlecontainertools.github.com/v1alpha2` `Plugin` YAML (`metadata.name: ddx`, normalized `spec.version: vX.Y.Z`, and platform entries for all present archives).
  - `.krew.yaml` (`krew-release-bot` template for `AdrienneCohea/kubectl-ddx` across all 5 platforms)
  - `.github/workflows/release.yml` (triggered on `v*.*.*` tags + `workflow_dispatch`; builds `linux/amd64`, `linux/arm64`, `darwin/amd64`, `darwin/arm64`, `windows/amd64`; publishes archives + `ddx.yaml` + `checksums.txt`; gates `rajatjindal/krew-release-bot` behind `if: vars.ENABLE_KREW_BOT == 'true'`)

- [ ] **Step 1: Write failing integration test `tests/krew_packaging.rs`**

Create `tests/krew_packaging.rs` exercising Review Focus #3 & #4:
- Invokes `scripts/package-krew.sh archive` for `linux/amd64` (passing unprefixed `--version 0.1.0`) and `windows/amd64` (using a dummy binary copy), then `scripts/package-krew.sh manifest`.
- Asserts `kubectl-ddx-v0.1.0-linux-amd64.tar.gz` lists `kubectl-ddx` and `LICENSE` at root (`tar -tzf`).
- Asserts `kubectl-ddx-v0.1.0-windows-amd64.zip` lists `kubectl-ddx.exe` and `LICENSE` at root (`unzip -Z1` or `python3 -m zipfile -l`).
- Asserts rendered `ddx.yaml` contains `name: ddx`, `version: "v0.1.0"`, 64-char hex `sha256:` values matching actual file hashes, `bin: kubectl-ddx` for Linux, and `bin: kubectl-ddx.exe` for Windows.
- Asserts `.krew.yaml` declares all 5 OS/arch combinations and `LICENSE` exists with `"MIT License"` and `"Adrienne Cohea"`.

- [ ] **Step 2: Run `cargo test --test krew_packaging` to verify it fails**

Run: `cargo test --test krew_packaging`
Expected: FAIL (`scripts/package-krew.sh`, `LICENSE`, and `.krew.yaml` do not exist yet).

- [ ] **Step 3: Create `LICENSE`, `.gitignore`, `scripts/package-krew.sh`, `.krew.yaml`, and `.github/workflows/release.yml`**

- `.gitignore`: Ignore `/target` and `/dist`.
- `LICENSE`: Standard MIT text with `Copyright (c) 2026 Adrienne Cohea`.
- `scripts/package-krew.sh` (`chmod +x`):
  - Normalize `--version` by prepending `v` if missing (`v="${ver#v}"; VERSION="v${v}"`).
  - `archive`: Stage `<bin>` (named `kubectl-ddx` or `kubectl-ddx.exe` when `os == windows`) and repo-root `LICENSE` in a temp dir; create `.tar.gz` via `tar -czf` for `linux`/`darwin`, or `.zip` via `python3 -m zipfile -c` (fallback `zip -j`) for `windows` so it works identically on Linux, macOS, and Windows runners without extra packages.
  - `manifest`: Default `--base-uri` to `https://github.com/${REPO}/releases/download/${VERSION}`; iterate ordered pairs `linux:amd64`, `linux:arm64`, `darwin:amd64`, `darwin:arm64`, `windows:amd64`; for each matching archive present in `--dist-dir`, compute portable SHA256 (`sha256sum` or `shasum -a 256`) and emit its `selector` / `uri` / `sha256` / `bin` block into `--out`.
- `.krew.yaml`: `apiVersion: krew.googlecontainertools.github.com/v1alpha2`, `kind: Plugin`, `metadata.name: ddx`, `homepage: https://github.com/AdrienneCohea/kubectl-ddx`, `shortDescription: Differential diagnosis for unhealthy Kubernetes workloads`, `description`, and `{{addURIAndSha ...}}` entries for all 5 platforms (`kubectl-ddx-{{ .TagName }}-<os>-<arch>.tar.gz` / `.zip`).
- `.github/workflows/release.yml`:
  - `build` job matrix:
    - `linux/amd64` on `ubuntu-latest` (`x86_64-unknown-linux-gnu`)
    - `linux/arm64` on `ubuntu-24.04-arm` (`aarch64-unknown-linux-gnu`)
    - `darwin/amd64` on `macos-latest` (`x86_64-apple-darwin`)
    - `darwin/arm64` on `macos-latest` (`aarch64-apple-darwin`)
    - `windows/amd64` on `windows-latest` (`x86_64-pc-windows-msvc`)
  - Packages each target with `./scripts/package-krew.sh archive` (`shell: bash`) and uploads artifact.
  - `publish` job downloads all archives into `dist/`, generates `dist/ddx.yaml` via `./scripts/package-krew.sh manifest` and `dist/checksums.txt`, and publishes release assets via `softprops/action-gh-release@v2` (`permissions: contents: write`).
  - `krew-release-bot` job runs `rajatjindal/krew-release-bot@v0.0.50` gated with `if: startsWith(github.ref, 'refs/tags/v') && vars.ENABLE_KREW_BOT == 'true'`.

- [ ] **Step 4: Run `cargo test --test krew_packaging` and end-to-end local Krew install check**

Run:
```bash
cargo test --test krew_packaging
cargo build --release
./scripts/package-krew.sh archive --version v0.1.0 --os linux --arch amd64 --bin target/release/kubectl-ddx --out-dir dist
./scripts/package-krew.sh manifest --version v0.1.0 --repo AdrienneCohea/kubectl-ddx --dist-dir dist --out dist/ddx.yaml
kubectl krew install --manifest=dist/ddx.yaml --archive=dist/kubectl-ddx-v0.1.0-linux-amd64.tar.gz
kubectl ddx --help
kubectl krew uninstall ddx
rm -rf dist
```
Expected: `cargo test` passes; `kubectl krew install` installs `ddx`; `kubectl ddx --help` prints `Usage: kubectl ddx [OPTIONS] <RESOURCE> [NAME]`; `kubectl krew uninstall ddx` cleans up cleanly.

- [ ] **Step 5: Commit Task 2**

```bash
git add .gitignore LICENSE .krew.yaml scripts/package-krew.sh .github/workflows/release.yml tests/krew_packaging.rs
git commit -m "build: add MIT license, Krew packaging script, and 5-platform release workflow"
```

---

### Task 3: Rename Playground, Add `README.md`, Migrate Local XDG Config, and Publish GitHub Repo

**Files:**
- Modify: `playground/kind-config.yaml`
- Modify: `playground/broken-workloads.yaml`
- Modify: `playground/setup.sh`
- Modify: `playground/teardown.sh`
- Create: `README.md`
- Create: `tests/repo_hygiene.rs`

**Interfaces:**
- Consumes: CLI flags/env vars from Task 1 and Krew packaging workflow/manifest URLs from Task 2.
- Produces:
  - Renamed playground (`ddx-playground`, `ddx-playground-quota`, `ddx-playground-broken-webhook`, `ddx-webhook-trap`)
  - `README.md` documenting installation (`kubectl krew install --manifest-url`, prebuilt archives, `cargo install`), usage (`kubectl ddx`), BYO-LLM config (`~/.config/kubectl-ddx/config.toml` & `KDDX_*`), and playground
  - Local config migrated to `~/.config/kubectl-ddx/config.toml`
  - Public GitHub repository `https://github.com/AdrienneCohea/kubectl-ddx` configured as `origin` and pushed

- [ ] **Step 1: Write failing hygiene test `tests/repo_hygiene.rs`**

Create `tests/repo_hygiene.rs` exercising Review Focus #5:
- Scans `Cargo.toml`, `README.md`, `.krew.yaml`, `src/`, `playground/`, `scripts/`, and `.github/` for forbidden legacy tokens (`kubectl-why`, `kubernetes-why`, `KWHY_`, `why-playground`, `why-webhook-trap`).
- Parses `playground/broken-workloads.yaml` text to assert `ddx-webhook-trap: "true"` appears in both the `ValidatingWebhookConfiguration` `objectSelector` and the `failed-create-webhook` pod template labels.

- [ ] **Step 2: Run `cargo test --test repo_hygiene` to verify it fails**

Run: `cargo test --test repo_hygiene`
Expected: FAIL (`README.md` missing; `playground/*` still contains `why-playground` and `why-webhook-trap`).

- [ ] **Step 3: Update `playground/*` and write `README.md`**

- `playground/kind-config.yaml`, `playground/setup.sh`, `playground/teardown.sh`, `playground/broken-workloads.yaml`: Replace `why-playground` → `ddx-playground`, `why-playground-quota` → `ddx-playground-quota`, `why-playground-broken-webhook` → `ddx-playground-broken-webhook`, `why-webhook-trap` → `ddx-webhook-trap`, and update `setup.sh` example commands to show both `kubectl ddx` and `cargo run --`.
- `README.md`: Concise project overview ("differential diagnosis for Kubernetes workloads"), what failure modes `kubectl ddx` diagnoses deterministically, installation via Krew (`kubectl krew install --manifest-url https://github.com/AdrienneCohea/kubectl-ddx/releases/latest/download/ddx.yaml`) and source, CLI flags + `KDDX_*` env vars + `~/.config/kubectl-ddx/config.toml` example, and kind playground quickstart.

- [ ] **Step 4: Run full test suite (`cargo test` + `cargo clippy`)**

Run: `cargo test && cargo clippy --all-targets -- -D warnings`
Expected: PASS with zero warnings.

- [ ] **Step 5: Commit Task 3, migrate local XDG config, and create/push GitHub repo via `gh`**

```bash
git add playground/ README.md tests/repo_hygiene.rs
git commit -m "docs: update playground to ddx-playground and add README"

# Migrate local XDG config directory
if [ -d "${XDG_CONFIG_HOME:-$HOME/.config}/kubectl-why" ] && [ ! -e "${XDG_CONFIG_HOME:-$HOME/.config}/kubectl-ddx" ]; then
  mv "${XDG_CONFIG_HOME:-$HOME/.config}/kubectl-why" "${XDG_CONFIG_HOME:-$HOME/.config}/kubectl-ddx"
fi

# Create public GitHub repo and push main (no release tag pushed)
gh repo create AdrienneCohea/kubectl-ddx --public --source=. --remote=origin --description "Differential diagnosis for unhealthy Kubernetes workloads (kubectl ddx)" --push
```
Expected: `~/.config/kubectl-ddx/config.toml` exists locally (`~/.config/kubectl-why` gone), and `https://github.com/AdrienneCohea/kubectl-ddx` is live with `main` pushed.
