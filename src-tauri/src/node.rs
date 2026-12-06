use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use tauri::{AppHandle, Manager};

use crate::cli;
use crate::model::{EnvStatus, RemoteVersion, VersionItem, VersionPage};
use crate::runtime::layout::{self, Mode, Tool};
use crate::runtime::{config, download, env, link};
use crate::tasks::{self, Tasks};

const INDEX_OFFICIAL: &str = "https://nodejs.org/dist/index.json";
const INDEX_MIRROR: &str = "https://npmmirror.com/mirrors/node/index.json";
const BASE_OFFICIAL: &str = "https://nodejs.org/dist";
const BASE_MIRROR: &str = "https://npmmirror.com/mirrors/node";
const NPM_REGISTRY: &str = "https://registry.npmmirror.com";
const REMOTE_DEFAULT_LIMIT: usize = 40;

#[derive(Deserialize)]
struct IndexEntry {
    version: String,
    #[serde(default)]
    lts: serde_json::Value,
    #[serde(default)]
    files: Vec<String>,
}

fn index_url(source: &str) -> &'static str {
    if source == "npmmirror" {
        INDEX_MIRROR
    } else {
        INDEX_OFFICIAL
    }
}

fn base_url(source: &str) -> &'static str {
    if source == "npmmirror" {
        BASE_MIRROR
    } else {
        BASE_OFFICIAL
    }
}

fn version_dir(version: &str) -> String {
    format!("v{version}")
}

fn version_key(version: &str) -> Vec<u64> {
    version
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|part| part.parse().ok())
        .collect()
}

fn compare_versions(a: &str, b: &str) -> std::cmp::Ordering {
    version_key(a).cmp(&version_key(b))
}

fn list_versions(store: &Path) -> Vec<VersionItem> {
    let mut items = Vec::new();
    let Ok(entries) = std::fs::read_dir(store) else {
        return items;
    };
    for entry in entries.filter_map(|entry| entry.ok()) {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        let Some(version) = name.strip_prefix('v') else {
            continue;
        };
        if version.is_empty()
            || !version
                .chars()
                .next()
                .map(|c| c.is_ascii_digit())
                .unwrap_or(false)
        {
            continue;
        }
        items.push(VersionItem {
            version: version.to_string(),
            active: false,
            path: Some(path.to_string_lossy().to_string()),
        });
    }
    items.sort_by(|a, b| compare_versions(&b.version, &a.version));
    items
}

fn mark_active(items: &mut [VersionItem], link_target: Option<&str>) {
    let Some(target) = link_target else {
        return;
    };
    let name = target.rsplit(['\\', '/']).next().unwrap_or(target);
    for item in items.iter_mut() {
        item.active = version_dir(&item.version) == name;
    }
}

fn read_link_target(link: Option<&Path>) -> Option<String> {
    let link = link?;
    cli::read_link(&link.to_string_lossy())
        .map(|target| target.trim_start_matches(r"\\?\").to_string())
}

fn normalize(value: &str) -> String {
    value
        .trim()
        .to_ascii_lowercase()
        .trim_start_matches('v')
        .trim_end_matches(['\\', '/'])
        .to_string()
}

fn probe_node() -> Option<String> {
    let node = env::find_tool_effective("node.exe", &[])?;
    let out = cli::run(&node, &["-v"], Duration::from_secs(10)).ok()?;
    let text = out.stdout.trim().trim_start_matches('v').to_string();
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0)
}

fn parse_index(text: &str, installed: &[String]) -> Vec<RemoteVersion> {
    let Ok(entries) = serde_json::from_str::<Vec<IndexEntry>>(text) else {
        return Vec::new();
    };
    entries
        .into_iter()
        .filter(|entry| entry.files.iter().any(|file| file == "win-x64-zip"))
        .filter_map(|entry| {
            let version = entry.version.trim_start_matches('v').to_string();
            if version.is_empty() {
                return None;
            }
            let group = if entry.lts.is_string() { "LTS" } else { "Current" };
            Some(RemoteVersion {
                installed: installed.iter().any(|item| item == &version),
                version,
                group: Some(group.to_string()),
            })
        })
        .collect()
}

fn parse_shasums(text: &str, filename: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        if name == filename && hash.len() == 64 {
            Some(hash.to_ascii_lowercase())
        } else {
            None
        }
    })
}

pub fn load_status() -> VersionPage {
    let resolved = layout::resolve(Tool::Node);
    let mut warnings = Vec::new();
    let mut versions = resolved
        .store
        .as_deref()
        .map(list_versions)
        .unwrap_or_default();
    let link_path = resolved
        .link
        .as_ref()
        .map(|path| path.to_string_lossy().to_string());
    let link_target = read_link_target(resolved.link.as_deref());
    mark_active(&mut versions, link_target.as_deref());
    let active = versions
        .iter()
        .find(|item| item.active)
        .map(|item| item.version.clone());
    let probe = probe_node();

    match resolved.mode {
        Mode::None => {}
        Mode::BrokenNvm => warnings.push(
            "原接管的 nvm 已不存在，settings.txt 记录的链接可能已失效。可初始化为 Toolbox 自管环境，或重新安装 nvm 后刷新。"
                .to_string(),
        ),
        _ => {
            if !versions.is_empty() {
                if active.is_none() {
                    warnings.push("未能识别当前版本：链接目标与版本目录不匹配".into());
                } else {
                    match (&probe, &link_target) {
                        (Some(probe), Some(target)) => {
                            let name = target.rsplit(['\\', '/']).next().unwrap_or(target);
                            if normalize(probe) != normalize(name) {
                                warnings.push(format!(
                                    "PATH 中的 node（{probe}）不是链接目标 {name}，切换不会生效"
                                ));
                            }
                        }
                        (None, _) => {
                            warnings.push("执行 node -v 失败，PATH 中可能没有 node".into())
                        }
                        _ => {}
                    }
                }
            }
            if let (Some(path), None) = (resolved.link.as_deref(), &link_target) {
                if path.exists() {
                    warnings.push(format!("无法读取符号链接：{}", path.display()));
                }
            }
        }
    }

    let consistent = warnings.is_empty();
    let needs_init = resolved.mode == Mode::None;
    VersionPage {
        status: EnvStatus {
            tool_path: cli::nvm_path().map(|path| path.to_string_lossy().to_string()),
            current: active,
            link_path,
            link_target,
            probe,
            consistent,
            warnings,
            mode: resolved.mode.as_str().to_string(),
            store_dir: resolved
                .store
                .as_ref()
                .map(|path| path.to_string_lossy().to_string()),
            needs_init,
            init_steps: if needs_init {
                env::init_steps(Tool::Node)
            } else {
                Vec::new()
            },
            legacy: if needs_init {
                env::legacy_issues(Tool::Node)
            } else {
                Vec::new()
            },
        },
        versions,
        error: None,
    }
}

#[tauri::command]
pub async fn node_status() -> Result<VersionPage, String> {
    tauri::async_runtime::spawn_blocking(load_status)
        .await
        .map_err(|error| format!("读取 Node 状态失败：{error}"))
}

#[tauri::command]
pub async fn node_switch(app: AppHandle, version: String) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let target = switch_version(&version)?;
        start_pnpm_install(&app, &version, &target)
    })
    .await
    .map_err(|error| format!("切换 Node 失败：{error}"))?
}

fn switch_version(version: &str) -> Result<PathBuf, String> {
    let resolved = layout::resolve(Tool::Node);
    match resolved.mode {
        Mode::Managed => {}
        Mode::TakeoverNvm => crate::runtime::require_admin("切换 Node 版本")?,
        Mode::None => return Err("Node 环境未初始化，请先初始化环境".into()),
        _ => return Err("原接管的 nvm 已失效，请先初始化为 Toolbox 自管环境".into()),
    }
    let store = resolved.store.ok_or("无法定位 Node 版本目录")?;
    let link_path = resolved.link.ok_or("无法定位 Node 链接路径")?;
    let target = store.join(version_dir(version));
    if !target.is_dir() {
        return Err(format!("版本 {version} 未安装，请先安装"));
    }
    link::ensure_junction(&link_path, &target)?;
    Ok(target)
}

/// 按 pnpm 各版本的 engines 要求选择规格；None 表示 Node 过低（<12.17），不自动安装。
fn pnpm_spec(version: &str) -> Option<&'static str> {
    let key = version_key(version);
    let major = *key.first()?;
    let minor = key.get(1).copied().unwrap_or(0);
    if major > 18 || (major == 18 && minor >= 12) {
        Some("latest")
    } else if major > 16 || (major == 16 && minor >= 14) {
        Some("8")
    } else if major > 14 || (major == 14 && minor >= 19) {
        Some("7")
    } else if major >= 12 {
        Some("6")
    } else {
        None
    }
}

/// 切换成功后检查目标版本：已带 pnpm 或版本过低时返回 None，缺失则注册后台安装任务并返回任务 id。
fn start_pnpm_install(app: &AppHandle, version: &str, target: &Path) -> Result<Option<String>, String> {
    if target.join("pnpm.cmd").is_file() || pnpm_spec(version).is_none() {
        return Ok(None);
    }
    let task_id = format!("node-pnpm-{}-{version}", now_millis());
    let cancel = app.state::<Tasks>().register(&task_id);
    let app_handle = app.clone();
    let task = task_id.clone();
    let version_clone = version.to_string();
    let target = target.to_path_buf();
    std::thread::spawn(move || {
        let result = install_pnpm(&app_handle, &task, &version_clone, &target, &cancel);
        if let Some(tasks) = app_handle.try_state::<Tasks>() {
            tasks.finish(&task);
        }
        tasks::emit_finish(&app_handle, &task, result);
    });
    Ok(Some(task_id))
}

fn install_pnpm(
    app: &AppHandle,
    task_id: &str,
    version: &str,
    target: &Path,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let spec = pnpm_spec(version).ok_or_else(|| format!("Node {version} 版本过低，pnpm 已不支持"))?;
    let node_exe = target.join("node.exe");
    let npm_cli = target.join("node_modules").join("npm").join("bin").join("npm-cli.js");
    if !node_exe.is_file() || !npm_cli.is_file() {
        return Err(format!("版本 {version} 缺少 node.exe 或 npm，无法安装 pnpm"));
    }
    tasks::emit_line(
        app,
        task_id,
        format!("未检测到 pnpm，开始从 {NPM_REGISTRY} 安装 pnpm@{spec}"),
    );
    tasks::emit_line(
        app,
        task_id,
        "npm 正在后台下载安装，完成后显示完整日志".into(),
    );
    let npm_cli_path = npm_cli.to_string_lossy().to_string();
    let package = format!("pnpm@{spec}");
    let registry_arg = format!("--registry={NPM_REGISTRY}");
    let output = cli::run_with_cancel(
        &node_exe,
        &[
            npm_cli_path.as_str(),
            "install",
            "-g",
            package.as_str(),
            registry_arg.as_str(),
            "--no-fund",
            "--no-audit",
        ],
        Duration::from_secs(900),
        Some(cancel),
    )?;
    for line in output.stdout.lines().chain(output.stderr.lines()) {
        let line = line.trim_end();
        if !line.trim().is_empty() {
            tasks::emit_line(app, task_id, line.to_string());
        }
    }
    if !output.success {
        return Err(format!("npm 退出码 {}，pnpm 安装失败", output.code));
    }
    if !target.join("pnpm.cmd").is_file() {
        return Err("安装命令已结束，但未找到 pnpm.cmd，请检查任务日志".into());
    }
    tasks::emit_line(
        app,
        task_id,
        format!("pnpm@{spec} 已安装到 {}，切换后即可使用", target.display()),
    );
    Ok(())
}

#[tauri::command]
pub async fn node_remote(all: bool) -> Result<Vec<RemoteVersion>, String> {
    tauri::async_runtime::spawn_blocking(move || fetch_remote(all))
        .await
        .map_err(|error| format!("加载 Node 远程版本失败：{error}"))?
}

fn fetch_remote(all: bool) -> Result<Vec<RemoteVersion>, String> {
    let config = config::load();
    let text = download::fetch_text(index_url(&config.node_source))?;
    let installed: Vec<String> = layout::resolve(Tool::Node)
        .store
        .as_deref()
        .map(|store| {
            list_versions(store)
                .into_iter()
                .map(|item| item.version)
                .collect()
        })
        .unwrap_or_default();
    let mut items = parse_index(&text, &installed);
    if !all {
        items.truncate(REMOTE_DEFAULT_LIMIT);
    }
    Ok(items)
}

fn install_node(
    app: &AppHandle,
    task_id: &str,
    store: &PathBuf,
    version: &str,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let config = config::load();
    let index = download::fetch_text(index_url(&config.node_source))?;
    let entries: Vec<IndexEntry> =
        serde_json::from_str(&index).map_err(|e| format!("解析 Node 版本索引失败：{e}"))?;
    let entry = entries
        .iter()
        .find(|entry| entry.version.trim_start_matches('v') == version)
        .ok_or_else(|| format!("远程索引中不存在版本 {version}"))?;
    if !entry.files.iter().any(|file| file == "win-x64-zip") {
        return Err(format!("版本 {version} 没有 Windows x64 压缩包"));
    }

    let tag = format!("v{version}");
    let zip_name = format!("node-{tag}-win-x64.zip");
    let shasums = download::fetch_text(&format!(
        "{}/{tag}/SHASUMS256.txt",
        base_url(&config.node_source)
    ))?;
    let expected = parse_shasums(&shasums, &zip_name)
        .ok_or_else(|| format!("未找到 {zip_name} 的 sha256 校验值"))?;

    let downloads = layout::downloads_dir().ok_or("无法定位下载目录")?;
    let zip_path = downloads.join(format!("{task_id}.zip"));
    let url = format!("{}/{tag}/{zip_name}", base_url(&config.node_source));
    let actual = download::download(app, task_id, &url, &zip_path, cancel)?;
    if actual != expected {
        let _ = std::fs::remove_file(&zip_path);
        return Err(format!("校验失败：期望 {expected}，实际 {actual}，已中止安装"));
    }

    tasks::emit_line(app, task_id, "校验通过，开始解压".into());
    let extract_dir = downloads.join(task_id);
    let root = download::extract_zip(&zip_path, &extract_dir)?;
    std::fs::create_dir_all(store).map_err(|e| format!("创建版本目录失败：{e}"))?;
    let target = store.join(version_dir(version));
    if std::fs::symlink_metadata(&target).is_ok() {
        let _ = std::fs::remove_file(&zip_path);
        let _ = std::fs::remove_dir_all(&extract_dir);
        return Err(format!(
            "目标版本目录已存在：{}（如为之前失败的残留，请先删除后重试）",
            target.display()
        ));
    }
    let moved = download::move_dir(&root, &target);
    let _ = std::fs::remove_file(&zip_path);
    let _ = std::fs::remove_dir_all(&extract_dir);
    moved?;
    tasks::emit_line(app, task_id, format!("已安装 Node {version}"));
    Ok(())
}

#[tauri::command]
pub fn node_install(app: AppHandle, version: String) -> Result<String, String> {
    let resolved = layout::resolve(Tool::Node);
    match resolved.mode {
        Mode::Managed | Mode::TakeoverNvm => {}
        Mode::None => return Err("Node 环境未初始化，请先在页面中初始化环境".into()),
        _ => return Err("原接管的 nvm 已失效，请先初始化为 Toolbox 自管环境".into()),
    }
    let store = resolved.store.ok_or("无法定位 Node 版本目录")?;
    if std::fs::symlink_metadata(store.join(version_dir(&version))).is_ok() {
        return Err(format!("{version} 已安装"));
    }
    let task_id = format!("node-install-{}-{version}", now_millis());
    let cancel = app.state::<Tasks>().register(&task_id);
    let app_handle = app.clone();
    let task = task_id.clone();
    let version_clone = version.clone();
    std::thread::spawn(move || {
        let result = install_node(&app_handle, &task, &store, &version_clone, &cancel);
        if let Some(tasks) = app_handle.try_state::<Tasks>() {
            tasks.finish(&task);
        }
        tasks::emit_finish(&app_handle, &task, result);
    });
    Ok(task_id)
}

#[tauri::command]
pub async fn node_uninstall(version: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || uninstall_version(version))
        .await
        .map_err(|error| format!("卸载 Node 失败：{error}"))?
}

fn uninstall_version(version: String) -> Result<(), String> {
    let resolved = layout::resolve(Tool::Node);
    let store = resolved.store.ok_or("无法定位 Node 版本目录")?;
    let target = store.join(version_dir(&version));
    if !target.is_dir() {
        return Err(format!("版本 {version} 未安装"));
    }
    if let Some(link_target) = read_link_target(resolved.link.as_deref()) {
        let name = link_target
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or(&link_target);
        if name == version_dir(&version) {
            return Err("当前正在使用的版本不能卸载，请先切换到其他版本".into());
        }
    }
    std::fs::remove_dir_all(&target).map_err(|e| format!("删除版本目录失败：{e}"))
}

#[tauri::command]
pub fn node_mirror() -> String {
    config::load().node_source
}

#[tauri::command]
pub fn node_mirror_set(source: String) -> Result<(), String> {
    if source != "official" && source != "npmmirror" {
        return Err("未知的 Node 下载源".into());
    }
    let mut config = config::load();
    config.node_source = source;
    config::save(&config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_node_index() {
        let text = r#"[
            {"version":"v22.14.0","lts":false,"files":["linux-x64","win-x64-zip"]},
            {"version":"v20.18.0","lts":"Iron","files":["win-x64-zip","win-x86-zip"]},
            {"version":"v18.0.0","lts":false,"files":["win-x64-exe"]}
        ]"#;
        let installed = vec!["20.18.0".to_string()];
        let items = parse_index(text, &installed);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].version, "22.14.0");
        assert_eq!(items[0].group.as_deref(), Some("Current"));
        assert!(!items[0].installed);
        assert_eq!(items[1].group.as_deref(), Some("LTS"));
        assert!(items[1].installed);
    }

    #[test]
    fn parses_shasums_line() {
        let text = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef  node-v20.18.0-win-x64.zip\n";
        let hash = parse_shasums(text, "node-v20.18.0-win-x64.zip");
        assert!(hash.is_some());
        assert_eq!(hash.unwrap().len(), 64);
        assert!(parse_shasums(text, "node-v20.18.0-win-x86.zip").is_none());
    }

    #[test]
    fn maps_pnpm_spec_by_node_version() {
        assert_eq!(pnpm_spec("24.23.0"), Some("latest"));
        assert_eq!(pnpm_spec("18.12.0"), Some("latest"));
        assert_eq!(pnpm_spec("18.11.0"), Some("8"));
        assert_eq!(pnpm_spec("16.15.1"), Some("8"));
        assert_eq!(pnpm_spec("14.19.3"), Some("7"));
        assert_eq!(pnpm_spec("14.15.5"), Some("6"));
        assert_eq!(pnpm_spec("12.17.0"), Some("6"));
        assert_eq!(pnpm_spec("10.24.1"), None);
    }

    #[test]
    fn sorts_versions_descending() {
        assert_eq!(compare_versions("22.14.0", "20.18.0"), std::cmp::Ordering::Greater);
        assert_eq!(compare_versions("20.18.0", "20.19.5"), std::cmp::Ordering::Less);
    }
}
