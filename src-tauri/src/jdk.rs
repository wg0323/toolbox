use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use tauri::{AppHandle, Manager};

use crate::cli;
use crate::model::{EnvStatus, RemoteVersion, VersionItem, VersionPage};
use crate::runtime::layout::{self, Mode, Tool};
use crate::runtime::{config, download, env, link};
use crate::tasks::{self, Tasks};

const API: &str = "https://api.adoptium.net";
const TUNA_BASE: &str = "https://mirrors.tuna.tsinghua.edu.cn/Adoptium";

#[derive(Deserialize)]
struct AvailableReleases {
    available_releases: Vec<u32>,
    #[serde(default)]
    available_lts_releases: Vec<u32>,
}

#[derive(Deserialize)]
struct Release {
    version_data: VersionData,
    binaries: Vec<Binary>,
}

#[derive(Deserialize)]
struct VersionData {
    openjdk_version: String,
}

/// Adoptium 的 semver 在补丁版本上会拼出 `21.0.13+100000002.0.LTS` 这类怪值，
/// openjdk_version（如 `21.0.13.1+2-LTS`）才是可读版本；去掉 LTS 后缀作为展示与目录名。
fn canonical_version(release: &Release) -> String {
    release
        .version_data
        .openjdk_version
        .strip_suffix("-LTS")
        .unwrap_or(&release.version_data.openjdk_version)
        .to_string()
}

fn feature_of(version: &str) -> Option<u32> {
    if version.starts_with("1.8") {
        return Some(8);
    }
    version
        .split('.')
        .next()
        .and_then(|value| value.parse().ok())
}

#[derive(Deserialize)]
struct Binary {
    #[serde(default)]
    os: String,
    #[serde(default)]
    architecture: String,
    #[serde(default)]
    image_type: String,
    package: Package,
}

#[derive(Deserialize)]
struct Package {
    name: String,
    link: String,
    checksum: String,
}

fn feature_group(feature: u32, lts: bool) -> String {
    if lts {
        format!("{feature} · LTS")
    } else {
        feature.to_string()
    }
}

fn feature_releases_url(feature: u32, page_size: u32) -> String {
    format!(
        "{API}/v3/assets/feature_releases/{feature}/ga?architecture=x64&heap_size=normal&image_type=jdk&jvm_impl=hotspot&os=windows&page=0&page_size={page_size}&sort_order=DESC&vendor=eclipse"
    )
}

fn pick_package(release: &Release) -> Option<&Package> {
    release
        .binaries
        .iter()
        .find(|binary| {
            binary.os == "windows" && binary.architecture == "x64" && binary.image_type == "jdk"
        })
        .map(|binary| &binary.package)
}

fn download_url(package: &Package, feature: u32, source: &str) -> String {
    if source == "tuna" {
        format!("{TUNA_BASE}/{feature}/jdk/x64/windows/{}", package.name)
    } else {
        package.link.clone()
    }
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
        if name.is_empty()
            || !name
                .chars()
                .next()
                .map(|c| c.is_ascii_digit())
                .unwrap_or(false)
        {
            continue;
        }
        items.push(VersionItem {
            version: name,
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
        item.active = item.version == name;
    }
}

fn read_link_target(link: Option<&Path>) -> Option<String> {
    let link = link?;
    cli::read_link(&link.to_string_lossy())
        .map(|target| target.trim_start_matches(r"\\?\").to_string())
}

fn link_last_segment(target: &str) -> &str {
    target.rsplit(['\\', '/']).next().unwrap_or(target)
}

fn normalize(value: &str) -> String {
    value.trim().to_ascii_lowercase().trim_end_matches(['\\', '/']).to_string()
}

fn same_version(left: &str, right: &str) -> bool {
    let a = normalize(left);
    let b = normalize(right);
    a == b || a.starts_with(&b) || b.starts_with(&a)
}

fn parse_java_version(text: &str) -> Option<String> {
    for line in text.lines() {
        if !line.to_ascii_lowercase().contains("version") {
            continue;
        }
        if let Some(start) = line.find('"') {
            if let Some(end) = line[start + 1..].find('"') {
                return Some(line[start + 1..start + 1 + end].to_string());
            }
        }
    }
    None
}

fn probe_java(link: Option<&Path>) -> Option<String> {
    let fallbacks: Vec<String> = link
        .map(|path| vec![path.join("bin").join("java.exe").to_string_lossy().to_string()])
        .unwrap_or_default();
    let java = env::find_tool_effective("java.exe", &fallbacks)?;
    let out = cli::run(&java, &["-version"], Duration::from_secs(10)).ok()?;
    let text = if out.stdout.trim().is_empty() {
        out.stderr
    } else {
        out.stdout
    };
    parse_java_version(&text)
}

fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0)
}

pub fn load_status() -> VersionPage {
    let resolved = layout::resolve(Tool::Jdk);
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
    let probe = probe_java(resolved.link.as_deref());

    match resolved.mode {
        Mode::None => {}
        Mode::BrokenJvms => warnings.push(
            "原接管的 jvms 已不存在，C:\\Program Files\\jdk 链接可能已失效。可初始化为 Toolbox 自管环境，或重新安装 jvms 后刷新。"
                .to_string(),
        ),
        _ => {
            if !versions.is_empty() {
                if active.is_none() {
                    warnings.push("未能识别当前版本：链接目标与版本目录不匹配".into());
                } else {
                    match (&probe, &link_target) {
                        (Some(probe), Some(target)) => {
                            let name = link_last_segment(target);
                            if !same_version(probe, name) {
                                warnings.push(format!(
                                    "PATH 中的 java（{probe}）不是链接目标 {name}，切换不会生效"
                                ));
                            }
                        }
                        (None, _) => {
                            warnings.push("执行 java -version 失败，PATH 中可能没有 java".into())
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
            tool_path: cli::jvms_path().map(|path| path.to_string_lossy().to_string()),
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
                env::init_steps(Tool::Jdk)
            } else {
                Vec::new()
            },
            legacy: if needs_init {
                env::legacy_issues(Tool::Jdk)
            } else {
                Vec::new()
            },
        },
        versions,
        error: None,
    }
}

#[tauri::command]
pub async fn jdk_status() -> Result<VersionPage, String> {
    tauri::async_runtime::spawn_blocking(load_status)
        .await
        .map_err(|error| format!("读取 JDK 状态失败：{error}"))
}

#[tauri::command]
pub async fn jdk_switch(version: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || switch_version(version))
        .await
        .map_err(|error| format!("切换 JDK 失败：{error}"))?
}

fn switch_version(version: String) -> Result<(), String> {
    let resolved = layout::resolve(Tool::Jdk);
    match resolved.mode {
        Mode::Managed => {}
        Mode::TakeoverJvms => crate::runtime::require_admin("切换 JDK 版本")?,
        Mode::None => return Err("JDK 环境未初始化，请先初始化环境".into()),
        _ => return Err("原接管的 jvms 已失效，请先初始化为 Toolbox 自管环境".into()),
    }
    let store = resolved.store.ok_or("无法定位 JDK 版本目录")?;
    let link_path = resolved.link.ok_or("无法定位 JDK 链接路径")?;
    let target = store.join(&version);
    if !target.is_dir() {
        return Err(format!("版本 {version} 未安装，请先安装"));
    }
    link::ensure_junction(&link_path, &target)
}

#[tauri::command]
pub async fn jdk_remote(all: bool) -> Result<Vec<RemoteVersion>, String> {
    tauri::async_runtime::spawn_blocking(move || fetch_remote(all))
        .await
        .map_err(|error| format!("加载 JDK 远程版本失败：{error}"))?
}

fn fetch_remote(all: bool) -> Result<Vec<RemoteVersion>, String> {
    let installed: Vec<String> = layout::resolve(Tool::Jdk)
        .store
        .as_deref()
        .map(|store| {
            list_versions(store)
                .into_iter()
                .map(|item| item.version)
                .collect()
        })
        .unwrap_or_default();

    let available: AvailableReleases =
        download::fetch_json(&format!("{API}/v3/info/available_releases"))?;
    let mut items = Vec::new();
    let mut last_error = None;
    for feature in available.available_releases.iter().rev() {
        let page_size = if all { 50 } else { 1 };
        match download::fetch_json::<Vec<Release>>(&feature_releases_url(*feature, page_size)) {
            Ok(releases) => {
                for release in releases {
                    if pick_package(&release).is_none() {
                        continue;
                    }
                    let version = canonical_version(&release);
                    let lts = available.available_lts_releases.contains(feature);
                    items.push(RemoteVersion {
                        installed: installed.contains(&version),
                        version,
                        group: Some(feature_group(*feature, lts)),
                    });
                }
            }
            Err(error) => last_error = Some(error),
        }
    }
    if items.is_empty() {
        return Err(last_error.unwrap_or_else(|| "未获取到可安装的 JDK 版本".into()));
    }
    Ok(items)
}

fn install_jdk(
    app: &AppHandle,
    task_id: &str,
    store: &PathBuf,
    version: &str,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let feature = feature_of(version).ok_or_else(|| format!("无法解析版本号：{version}"))?;
    tasks::emit_line(app, task_id, format!("解析 JDK {version} 下载地址…"));
    let releases: Vec<Release> = download::fetch_json(&feature_releases_url(feature, 50))?;
    let release = releases
        .iter()
        .find(|release| canonical_version(release) == version)
        .ok_or_else(|| format!("Adoptium 未提供版本 {version}"))?;
    let package = pick_package(release).ok_or("该版本没有 Windows x64 的 JDK 包")?;
    let source = config::load().jdk_source;
    let url = download_url(package, feature, &source);
    let expected = package
        .checksum
        .trim()
        .trim_start_matches("sha256:")
        .to_ascii_lowercase();
    if expected.len() != 64 {
        return Err("下载信息缺少有效的 sha256 校验值".into());
    }

    let downloads = layout::downloads_dir().ok_or("无法定位下载目录")?;
    let zip_path = downloads.join(format!("{task_id}.zip"));
    let actual = download::download(app, task_id, &url, &zip_path, cancel).map_err(|error| {
        if source == "tuna" {
            format!(
                "{error}。清华镜像只同步 LTS 版本线（8/11/17/21/25），非 LTS 版本请切换到 Adoptium 官方源（需能访问 GitHub），或手动下载 zip 后用「导入 JDK」"
            )
        } else {
            format!(
                "{error}。Adoptium 官方安装包托管在 GitHub Releases，需能访问 GitHub；LTS 版本可切换到清华镜像下载"
            )
        }
    })?;
    if actual != expected {
        let _ = std::fs::remove_file(&zip_path);
        return Err(format!("校验失败：期望 {expected}，实际 {actual}，已中止安装"));
    }

    tasks::emit_line(app, task_id, "校验通过，开始解压".into());
    let extract_dir = downloads.join(task_id);
    let root = download::extract_zip(&zip_path, &extract_dir)?;
    std::fs::create_dir_all(store).map_err(|e| format!("创建版本目录失败：{e}"))?;
    let target = store.join(version);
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
    tasks::emit_line(app, task_id, format!("已安装 JDK {version}"));
    Ok(())
}

#[tauri::command]
pub fn jdk_install(app: AppHandle, version: String) -> Result<String, String> {
    let resolved = layout::resolve(Tool::Jdk);
    match resolved.mode {
        Mode::Managed | Mode::TakeoverJvms => {}
        Mode::None => return Err("JDK 环境未初始化，请先在页面中初始化环境".into()),
        _ => return Err("原接管的 jvms 已失效，请先初始化为 Toolbox 自管环境".into()),
    }
    let store = resolved.store.ok_or("无法定位 JDK 版本目录")?;
    if std::fs::symlink_metadata(store.join(&version)).is_ok() {
        return Err(format!("{version} 已安装"));
    }
    let task_id = format!("jdk-install-{}-{version}", now_millis());
    let cancel = app.state::<Tasks>().register(&task_id);
    let app_handle = app.clone();
    let task = task_id.clone();
    let version_clone = version.clone();
    std::thread::spawn(move || {
        let result = install_jdk(&app_handle, &task, &store, &version_clone, &cancel);
        if let Some(tasks) = app_handle.try_state::<Tasks>() {
            tasks.finish(&task);
        }
        tasks::emit_finish(&app_handle, &task, result);
    });
    Ok(task_id)
}

#[tauri::command]
pub async fn jdk_remove(version: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || remove_version(version))
        .await
        .map_err(|error| format!("卸载 JDK 失败：{error}"))?
}

fn remove_version(version: String) -> Result<(), String> {
    let resolved = layout::resolve(Tool::Jdk);
    let store = resolved.store.ok_or("无法定位 JDK 版本目录")?;
    let target = store.join(&version);
    if !target.is_dir() {
        return Err(format!("版本 {version} 未安装"));
    }
    if let Some(link_target) = read_link_target(resolved.link.as_deref()) {
        if link_last_segment(&link_target) == version {
            return Err("当前正在使用的版本不能卸载，请先切换到其他版本".into());
        }
    }
    std::fs::remove_dir_all(&target).map_err(|e| format!("删除版本目录失败：{e}"))
}

#[tauri::command]
pub fn jdk_source() -> String {
    config::load().jdk_source
}

#[tauri::command]
pub fn jdk_source_set(source: String) -> Result<(), String> {
    if source != "adoptium" && source != "tuna" {
        return Err("未知的 JDK 下载源".into());
    }
    let mut config = config::load();
    config.jdk_source = source;
    config::save(&config)
}

fn pick_zip_file() -> Result<Option<String>, String> {
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::UI::Controls::Dialogs::{
        CommDlgExtendedError, GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR,
        OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };

    let mut buffer = [0u16; 1024];
    let filter: Vec<u16> = "JDK 压缩包 (*.zip)\0*.zip\0所有文件 (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let title: Vec<u16> = "选择 JDK 压缩包\0".encode_utf16().collect();
    let mut options = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(buffer.as_mut_ptr()),
        nMaxFile: buffer.len() as u32,
        lpstrTitle: PCWSTR(title.as_ptr()),
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };

    let selected = unsafe { GetOpenFileNameW(&mut options) };
    if !selected.as_bool() {
        let error = unsafe { CommDlgExtendedError() };
        return if error.0 == 0 {
            Ok(None)
        } else {
            Err(format!("打开文件对话框失败（错误码 {}）", error.0))
        };
    }
    let end = buffer.iter().position(|&unit| unit == 0).unwrap_or(0);
    if end == 0 {
        return Ok(None);
    }
    Ok(Some(String::from_utf16_lossy(&buffer[..end])))
}

#[tauri::command]
pub fn jdk_pick_zip() -> Result<Option<String>, String> {
    pick_zip_file()
}

fn import_jdk_zip(
    app: &AppHandle,
    task_id: &str,
    store: &PathBuf,
    zip_path: &Path,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let name = zip_path
        .file_name()
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_else(|| "JDK 压缩包".to_string());
    tasks::emit_line(app, task_id, format!("解压 {name}…"));
    let downloads = layout::downloads_dir().ok_or("无法定位临时目录")?;
    let extract_dir = downloads.join(task_id);
    let root = download::extract_zip(zip_path, &extract_dir)?;
    if cancel.load(Ordering::SeqCst) {
        let _ = std::fs::remove_dir_all(&extract_dir);
        return Err("任务已取消".into());
    }

    let java_exe = root.join("bin").join("java.exe");
    if !java_exe.is_file() {
        let _ = std::fs::remove_dir_all(&extract_dir);
        return Err("压缩包内未找到 bin\\java.exe，可能不是完整的 JDK 压缩包".into());
    }

    tasks::emit_line(app, task_id, "识别 JDK 版本…".into());
    let output = cli::run(&java_exe, &["-version"], Duration::from_secs(15))?;
    let text = if output.stdout.trim().is_empty() {
        output.stderr
    } else {
        output.stdout
    };
    let version = parse_java_version(&text)
        .ok_or("无法识别 JDK 版本（java -version 输出中未找到版本号）")?;
    if std::fs::symlink_metadata(store.join(&version)).is_ok() {
        let _ = std::fs::remove_dir_all(&extract_dir);
        return Err(format!("版本 {version} 已存在，无需重复导入"));
    }

    std::fs::create_dir_all(store).map_err(|e| format!("创建版本目录失败：{e}"))?;
    download::move_dir(&root, &store.join(&version))?;
    let _ = std::fs::remove_dir_all(&extract_dir);
    tasks::emit_line(app, task_id, format!("已导入 JDK {version}"));
    Ok(())
}

#[tauri::command]
pub fn jdk_import_zip(app: AppHandle, zip_path: String) -> Result<String, String> {
    let resolved = layout::resolve(Tool::Jdk);
    match resolved.mode {
        Mode::Managed | Mode::TakeoverJvms => {}
        Mode::None => return Err("JDK 环境未初始化，请先在页面中初始化环境".into()),
        _ => return Err("原接管的 jvms 已失效，请先初始化为 Toolbox 自管环境".into()),
    }
    let store = resolved.store.ok_or("无法定位 JDK 版本目录")?;
    let path = PathBuf::from(&zip_path);
    if !path.is_file() {
        return Err("所选文件不存在".into());
    }
    if !zip_path.to_ascii_lowercase().ends_with(".zip") {
        return Err("仅支持导入 .zip 压缩包".into());
    }

    let task_id = format!("jdk-import-{}", now_millis());
    let cancel = app.state::<Tasks>().register(&task_id);
    let app_handle = app.clone();
    let task = task_id.clone();
    std::thread::spawn(move || {
        let result = import_jdk_zip(&app_handle, &task, &store, &path, &cancel);
        if let Some(tasks) = app_handle.try_state::<Tasks>() {
            tasks.finish(&task);
        }
        tasks::emit_finish(&app_handle, &task, result);
    });
    Ok(task_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_release_and_picks_windows_package() {
        // 真实 Adoptium v3 结构：os / architecture / image_type 在 binary 层，package 里没有这些字段。
        let text = r#"[{
            "version_data": {"openjdk_version": "21.0.5+11"},
            "binaries": [
                {"os":"linux","architecture":"x64","image_type":"jdk","package":{"name":"OpenJDK21U-jdk_x64_linux_hotspot_21.0.5_11.tar.gz","link":"https://example.com/linux","checksum":"abc"}},
                {"os":"windows","architecture":"x64","image_type":"jdk","package":{"name":"OpenJDK21U-jdk_x64_windows_hotspot_21.0.5_11.zip","link":"https://example.com/win","checksum":"def"}},
                {"package":{"name":"unknown.zip","link":"https://example.com/unknown","checksum":"ghi"}}
            ]
        }]"#;
        let releases: Vec<Release> = serde_json::from_str(text).unwrap();
        let package = pick_package(&releases[0]).unwrap();
        assert_eq!(package.name, "OpenJDK21U-jdk_x64_windows_hotspot_21.0.5_11.zip");
        assert_eq!(canonical_version(&releases[0]), "21.0.5+11");
    }

    #[test]
    fn normalizes_adoptium_patch_versions() {
        // 21 的补丁版本的 semver 是 21.0.13+100000002.0.LTS，openjdk_version 才是真实版本。
        let text = r#"[{
            "version_data": {"openjdk_version": "21.0.13.1+2-LTS"},
            "binaries": []
        }]"#;
        let releases: Vec<Release> = serde_json::from_str(text).unwrap();
        assert_eq!(canonical_version(&releases[0]), "21.0.13.1+2");
    }

    #[test]
    fn maps_jdk8_to_feature_8() {
        assert_eq!(feature_of("1.8.0_514-b01"), Some(8));
        assert_eq!(feature_of("17.0.21.1+2"), Some(17));
        assert_eq!(feature_of("jdk8u514-b01"), None);
    }

    #[test]
    fn builds_mirror_url_from_package_name() {
        let package = Package {
            name: "OpenJDK21U-jdk_x64_windows_hotspot_21.0.5_11.zip".into(),
            link: "https://github.com/adoptium/example".into(),
            checksum: "abc".into(),
        };
        let url = download_url(&package, 21, "tuna");
        assert!(url.starts_with("https://mirrors.tuna.tsinghua.edu.cn/Adoptium/21/jdk/x64/windows/"));
        assert!(url.ends_with(&package.name));
        assert_eq!(download_url(&package, 21, "adoptium"), package.link);
    }

    #[test]
    fn parses_java_version_line() {
        let text = "java version \"1.8.0_431\"\nJava(TM) SE Runtime Environment";
        assert_eq!(parse_java_version(text).as_deref(), Some("1.8.0_431"));
        assert!(same_version("21.0.5+11", "21.0.5+11"));
        assert!(same_version("21.0.5+11", "21.0.5+11/"));
        assert!(!same_version("17.0.11", "21.0.4"));
    }

    #[test]
    fn marks_lts_feature_groups() {
        assert_eq!(feature_group(21, true), "21 · LTS");
        assert_eq!(feature_group(24, false), "24");
    }

    #[test]
    fn lts_list_defaults_to_empty() {
        let info: AvailableReleases = serde_json::from_str(r#"{"available_releases":[21]}"#).unwrap();
        assert!(info.available_lts_releases.is_empty());
        let info: AvailableReleases =
            serde_json::from_str(r#"{"available_releases":[21],"available_lts_releases":[21]}"#)
                .unwrap();
        assert_eq!(info.available_lts_releases, vec![21]);
    }

    #[test]
    fn sorts_versions_descending() {
        assert_eq!(compare_versions("21.0.5+11", "11.0.25+9"), std::cmp::Ordering::Greater);
        assert_eq!(compare_versions("1.8.0_431", "21.0.4"), std::cmp::Ordering::Less);
    }
}
