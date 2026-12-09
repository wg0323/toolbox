use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

use super::detect::IdeSpec;
use super::model::{ExtEntry, IdeDetection, IdeProfile};

fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn read_json_loose(file: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(file).ok()?;
    if text.trim().is_empty() {
        return None;
    }
    serde_json::from_str(&strip_jsonc(&text)).ok()
}

fn read_json(file: &Path) -> Result<Option<Value>, String> {
    let text = std::fs::read_to_string(file)
        .map_err(|e| format!("读取 {} 失败：{e}", file.display()))?;
    if text.trim().is_empty() {
        return Ok(None);
    }
    serde_json::from_str(&strip_jsonc(&text))
        .map(Some)
        .map_err(|e| format!("解析 {} 失败（请检查 JSON 是否有效）：{e}", file.display()))
}

/// VSCode 系的 settings.json / mcp.json 允许注释与尾逗号（JSONC），
/// serde_json 无法直接解析；去掉注释并移除尾逗号后再解析。
pub fn strip_jsonc(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut in_string = false;
    let mut escaped = false;
    while let Some(ch) = chars.next() {
        if in_string {
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => {
                in_string = true;
                out.push(ch);
            }
            '/' => match chars.peek() {
                Some('/') => {
                    for next in chars.by_ref() {
                        if next == '\n' {
                            out.push('\n');
                            break;
                        }
                    }
                }
                Some('*') => {
                    chars.next();
                    let mut prev = '\0';
                    for next in chars.by_ref() {
                        if prev == '*' && next == '/' {
                            break;
                        }
                        prev = next;
                    }
                }
                _ => out.push(ch),
            },
            _ => out.push(ch),
        }
    }
    remove_trailing_commas(&out)
}

fn remove_trailing_commas(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut in_string = false;
    let mut escaped = false;
    let mut index = 0;
    while index < chars.len() {
        let ch = chars[index];
        if in_string {
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            index += 1;
            continue;
        }
        if ch == '"' {
            in_string = true;
            out.push(ch);
            index += 1;
            continue;
        }
        if ch == ',' {
            let mut look = index + 1;
            while look < chars.len() && chars[look].is_whitespace() {
                look += 1;
            }
            if look < chars.len() && (chars[look] == '}' || chars[look] == ']') {
                index += 1;
                continue;
            }
        }
        out.push(ch);
        index += 1;
    }
    out
}

fn object_entries(value: Option<&Value>, key: &str) -> BTreeMap<String, Value> {
    let mut map = BTreeMap::new();
    if let Some(object) = value
        .and_then(|v| v.get(key))
        .and_then(|v| v.as_object())
    {
        for (name, server) in object {
            map.insert(name.clone(), server.clone());
        }
    }
    map
}

pub fn read_extensions(dir: &Path) -> Result<Vec<ExtEntry>, String> {
    let file = dir.join("extensions.json");
    if !file.is_file() {
        return Ok(Vec::new());
    }
    let Some(value) = read_json(&file)? else {
        return Ok(Vec::new());
    };
    let mut list = Vec::new();
    for item in value.as_array().into_iter().flatten() {
        let id = item
            .pointer("/identifier/id")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .trim();
        let version = item
            .get("version")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .trim();
        if !id.is_empty() && !version.is_empty() {
            list.push(ExtEntry {
                id: id.to_string(),
                version: version.to_string(),
            });
        }
    }
    list.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(list)
}

pub fn read_mcp(file: &Path, mcp_key: &str) -> Result<BTreeMap<String, Value>, String> {
    if !file.is_file() {
        return Ok(BTreeMap::new());
    }
    let value = read_json(file)?;
    Ok(object_entries(value.as_ref(), mcp_key))
}

pub fn read_settings(file: &Path) -> Result<BTreeMap<String, Value>, String> {
    if !file.is_file() {
        return Ok(BTreeMap::new());
    }
    let Some(value) = read_json(file)? else {
        return Ok(BTreeMap::new());
    };
    let mut map: BTreeMap<String, Value> = BTreeMap::new();
    if let Some(object) = value.as_object() {
        for (key, item) in object {
            // VSCode 的 `mcp` 段是 MCP 的第二来源，单独并入 mcpServers，不进入设置快照。
            if key == "mcp" {
                continue;
            }
            map.insert(key.clone(), item.clone());
        }
    }
    Ok(map)
}

pub fn count_extensions(dir: &Path) -> usize {
    read_extensions(dir).map(|list| list.len()).unwrap_or(0)
}

pub fn count_mcp(file: &Path, mcp_key: &str) -> usize {
    let mut map = read_mcp(file, mcp_key).unwrap_or_default();
    if mcp_key == "servers" {
        if let Some(settings) = file
            .parent()
            .map(|dir| dir.join("settings.json"))
            .filter(|path| path.is_file())
        {
            if let Some(value) = read_json_loose(&settings) {
                for (name, server) in object_entries(value.get("mcp"), "servers") {
                    map.entry(name).or_insert(server);
                }
            }
        }
    }
    map.len()
}

pub fn count_settings(file: &Path) -> usize {
    read_settings(file).map(|map| map.len()).unwrap_or(0)
}

/// 采集单个 IDE 的完整同步载荷。VSCode 的 settings.json `mcp.servers` 段并入 MCP 集合。
pub fn collect_profile(spec: &IdeSpec, detection: &IdeDetection) -> Result<IdeProfile, String> {
    let mut profile = IdeProfile::default();

    if let Some(dir) = detection.extensions_dir.as_deref() {
        profile.extensions = read_extensions(Path::new(dir))?;
    }

    if let Some(file) = detection.mcp_file.as_deref() {
        profile.mcp_servers = read_mcp(Path::new(file), spec.mcp_key)?;
    }

    if let Some(file) = detection.settings_file.as_deref() {
        let path = Path::new(file);
        profile.settings = read_settings(path)?;
        if spec.mcp_key == "servers" {
            if let Some(value) = read_json(path)? {
                for (name, server) in object_entries(value.get("mcp"), "servers") {
                    profile.mcp_servers.entry(name).or_insert(server);
                }
            }
        }
    }

    Ok(profile)
}

fn backup_file(file: &Path) -> Result<Option<PathBuf>, String> {
    if !file.is_file() {
        return Ok(None);
    }
    let backup = PathBuf::from(format!("{}.bak-{}", file.display(), now_millis()));
    std::fs::copy(file, &backup)
        .map_err(|e| format!("备份 {} 失败：{e}", file.display()))?;
    Ok(Some(backup))
}

fn atomic_write(file: &Path, text: &str) -> Result<(), String> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("创建目录失败：{e}"))?;
    }
    let tmp = file.with_extension("toolbox-tmp");
    std::fs::write(&tmp, text).map_err(|e| format!("写入临时文件失败：{e}"))?;
    std::fs::rename(&tmp, file).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("替换 {} 失败：{e}", file.display())
    })
}

/// 把服务器集合写回 MCP 配置文件，保留文件中的其他键（如 VSCode 的 inputs）。
pub fn write_mcp(
    file: &Path,
    mcp_key: &str,
    servers: &BTreeMap<String, Value>,
) -> Result<Option<PathBuf>, String> {
    let mut root = if file.is_file() {
        read_json(file)?.unwrap_or_else(|| Value::Object(Default::default()))
    } else {
        Value::Object(Default::default())
    };
    if !root.is_object() {
        root = Value::Object(Default::default());
    }
    let backup = backup_file(file)?;
    let servers_value =
        serde_json::to_value(servers).map_err(|e| format!("序列化 MCP 配置失败：{e}"))?;
    root[mcp_key] = servers_value;
    let text = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
    atomic_write(file, &text)?;
    Ok(backup)
}

/// 把设置更新（覆盖）与删除写回设置文件，未涉及的键原样保留。
pub fn write_settings(
    file: &Path,
    updates: &BTreeMap<String, Value>,
    deletes: &[String],
) -> Result<Option<PathBuf>, String> {
    let mut root = if file.is_file() {
        read_json(file)?.unwrap_or_else(|| Value::Object(Default::default()))
    } else {
        Value::Object(Default::default())
    };
    if !root.is_object() {
        root = Value::Object(Default::default());
    }
    let backup = backup_file(file)?;
    let object = root.as_object_mut().ok_or("设置文件结构异常")?;
    for (key, value) in updates {
        object.insert(key.clone(), value.clone());
    }
    for key in deletes {
        object.remove(key);
    }
    let text = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
    atomic_write(file, &text)?;
    Ok(backup)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("toolbox-idesync-{}-{}", tag, now_millis()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn reads_vscode_extensions_json() {
        let dir = temp_dir("ext");
        std::fs::write(
            dir.join("extensions.json"),
            r#"[{"identifier":{"id":"vue.volar"},"version":"3.4.1"},
                {"identifier":{"id":"dbaeumer.vscode-eslint"},"version":"3.0.34"},
                {"identifier":{}}]"#,
        )
        .unwrap();
        let list = read_extensions(&dir).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, "dbaeumer.vscode-eslint");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_mcp_file_reads_as_empty() {
        let dir = temp_dir("mcp-empty");
        let file = dir.join("mcp.json");
        std::fs::write(&file, "  ").unwrap();
        let map = read_mcp(&file, "mcpServers").unwrap();
        assert!(map.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reads_servers_key_for_vscode_layout() {
        let dir = temp_dir("mcp-vscode");
        let file = dir.join("mcp.json");
        std::fs::write(
            &file,
            r#"{"servers":{"playwright":{"command":"npx","args":["@playwright/mcp"]}}}"#,
        )
        .unwrap();
        let map = read_mcp(&file, "servers").unwrap();
        assert!(map.contains_key("playwright"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_mcp_preserves_other_keys_and_backs_up() {
        let dir = temp_dir("mcp-write");
        let file = dir.join("mcp.json");
        std::fs::write(
            &file,
            r#"{"inputs":[{"id":"token"}],"servers":{"old":{"command":"x"}}}"#,
        )
        .unwrap();
        let mut servers = BTreeMap::new();
        servers.insert("fresh".to_string(), serde_json::json!({"command":"npx"}));
        let backup = write_mcp(&file, "servers", &servers).unwrap();
        assert!(backup.unwrap().is_file());
        let value = read_json(&file).unwrap().unwrap();
        assert!(value.get("inputs").is_some());
        assert!(value.pointer("/servers/fresh").is_some());
        assert!(value.pointer("/servers/old").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_settings_applies_updates_and_deletes() {
        let dir = temp_dir("settings-write");
        let file = dir.join("settings.json");
        std::fs::write(&file, r#"{"editor.fontSize":14,"workbench.theme":"dark"}"#).unwrap();
        let mut updates = BTreeMap::new();
        updates.insert("editor.fontSize".to_string(), serde_json::json!(16));
        updates.insert("editor.formatOnSave".to_string(), serde_json::json!(true));
        write_settings(&file, &updates, &["workbench.theme".to_string()]).unwrap();
        let value = read_json(&file).unwrap().unwrap();
        assert_eq!(value["editor.fontSize"], serde_json::json!(16));
        assert_eq!(value["editor.formatOnSave"], serde_json::json!(true));
        assert!(value.get("workbench.theme").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn strips_jsonc_comments_and_trailing_commas() {
        let text = r#"{
  // 行注释
  "url": "https://example.com/a//b",
  /* 块注释 */
  "list": [1, 2,],
}"#;
        let value: Value = serde_json::from_str(&strip_jsonc(text)).unwrap();
        assert_eq!(value["url"], serde_json::json!("https://example.com/a//b"));
        assert_eq!(value["list"], serde_json::json!([1, 2]));
    }

    #[test]
    fn jsonc_keeps_string_content_with_slashes() {
        let text = r#"{"glob": "src/**/*.ts", "expr": "a/b\"c//d"}"#;
        let value: Value = serde_json::from_str(&strip_jsonc(text)).unwrap();
        assert_eq!(value["glob"], serde_json::json!("src/**/*.ts"));
    }

    #[test]
    fn settings_snapshot_skips_vscode_mcp_section() {
        let dir = temp_dir("settings-mcp");
        let file = dir.join("settings.json");
        std::fs::write(
            &file,
            r#"{"editor.fontSize":14,"mcp":{"servers":{"github":{"command":"x"}}}}"#,
        )
        .unwrap();
        let map = read_settings(&file).unwrap();
        assert!(map.contains_key("editor.fontSize"));
        assert!(!map.contains_key("mcp"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
