# Problem Classes Diagnosed by `kubectl-ddx`

`kubectl-ddx` inspects unhealthy Pods, ReplicaSets, and Deployments to surface deterministic root-cause evidence across several categories of Kubernetes failures.

---

## 1. Crash Loops, OOMKills, Probe Kills, & Signals

- **Probe Kills vs. Genuine OOMKills:** Distinguishes container restarts caused by failing liveness/startup probes (which terminate via `SIGTERM`/`SIGKILL` with exit code `137`) from true kernel out-of-memory kills (`OOMKilled: true`, exit code `137`).
- **OOM Runtime Heuristics:**
  - **Short-lived OOM (< 2 min):** Flags memory-intensive startup allocations, large initial heap sizes, or memory limits set too low for baseline process startup.
  - **Long-lived OOM (≥ 10 min):** Flags gradual memory leaks, unbounded cache/queue growth, or memory footprints scaling with traffic over time.
- **Resource Limits & Requests:** Prints container memory/CPU requests and limits alongside termination events to highlight misconfigurations.
- **Signal Classification:** Identifies segfaults (`SIGSEGV`, exit code `139`), often indicative of libc mismatches (e.g., glibc/Debian binaries copied into an Alpine/musl container in multi-stage builds) or native FFI crashes.
- **Log Tailing:** Captures the trailing logs (previous container instance or current instance) for crashing containers.

---

## 2. Running-But-Unready & Pod Disruptions

- **Readiness Probes (`Ready=False`):** Identifies containers that are running but failing readiness checks (e.g., HTTP 5xx codes, connection refused, or probe timeouts), preventing endpoints from receiving traffic.
- **Evictions:** Detects `Evicted` pods resulting from node memory pressure, disk pressure, or PID pressure.
- **Node Disruptions:** Flags `NodeLost`, `Unknown`, or node unreachable states.
- **Disruption Targets:** Identifies `DisruptionTarget` conditions when pods are terminated due to node drains, preemptions, or cluster autoscaler scale-downs.

---

## 3. Scheduling Blocks (`PodScheduled=False`)

- **Node Taints & Tolerations:** Surfaces un-tolerated node taints preventing pod placement.
- **Affinity & Anti-Affinity:** Identifies failed node affinity (`nodeSelector`, `nodeAffinity`) and inter-pod anti-affinity constraints.
- **Resource Constraints:** Identifies insufficient CPU, memory, or ephemeral storage across available cluster nodes.
- **Scheduler Events:** Extracts and correlates warnings from `default-scheduler`.

---

## 4. Container Startup & Image Failures

- **Image Pull Issues:** Extracts detailed root causes for `ImagePullBackOff`, `ErrImagePull`, and `InvalidImageName` (e.g., authorization failures, nonexistent tags, or rate limiting).
- **Storage & Volume Mounts:** Diagnoses volume attachment timeouts, PVC provisioning delays, multi-attach errors for `ReadWriteOnce` volumes, and missing ConfigMap/Secret keys.
- **CNI & Sandbox Errors:** Surfaces container runtime network setup failures and pod sandbox creation errors.
- **Init Container Blocks:** Identifies failing or blocked init containers that prevent application containers from starting.

---

## 5. `ReplicaSet` `FailedCreate` (0 Pods Created)

When a Deployment or ReplicaSet fails to create any pods, standard `kubectl get pods` displays nothing. `kubectl-ddx` inspects the ReplicaSet and classifies the underlying cause:

- **Admission Webhooks:** Detects unreachable admission webhooks (timeouts, DNS failures, connection refused) or explicit webhook rejections.
- **Validating Admission Policies (`ValidatingAdmissionPolicy`):** Identifies in-tree admission policy denials and audit annotations.
- **Pod Security Standards (`PodSecurity`):** Classifies rejections from the Pod Security Admission controller (e.g., `privileged`, `hostPath`, `runAsNonRoot` violations).
- **Resource Quotas (`ResourceQuota`):** Detects hard quota exhaustion in the namespace (e.g., pod count, total memory/CPU requests).
- **LimitRanges (`LimitRange`):** Identifies pods rejected for violating minimum/maximum container CPU/memory bounds.
- **Missing References:** Surfaces missing `ServiceAccount` or `PriorityClass` references.
