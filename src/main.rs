mod cli;
mod config;
mod diagnose;
mod failed_create;
mod prompt;

use anyhow::{Context, Result, bail};
use clap::Parser;
use cli::Cli;
use kube::config::{KubeConfigOptions, Kubeconfig};
use kube::{Client, Config};

fn main() -> Result<()> {
    let cli = Cli::parse();
    let target = cli.target()?;
    let cfg = config::load_config(cli.config.as_deref())?;

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("failed to start tokio runtime")?;

    rt.block_on(async move {
        let client = build_client(cli.context.as_deref()).await?;
        let namespace = cli
            .namespace
            .as_deref()
            .unwrap_or_else(|| client.default_namespace())
            .to_string();

        let findings = diagnose::run(client, &namespace, &target, cli.tail).await?;

        if cli.prompt {
            let rendered = prompt::build_prompt(&target, &namespace, &findings);
            print!("{rendered}");
            return Ok(());
        }

        diagnose::print_findings(&target, &namespace, &findings);

        if cli.no_llm {
            return Ok(());
        }

        if let Some(cmd) = resolve_llm_command(cli.ask.as_deref(), cfg.llm.as_ref())? {
            let rendered = prompt::build_prompt(&target, &namespace, &findings);
            println!();
            prompt::run_llm_command(&cmd, &rendered)?;
        }

        Ok(())
    })
}

fn resolve_llm_command(
    ask_flag: Option<&str>,
    cfg_llm: Option<&config::LlmConfig>,
) -> Result<Option<String>> {
    let env_cmd = std::env::var("KDDX_LLM_CMD").ok();
    resolve_llm_command_with_env(ask_flag, env_cmd.as_deref(), cfg_llm)
}

fn resolve_llm_command_with_env(
    ask_flag: Option<&str>,
    env_cmd: Option<&str>,
    cfg_llm: Option<&config::LlmConfig>,
) -> Result<Option<String>> {
    if let Some(flag_val) = ask_flag {
        if !flag_val.trim().is_empty() {
            return Ok(Some(flag_val.to_string()));
        }
        if let Some(val) = env_cmd
            && !val.trim().is_empty()
        {
            return Ok(Some(val.to_string()));
        }
        if let Some(llm) = cfg_llm
            && let Some(cmd) = llm.render_command()?
        {
            return Ok(Some(cmd));
        }
        bail!(
            "--ask requires a command (e.g. --ask \"agy -p\"), KDDX_LLM_CMD, or [llm] in config.toml"
        );
    }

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_llm_command_mentions_kddx_llm_cmd_on_empty_ask() {
        let err = resolve_llm_command_with_env(Some(""), None, None)
            .unwrap_err()
            .to_string();
        assert!(err.contains("KDDX_LLM_CMD"));
        assert!(!err.contains("KWHY_"));
        assert_eq!(
            resolve_llm_command_with_env(Some(""), Some("claude -p"), None).unwrap(),
            Some("claude -p".to_string())
        );
    }
}
