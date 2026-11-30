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

## Local `kind` Playground

Spin up a local [kind](https://kind.sigs.k8s.io/) cluster populated with broken workloads (`crashloop`, `oom-137`, `unready`, `unschedulable`, `scaled-zero`, `failed-create-webhook`, and `failed-create-quota`):

```bash
./playground/setup.sh
kubectl ddx deploy/crashloop -n ddx-playground
kubectl ddx deploy/failed-create-webhook -n ddx-playground
./playground/teardown.sh
```

## What It Diagnoses

- **Crash loops, OOMKills vs. probe kills, & signals:** Distinguishes liveness/startup probe `SIGKILL`/`SIGTERM` restarts from genuine `OOMKilled` (exit `137`) terminations, calculates runtime-before-OOM heuristics (startup spike vs. gradual leak), prints container resource requests/limits, flags `SIGSEGV` (`139`), and tails crashing container logs.
- **Running-but-unready & pod disruptions:** Highlights failing readiness probes (`Ready=False`), `Evicted` pods, `NodeLost` / `Unknown` states, and `DisruptionTarget` conditions.
- **Scheduling blocks (`PodScheduled=False`):** Surfaces node taint/toleration, affinity, and insufficient resource constraints alongside relevant scheduler events.
- **Container startup & image failures:** Extracts volume mount, CNI sandbox, init-container blocks, and image pull error details (`ImagePullBackOff`, `ErrImagePull`, `InvalidImageName`).
- **`ReplicaSet` `FailedCreate` (0 pods created):** Classifies unreachable or rejecting admission webhooks, `ValidatingAdmissionPolicy` denials, Pod Security Admission (`PodSecurity`) violations, `ResourceQuota` exhaustion, `LimitRange` bounds, and missing `ServiceAccount` / `PriorityClass` references.

## License

[MIT](LICENSE)
