use anyhow::{Context, Result, bail};
use serde::Deserialize;
use std::path::{Path, PathBuf};

pub const DEFAULT_PROMPT_PREAMBLE: &str =
    "You are helping debug an unhealthy Kubernetes workload.";

pub const DEFAULT_PROMPT_CONSTRAINTS: &str =
    "Be concise: state the root cause in 2–3 sentences and list only the concrete next steps. Be mindful to avoid complicated words, concepts, or low-level jargon.";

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
    /// Optional customizations for the generated prompt (`[llm.prompt]`).
    pub prompt: Option<PromptConfig>,
}

#[derive(Debug, Default, Deserialize, PartialEq, Eq)]
pub struct PromptConfig {
    /// Path to a file containing custom Part 1 preamble text for the prompt.
    pub preamble_file: Option<PathBuf>,
    /// Path to a file containing custom Part 4 constraints text for the prompt.
    pub constraints_file: Option<PathBuf>,
}

impl PromptConfig {
    pub fn preamble(&self) -> Result<String> {
        if let Some(path) = &self.preamble_file {
            let content = std::fs::read_to_string(path)
                .with_context(|| format!("failed to read preamble_file '{}'", path.display()))?;
            return Ok(content.trim().to_string());
        }
        Ok(DEFAULT_PROMPT_PREAMBLE.to_string())
    }

    pub fn constraints(&self) -> Result<String> {
        if let Some(path) = &self.constraints_file {
            let content = std::fs::read_to_string(path)
                .with_context(|| format!("failed to read constraints_file '{}'", path.display()))?;
            return Ok(content.trim().to_string());
        }
        Ok(DEFAULT_PROMPT_CONSTRAINTS.to_string())
    }
}

impl LlmConfig {
    pub fn preamble(&self) -> Result<String> {
        if let Some(prompt) = &self.prompt {
            prompt.preamble()
        } else {
            Ok(DEFAULT_PROMPT_PREAMBLE.to_string())
        }
    }

    pub fn constraints(&self) -> Result<String> {
        if let Some(prompt) = &self.prompt {
            prompt.constraints()
        } else {
            Ok(DEFAULT_PROMPT_CONSTRAINTS.to_string())
        }
    }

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

pub(crate) fn resolve_default_config_path(
    xdg: Option<&str>,
    home: Option<&str>,
    appdata: Option<&str>,
) -> Option<PathBuf> {
    if let Some(xdg) = xdg.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(PathBuf::from(xdg).join("kubectl-ddx").join("config.toml"));
    }
    if let Some(home) = home.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(
            PathBuf::from(home)
                .join(".config")
                .join("kubectl-ddx")
                .join("config.toml"),
        );
    }
    if let Some(appdata) = appdata.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(
            PathBuf::from(appdata)
                .join("kubectl-ddx")
                .join("config.toml"),
        );
    }
    None
}

pub fn default_config_path() -> Option<PathBuf> {
    let xdg = std::env::var("XDG_CONFIG_HOME").ok();
    let home = std::env::var("HOME").ok();
    let appdata = std::env::var("APPDATA").ok();
    resolve_default_config_path(xdg.as_deref(), home.as_deref(), appdata.as_deref())
}

pub fn load_config(explicit_path: Option<&Path>) -> Result<Config> {
    if let Some(path) = explicit_path {
        return read_toml(path);
    }
    if let Ok(env_path) = std::env::var("KDDX_CONFIG")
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

    #[test]
    fn resolves_config_path_across_xdg_home_and_appdata() {
        assert_eq!(
            resolve_default_config_path(Some("/xdg"), Some("/home/u"), Some("C:\\AppData")),
            Some(PathBuf::from("/xdg/kubectl-ddx/config.toml"))
        );
        assert_eq!(
            resolve_default_config_path(Some("  "), Some("/home/u"), Some("C:\\AppData")),
            Some(PathBuf::from("/home/u/.config/kubectl-ddx/config.toml"))
        );
        assert_eq!(
            resolve_default_config_path(Some(""), Some(" "), Some("/appdata")),
            Some(PathBuf::from("/appdata").join("kubectl-ddx").join("config.toml"))
        );
        assert_eq!(resolve_default_config_path(None, None, Some("")), None);
    }

    #[test]
    fn custom_preamble_and_constraints_file_loading() {
        let temp_dir = std::env::temp_dir().join(format!("kddx-test-{}", std::process::id()));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let preamble_path = temp_dir.join("preamble.txt");
        let constraints_path = temp_dir.join("constraints.txt");

        std::fs::write(&preamble_path, "Custom Preamble From File\n").unwrap();
        std::fs::write(&constraints_path, "Custom Constraints From File\n").unwrap();

        let cfg: Config = toml::from_str(&format!(
            r#"
            [llm]
            enabled = true

            [llm.prompt]
            preamble_file = "{}"
            constraints_file = "{}"
            "#,
            preamble_path.display(),
            constraints_path.display()
        ))
        .unwrap();

        let llm = cfg.llm.unwrap();
        assert_eq!(llm.preamble().unwrap(), "Custom Preamble From File");
        assert_eq!(llm.constraints().unwrap(), "Custom Constraints From File");

        let default_llm = LlmConfig::default();
        assert_eq!(default_llm.preamble().unwrap(), DEFAULT_PROMPT_PREAMBLE);
        assert_eq!(default_llm.constraints().unwrap(), DEFAULT_PROMPT_CONSTRAINTS);

        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}
