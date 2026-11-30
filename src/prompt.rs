use crate::cli::Target;
use crate::diagnose::{Finding, Severity};
use anyhow::{Context, Result, bail};
use std::io::Write;
use std::process::{Command, Stdio};

/// Render a structured, self-contained prompt from deterministic findings.
pub fn build_prompt(
    target: &Target,
    namespace: &str,
    findings: &[Finding],
    preamble: &str,
    constraints: &str,
) -> String {
    let mut out = String::new();
    out.push_str(preamble);
    out.push_str("\n\n");
    out.push_str(&format!("Target: {}/{}\n", target.kind, target.name));
    out.push_str(&format!("Namespace: {namespace}\n\n"));
    out.push_str("Deterministic findings:\n");

    for f in findings {
        let sev = match f.severity {
            Severity::Ok => "OK",
            Severity::Info => "INFO",
            Severity::Warn => "WARN",
            Severity::Error => "FAIL",
        };
        out.push_str(&format!("- [{sev}] {} — {}\n", f.subject, f.summary));
        for d in &f.details {
            out.push_str(&format!("  {d}\n"));
        }
    }

    let theories = infer_theories(findings);
    if !theories.is_empty() {
        out.push_str("\nLikely theories to check:\n");
        for theory in theories {
            out.push_str(&format!("- {theory}\n"));
        }
    }

    out.push('\n');
    out.push_str(constraints);
    out.push('\n');
    out
}

fn infer_theories(findings: &[Finding]) -> Vec<&'static str> {
    let mut theories = Vec::new();
    let mut has_segfault = false;
    let mut has_probe_kill = false;
    let mut has_oom = false;
    let mut has_short_oom = false;
    let mut has_long_oom = false;

    for f in findings {
        let hay = format!("{} {}", f.summary, f.details.join(" "));
        if hay.contains("139") || hay.contains("SIGSEGV") || hay.contains("Segmentation fault") {
            has_segfault = true;
        }
        let is_probe_kill = hay.contains("liveness/startup probe")
            || hay.contains("Liveness probe failed")
            || hay.contains("Startup probe failed");
        if is_probe_kill {
            has_probe_kill = true;
        }
        if !is_probe_kill && (hay.contains("137") || hay.contains("OOMKilled")) {
            has_oom = true;
            if hay.contains("short-lived") {
                has_short_oom = true;
            }
            if hay.contains("long-lived") {
                has_long_oom = true;
            }
        }
    }

    if has_segfault {
        theories.push(
            "Multi-stage Docker build libc mismatch (e.g. binary compiled on glibc/Debian copied into Alpine/musl, or vice versa), or native FFI ABI mismatch.",
        );
    }
    if has_probe_kill {
        theories.push(
            "Container was restarted by a failing liveness or startup probe (not an out-of-memory kill): verify the probe path/port, increase initialDelaySeconds or timeoutSeconds if startup is slow, or check for app deadlocks.",
        );
    }
    if has_oom {
        if has_short_oom && !has_long_oom {
            theories.push(
                "Short-lived OOM (<2m): likely memory-intensive startup cost, large initial allocation, or memory limit set too low for baseline usage.",
            );
        } else if has_long_oom && !has_short_oom {
            theories.push(
                "Long-lived OOM (>=10m): likely a memory leak, unbounded cache/queue growth, or memory growing with traffic over time.",
            );
        } else {
            theories.extend([
                "Container memory limit is too low.",
                "Application may have a memory leak.",
            ]);
        }
    }
    theories
}

/// Execute a user-configured LLM CLI command, passing the prompt either via
/// `{prompt}` argument placeholder or via stdin.
pub fn run_llm_command(cmd_template: &str, prompt: &str) -> Result<()> {
    if is_llm_disabled() {
        bail!("LLM handoff is disabled via KDDX_DISABLE_LLM");
    }

    let parts: Vec<&str> = cmd_template.split_whitespace().collect();
    let (program, args) = parts.split_first().context("LLM command cannot be empty")?;

    let uses_placeholder = args.iter().any(|a| a.contains("{prompt}"));
    let mut cmd = Command::new(program);
    for arg in args {
        if arg.contains("{prompt}") {
            cmd.arg(arg.replace("{prompt}", prompt));
        } else {
            cmd.arg(arg);
        }
    }

    if uses_placeholder {
        cmd.stdin(Stdio::null());
    } else {
        cmd.stdin(Stdio::piped());
    }
    cmd.stdout(Stdio::inherit()).stderr(Stdio::inherit());

    let mut child = cmd
        .spawn()
        .with_context(|| format!("failed to start LLM command '{program}'"))?;

    if !uses_placeholder && let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(prompt.as_bytes())
            .context("failed to write prompt to LLM command stdin")?;
    }

    let status = child
        .wait()
        .with_context(|| format!("failed while waiting for '{program}'"))?;
    if !status.success() {
        bail!("LLM command '{program}' exited with {status}");
    }
    Ok(())
}

pub(crate) fn parse_bool_env(val: Option<&str>) -> bool {
    val.map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
        .unwrap_or(false)
}

fn is_llm_disabled() -> bool {
    let val = std::env::var("KDDX_DISABLE_LLM").ok();
    parse_bool_env(val.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::TargetKind;

    #[test]
    fn builds_prompt_with_segfault_theory() {
        let target = Target {
            kind: TargetKind::Deployment,
            name: "billing".into(),
        };
        let findings = vec![Finding {
            severity: Severity::Error,
            subject: "pod/billing-abc (container 'app')".into(),
            summary: "Terminated: exit code 139 [Error] (SIGSEGV — segmentation fault)".into(),
            details: vec!["  | Segmentation fault (core dumped)".into()],
        }];

        let prompt = build_prompt(
            &target,
            "prod",
            &findings,
            crate::config::DEFAULT_PROMPT_PREAMBLE,
            crate::config::DEFAULT_PROMPT_CONSTRAINTS,
        );
        assert!(prompt.contains("Target: deployment/billing"));
        assert!(prompt.contains("Namespace: prod"));
        assert!(prompt.contains("exit code 139"));
        assert!(prompt.contains("Alpine/musl"));
    }

    #[test]
    fn probe_kill_with_137_does_not_emit_oom_theory() {
        let target = Target {
            kind: TargetKind::Deployment,
            name: "api".into(),
        };
        let findings = vec![Finding {
            severity: Severity::Error,
            subject: "pod/api-abc (container 'app')".into(),
            summary: "Waiting [CrashLoopBackOff]".into(),
            details: vec![
                "Last termination: exit code 137 [Error] (SIGKILL — killed by failing liveness/startup probe after failing to stop on SIGTERM)".into(),
                "Event [Warning/Unhealthy x3]: Liveness probe failed: HTTP probe failed with statuscode: 500".into(),
            ],
        }];

        let prompt = build_prompt(
            &target,
            "prod",
            &findings,
            crate::config::DEFAULT_PROMPT_PREAMBLE,
            crate::config::DEFAULT_PROMPT_CONSTRAINTS,
        );
        assert!(prompt.contains("failing liveness or startup probe"));
        assert!(!prompt.contains("memory limit is too low"));
    }

    #[test]
    fn custom_preamble_and_constraints_are_rendered() {
        let target = Target {
            kind: TargetKind::Pod,
            name: "test-pod".into(),
        };
        let findings = vec![];
        let prompt = build_prompt(
            &target,
            "default",
            &findings,
            "CUSTOM PREAMBLE TEXT",
            "CUSTOM CONSTRAINTS TEXT",
        );
        assert!(prompt.starts_with("CUSTOM PREAMBLE TEXT\n\n"));
        assert!(prompt.ends_with("CUSTOM CONSTRAINTS TEXT\n"));
    }

    #[test]
    fn parses_disable_llm_flag_values() {
        assert!(parse_bool_env(Some("1")));
        assert!(parse_bool_env(Some(" TRUE ")));
        assert!(parse_bool_env(Some("yes")));
        assert!(!parse_bool_env(Some("0")));
        assert!(!parse_bool_env(None));
    }
}
