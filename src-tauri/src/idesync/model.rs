use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub const SCHEMA_VERSION: u32 = 1;

/// 单个扩展的最小身份：id（publisher.name）与版本。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtEntry {
    pub id: String,
    pub version: String,
}

/// 一个 IDE 的同步载荷，扩展/ MCP / 用户设置三个维度。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct IdeProfile {
    pub extensions: Vec<ExtEntry>,
    pub mcp_servers: BTreeMap<String, serde_json::Value>,
    pub settings: BTreeMap<String, serde_json::Value>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Machine {
    pub machine: String,
    pub user: String,
}

/// 云端快照文件（latest.json）的完整结构。
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Snapshot {
    pub schema: u32,
    pub updated_at: String,
    pub updated_by: Machine,
    pub ides: BTreeMap<String, IdeProfile>,
}

impl Default for Snapshot {
    fn default() -> Self {
        Self {
            schema: SCHEMA_VERSION,
            updated_at: String::new(),
            updated_by: Machine::default(),
            ides: BTreeMap::new(),
        }
    }
}

/// 本机单个 IDE 的检测结果（前端展示用）。
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IdeDetection {
    pub id: String,
    pub name: String,
    pub installed: bool,
    pub extensions_dir: Option<String>,
    pub mcp_file: Option<String>,
    pub settings_file: Option<String>,
    pub cli_path: Option<String>,
    pub extension_count: usize,
    pub mcp_count: usize,
    pub settings_count: usize,
    pub warnings: Vec<String>,
}

/// Gitee 云端连接参数，持久化在现有 config.json。
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GiteeConfig {
    pub owner: String,
    pub repo: String,
    pub branch: String,
    pub path: String,
    pub token: String,
}

impl Default for GiteeConfig {
    fn default() -> Self {
        Self {
            owner: String::new(),
            repo: String::new(),
            branch: "master".into(),
            path: "latest.json".into(),
            token: String::new(),
        }
    }
}

impl GiteeConfig {
    pub fn is_configured(&self) -> bool {
        !self.owner.trim().is_empty()
            && !self.repo.trim().is_empty()
            && !self.token.trim().is_empty()
    }
}

/// 云端快照的元信息摘要。
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudStatus {
    pub configured: bool,
    pub exists: bool,
    pub updated_at: Option<String>,
    pub updated_by: Option<String>,
    pub extension_count: usize,
    pub mcp_count: usize,
    pub settings_count: usize,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtPair {
    pub id: String,
    pub local: String,
    pub cloud: String,
}

/// 单个 IDE 的双向差异报告。
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IdeDiff {
    pub ide: String,
    pub name: String,
    pub error: Option<String>,
    pub extensions_only_local: Vec<ExtEntry>,
    pub extensions_only_cloud: Vec<ExtEntry>,
    pub extensions_version_diff: Vec<ExtPair>,
    pub mcp_only_local: Vec<String>,
    pub mcp_only_cloud: Vec<String>,
    pub mcp_value_diff: Vec<String>,
    pub settings_only_local: Vec<String>,
    pub settings_only_cloud: Vec<String>,
    pub settings_value_diff: Vec<String>,
}

impl IdeDiff {
    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.extensions_only_local.is_empty()
            && self.extensions_only_cloud.is_empty()
            && self.extensions_version_diff.is_empty()
            && self.mcp_only_local.is_empty()
            && self.mcp_only_cloud.is_empty()
            && self.mcp_value_diff.is_empty()
            && self.settings_only_local.is_empty()
            && self.settings_only_cloud.is_empty()
            && self.settings_value_diff.is_empty()
    }
}

/// 前端在差异清单中勾选后提交的单条动作。
/// kind：install-ext / uninstall-ext / write-mcp / delete-mcp / write-setting / delete-setting
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyAction {
    pub ide: String,
    pub kind: String,
    pub key: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_tolerates_missing_fields() {
        let snapshot: Snapshot = serde_json::from_str("{\"ides\":{\"vscode\":{}}}").unwrap();
        assert_eq!(snapshot.schema, SCHEMA_VERSION);
        assert!(snapshot.updated_at.is_empty());
        assert!(snapshot.ides["vscode"].extensions.is_empty());
    }

    #[test]
    fn snapshot_roundtrip_keeps_mcp_and_settings() {
        let mut profile = IdeProfile::default();
        profile.extensions.push(ExtEntry {
            id: "vue.volar".into(),
            version: "3.4.1".into(),
        });
        profile.mcp_servers.insert(
            "playwright".into(),
            serde_json::json!({"command": "npx", "args": ["@playwright/mcp"]}),
        );
        profile
            .settings
            .insert("editor.fontSize".into(), serde_json::json!(14));
        let mut snapshot = Snapshot::default();
        snapshot.ides.insert("vscode".into(), profile);

        let text = serde_json::to_string(&snapshot).unwrap();
        let back: Snapshot = serde_json::from_str(&text).unwrap();
        assert_eq!(back.ides["vscode"].extensions[0].id, "vue.volar");
        assert_eq!(back.ides["vscode"].mcp_servers.len(), 1);
        assert_eq!(
            back.ides["vscode"].settings["editor.fontSize"],
            serde_json::json!(14)
        );
    }

    #[test]
    fn gitee_config_defaults() {
        let config = GiteeConfig::default();
        assert_eq!(config.branch, "master");
        assert_eq!(config.path, "latest.json");
        assert!(!config.is_configured());
    }
}
