use std::process::Command;

/// ShellCompDirectiveNoFileComp directive value for kubectl/Cobra.
pub const DIRECTIVE_NO_FILE_COMP: &str = ":4";

const FLAGS: &[&str] = &[
    "-n",
    "--namespace",
    "--context",
    "--tail",
    "--config",
    "--no-llm",
    "-h",
    "--help",
    "-V",
    "--version",
];

const RESOURCE_KINDS: &[&str] = &[
    "deploy/",
    "deployment/",
    "deployments/",
    "pod/",
    "pods/",
    "po/",
    "rs/",
    "replicaset/",
    "replicasets/",
];

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ParsedContext {
    pub namespace: Option<String>,
    pub context: Option<String>,
    pub words: Vec<String>,
    pub current_word: String,
    pub prev_word: Option<String>,
}

pub fn parse_completion_args(args: &[String]) -> ParsedContext {
    let mut ctx = ParsedContext::default();
    let mut iter = args.iter().peekable();
    let mut words = Vec::new();

    while let Some(arg) = iter.next() {
        if arg == "-n" || arg == "--namespace" {
            if let Some(val) = iter.peek()
                && !val.starts_with('-')
            {
                ctx.namespace = Some((*val).clone());
                words.push(arg.clone());
                words.push((*val).clone());
                iter.next();
                continue;
            }
        } else if let Some(stripped) = arg.strip_prefix("--namespace=") {
            ctx.namespace = Some(stripped.to_string());
            words.push(arg.clone());
            continue;
        } else if arg == "--context" {
            if let Some(val) = iter.peek()
                && !val.starts_with('-')
            {
                ctx.context = Some((*val).clone());
                words.push(arg.clone());
                words.push((*val).clone());
                iter.next();
                continue;
            }
        } else if let Some(stripped) = arg.strip_prefix("--context=") {
            ctx.context = Some(stripped.to_string());
            words.push(arg.clone());
            continue;
        }

        words.push(arg.clone());
    }

    if let Some(last) = words.last() {
        ctx.current_word = last.clone();
    }
    if words.len() >= 2 {
        ctx.prev_word = Some(words[words.len() - 2].clone());
    }
    ctx.words = words;
    ctx
}

pub fn run_complete(raw_args: &[String]) {
    let candidates = get_candidates(raw_args);
    for cand in candidates {
        println!("{cand}");
    }
    println!("{DIRECTIVE_NO_FILE_COMP}");
}

/// Automatically install a symlink or copy of kubectl_complete-ddx in the same
/// directory as the currently running binary.
#[allow(dead_code)]
pub fn install_completion() -> anyhow::Result<()> {
    let current_exe = std::env::current_exe()
        .map_err(|e| anyhow::anyhow!("failed to determine current executable path: {e}"))?;
    install_completion_to(&current_exe)
}

#[allow(dead_code)]
pub(crate) fn install_completion_to(current_exe: &std::path::Path) -> anyhow::Result<()> {
    let bin_dir = current_exe
        .parent()
        .ok_or_else(|| anyhow::anyhow!("failed to find parent directory of current executable"))?;

    let is_windows = cfg!(windows);
    let target_name = if is_windows {
        "kubectl_complete-ddx.exe"
    } else {
        "kubectl_complete-ddx"
    };
    let dest_path = bin_dir.join(target_name);

    if dest_path.exists() {
        println!(
            "Completion helper already exists at {}",
            dest_path.display()
        );
        return Ok(());
    }

    #[cfg(unix)]
    {
        let src_file_name = current_exe
            .file_name()
            .ok_or_else(|| anyhow::anyhow!("invalid binary file name"))?;
        std::os::unix::fs::symlink(src_file_name, &dest_path).map_err(|e| {
            anyhow::anyhow!(
                "failed to create symlink from {} to {}: {e}",
                dest_path.display(),
                src_file_name.to_string_lossy()
            )
        })?;
        println!("Created completion symlink at {}", dest_path.display());
    }

    #[cfg(windows)]
    {
        // Try creating a symlink first, fall back to copy if unprivileged
        if let Err(_) = std::os::windows::fs::symlink_file(&current_exe, &dest_path) {
            std::fs::copy(&current_exe, &dest_path).map_err(|e| {
                anyhow::anyhow!(
                    "failed to copy binary to {}: {e}",
                    dest_path.display()
                )
            })?;
            println!("Copied completion helper to {}", dest_path.display());
        } else {
            println!("Created completion symlink at {}", dest_path.display());
        }
    }

    #[cfg(not(any(unix, windows)))]
    {
        std::fs::copy(&current_exe, &dest_path).map_err(|e| {
            anyhow::anyhow!("failed to copy binary to {}: {e}", dest_path.display())
        })?;
        println!("Installed completion helper to {}", dest_path.display());
    }

    println!("Kubectl plugin completion is now enabled!");
    Ok(())
}

pub fn get_candidates(raw_args: &[String]) -> Vec<String> {
    let ctx = parse_completion_args(raw_args);

    if let Some(prev) = &ctx.prev_word {
        if prev == "-n" || prev == "--namespace" {
            return complete_namespaces(ctx.context.as_deref(), &ctx.current_word);
        }
        if prev == "--context" {
            return complete_contexts(&ctx.current_word);
        }
        if prev == "--tail" || prev == "--config" {
            return Vec::new();
        }
    }

    let cur = &ctx.current_word;

    if cur.starts_with('-') {
        return FLAGS
            .iter()
            .filter(|f| f.starts_with(cur))
            .map(|f| f.to_string())
            .collect();
    }

    // Check if the current word is in `<kind>/<prefix>` form
    if let Some((kind_str, name_prefix)) = cur.split_once('/') {
        let normalized_kind = match kind_str.to_ascii_lowercase().as_str() {
            "deploy" | "deployment" | "deployments" => "deployment",
            "pod" | "pods" | "po" => "pod",
            "rs" | "replicaset" | "replicasets" => "replicaset",
            _ => return Vec::new(),
        };

        return query_kubectl_resources(
            normalized_kind,
            kind_str,
            name_prefix,
            ctx.namespace.as_deref(),
            ctx.context.as_deref(),
        );
    }

    // Check if the previous word was a bare kind (e.g. `kubectl ddx deploy <TAB>`)
    if let Some(prev) = &ctx.prev_word {
        let normalized_kind = match prev.to_ascii_lowercase().as_str() {
            "deploy" | "deployment" | "deployments" => Some("deployment"),
            "pod" | "pods" | "po" => Some("pod"),
            "rs" | "replicaset" | "replicasets" => Some("replicaset"),
            _ => None,
        };

        if let Some(kind) = normalized_kind {
            return query_kubectl_resource_names(
                kind,
                cur,
                ctx.namespace.as_deref(),
                ctx.context.as_deref(),
            );
        }
    }

    // Offer resource kind prefixes or matching flags
    let mut out: Vec<String> = RESOURCE_KINDS
        .iter()
        .filter(|k| k.starts_with(cur))
        .map(|k| k.to_string())
        .collect();

    if cur.is_empty() {
        for flag in ["-n", "--namespace", "--context", "--no-llm"] {
            out.push(flag.to_string());
        }
    }

    out
}

fn complete_namespaces(context: Option<&str>, prefix: &str) -> Vec<String> {
    let mut cmd = Command::new("kubectl");
    cmd.args(["get", "namespaces", "-o", "jsonpath={.items[*].metadata.name}"]);
    if let Some(ctx) = context {
        cmd.args(["--context", ctx]);
    }
    match cmd.output() {
        Ok(out) if out.status.success() => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            stdout
                .split_whitespace()
                .filter(|ns| ns.starts_with(prefix))
                .map(str::to_string)
                .collect()
        }
        _ => Vec::new(),
    }
}

fn complete_contexts(prefix: &str) -> Vec<String> {
    let mut cmd = Command::new("kubectl");
    cmd.args(["config", "get-contexts", "-o", "name"]);
    match cmd.output() {
        Ok(out) if out.status.success() => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            stdout
                .lines()
                .map(str::trim)
                .filter(|c| !c.is_empty() && c.starts_with(prefix))
                .map(str::to_string)
                .collect()
        }
        _ => Vec::new(),
    }
}

fn query_kubectl_resources(
    api_kind: &str,
    user_kind: &str,
    name_prefix: &str,
    namespace: Option<&str>,
    context: Option<&str>,
) -> Vec<String> {
    let names = query_kubectl_resource_names(api_kind, name_prefix, namespace, context);
    names.into_iter().map(|name| format!("{user_kind}/{name}")).collect()
}

fn query_kubectl_resource_names(
    api_kind: &str,
    name_prefix: &str,
    namespace: Option<&str>,
    context: Option<&str>,
) -> Vec<String> {
    let mut cmd = Command::new("kubectl");
    cmd.args(["get", api_kind, "-o", "jsonpath={.items[*].metadata.name}"]);
    if let Some(ns) = namespace {
        cmd.args(["-n", ns]);
    }
    if let Some(ctx) = context {
        cmd.args(["--context", ctx]);
    }

    match cmd.output() {
        Ok(out) if out.status.success() => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            stdout
                .split_whitespace()
                .filter(|name| name.starts_with(name_prefix))
                .map(str::to_string)
                .collect()
        }
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_context_and_namespace_from_args() {
        let args: Vec<String> = vec![
            "-n".into(),
            "kube-system".into(),
            "--context".into(),
            "minikube".into(),
            "deploy/".into(),
        ];
        let ctx = parse_completion_args(&args);
        assert_eq!(ctx.namespace.as_deref(), Some("kube-system"));
        assert_eq!(ctx.context.as_deref(), Some("minikube"));
        assert_eq!(ctx.current_word, "deploy/");
    }

    #[test]
    fn parses_equal_flags() {
        let args: Vec<String> = vec![
            "--namespace=prod".into(),
            "--context=gke-prod".into(),
            "po".into(),
        ];
        let ctx = parse_completion_args(&args);
        assert_eq!(ctx.namespace.as_deref(), Some("prod"));
        assert_eq!(ctx.context.as_deref(), Some("gke-prod"));
        assert_eq!(ctx.current_word, "po");
    }

    #[test]
    fn suggests_flags_when_hyphen_typed() {
        let args = vec!["--no".to_string()];
        let cands = get_candidates(&args);
        assert!(cands.contains(&"--no-llm".to_string()));
    }

    #[test]
    fn install_completion_creates_helper_file() {
        let temp_dir = std::env::temp_dir().join(format!("kddx-complete-test-{}", std::process::id()));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let fake_exe = temp_dir.join("kubectl-ddx");
        std::fs::write(&fake_exe, "mock-binary").unwrap();

        install_completion_to(&fake_exe).unwrap();

        let expected_name = if cfg!(windows) {
            "kubectl_complete-ddx.exe"
        } else {
            "kubectl_complete-ddx"
        };
        let created = temp_dir.join(expected_name);
        assert!(created.exists());

        // Running again shouldn't fail
        install_completion_to(&fake_exe).unwrap();

        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}
