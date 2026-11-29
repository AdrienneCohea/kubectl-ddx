# `kubectl-ddx`

**Differential diagnosis (`DDx`) for unhealthy Kubernetes workloads.**

`kubectl ddx` walks the ownership chain of a `Deployment`, `ReplicaSet`, or `Pod` and surfaces deterministic root-cause evidence in one shot—so you don't have to bounce between `kubectl get`, `kubectl describe`, `kubectl get events`, and `kubectl logs --previous`.

## What It Diagnoses

- **`ReplicaSet` `FailedCreate` (0 pods created):** Classifies unreachable or rejecting admission webhooks, `ValidatingAdmissionPolicy` denials, Pod Security Admission (`PodSecurity`) violations, `ResourceQuota` exhaustion, `LimitRange` bounds, and missing `ServiceAccount` / `PriorityClass` references.
- **Scheduling blocks (`PodScheduled=False`):** Surfaces node taint/toleration, affinity, and insufficient resource constraints alongside relevant scheduler events.
- **Container startup & image failures:** Extracts volume mount, CNI sandbox, init-container blocks, and image pull error details (`ImagePullBackOff`, `ErrImagePull`, `InvalidImageName`).
- **Crash loops, OOMKills vs. probe kills, & signals:** Distinguishes liveness/startup probe `SIGKILL`/`SIGTERM` restarts from genuine `OOMKilled` (exit `137`) terminations, calculates runtime-before-OOM heuristics (startup spike vs. gradual leak), prints container resource requests/limits, flags `SIGSEGV` (`139`), and tails crashing container logs.
- **Running-but-unready & pod disruptions:** Highlights failing readiness probes (`Ready=False`), `Evicted` pods, `NodeLost` / `Unknown` states, and `DisruptionTarget` conditions.
- **Optional BYO-LLM handoff:** Render a self-contained diagnostic prompt (`--prompt`) or pipe it straight into your preferred local CLI (`claude`, `agy`, `copilot`, `llm`, etc.) via `--ask` or `config.toml`.

## Installation

### Via [Krew](https://krew.sigs.k8s.io/) (from GitHub Releases)

Prebuilt archives are published for `linux/amd64`, `linux/arm64`, `darwin/amd64`, `darwin/arm64`, and `windows/amd64` alongside a ready-to-install `ddx.yaml` Krew manifest:

```bash
kubectl krew install --manifest-url https://github.com/AdrienneCohea/kubectl-ddx/releases/latest/download/ddx.yaml
```

### From Source (Cargo)

```bash
cargo install --git https://github.com/AdrienneCohea/kubectl-ddx
```

Ensure `~/.cargo/bin` (or `~/.krew/bin`) is on your `$PATH`, then verify with `kubectl plugin list` and `kubectl ddx --help`.

## Usage

```bash
# Diagnose a Deployment, ReplicaSet, or Pod (slash or space-separated syntax)
kubectl ddx deploy/my-api -n prod
kubectl ddx pod my-api-7d9f8b-xyz -n prod --context prod-us-west

# Emit a structured diagnostic prompt for an LLM without executing one
kubectl ddx deploy/my-api --prompt

# Hand off deterministic findings to a local LLM CLI for a concise summary
kubectl ddx deploy/my-api --ask "claude -p"
```

### CLI Options

| Flag | Description |
| :--- | :--- |
| `-n, --namespace <NS>` | Kubernetes namespace (defaults to active kubeconfig context namespace) |
| `--context <CTX>` | Kubeconfig context override |
| `--tail <LINES>` | Previous/current log lines to include for crashing containers (default: `20`) |
| `--config <PATH>` | Path to config file (defaults to `$XDG_CONFIG_HOME/kubectl-ddx/config.toml`) |
| `--prompt` | Print the structured diagnostic prompt to `stdout` and exit |
| `--ask [<CMD>]` | Pass the diagnostic prompt to `<CMD>` (falls back to `KDDX_LLM_CMD` or `[llm]` in `config.toml`) |
| `--no-llm` | Skip automatic LLM handoff even when `[llm]` is enabled in `config.toml` |

## Configuration & Environment Variables

Optional BYO-LLM defaults live in `$XDG_CONFIG_HOME/kubectl-ddx/config.toml` (or `~/.config/kubectl-ddx/config.toml` on Linux/macOS, `%APPDATA%\kubectl-ddx\config.toml` on Windows):

```toml
[llm]
enabled = true
command = "claude -p --model {model}"
model = "claude-sonnet-4-5"
```

| Variable | Purpose |
| :--- | :--- |
| `KDDX_CONFIG` | Override path to `config.toml` |
| `KDDX_LLM_CMD` | Default LLM command used when `--ask` is passed with no value |
| `KDDX_DISABLE_LLM` | Set to `1`, `true`, or `yes` to hard-disable LLM execution |

## Local `kind` Playground

Spin up a local [kind](https://kind.sigs.k8s.io/) cluster populated with broken workloads (`crashloop`, `oom-137`, `unready`, `unschedulable`, `scaled-zero`, `failed-create-webhook`, and `failed-create-quota`):

```bash
./playground/setup.sh
kubectl ddx deploy/crashloop -n ddx-playground
kubectl ddx deploy/failed-create-webhook -n ddx-playground
./playground/teardown.sh
```

## License

[MIT](LICENSE)
