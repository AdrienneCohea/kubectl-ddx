use crate::cli::{Target, TargetKind};
use crate::failed_create::classify_failed_create;
use anyhow::{Context, Result};
use k8s_openapi::api::apps::v1::{Deployment, ReplicaSet};
use k8s_openapi::api::core::v1::{ContainerStatus, Event, Pod};
use kube::api::{ListParams, LogParams};
use kube::{Api, Client, ResourceExt};
use owo_colors::OwoColorize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Ok,
    Info,
    Warn,
    Error,
}

#[derive(Debug, Clone)]
pub struct Finding {
    pub severity: Severity,
    pub subject: String,
    pub summary: String,
    pub details: Vec<String>,
}

impl Finding {
    fn new(severity: Severity, subject: impl Into<String>, summary: impl Into<String>) -> Self {
        Self {
            severity,
            subject: subject.into(),
            summary: summary.into(),
            details: Vec::new(),
        }
    }

    fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.details.push(detail.into());
        self
    }
}

pub async fn run(client: Client, namespace: &str, target: &Target, tail: i64) -> Result<Vec<Finding>> {
    match target.kind {
        TargetKind::Deployment => diagnose_deployment(&client, namespace, &target.name, tail).await,
        TargetKind::ReplicaSet => diagnose_replicaset(&client, namespace, &target.name, tail).await,
        TargetKind::Pod => diagnose_pod(&client, namespace, &target.name, tail).await,
    }
}

pub fn print_findings(target: &Target, namespace: &str, findings: &[Finding]) {
    println!(
        "{} {}/{} (namespace: {})",
        "Target:".bold(),
        target.kind,
        target.name.cyan(),
        namespace.cyan()
    );
    println!();

    for finding in findings {
        let badge = match finding.severity {
            Severity::Ok => "OK".green().bold().to_string(),
            Severity::Info => "INFO".blue().bold().to_string(),
            Severity::Warn => "WARN".yellow().bold().to_string(),
            Severity::Error => "FAIL".red().bold().to_string(),
        };

        println!("[{badge}] {} — {}", finding.subject.bold(), finding.summary);
        for detail in &finding.details {
            println!("       {detail}");
        }
    }
}

async fn diagnose_deployment(
    client: &Client,
    namespace: &str,
    name: &str,
    tail: i64,
) -> Result<Vec<Finding>> {
    let deployments: Api<Deployment> = Api::namespaced(client.clone(), namespace);
    let deploy = deployments
        .get(name)
        .await
        .with_context(|| format!("failed to get deployment '{name}' in namespace '{namespace}'"))?;

    let mut findings = Vec::new();
    let desired = deploy.spec.replicas.unwrap_or(1);
    let paused = deploy.spec.paused.unwrap_or(false);

    if desired == 0 {
        findings.push(Finding::new(
            Severity::Warn,
            format!("deployment/{name}"),
            "Deployment is scaled to 0 replicas (spec.replicas = 0)",
        ));
        return Ok(findings);
    }

    if paused {
        findings.push(Finding::new(
            Severity::Warn,
            format!("deployment/{name}"),
            "Deployment rollout is paused (spec.paused = true)",
        ));
    }

    let deploy_uid = deploy.uid();
    let rs_api: Api<ReplicaSet> = Api::namespaced(client.clone(), namespace);
    let all_rs = rs_api.list(&ListParams::default()).await?;

    let owned_rs: Vec<ReplicaSet> = all_rs
        .items
        .into_iter()
        .filter(|rs| is_owned_by(rs.metadata.owner_references.as_deref(), deploy_uid.as_deref()))
        .collect();

    if owned_rs.is_empty() {
        let mut f = Finding::new(
            Severity::Error,
            format!("deployment/{name}"),
            format!("Desired {desired} replicas, but no owned ReplicaSets exist"),
        );
        for msg in fetch_object_events(client, namespace, deploy_uid.as_deref()).await? {
            f = f.with_detail(msg);
        }
        findings.push(f);
        return Ok(findings);
    }

    // Focus on active ReplicaSets (desired > 0) first; if none, inspect the newest one.
    let mut active_rs: Vec<ReplicaSet> = owned_rs
        .iter()
        .filter(|rs| rs.spec.replicas.unwrap_or(0) > 0)
        .cloned()
        .collect();
    if active_rs.is_empty()
        && let Some(first) = owned_rs.into_iter().next()
    {
        active_rs.push(first);
    }

    for rs in active_rs {
        let rs_name = rs.name_any();
        findings.extend(inspect_replicaset(client, namespace, &rs, tail).await?);
        if findings.is_empty() {
            findings.push(Finding::new(
                Severity::Ok,
                format!("replicaset/{rs_name}"),
                "ReplicaSet looks healthy",
            ));
        }
    }

    Ok(findings)
}

async fn diagnose_replicaset(
    client: &Client,
    namespace: &str,
    name: &str,
    tail: i64,
) -> Result<Vec<Finding>> {
    let rs_api: Api<ReplicaSet> = Api::namespaced(client.clone(), namespace);
    let rs = rs_api
        .get(name)
        .await
        .with_context(|| format!("failed to get replicaset '{name}' in namespace '{namespace}'"))?;

    inspect_replicaset(client, namespace, &rs, tail).await
}

async fn inspect_replicaset(
    client: &Client,
    namespace: &str,
    rs: &ReplicaSet,
    tail: i64,
) -> Result<Vec<Finding>> {
    let rs_name = rs.name_any();
    let rs_uid = rs.uid();
    let desired = rs.spec.replicas.unwrap_or(0);
    let current = rs.status.as_ref().map(|s| s.replicas).unwrap_or(0);
    let ready = rs.status.as_ref().and_then(|s| s.ready_replicas).unwrap_or(0);

    let mut findings = Vec::new();

    if desired == 0 {
        findings.push(Finding::new(
            Severity::Info,
            format!("replicaset/{rs_name}"),
            "ReplicaSet is scaled to 0 replicas",
        ));
        return Ok(findings);
    }

    let mut replica_failure_findings = Vec::new();
    if let Some(conditions) = rs.status.as_ref().and_then(|s| s.conditions.as_ref()) {
        for cond in conditions {
            if cond.type_.as_deref() == Some("ReplicaFailure")
                && cond.status.as_deref() == Some("True")
            {
                let mut f = Finding::new(
                    Severity::Error,
                    format!("replicaset/{rs_name}"),
                    format!(
                        "ReplicaFailure: {}",
                        cond.message.as_deref().unwrap_or("unknown reason")
                    ),
                );
                if let Some(reason) = &cond.reason {
                    f = f.with_detail(format!("Reason: {reason}"));
                }
                replica_failure_findings.push(f);
            }
        }
    }

    let pod_api: Api<Pod> = Api::namespaced(client.clone(), namespace);
    let all_pods = pod_api.list(&ListParams::default()).await?;
    let owned_pods: Vec<Pod> = all_pods
        .items
        .into_iter()
        .filter(|p| is_owned_by(p.metadata.owner_references.as_deref(), rs_uid.as_deref()))
        .collect();

    if owned_pods.is_empty() {
        let mut f = Finding::new(
            Severity::Error,
            format!("replicaset/{rs_name}"),
            format!("Desired {desired} replicas (status: {current} current, {ready} ready), but 0 Pods exist"),
        );

        match fetch_warning_events(client, namespace, rs_uid.as_deref()).await? {
            None => {
                f = f.with_detail("Events unavailable (RBAC 403 Forbidden)");
                findings.extend(replica_failure_findings);
                findings.push(f);
            }
            Some(events) => {
                let mut failed_create_findings = Vec::new();
                for ev in events {
                    if ev.reason == "FailedCreate" {
                        let cause = classify_failed_create(&ev.message);
                        let mut fc = Finding::new(
                            Severity::Error,
                            format!(
                                "replicaset/{rs_name} (0/{desired} pods, FailedCreate x{})",
                                ev.count
                            ),
                            cause.summary(),
                        );
                        for hint in cause.hints() {
                            fc = fc.with_detail(hint);
                        }
                        failed_create_findings.push(fc);
                    } else {
                        f = f.with_detail(ev.format_line());
                    }
                }

                if failed_create_findings.is_empty() {
                    findings.extend(replica_failure_findings);
                    findings.push(f);
                } else {
                    // FailedCreate already captures both the missing-pods state and ReplicaFailure message.
                    if !f.details.is_empty() {
                        findings.push(f);
                    }
                    findings.extend(failed_create_findings);
                }
            }
        }
        return Ok(findings);
    }

    findings.extend(replica_failure_findings);
    for pod in owned_pods {
        findings.extend(inspect_pod(client, namespace, &pod, tail).await?);
    }

    Ok(findings)
}

async fn diagnose_pod(client: &Client, namespace: &str, name: &str, tail: i64) -> Result<Vec<Finding>> {
    let pod_api: Api<Pod> = Api::namespaced(client.clone(), namespace);
    let pod = pod_api
        .get(name)
        .await
        .with_context(|| format!("failed to get pod '{name}' in namespace '{namespace}'"))?;

    inspect_pod(client, namespace, &pod, tail).await
}

async fn inspect_pod(client: &Client, namespace: &str, pod: &Pod, tail: i64) -> Result<Vec<Finding>> {
    let pod_name = pod.name_any();
    let pod_uid = pod.uid();
    let Some(status) = pod.status.as_ref() else {
        return Ok(vec![Finding::new(
            Severity::Warn,
            format!("pod/{pod_name}"),
            "Pod has no status reported yet",
        )]);
    };

    let mut findings = Vec::new();
    let phase = status.phase.as_deref().unwrap_or("Unknown");
    let mut events_cache: Option<Option<Vec<WarningEvent>>> = None;

    // 0. Pod-level terminal/abnormal phase checks (Evicted, Preempted, NodeLost, Failed, Unknown)
    if let Some(mut f) = check_pod_phase_failure(&pod_name, status) {
        let events =
            get_cached_events(client, namespace, pod_uid.as_deref(), &mut events_cache).await?;
        for msg in format_events_for_condition(events, "PodPhase") {
            f = f.with_detail(msg);
        }
        findings.push(f);
    }

    // 1. Scheduling check (taints/tolerations, insufficient resources, etc.)
    if let Some(conditions) = status.conditions.as_ref() {
        for cond in conditions {
            if cond.type_ == "PodScheduled" && cond.status == "False" {
                let mut f = Finding::new(
                    Severity::Error,
                    format!("pod/{pod_name}"),
                    format!(
                        "Pod unscheduled ({}): {}",
                        cond.reason.as_deref().unwrap_or("Unknown"),
                        cond.message.as_deref().unwrap_or("")
                    ),
                );
                let events =
                    get_cached_events(client, namespace, pod_uid.as_deref(), &mut events_cache).await?;
                for msg in format_events_for_condition(events, "PodScheduled") {
                    f = f.with_detail(msg);
                }
                findings.push(f);
            }
        }
    }

    // 2. Init containers & regular containers
    for cs in status.init_container_statuses.iter().flatten() {
        if let Some(f) = inspect_container_status(
            client,
            namespace,
            pod,
            &pod_name,
            pod_uid.as_deref(),
            status,
            cs,
            true,
            tail,
            &mut events_cache,
        )
        .await?
        {
            findings.push(f);
        }
    }
    for cs in status.container_statuses.iter().flatten() {
        if let Some(f) = inspect_container_status(
            client,
            namespace,
            pod,
            &pod_name,
            pod_uid.as_deref(),
            status,
            cs,
            false,
            tail,
            &mut events_cache,
        )
        .await?
        {
            findings.push(f);
        }
    }

    // 3. Running but not ready (readiness probe failing)
    // Skip if we already surfaced container-level failures for this pod.
    if findings.is_empty()
        && phase == "Running"
        && let Some(conditions) = status.conditions.as_ref()
    {
        for cond in conditions {
            if cond.type_ == "Ready" && cond.status == "False" {
                let mut f = Finding::new(
                    Severity::Warn,
                    format!("pod/{pod_name}"),
                    format!(
                        "Pod is Running but Ready=False ({}): {}",
                        cond.reason.as_deref().unwrap_or("NotReady"),
                        cond.message.as_deref().unwrap_or("")
                    ),
                );
                let events =
                    get_cached_events(client, namespace, pod_uid.as_deref(), &mut events_cache).await?;
                for msg in format_events_for_condition(events, "Ready") {
                    f = f.with_detail(msg);
                }
                findings.push(f);
            }
        }
    }

    if findings.is_empty() {
        let fallback = match phase {
            "Running" => Finding::new(
                Severity::Ok,
                format!("pod/{pod_name}"),
                "Pod is Running and Ready",
            ),
            "Succeeded" => Finding::new(
                Severity::Ok,
                format!("pod/{pod_name}"),
                "Pod Succeeded",
            ),
            "Pending" => Finding::new(
                Severity::Warn,
                format!("pod/{pod_name}"),
                "Pod is Pending (no specific failure condition reported yet)",
            ),
            _ => Finding::new(
                Severity::Error,
                format!("pod/{pod_name}"),
                format!("Pod is in {phase} phase"),
            ),
        };
        findings.push(fallback);
    }

    Ok(findings)
}

fn check_pod_phase_failure(
    pod_name: &str,
    status: &k8s_openapi::api::core::v1::PodStatus,
) -> Option<Finding> {
    let phase = status.phase.as_deref().unwrap_or("Unknown");
    let reason = status.reason.as_deref();
    let message = status.message.as_deref().unwrap_or("");

    if reason == Some("Evicted") {
        let summary = if message.is_empty() {
            "Pod was Evicted".to_string()
        } else {
            format!("Pod was Evicted: {message}")
        };
        return Some(Finding::new(Severity::Error, format!("pod/{pod_name}"), summary));
    }

    if phase == "Unknown" || reason == Some("NodeLost") {
        let label = reason.unwrap_or("Unknown");
        let summary = if message.is_empty() {
            format!("Pod is in Unknown state [{label}]")
        } else {
            format!("Pod is in Unknown state [{label}]: {message}")
        };
        return Some(
            Finding::new(Severity::Error, format!("pod/{pod_name}"), summary).with_detail(
                "Hint: The node may have stopped reporting heartbeats or lost network connectivity.",
            ),
        );
    }

    if let Some(cond) = status
        .conditions
        .as_ref()
        .and_then(|c| c.iter().find(|c| c.type_ == "DisruptionTarget" && c.status == "True"))
    {
        let cond_reason = cond.reason.as_deref().unwrap_or("Disrupted");
        let cond_msg = cond.message.as_deref().unwrap_or(message);
        let summary = if cond_msg.is_empty() {
            format!("Pod disrupted [{cond_reason}]")
        } else {
            format!("Pod disrupted [{cond_reason}]: {cond_msg}")
        };
        return Some(Finding::new(Severity::Error, format!("pod/{pod_name}"), summary));
    }

    if phase == "Failed" {
        let summary = match (reason, message.is_empty()) {
            (Some(r), false) => format!("Pod Failed [{r}]: {message}"),
            (Some(r), true) => format!("Pod Failed [{r}]"),
            (None, false) => format!("Pod Failed: {message}"),
            (None, true) => return None, // Let container-level termination details speak first; fallback handles empty containers.
        };
        return Some(Finding::new(Severity::Error, format!("pod/{pod_name}"), summary));
    }

    None
}

#[allow(clippy::too_many_arguments)]
async fn inspect_container_status(
    client: &Client,
    namespace: &str,
    pod: &Pod,
    pod_name: &str,
    pod_uid: Option<&str>,
    pod_status: &k8s_openapi::api::core::v1::PodStatus,
    cs: &ContainerStatus,
    is_init: bool,
    tail: i64,
    events_cache: &mut Option<Option<Vec<WarningEvent>>>,
) -> Result<Option<Finding>> {
    let prefix = if is_init { "initContainer" } else { "container" };
    let subject = format!("pod/{pod_name} ({prefix} '{}')", cs.name);

    let state = cs.state.as_ref();
    let waiting = state.and_then(|s| s.waiting.as_ref());
    let terminated = state.and_then(|s| s.terminated.as_ref());

    if let Some(w) = waiting {
        let reason = w.reason.as_deref().unwrap_or("Waiting");
        let msg = w.message.as_deref().unwrap_or("");
        let summary = if msg.is_empty() {
            format!("Waiting [{reason}]")
        } else {
            format!("Waiting [{reason}]: {msg}")
        };
        let mut f = Finding::new(Severity::Error, subject, summary);

        if matches!(reason, "ContainerCreating" | "PodInitializing") {
            if reason == "PodInitializing" {
                for init_cs in pod_status.init_container_statuses.iter().flatten() {
                    if init_cs
                        .state
                        .as_ref()
                        .and_then(|s| s.running.as_ref())
                        .is_some()
                    {
                        f = f.with_detail(format!(
                            "Blocked by currently running initContainer '{}'",
                            init_cs.name
                        ));
                    }
                }
            }
            let events = get_cached_events(client, namespace, pod_uid, events_cache).await?;
            for line in events_for_container_creating(events) {
                f = f.with_detail(line);
            }
        } else if matches!(
            reason,
            "ImagePullBackOff" | "ErrImagePull" | "InvalidImageName" | "ImageInspectError"
        ) {
            let events = get_cached_events(client, namespace, pod_uid, events_cache).await?;
            for line in events_for_image_pull(events, &cs.name) {
                f = f.with_detail(line);
            }
        }

        if let Some(prev) = cs.last_state.as_ref().and_then(|s| s.terminated.as_ref()) {
            let events = get_cached_events(client, namespace, pod_uid, events_cache).await?;
            let probe_kills = probe_kill_events(events, &cs.name);
            let probe_killed = !probe_kills.is_empty() && prev.reason.as_deref() != Some("OOMKilled");

            f = f.with_detail(format_terminated_summary("Last termination", prev, probe_killed));
            if probe_killed {
                for line in probe_kills {
                    f = f.with_detail(line);
                }
            } else {
                f = append_oom_context(f, pod, &cs.name, is_init, prev);
            }
            if let Some(logs) =
                fetch_logs_preferring(client, namespace, pod_name, &cs.name, tail, true).await
            {
                f = f.with_detail(format!("Previous logs (last {tail} lines):"));
                for line in logs.lines() {
                    f = f.with_detail(format!("  | {line}"));
                }
            }
        }
        return Ok(Some(f));
    }

    if let Some(t) = terminated
        && t.exit_code != 0
    {
        let events = get_cached_events(client, namespace, pod_uid, events_cache).await?;
        let probe_kills = probe_kill_events(events, &cs.name);
        let probe_killed = !probe_kills.is_empty() && t.reason.as_deref() != Some("OOMKilled");

        let mut f = Finding::new(
            Severity::Error,
            subject,
            format_terminated_summary("Terminated", t, probe_killed),
        );
        if probe_killed {
            for line in probe_kills {
                f = f.with_detail(line);
            }
        } else {
            f = append_oom_context(f, pod, &cs.name, is_init, t);
        }
        if let Some(logs) =
            fetch_logs_preferring(client, namespace, pod_name, &cs.name, tail, false).await
        {
            f = f.with_detail(format!("Logs (last {tail} lines):"));
            for line in logs.lines() {
                f = f.with_detail(format!("  | {line}"));
            }
        }
        return Ok(Some(f));
    }

    Ok(None)
}

fn append_oom_context(
    mut f: Finding,
    pod: &Pod,
    container_name: &str,
    is_init: bool,
    t: &k8s_openapi::api::core::v1::ContainerStateTerminated,
) -> Finding {
    if !is_oom_candidate(t) {
        return f;
    }
    if let Some(runtime) = format_oom_runtime_detail(t) {
        f = f.with_detail(runtime);
    }
    if let Some(res) = format_container_resources(pod, container_name, is_init) {
        f = f.with_detail(res);
    }
    f
}

fn format_oom_runtime_detail(
    t: &k8s_openapi::api::core::v1::ContainerStateTerminated,
) -> Option<String> {
    let start = t.started_at.as_ref()?.0;
    let end = t.finished_at.as_ref()?.0;
    let secs = end.duration_since(start).as_secs();
    if secs < 0 {
        return None;
    }

    let dur = format_duration_secs(secs);
    let hint = if secs < 120 {
        "short-lived — likely memory-intensive startup or memory limit too low"
    } else if secs >= 600 {
        "long-lived — likely memory leak or unbounded cache/traffic growth"
    } else {
        "moderate — could be workload spike or gradual memory growth"
    };
    Some(format!("Runtime before OOM: {dur} ({hint})"))
}

fn format_duration_secs(secs: i64) -> String {
    if secs < 60 {
        return format!("{secs}s");
    }
    let mins = secs / 60;
    let rem_secs = secs % 60;
    if mins < 60 {
        return if rem_secs == 0 {
            format!("{mins}m")
        } else {
            format!("{mins}m {rem_secs}s")
        };
    }
    let hours = mins / 60;
    let rem_mins = mins % 60;
    if rem_mins == 0 {
        format!("{hours}h")
    } else {
        format!("{hours}h {rem_mins}m")
    }
}

fn is_oom_candidate(t: &k8s_openapi::api::core::v1::ContainerStateTerminated) -> bool {
    t.exit_code == 137 || t.reason.as_deref() == Some("OOMKilled")
}

fn format_container_resources(pod: &Pod, container_name: &str, is_init: bool) -> Option<String> {
    let spec = pod.spec.as_ref()?;
    let containers = if is_init {
        spec.init_containers.as_deref().unwrap_or(&[])
    } else {
        spec.containers.as_slice()
    };
    let container = containers.iter().find(|c| c.name == container_name)?;
    let res = container.resources.as_ref();

    let fmt_map =
        |map: Option<&std::collections::BTreeMap<String, k8s_openapi::apimachinery::pkg::api::resource::Quantity>>| {
            let Some(m) = map.filter(|m| !m.is_empty()) else {
                return "none".to_string();
            };
            m.iter()
                .map(|(k, v)| format!("{k}={}", v.0))
                .collect::<Vec<_>>()
                .join(", ")
        };

    let requests = fmt_map(res.and_then(|r| r.requests.as_ref()));
    let limits = fmt_map(res.and_then(|r| r.limits.as_ref()));
    Some(format!("Resources: requests=[{requests}], limits=[{limits}]"))
}

fn format_terminated_summary(
    label: &str,
    t: &k8s_openapi::api::core::v1::ContainerStateTerminated,
    probe_killed: bool,
) -> String {
    let reason = t.reason.as_deref().unwrap_or("Unknown");
    let hint = match (t.exit_code, probe_killed) {
        (137, true) => {
            " (SIGKILL — killed by failing liveness/startup probe after failing to stop on SIGTERM)"
        }
        (143, true) => " (SIGTERM — killed by failing liveness/startup probe)",
        (137, false) => " (SIGKILL / often OOMKilled — check memory limits)",
        (143, false) => " (SIGTERM — graceful shutdown / eviction)",
        (139, _) => " (SIGSEGV — segmentation fault)",
        _ => "",
    };
    format!("{label}: exit code {} [{reason}]{hint}", t.exit_code)
}

async fn fetch_logs_preferring(
    client: &Client,
    namespace: &str,
    pod_name: &str,
    container: &str,
    tail: i64,
    prefer_previous: bool,
) -> Option<String> {
    let pod_api: Api<Pod> = Api::namespaced(client.clone(), namespace);
    for previous in [prefer_previous, !prefer_previous] {
        let params = LogParams {
            container: Some(container.to_string()),
            previous,
            tail_lines: Some(tail),
            ..Default::default()
        };
        if let Ok(logs) = pod_api.logs(pod_name, &params).await
            && is_usable_log_output(&logs)
        {
            return Some(logs);
        }
    }
    None
}

fn is_usable_log_output(logs: &str) -> bool {
    let trimmed = logs.trim();
    !trimmed.is_empty() && !trimmed.starts_with("unable to retrieve container logs for ")
}

async fn get_cached_events<'a>(
    client: &Client,
    namespace: &str,
    uid: Option<&str>,
    cache: &'a mut Option<Option<Vec<WarningEvent>>>,
) -> Result<Option<&'a [WarningEvent]>> {
    if cache.is_none() {
        *cache = Some(fetch_warning_events(client, namespace, uid).await?);
    }
    Ok(cache.as_ref().and_then(|inner| inner.as_deref()))
}

fn is_scheduling_event_reason(reason: &str) -> bool {
    matches!(
        reason,
        "FailedScheduling"
            | "FailedProvisioning"
            | "ProvisioningFailed"
            | "NotTriggerScaleUp"
            | "FailedScaleUp"
    ) || reason.contains("Scheduling")
        || reason.contains("Provisioning")
}

fn format_events_for_condition(
    events: Option<&[WarningEvent]>,
    condition_type: &str,
) -> Vec<String> {
    let Some(events) = events else {
        return vec!["Events unavailable (RBAC 403 Forbidden)".to_string()];
    };

    events
        .iter()
        .filter(|ev| match condition_type {
            "PodScheduled" => is_scheduling_event_reason(&ev.reason),
            "Ready" => !is_scheduling_event_reason(&ev.reason),
            "PodPhase" => !is_scheduling_event_reason(&ev.reason),
            _ => true,
        })
        .map(WarningEvent::format_line)
        .collect()
}

fn events_for_container_creating(events: Option<&[WarningEvent]>) -> Vec<String> {
    let Some(events) = events else {
        return vec!["Events unavailable (RBAC 403 Forbidden)".to_string()];
    };

    events
        .iter()
        .filter(|ev| {
            !is_scheduling_event_reason(&ev.reason)
                && !matches!(ev.reason.as_str(), "Unhealthy" | "BackOff")
        })
        .map(WarningEvent::format_line)
        .collect()
}

fn events_for_image_pull(events: Option<&[WarningEvent]>, container_name: &str) -> Vec<String> {
    let Some(events) = events else {
        return vec!["Events unavailable (RBAC 403 Forbidden)".to_string()];
    };

    events
        .iter()
        .filter(|ev| {
            ev.matches_container(container_name)
                && (matches!(
                    ev.reason.as_str(),
                    "Failed" | "InspectFailed" | "ErrImagePull" | "FailedToRetrieveImagePullSecret"
                ) || ev.message.to_ascii_lowercase().contains("pull image"))
        })
        .map(WarningEvent::format_line)
        .collect()
}

fn probe_kill_events(events: Option<&[WarningEvent]>, container_name: &str) -> Vec<String> {
    let Some(events) = events else {
        return Vec::new();
    };

    events
        .iter()
        .filter(|ev| {
            if !ev.matches_container(container_name) {
                return false;
            }
            let msg = ev.message.to_ascii_lowercase();
            (ev.reason == "Unhealthy"
                && (msg.contains("liveness probe failed") || msg.contains("startup probe failed")))
                || (ev.reason == "Killing"
                    && (msg.contains("liveness probe") || msg.contains("startup probe")))
        })
        .map(WarningEvent::format_line)
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct WarningEvent {
    ev_type: String,
    reason: String,
    message: String,
    count: i32,
    field_path: Option<String>,
}

impl WarningEvent {
    fn format_line(&self) -> String {
        format!(
            "Event [{}/{} x{}]: {}",
            self.ev_type, self.reason, self.count, self.message
        )
    }

    fn matches_container(&self, container_name: &str) -> bool {
        let Some(fp) = self.field_path.as_deref() else {
            return true;
        };
        fp.contains(&format!("{{{container_name}}}"))
    }
}

async fn fetch_object_events(
    client: &Client,
    namespace: &str,
    uid: Option<&str>,
) -> Result<Vec<String>> {
    match fetch_warning_events(client, namespace, uid).await? {
        Some(events) => Ok(events.into_iter().map(|e| e.format_line()).collect()),
        None => Ok(vec!["Events unavailable (RBAC 403 Forbidden)".to_string()]),
    }
}

async fn fetch_warning_events(
    client: &Client,
    namespace: &str,
    uid: Option<&str>,
) -> Result<Option<Vec<WarningEvent>>> {
    let Some(uid) = uid else {
        return Ok(Some(Vec::new()));
    };
    let events: Api<Event> = Api::namespaced(client.clone(), namespace);
    let lp = ListParams::default().fields(&format!("involvedObject.uid={uid}"));
    let list = match events.list(&lp).await {
        Ok(list) => list,
        Err(kube::Error::Api(ae)) if ae.code == 403 => return Ok(None),
        Err(err) => return Err(err.into()),
    };

    let mut out = Vec::new();
    for ev in list.items {
        let ev_type = ev.type_.as_deref().unwrap_or("Normal");
        if ev_type == "Normal" {
            continue;
        }
        out.push(WarningEvent {
            ev_type: ev_type.to_string(),
            reason: ev.reason.as_deref().unwrap_or("Event").to_string(),
            message: ev.message.as_deref().unwrap_or("").to_string(),
            count: ev.count.unwrap_or(1),
            field_path: ev.involved_object.field_path,
        });
    }
    Ok(Some(out))
}

fn is_owned_by(
    owner_refs: Option<&[k8s_openapi::apimachinery::pkg::apis::meta::v1::OwnerReference]>,
    uid: Option<&str>,
) -> bool {
    let Some(uid) = uid else {
        return false;
    };
    owner_refs
        .unwrap_or(&[])
        .iter()
        .any(|owner| owner.uid == uid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_events_by_active_condition() {
        let events = vec![
            WarningEvent {
                ev_type: "Warning".into(),
                reason: "FailedScheduling".into(),
                message: "0/1 nodes are available: 1 node(s) had untolerated taint(s)".into(),
                count: 1,
                field_path: None,
            },
            WarningEvent {
                ev_type: "Warning".into(),
                reason: "Unhealthy".into(),
                message: "Readiness probe failed: connection refused".into(),
                count: 5,
                field_path: Some("spec.containers{app}".into()),
            },
        ];

        let ready_filtered = format_events_for_condition(Some(&events), "Ready");
        assert_eq!(ready_filtered.len(), 1);
        assert!(ready_filtered[0].contains("Unhealthy"));

        let sched_filtered = format_events_for_condition(Some(&events), "PodScheduled");
        assert_eq!(sched_filtered.len(), 1);
        assert!(sched_filtered[0].contains("FailedScheduling"));
    }

    #[test]
    fn detects_evicted_and_unknown_pod_phases() {
        use k8s_openapi::api::core::v1::PodStatus;

        let evicted = PodStatus {
            phase: Some("Failed".into()),
            reason: Some("Evicted".into()),
            message: Some("The node was low on resource: ephemeral-storage.".into()),
            ..Default::default()
        };
        let f = check_pod_phase_failure("api-1", &evicted).unwrap();
        assert_eq!(f.severity, Severity::Error);
        assert!(f.summary.contains("Evicted"));
        assert!(f.summary.contains("ephemeral-storage"));

        let lost = PodStatus {
            phase: Some("Unknown".into()),
            reason: Some("NodeLost".into()),
            message: Some("Node ip-10-0-0-5 which was running pod api-1 is unresponsive".into()),
            ..Default::default()
        };
        let f = check_pod_phase_failure("api-1", &lost).unwrap();
        assert_eq!(f.severity, Severity::Error);
        assert!(f.summary.contains("NodeLost"));
    }

    #[test]
    fn extracts_mount_sandbox_and_image_pull_events() {
        let events = vec![
            WarningEvent {
                ev_type: "Warning".into(),
                reason: "FailedScheduling".into(),
                message: "stale scheduling event".into(),
                count: 1,
                field_path: None,
            },
            WarningEvent {
                ev_type: "Warning".into(),
                reason: "FailedMount".into(),
                message: "MountVolume.SetUp failed for volume \"cfg\": secret \"db-creds\" not found".into(),
                count: 3,
                field_path: None,
            },
            WarningEvent {
                ev_type: "Warning".into(),
                reason: "FailedCreatePodSandBox".into(),
                message: "Failed to create pod sandbox: Network plugin not ready".into(),
                count: 2,
                field_path: None,
            },
            WarningEvent {
                ev_type: "Warning".into(),
                reason: "Failed".into(),
                message: "Failed to pull image \"private/app:v1\": unauthorized".into(),
                count: 4,
                field_path: Some("spec.containers{app}".into()),
            },
            WarningEvent {
                ev_type: "Warning".into(),
                reason: "Failed".into(),
                message: "Failed to pull image \"other/sidecar:v1\": not found".into(),
                count: 1,
                field_path: Some("spec.containers{sidecar}".into()),
            },
        ];

        let creating = events_for_container_creating(Some(&events));
        assert!(creating.iter().any(|e| e.contains("FailedMount")));
        assert!(creating.iter().any(|e| e.contains("FailedCreatePodSandBox")));
        assert!(!creating.iter().any(|e| e.contains("FailedScheduling")));

        let pull = events_for_image_pull(Some(&events), "app");
        assert_eq!(pull.len(), 1);
        assert!(pull[0].contains("unauthorized"));
    }

    #[test]
    fn distinguishes_liveness_probe_kill_from_oom() {
        use k8s_openapi::api::core::v1::ContainerStateTerminated;

        let events = vec![
            WarningEvent {
                ev_type: "Warning".into(),
                reason: "Unhealthy".into(),
                message: "Liveness probe failed: HTTP probe failed with statuscode: 500".into(),
                count: 3,
                field_path: Some("spec.containers{app}".into()),
            },
            WarningEvent {
                ev_type: "Warning".into(),
                reason: "Unhealthy".into(),
                message: "Readiness probe failed: connection refused".into(),
                count: 5,
                field_path: Some("spec.containers{app}".into()),
            },
        ];

        let kills = probe_kill_events(Some(&events), "app");
        assert_eq!(kills.len(), 1);
        assert!(kills[0].contains("Liveness probe failed"));

        let other_container_kills = probe_kill_events(Some(&events), "sidecar");
        assert!(other_container_kills.is_empty());

        let term = ContainerStateTerminated {
            exit_code: 137,
            reason: Some("Error".into()),
            ..Default::default()
        };
        let summary = format_terminated_summary("Last termination", &term, true);
        assert!(summary.contains("liveness/startup probe"));
        assert!(!summary.contains("OOMKilled"));
    }

    #[test]
    fn formats_container_resources_for_oom() {
        use k8s_openapi::api::core::v1::{Container, PodSpec, ResourceRequirements};
        use k8s_openapi::apimachinery::pkg::api::resource::Quantity;
        use std::collections::BTreeMap;

        let mut requests = BTreeMap::new();
        requests.insert("memory".to_string(), Quantity("8Mi".to_string()));
        let mut limits = BTreeMap::new();
        limits.insert("memory".to_string(), Quantity("16Mi".to_string()));

        let pod = Pod {
            spec: Some(PodSpec {
                containers: vec![Container {
                    name: "app".to_string(),
                    resources: Some(ResourceRequirements {
                        requests: Some(requests),
                        limits: Some(limits),
                        ..Default::default()
                    }),
                    ..Default::default()
                }],
                ..Default::default()
            }),
            ..Default::default()
        };

        assert_eq!(
            format_container_resources(&pod, "app", false).as_deref(),
            Some("Resources: requests=[memory=8Mi], limits=[memory=16Mi]")
        );
    }

    #[test]
    fn distinguishes_short_and_long_oom_runtimes() {
        use k8s_openapi::api::core::v1::ContainerStateTerminated;
        use k8s_openapi::apimachinery::pkg::apis::meta::v1::Time;
        use k8s_openapi::jiff::Timestamp;

        let t0: Timestamp = "2026-11-28T20:00:00Z".parse().unwrap();
        let t_short: Timestamp = "2026-11-28T20:00:05Z".parse().unwrap();
        let t_long: Timestamp = "2026-11-28T22:15:00Z".parse().unwrap();

        let short_term = ContainerStateTerminated {
            exit_code: 137,
            reason: Some("OOMKilled".into()),
            started_at: Some(Time(t0)),
            finished_at: Some(Time(t_short)),
            ..Default::default()
        };
        let long_term = ContainerStateTerminated {
            exit_code: 137,
            reason: Some("OOMKilled".into()),
            started_at: Some(Time(t0)),
            finished_at: Some(Time(t_long)),
            ..Default::default()
        };

        let short_msg = format_oom_runtime_detail(&short_term).unwrap();
        assert!(short_msg.contains("5s"));
        assert!(short_msg.contains("short-lived"));

        let long_msg = format_oom_runtime_detail(&long_term).unwrap();
        assert!(long_msg.contains("2h 15m"));
        assert!(long_msg.contains("long-lived"));
    }
}
