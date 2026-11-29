use anyhow::{Context, Result, bail};
use serde::Deserialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Default, Deserialize, PartialEq, Eq)]
pub struct Config {
    pub llm: Option<LlmConfig>,
}

#[derive(Debug, Default, Deserialize, PartialEq, Eq)]
pub struct LlmConfig {
    /// Set to false to disable automatic LLM handoff even when `command` is configured.
    pub enabled: Option<bool>,
    /// Harness command template, e.g. "agy -p --model {model} --effort {effort}".
    pub command: Option<String>,
    /// Model identifier substituted for `{model}`.
    pub model: Option<String>,
    /// Reasoning effort substituted for `{effort}`.
    pub effort: Option<String>,
}

impl LlmConfig {
    pub fn render_command(&self) -> Result<Option<String>> {
        if self.enabled == Some(false) {
            return Ok(None);
        }
        let Some(template) = self.command.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
            return Ok(None);
        };

        let mut rendered = template.to_string();
        if rendered.contains("{model}") {
            let model = self
                .model
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .context("config.llm.command references {model}, but config.llm.model is not set")?;
            rendered = rendered.replace("{model}", model);
        }
        if rendered.contains("{effort}") {
            let effort = self
                .effort
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .context(
                    "config.llm.command references {effort}, but config.llm.effort is not set",
                )?;
            rendered = rendered.replace("{effort}", effort);
        }
        Ok(Some(rendered))
    }
}

pub fn default_config_path() -> Option<PathBuf> {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
        && !xdg.trim().is_empty()
    {
        return Some(PathBuf::from(xdg).join("kubectl-why").join("config.toml"));
    }
    let home = std::env::var("HOME").ok()?;
    if home.trim().is_empty() {
        return None;
    }
    Some(
        PathBuf::from(home)
            .join(".config")
            .join("kubectl-why")
            .join("config.toml"),
    )
}

pub fn load_config(explicit_path: Option<&Path>) -> Result<Config> {
    if let Some(path) = explicit_path {
        return read_toml(path);
    }
    if let Ok(env_path) = std::env::var("KWHY_CONFIG")
        && !env_path.trim().is_empty()
    {
        return read_toml(Path::new(&env_path));
    }

    let Some(path) = default_config_path() else {
        return Ok(Config::default());
    };
    if !path.exists() {
        return Ok(Config::default());
    }
    read_toml(&path)
}

fn read_toml(path: &Path) -> Result<Config> {
    let contents = std::fs::read_to_string(path)
        .with_context(|| format!("failed to read config file '{}'", path.display()))?;
    let cfg: Config = toml::from_str(&contents)
        .with_context(|| format!("failed to parse TOML config '{}'", path.display()))?;
    if let Some(llm) = &cfg.llm
        && llm.enabled == Some(true)
        && llm.command.as_deref().map(str::trim).unwrap_or("").is_empty()
    {
        bail!(
            "config '{}' sets llm.enabled = true, but llm.command is empty",
            path.display()
        );
    }
    Ok(cfg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_llm_config_and_substitutes_variables() {
        let raw = r#"
            [llm]
            command = "agy -p --model {model} --effort {effort}"
            model = "gemini-3.8-flash-low"
            effort = "low"
        "#;
        let cfg: Config = toml::from_str(raw).unwrap();
        let rendered = cfg.llm.unwrap().render_command().unwrap();
        assert_eq!(
            rendered.as_deref(),
            Some("agy -p --model gemini-3.8-flash-low --effort low")
        );
    }

    #[test]
    fn respects_enabled_false_and_missing_vars() {
        let disabled: Config = toml::from_str(
            r#"
            [llm]
            enabled = false
            command = "agy -p --model {model}"
            "#,
        )
        .unwrap();
        assert_eq!(disabled.llm.unwrap().render_command().unwrap(), None);

        let missing_var: Config = toml::from_str(
            r#"
            [llm]
            command = "agy -p --model {model}"
            "#,
        )
        .unwrap();
        assert!(missing_var.llm.unwrap().render_command().is_err());
    }
}
