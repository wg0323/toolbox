use std::collections::BTreeMap;

use serde_json::Value;

use super::model::{ExtEntry, ExtPair, IdeDiff, IdeProfile, Machine, Snapshot};

/// 上传合并：本地 ∪ 云端，三个维度均本地优先。
pub fn merge_upload(local: &IdeProfile, cloud: Option<&IdeProfile>) -> IdeProfile {
    let mut merged = local.clone();
    let Some(cloud) = cloud else {
        return merged;
    };

    for entry in &cloud.extensions {
        if !merged.extensions.iter().any(|item| item.id == entry.id) {
            merged.extensions.push(entry.clone());
        }
    }
    merged.extensions.sort_by(|a, b| a.id.cmp(&b.id));

    for (name, server) in &cloud.mcp_servers {
        merged
            .mcp_servers
            .entry(name.clone())
            .or_insert_with(|| server.clone());
    }
    for (key, value) in &cloud.settings {
        merged
            .settings
            .entry(key.clone())
            .or_insert_with(|| value.clone());
    }
    merged
}

/// 把本地快照并入云端快照：逐 IDE 合并，未采集的 IDE 保留云端原样。
pub fn merge_snapshots(
    cloud: &Snapshot,
    local_ides: BTreeMap<String, IdeProfile>,
    machine: Machine,
    updated_at: String,
) -> Snapshot {
    let mut merged = cloud.clone();
    for (ide, profile) in &local_ides {
        let cloud_profile = merged.ides.get(ide);
        let combined = merge_upload(profile, cloud_profile);
        merged.ides.insert(ide.clone(), combined);
    }
    merged.schema = super::model::SCHEMA_VERSION;
    merged.updated_at = updated_at;
    merged.updated_by = machine;
    merged
}

fn value_eq(a: &Value, b: &Value) -> bool {
    a == b
}

pub fn diff_profile(ide: &str, name: &str, local: &IdeProfile, cloud: &IdeProfile) -> IdeDiff {
    let mut diff = IdeDiff {
        ide: ide.to_string(),
        name: name.to_string(),
        ..Default::default()
    };

    for entry in &local.extensions {
        match cloud.extensions.iter().find(|item| item.id == entry.id) {
            None => diff.extensions_only_local.push(entry.clone()),
            Some(remote) if remote.version != entry.version => diff.extensions_version_diff.push(ExtPair {
                id: entry.id.clone(),
                local: entry.version.clone(),
                cloud: remote.version.clone(),
            }),
            Some(_) => {}
        }
    }
    for entry in &cloud.extensions {
        if !local.extensions.iter().any(|item| item.id == entry.id) {
            diff.extensions_only_cloud.push(entry.clone());
        }
    }

    for name in local.mcp_servers.keys() {
        match cloud.mcp_servers.get(name) {
            None => diff.mcp_only_local.push(name.clone()),
            Some(remote) if !value_eq(&local.mcp_servers[name], remote) => {
                diff.mcp_value_diff.push(name.clone())
            }
            Some(_) => {}
        }
    }
    for name in cloud.mcp_servers.keys() {
        if !local.mcp_servers.contains_key(name) {
            diff.mcp_only_cloud.push(name.clone());
        }
    }

    for key in local.settings.keys() {
        match cloud.settings.get(key) {
            None => diff.settings_only_local.push(key.clone()),
            Some(remote) if !value_eq(&local.settings[key], remote) => {
                diff.settings_value_diff.push(key.clone())
            }
            Some(_) => {}
        }
    }
    for key in cloud.settings.keys() {
        if !local.settings.contains_key(key) {
            diff.settings_only_cloud.push(key.clone());
        }
    }

    diff
}

pub fn find_extension<'a>(profile: &'a IdeProfile, id: &str) -> Option<&'a ExtEntry> {
    profile.extensions.iter().find(|item| item.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(
        extensions: &[(&str, &str)],
        mcp: &[(&str, Value)],
        settings: &[(&str, Value)],
    ) -> IdeProfile {
        let mut profile = IdeProfile::default();
        for (id, version) in extensions {
            profile.extensions.push(ExtEntry {
                id: id.to_string(),
                version: version.to_string(),
            });
        }
        for (name, value) in mcp {
            profile.mcp_servers.insert(name.to_string(), value.clone());
        }
        for (key, value) in settings {
            profile.settings.insert(key.to_string(), value.clone());
        }
        profile
    }

    #[test]
    fn merge_upload_keeps_local_priority_and_adds_cloud_only() {
        let local = profile(
            &[("a.ext", "1.0.0")],
            &[("redis", serde_json::json!({"local": true}))],
            &[("editor.fontSize", serde_json::json!(14))],
        );
        let cloud = profile(
            &[("a.ext", "0.9.0"), ("b.ext", "2.0.0")],
            &[
                ("redis", serde_json::json!({"cloud": true})),
                ("playwright", serde_json::json!({"command": "npx"})),
            ],
            &[
                ("editor.fontSize", serde_json::json!(16)),
                ("workbench.theme", serde_json::json!("dark")),
            ],
        );

        let merged = merge_upload(&local, Some(&cloud));
        assert_eq!(merged.extensions.len(), 2);
        assert_eq!(
            merged.extensions.iter().find(|e| e.id == "a.ext").unwrap().version,
            "1.0.0"
        );
        assert_eq!(merged.mcp_servers["redis"], serde_json::json!({"local": true}));
        assert!(merged.mcp_servers.contains_key("playwright"));
        assert_eq!(merged.settings["editor.fontSize"], serde_json::json!(14));
        assert_eq!(merged.settings["workbench.theme"], serde_json::json!("dark"));
    }

    #[test]
    fn diff_reports_three_groups() {
        let local = profile(
            &[("only.local", "1.0.0"), ("same.ext", "1.0.0"), ("ver.ext", "2.0.0")],
            &[("redis", serde_json::json!(1)), ("figma", serde_json::json!("local"))],
            &[("k.local", serde_json::json!(1)), ("k.same", serde_json::json!(true))],
        );
        let cloud = profile(
            &[("only.cloud", "1.0.0"), ("same.ext", "1.0.0"), ("ver.ext", "1.1.0")],
            &[("redis", serde_json::json!(1)), ("figma", serde_json::json!("cloud")), ("pw", serde_json::json!(2))],
            &[("k.cloud", serde_json::json!(2)), ("k.same", serde_json::json!(true))],
        );

        let diff = diff_profile("vscode", "VSCode", &local, &cloud);
        assert_eq!(diff.extensions_only_local.len(), 1);
        assert_eq!(diff.extensions_only_local[0].id, "only.local");
        assert_eq!(diff.extensions_only_cloud.len(), 1);
        assert_eq!(diff.extensions_only_cloud[0].id, "only.cloud");
        assert_eq!(diff.extensions_version_diff.len(), 1);
        assert_eq!(diff.extensions_version_diff[0].id, "ver.ext");
        assert_eq!(diff.mcp_value_diff, vec!["figma".to_string()]);
        assert_eq!(diff.mcp_only_cloud, vec!["pw".to_string()]);
        assert_eq!(diff.settings_only_local, vec!["k.local".to_string()]);
        assert_eq!(diff.settings_only_cloud, vec!["k.cloud".to_string()]);
        assert!(diff.settings_value_diff.is_empty());
        assert!(!diff.is_empty());
    }

    #[test]
    fn merge_snapshots_keeps_unrelated_ides() {
        let mut cloud = Snapshot::default();
        cloud.ides.insert(
            "cursor".into(),
            profile(&[("keep.ext", "1.0.0")], &[], &[]),
        );
        let mut local = BTreeMap::new();
        local.insert(
            "vscode".to_string(),
            profile(&[("new.ext", "1.0.0")], &[], &[]),
        );
        let merged = merge_snapshots(
            &cloud,
            local,
            Machine {
                machine: "PC-A".into(),
                user: "tester".into(),
            },
            "2026-12-09T12:00:00+08:00".into(),
        );
        assert!(merged.ides.contains_key("cursor"));
        assert_eq!(merged.ides["cursor"].extensions[0].id, "keep.ext");
        assert_eq!(merged.ides["vscode"].extensions[0].id, "new.ext");
        assert_eq!(merged.updated_by.machine, "PC-A");
    }
}
