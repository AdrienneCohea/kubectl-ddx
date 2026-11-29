use anyhow::{Context, bail};
use clap::Parser;
use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetKind {
    Pod,
    ReplicaSet,
    Deployment,
}

impl FromStr for TargetKind {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "po" | "pod" | "pods" => Ok(Self::Pod),
            "rs" | "replicaset" | "replicasets" => Ok(Self::ReplicaSet),
            "deploy" | "deployment" | "deployments" => Ok(Self::Deployment),
            other => bail!(
                "unsupported resource kind '{other}'; expected one of: pod (po), replicaset (rs), deployment (deploy)"
            ),
        }
    }
}

impl fmt::Display for TargetKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pod => f.write_str("pod"),
            Self::ReplicaSet => f.write_str("replicaset"),
            Self::Deployment => f.write_str("deployment"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub kind: TargetKind,
    pub name: String,
}

#[derive(Debug, Parser)]
#[command(
    name = "kubectl-ddx",
    bin_name = "kubectl ddx",
    version,
    about = "Differential diagnosis for unhealthy Kubernetes pods, replicasets, and deployments"
)]
pub struct Cli {
    /// Target workload in <kind>/<name> form (or <kind> followed by <name>)
    ///
    /// Valid kinds: pod (po), replicaset (rs), deployment (deploy)
    #[arg(value_name = "RESOURCE")]
    pub resource: String,

    /// Optional resource name when passing <kind> <name> as separate arguments
    #[arg(value_name = "NAME")]
    pub name: Option<String>,

    /// Kubernetes namespace (defaults to current kubeconfig context namespace)
    #[arg(short, long)]
    pub namespace: Option<String>,

    /// Kubeconfig context to use
    #[arg(long)]
    pub context: Option<String>,

    /// Number of previous log lines to fetch for crashing containers
    #[arg(long, default_value_t = 20)]
    pub tail: i64,

    /// Path to config file (defaults to $XDG_CONFIG_HOME/kubectl-ddx/config.toml)
    #[arg(long, value_name = "PATH")]
    pub config: Option<PathBuf>,

    /// Print a structured diagnostic prompt to stdout instead of running any LLM
    #[arg(long)]
    pub prompt: bool,

    /// Optionally pass the diagnostic prompt to a local LLM CLI (e.g. "claude -p", "copilot -p", "agy -p").
    /// Overrides any `[llm]` section in config.toml. Disabled when KDDX_DISABLE_LLM=1.
    #[arg(long, value_name = "CMD", num_args = 0..=1, default_missing_value = "")]
    pub ask: Option<String>,

    /// Skip automatic LLM handoff even if `[llm]` is configured in config.toml
    #[arg(long)]
    pub no_llm: bool,
}

impl Cli {
    /// Parse the positional arguments into a normalized `Target`.
    pub fn target(&self) -> anyhow::Result<Target> {
        match (&self.resource, &self.name) {
            (res, None) => {
                let (kind_str, name) = res.split_once('/').with_context(|| {
                    format!(
                        "expected '<kind>/<name>' or '<kind> <name>' (e.g. 'deploy/my-app'), got '{res}'"
                    )
                })?;
                if name.is_empty() {
                    bail!("resource name cannot be empty in '{res}'");
                }
                Ok(Target {
                    kind: kind_str.parse()?,
                    name: name.to_string(),
                })
            }
            (kind_str, Some(name)) => {
                if kind_str.contains('/') {
                    bail!("unexpected extra argument '{name}' after '{kind_str}'");
                }
                if name.is_empty() {
                    bail!("resource name cannot be empty");
                }
                Ok(Target {
                    kind: kind_str.parse()?,
                    name: name.clone(),
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_slash_syntax_and_aliases() {
        let cases = [
            ("deploy/api", TargetKind::Deployment, "api"),
            ("Deployment/api", TargetKind::Deployment, "api"),
            ("deployments/api", TargetKind::Deployment, "api"),
            ("rs/api-abc123", TargetKind::ReplicaSet, "api-abc123"),
            ("replicaset/api-abc123", TargetKind::ReplicaSet, "api-abc123"),
            ("po/api-abc123-xyz", TargetKind::Pod, "api-abc123-xyz"),
            ("pod/api-abc123-xyz", TargetKind::Pod, "api-abc123-xyz"),
            ("pods/api-abc123-xyz", TargetKind::Pod, "api-abc123-xyz"),
        ];

        for (input, expected_kind, expected_name) in cases {
            let cli = Cli::try_parse_from(["kubectl-ddx", input]).unwrap();
            let target = cli.target().unwrap();
            assert_eq!(target.kind, expected_kind);
            assert_eq!(target.name, expected_name);
        }
    }

    #[test]
    fn parses_space_separated_syntax() {
        let cli = Cli::try_parse_from(["kubectl-ddx", "deploy", "api"]).unwrap();
        let target = cli.target().unwrap();
        assert_eq!(target.kind, TargetKind::Deployment);
        assert_eq!(target.name, "api");
    }

    #[test]
    fn rejects_invalid_kind_or_missing_name() {
        let bad_kind = Cli::try_parse_from(["kubectl-ddx", "svc/api"]).unwrap();
        assert!(bad_kind.target().is_err());

        let missing_slash = Cli::try_parse_from(["kubectl-ddx", "api"]).unwrap();
        assert!(missing_slash.target().is_err());

        let empty_name = Cli::try_parse_from(["kubectl-ddx", "pod/"]).unwrap();
        assert!(empty_name.target().is_err());
    }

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
}
