mod cli;
mod complete;
mod config;
mod diagnose;
mod failed_create;
mod prompt;

use anyhow::{Context, Result};
use clap::Parser;
use cli::Cli;
use kube::config::{KubeConfigOptions, Kubeconfig};
use kube::{Client, Config};

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();

    // Check if invoked as the kubectl completion plugin (`kubectl_complete-ddx`)
    // or with the hidden completion flag (`__complete`)
    if is_completion_invocation(&args) {
        let comp_args = extract_completion_args(&args);
        complete::run_complete(&comp_args);
        return Ok(());
    }

    let cli = Cli::parse();
    if cli.install_completion {
        complete::install_completion()?;
        return Ok(());
    }
    let target = cli.target()?;
    let cfg = config::load_config(cli.config.as_deref())?;

    let client = build_client(cli.context.as_deref()).await?;
    let namespace = cli
        .namespace
        .as_deref()
        .unwrap_or_else(|| client.default_namespace())
        .to_string();

    let findings = diagnose::run(client, &namespace, &target, cli.tail).await?;

    diagnose::print_findings(&target, &namespace, &findings);

    if cli.no_llm {
        return Ok(());
    }

    if let Some(cmd) = resolve_llm_command(cfg.llm.as_ref())? {
        let (preamble, constraints) = match &cfg.llm {
            Some(llm) => (llm.preamble()?, llm.constraints()?),
            None => (
                config::DEFAULT_PROMPT_PREAMBLE.to_string(),
                config::DEFAULT_PROMPT_CONSTRAINTS.to_string(),
            ),
        };
        let rendered = prompt::build_prompt(&target, &namespace, &findings, &preamble, &constraints);
        println!();
        prompt::run_llm_command(&cmd, &rendered)?;
    }

    Ok(())
}

fn resolve_llm_command(cfg_llm: Option<&config::LlmConfig>) -> Result<Option<String>> {
    if let Some(llm) = cfg_llm {
        return llm.render_command();
    }
    Ok(None)
}

async fn build_client(context: Option<&str>) -> Result<Client> {
    let config = match context {
        Some(ctx) => {
            let kubeconfig = Kubeconfig::read().context("failed to read kubeconfig")?;
            let opts = KubeConfigOptions {
                context: Some(ctx.to_string()),
                ..Default::default()
            };
            Config::from_custom_kubeconfig(kubeconfig, &opts)
                .await
                .with_context(|| format!("failed to load kubeconfig context '{ctx}'"))?
        }
        None => Config::infer()
            .await
            .context("failed to infer Kubernetes client config")?,
    };

    Client::try_from(config).context("failed to initialize Kubernetes client")
}

fn is_completion_invocation(args: &[String]) -> bool {
    if let Some(arg0) = args.first() {
        let path = std::path::Path::new(arg0);
        if let Some(file_name) = path.file_name().and_then(|s| s.to_str()) {
            let lower = file_name.to_ascii_lowercase();
            if lower == "kubectl_complete-ddx" || lower == "kubectl_complete-ddx.exe" {
                return true;
            }
        }
    }
    if args.iter().skip(1).any(|a| a == "__complete") {
        return true;
    }
    false
}

fn extract_completion_args(args: &[String]) -> Vec<String> {
    if let Some(pos) = args.iter().position(|a| a == "__complete") {
        return args[pos + 1..].to_vec();
    }
    if args.len() > 1 {
        return args[1..].to_vec();
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_llm_command_respects_config() {
        let disabled_cfg = config::LlmConfig {
            enabled: Some(false),
            command: Some("claude -p".to_string()),
            model: None,
            effort: None,
            ..Default::default()
        };
        assert_eq!(resolve_llm_command(Some(&disabled_cfg)).unwrap(), None);

        let enabled_cfg = config::LlmConfig {
            enabled: Some(true),
            command: Some("claude -p --model {model}".to_string()),
            model: Some("claude-sonnet-4-5".to_string()),
            effort: None,
            ..Default::default()
        };
        assert_eq!(
            resolve_llm_command(Some(&enabled_cfg)).unwrap(),
            Some("claude -p --model claude-sonnet-4-5".to_string())
        );

        assert_eq!(resolve_llm_command(None).unwrap(), None);
    }
}
