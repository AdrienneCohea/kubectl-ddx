#  `kubectl-ddx`

**🩺 Differential Diagnosis for Unhealthy Kubernetes Workloads**

## Features

- **Deterministic Root-Cause Evidence**: Gathers `Deployment`, `ReplicaSet`, and `Pod` information for you.
- **Build Differentials**: Creates a list of most likely causes of failure.
- **No-AI Support**: Outputs the findings and the differential without depending on an LLM.
- **Optional LLM Handoff**: Pass salient details to the LLM of your choice.

## Usage

```bash
# Diagnose a Deployment, ReplicaSet, or Pod (slash or space-separated syntax)
kubectl ddx deploy/my-api -n prod
kubectl ddx pod my-api-7d9f8b-xyz -n prod --context prod-us-west

# Skip LLM handoff even if configured in config.toml
kubectl ddx deploy/my-api --no-llm
```

## Installation

### [Krew](https://krew.sigs.k8s.io/)

```bash
# Add custom krew index, install, and enable shell auto-completion
kubectl krew index add acohea https://github.com/AdrienneCohea/krew-index.git
kubectl krew install acohea/ddx
kubectl ddx --install-completion

# To upgrade in the future, standard Krew upgrades work automatically:
kubectl krew upgrade
```

### [Cargo](https://doc.rust-lang.org/cargo/commands/cargo-install.html)

```bash
cargo install --git https://github.com/AdrienneCohea/kubectl-ddx
```

> [!TIP]
> Shell auto-completion works out of the box: `kubectl_complete-ddx` is provided in the crate.

## Configuration

### LLM Handoff

Optional BYO-LLM integration is configured in `$XDG_CONFIG_HOME/kubectl-ddx/config.toml` (or `~/.config/kubectl-ddx/config.toml` on Linux/macOS, `%APPDATA%\kubectl-ddx\config.toml` on Windows):

```toml
[llm]
enabled = true
command = "claude -p --model {model}"
model = "claude-sonnet-4-5"

# Optional customizations for the generated prompt:
# [llm.prompt]
# Part 1 (defaults to: "You are helping debug an unhealthy Kubernetes workload.")
# preamble_file = "~/.config/kubectl-ddx/preamble.txt"
# Part 4 (defaults to: "Be concise: state the root cause in 2–3 sentences and list only the concrete next steps. Be mindful to avoid complicated words, concepts, or low-level jargon.")
# constraints_file = "~/.config/kubectl-ddx/constraints.txt"
```

### CLI Options

| Flag | Description |
| :--- | :--- |
| `-n, --namespace <NS>` | Kubernetes namespace (defaults to active kubeconfig context namespace) |
| `--context <CTX>` | Kubeconfig context override |
| `--tail <LINES>` | Previous/current log lines to include for crashing containers (default: `20`) |
| `--config <PATH>` | Path to config file (defaults to `$XDG_CONFIG_HOME/kubectl-ddx/config.toml`) |
| `--no-llm` | Skip automatic LLM handoff even when `[llm]` is enabled in `config.toml` |
| `--install-completion` | Set up the `kubectl_complete-ddx` completion helper in the binary's directory |

### Environment Variables

| Variable | Purpose |
| :--- | :--- |
| `KDDX_CONFIG` | Override path to `config.toml` |
| `KDDX_DISABLE_LLM` | Set to `1`, `true`, or `yes` to hard-disable LLM execution |

## Problem Classes

For an in-depth breakdown of failure categories diagnosed by `kubectl-ddx` (including probe vs. OOM heuristics, startup blocks, unready states, and `ReplicaSet` `FailedCreate` admission rejections), see [Problem Classes](docs/problem-classes.md).

## Testing

For instructions on spinning up the local test playground with broken workloads on `kind`, see [TESTING.md](TESTING.md).

## License

[MIT](LICENSE)
