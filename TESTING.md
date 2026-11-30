# Testing & Local Playground

`kubectl-ddx` includes a complete, automated local test playground powered by [kind](https://kind.sigs.k8s.io/) (Kubernetes in Docker).

---

## Local `kind` Playground

The playground spins up an ephemeral single-node cluster pre-configured with realistic, unhealthy workloads representing common Kubernetes failure modes:

| Workload | Namespace | Condition Diagnosed |
| :--- | :--- | :--- |
| `deploy/crashloop` | `ddx-playground` | Container crash looping with restart backoff |
| `deploy/oom-137` | `ddx-playground` | Short-lived container killed by Linux kernel OOM (`137`) |
| `deploy/unready` | `ddx-playground` | Container running but failing its HTTP readiness probe |
| `deploy/unschedulable` | `ddx-playground` | Pod pending due to impossible node selector constraints |
| `deploy/scaled-zero` | `ddx-playground` | Deployment scaled down to 0 replicas |
| `deploy/failed-create-webhook` | `ddx-playground` | ReplicaSet blocked by a broken admission webhook (0 pods created) |
| `deploy/failed-create-quota` | `ddx-playground-quota` | ReplicaSet blocked by `ResourceQuota` pod limit (0 pods created) |

---

### Prerequisites

Ensure the following tools are installed and present on your `$PATH`:
- [Docker](https://docs.docker.com/get-docker/) (or compatible container runtime)
- [kind](https://kind.sigs.k8s.io/) (v0.20+)
- [kubectl](https://kubernetes.io/docs/tasks/tools/)

---

### Setup

Run the setup script to create the cluster and deploy all broken workloads:

```bash
./playground/setup.sh
```

The script will:
1. Create a `kind` cluster named `ddx-playground`.
2. Configure a validating webhook that traps workloads labeled `ddx-webhook-trap: "true"`.
3. Create namespaces `ddx-playground` and `ddx-playground-quota`.
4. Apply the test deployments and wait for their unhealthy conditions to manifest.

---

### Running Diagnoses

Diagnose the failing workloads using `kubectl-ddx`:

```bash
# Crash loop
kubectl ddx deploy/crashloop -n ddx-playground

# Out-of-memory kill
kubectl ddx deploy/oom-137 -n ddx-playground

# Running but failing readiness probes
kubectl ddx deploy/unready -n ddx-playground

# Unschedulable
kubectl ddx deploy/unschedulable -n ddx-playground

# ReplicaSet FailedCreate due to a rejecting webhook (0 pods exist)
kubectl ddx deploy/failed-create-webhook -n ddx-playground

# ReplicaSet FailedCreate due to quota exhaustion
kubectl ddx deploy/failed-create-quota -n ddx-playground-quota
```

---

### Teardown

To delete the `kind` cluster and free all resources:

```bash
./playground/teardown.sh
```

---

## Automated Rust Test Suite

The repository includes unit and integration tests covering CLI parsing, diagnostic classification, Krew packaging, and repo hygiene:

```bash
cargo test
```
