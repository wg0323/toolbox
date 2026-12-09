use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::idesync::GiteeConfig;
use crate::runtime::layout;

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppConfig {
    pub jdk_mode: Option<String>,
    pub node_mode: Option<String>,
    pub jdk_source: String,
    pub node_source: String,
    pub gitee: Option<GiteeConfig>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            jdk_mode: None,
            node_mode: None,
            jdk_source: "adoptium".into(),
            node_source: "official".into(),
            gitee: None,
        }
    }
}

fn config_path() -> Option<PathBuf> {
    layout::app_config_dir().map(|dir| dir.join("config.json"))
}

pub fn load() -> AppConfig {
    config_path()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

pub fn save(config: &AppConfig) -> Result<(), String> {
    let path = config_path().ok_or("无法定位配置目录")?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("创建配置目录失败：{e}"))?;
    }
    let text = serde_json::to_string_pretty(config).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| format!("写入配置失败：{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_stable() {
        let config = AppConfig::default();
        assert_eq!(config.jdk_source, "adoptium");
        assert_eq!(config.node_source, "official");
        assert!(config.jdk_mode.is_none());
        assert!(config.gitee.is_none());
    }

    #[test]
    fn missing_fields_fall_back_to_defaults() {
        let config: AppConfig = serde_json::from_str("{\"nodeSource\":\"npmmirror\"}").unwrap();
        assert_eq!(config.node_source, "npmmirror");
        assert_eq!(config.jdk_source, "adoptium");
    }
}
