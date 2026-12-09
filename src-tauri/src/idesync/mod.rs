mod collect;
mod detect;
mod gitee;
mod merge;
pub mod model;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;
use tauri::{AppHandle, Manager};

use crate::runtime::config;
use crate::tasks::{self, Tasks};

use gitee::GiteeClient;
pub use model::GiteeConfig;
use model::{
    ApplyAction, CloudStatus, IdeDetection, IdeDiff, IdeProfile, Machine, Snapshot,
};

const EXT_CLI_TIMEOUT: Duration = Duration::from_secs(180);

fn now_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

fn hostname() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_else(|_| "unknown".into())
}

fn username() -> String {
    std::env::var("USERNAME").unwrap_or_else(|_| "unknown".into())
}

/// 生成 UTC ISO8601 时间戳（无 chrono 依赖，前端可直接解析并本地化展示）。
fn iso8601_utc(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (hour, minute, second) = (rem / 3_600, (rem % 3_600) / 60, rem % 60);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

fn now_iso8601() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    iso8601_utc(secs)
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::SeqCst) {
        return Err("任务已取消".into());
    }
    Ok(())
}

fn require_config() -> Result<GiteeConfig, String> {
    config::load()
        .gitee
        .filter(GiteeConfig::is_configured)
        .ok_or_else(|| "尚未配置 Gitee 仓库与私人令牌，请先在 IDE 同步页面完成连接".to_string())
}

fn load_cloud(client: &GiteeClient) -> Result<(Snapshot, Option<String>), String> {
    match client.get_snapshot()? {
        Some((text, sha)) => {
            let sha = if sha.trim().is_empty() {
                None
            } else {
                Some(sha)
            };
            if text.trim().is_empty() {
                // Gitee 对空文件的 contents 响应可能是 200 + 空内容，按“尚无快照”处理但保留 sha 供覆盖。
                return Ok((Snapshot::default(), sha));
            }
            let snapshot: Snapshot = serde_json::from_str(&text)
                .map_err(|e| format!("云端快照格式无法解析（可能不是 Toolbox 生成的快照）：{e}"))?;
            Ok((snapshot, sha))
        }
        None => Ok((Snapshot::default(), None)),
    }
}

fn profile_stats(profile: &IdeProfile) -> String {
    format!(
        "扩展 {} · MCP {} · 设置 {}",
        profile.extensions.len(),
        profile.mcp_servers.len(),
        profile.settings.len()
    )
}

/// 采集指定 IDE 的配置；单个 IDE 失败只记录错误，不中断整体。
fn collect_local(ides: &[String]) -> Result<(BTreeMap<String, IdeProfile>, Vec<String>), String> {
    let detections = detect::detect_all();
    let mut profiles = BTreeMap::new();
    let mut errors = Vec::new();
    for spec in detect::IDES {
        if !ides.iter().any(|id| id == spec.id) {
            continue;
        }
        let Some(detection) = detections.iter().find(|d| d.id == spec.id) else {
            continue;
        };
        if !detection.installed {
            errors.push(format!("{}：未检测到，已跳过", spec.name));
            continue;
        }
        match collect::collect_profile(spec, detection) {
            Ok(profile) => {
                profiles.insert(spec.id.to_string(), profile);
            }
            Err(error) => errors.push(format!("{}：{error}", spec.name)),
        }
    }
    if profiles.is_empty() && !errors.is_empty() {
        return Err(errors.join("；"));
    }
    Ok((profiles, errors))
}

// ---- 查询类命令 ----

#[tauri::command]
pub async fn ide_sync_detect() -> Result<Vec<IdeDetection>, String> {
    tauri::async_runtime::spawn_blocking(detect::detect_all)
        .await
        .map_err(|error| format!("检测 IDE 失败：{error}"))
}

#[tauri::command]
pub fn ide_sync_config_get() -> Result<GiteeConfig, String> {
    Ok(config::load().gitee.unwrap_or_default())
}

#[tauri::command]
pub fn ide_sync_config_set(gitee: GiteeConfig) -> Result<(), String> {
    let mut app_config = config::load();
    app_config.gitee = Some(gitee);
    config::save(&app_config)
}

#[tauri::command]
pub async fn ide_sync_test_connection() -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let client = GiteeClient::new(require_config()?)?;
        client.verify_repo()
    })
    .await
    .map_err(|error| format!("测试连接失败：{error}"))?
}

#[tauri::command]
pub async fn ide_sync_cloud_status() -> Result<CloudStatus, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let cfg = config::load().gitee.unwrap_or_default();
        if !cfg.is_configured() {
            return Ok(CloudStatus {
                configured: false,
                exists: false,
                updated_at: None,
                updated_by: None,
                extension_count: 0,
                mcp_count: 0,
                settings_count: 0,
            });
        }
        let client = GiteeClient::new(cfg)?;
        let mut status = CloudStatus {
            configured: true,
            exists: false,
            updated_at: None,
            updated_by: None,
            extension_count: 0,
            mcp_count: 0,
            settings_count: 0,
        };
        if let Some((text, _sha)) = client.get_snapshot()? {
            let snapshot: Snapshot = serde_json::from_str(&text)
                .map_err(|e| format!("云端快照格式无法解析：{e}"))?;
            status.exists = true;
            status.updated_at = Some(snapshot.updated_at.clone()).filter(|v| !v.is_empty());
            let machine = snapshot.updated_by.machine.clone();
            let user = snapshot.updated_by.user.clone();
            status.updated_by = Some(match (machine.is_empty(), user.is_empty()) {
                (false, false) => format!("{machine}（{user}）"),
                (false, true) => machine,
                _ => String::new(),
            })
            .filter(|v| !v.is_empty());
            for profile in snapshot.ides.values() {
                status.extension_count += profile.extensions.len();
                status.mcp_count += profile.mcp_servers.len();
                status.settings_count += profile.settings.len();
            }
        }
        Ok(status)
    })
    .await
    .map_err(|error| format!("读取云端状态失败：{error}"))?
}

#[tauri::command]
pub async fn ide_sync_diff() -> Result<Vec<IdeDiff>, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let client = GiteeClient::new(require_config()?)?;
        let (cloud, _sha) = load_cloud(&client)?;
        let detections = detect::detect_all();
        let mut diffs = Vec::new();
        for spec in detect::IDES {
            let Some(detection) = detections.iter().find(|d| d.id == spec.id) else {
                continue;
            };
            if !detection.installed {
                continue;
            }
            let cloud_profile = cloud.ides.get(spec.id).cloned().unwrap_or_default();
            match collect::collect_profile(spec, detection) {
                Ok(local) => diffs.push(merge::diff_profile(spec.id, spec.name, &local, &cloud_profile)),
                Err(error) => diffs.push(IdeDiff {
                    ide: spec.id.to_string(),
                    name: spec.name.to_string(),
                    error: Some(error),
                    ..Default::default()
                }),
            }
        }
        Ok(diffs)
    })
    .await
    .map_err(|error| format!("计算差异失败：{error}"))?
}

// ---- 任务类命令 ----

#[tauri::command]
pub fn ide_sync_upload(app: AppHandle, ides: Vec<String>) -> Result<String, String> {
    require_config()?;
    if ides.is_empty() {
        return Err("未选择任何 IDE".into());
    }
    let task_id = format!("ide-sync-upload-{}", now_millis());
    let cancel = app.state::<Tasks>().register(&task_id);
    let app_handle = app.clone();
    let task = task_id.clone();
    std::thread::spawn(move || {
        let result = run_upload(&app_handle, &task, ides, &cancel);
        if let Some(tasks) = app_handle.try_state::<Tasks>() {
            tasks.finish(&task);
        }
        tasks::emit_finish(&app_handle, &task, result);
    });
    Ok(task_id)
}

fn run_upload(
    app: &AppHandle,
    task_id: &str,
    ides: Vec<String>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let client = GiteeClient::new(require_config()?)?;
    tasks::emit_line(app, task_id, "检测并采集本机 IDE 配置…".into());
    let (profiles, errors) = collect_local(&ides)?;
    for error in &errors {
        tasks::emit_line(app, task_id, format!("跳过：{error}"));
    }
    for (ide, profile) in &profiles {
        let name = detect::spec_by_id(ide).map(|s| s.name).unwrap_or(ide.as_str());
        tasks::emit_line(app, task_id, format!("已采集 {name}：{}", profile_stats(profile)));
    }
    check_cancel(cancel)?;

    tasks::emit_line(app, task_id, "读取云端快照并合并…".into());
    let (cloud, sha) = load_cloud(&client)?;
    let merged = merge::merge_snapshots(
        &cloud,
        profiles,
        Machine {
            machine: hostname(),
            user: username(),
        },
        now_iso8601(),
    );
    for (ide, profile) in &merged.ides {
        let name = detect::spec_by_id(ide).map(|s| s.name).unwrap_or(ide.as_str());
        tasks::emit_line(app, task_id, format!("合并后 {name}：{}", profile_stats(profile)));
    }
    check_cancel(cancel)?;

    let text = serde_json::to_string_pretty(&merged)
        .map_err(|e| format!("序列化快照失败：{e}"))?;
    let message = format!("toolbox: sync from {} at {}", hostname(), merged.updated_at);
    tasks::emit_line(app, task_id, "上传到 Gitee…".into());
    client.put_snapshot(&text, sha.as_deref(), &message)?;
    tasks::emit_line(app, task_id, "上传完成".into());
    Ok(())
}

#[tauri::command]
pub fn ide_sync_apply(app: AppHandle, actions: Vec<ApplyAction>) -> Result<String, String> {
    require_config()?;
    if actions.is_empty() {
        return Err("没有勾选任何操作".into());
    }
    let task_id = format!("ide-sync-apply-{}", now_millis());
    let cancel = app.state::<Tasks>().register(&task_id);
    let app_handle = app.clone();
    let task = task_id.clone();
    std::thread::spawn(move || {
        let result = run_apply(&app_handle, &task, actions, &cancel);
        if let Some(tasks) = app_handle.try_state::<Tasks>() {
            tasks.finish(&task);
        }
        tasks::emit_finish(&app_handle, &task, result);
    });
    Ok(task_id)
}

fn cli_summary(output: &crate::model::CliOutput) -> String {
    // CLI 的进度提示多在 stdout，真正的失败原因多在 stderr；合并后取最后两行非空内容。
    let combined = format!("{}\n{}", output.stdout, output.stderr);
    let lines: Vec<&str> = combined
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    if lines.is_empty() {
        return "CLI 未返回错误信息".to_string();
    }
    let start = lines.len().saturating_sub(2);
    lines[start..].join(" ")
}

#[cfg(windows)]
fn run_ext_cli(cli: &str, args: &[&str], cancel: &AtomicBool) -> Result<crate::model::CliOutput, String> {
    let mut line = format!("\"{cli}\"");
    for arg in args {
        line.push(' ');
        if arg.contains(' ') {
            line.push('"');
            line.push_str(arg);
            line.push('"');
        } else {
            line.push_str(arg);
        }
    }
    crate::cli::run_cmd_line(&line, EXT_CLI_TIMEOUT, Some(cancel))
}

fn apply_extension_actions(
    app: &AppHandle,
    task_id: &str,
    spec: &detect::IdeSpec,
    detection: &IdeDetection,
    cloud_profile: &IdeProfile,
    actions: &[ApplyAction],
    cancel: &AtomicBool,
    failures: &mut Vec<String>,
) {
    let ext_actions: Vec<&ApplyAction> = actions
        .iter()
        .filter(|a| a.kind == "install-ext" || a.kind == "uninstall-ext")
        .collect();
    if ext_actions.is_empty() {
        return;
    }
    let Some(cli) = detection.cli_path.as_deref() else {
        tasks::emit_line(
            app,
            task_id,
            format!("{} 未探测到 CLI，跳过 {} 项扩展操作", spec.name, ext_actions.len()),
        );
        failures.push(format!("{}：无 CLI，扩展操作未执行", spec.name));
        return;
    };
    for action in ext_actions {
        match action.kind.as_str() {
            "install-ext" => {
                let Some(entry) = merge::find_extension(cloud_profile, &action.key) else {
                    tasks::emit_line(
                        app,
                        task_id,
                        format!("云端快照中没有扩展 {}，跳过", action.key),
                    );
                    continue;
                };
                let arg = format!("{}@{}", entry.id, entry.version);
                tasks::emit_line(app, task_id, format!("安装 {}…", arg));
                match run_ext_cli(cli, &["--install-extension", &arg], cancel) {
                    Ok(output) if output.success => {
                        tasks::emit_line(app, task_id, format!("已安装 {}", entry.id));
                    }
                    Ok(output) => {
                        tasks::emit_line(
                            app,
                            task_id,
                            format!("安装 {} 失败：{}", entry.id, cli_summary(&output)),
                        );
                        failures.push(entry.id.clone());
                    }
                    Err(error) => {
                        tasks::emit_line(app, task_id, error.clone());
                        failures.push(entry.id.clone());
                    }
                }
            }
            "uninstall-ext" => {
                tasks::emit_line(app, task_id, format!("卸载 {}…", action.key));
                match run_ext_cli(cli, &["--uninstall-extension", &action.key], cancel) {
                    Ok(output) if output.success => {
                        tasks::emit_line(app, task_id, format!("已卸载 {}", action.key));
                    }
                    Ok(output) => {
                        tasks::emit_line(
                            app,
                            task_id,
                            format!("卸载 {} 失败：{}", action.key, cli_summary(&output)),
                        );
                        failures.push(action.key.clone());
                    }
                    Err(error) => {
                        tasks::emit_line(app, task_id, error.clone());
                        failures.push(action.key.clone());
                    }
                }
            }
            _ => {}
        }
    }
}

fn apply_config_actions(
    app: &AppHandle,
    task_id: &str,
    spec: &detect::IdeSpec,
    detection: &IdeDetection,
    cloud_profile: &IdeProfile,
    local: &mut IdeProfile,
    actions: &[ApplyAction],
) -> Result<(), String> {
    let mut mcp_updates: BTreeMap<String, Value> = BTreeMap::new();
    let mut mcp_deletes: Vec<String> = Vec::new();
    let mut settings_updates: BTreeMap<String, Value> = BTreeMap::new();
    let mut settings_deletes: Vec<String> = Vec::new();

    for action in actions {
        match action.kind.as_str() {
            "write-mcp" => match cloud_profile.mcp_servers.get(&action.key) {
                Some(server) => {
                    mcp_updates.insert(action.key.clone(), server.clone());
                }
                None => tasks::emit_line(
                    app,
                    task_id,
                    format!("云端快照中没有 MCP {}，跳过", action.key),
                ),
            },
            "delete-mcp" => mcp_deletes.push(action.key.clone()),
            "write-setting" => match cloud_profile.settings.get(&action.key) {
                Some(value) => {
                    settings_updates.insert(action.key.clone(), value.clone());
                }
                None => tasks::emit_line(
                    app,
                    task_id,
                    format!("云端快照中没有设置项 {}，跳过", action.key),
                ),
            },
            "delete-setting" => settings_deletes.push(action.key.clone()),
            _ => {}
        }
    }

    if !mcp_updates.is_empty() || !mcp_deletes.is_empty() {
        let target = detection
            .mcp_file
            .as_deref()
            .map(PathBuf::from)
            .unwrap_or_else(|| detect::expand(spec.mcp_file[0]));
        let mut servers = local.mcp_servers.clone();
        for (key, value) in &mcp_updates {
            servers.insert(key.clone(), value.clone());
        }
        for key in &mcp_deletes {
            servers.remove(key);
        }
        let backup = collect::write_mcp(&target, spec.mcp_key, &servers)?;
        tasks::emit_line(
            app,
            task_id,
            format!(
                "已写入 {} 的 MCP 配置（新增/覆盖 {} 项、删除 {} 项），备份：{}",
                spec.name,
                mcp_updates.len(),
                mcp_deletes.len(),
                backup
                    .map(|path| path.to_string_lossy().to_string())
                    .unwrap_or_else(|| "原文件不存在，无需备份".into())
            ),
        );
        local.mcp_servers = servers;
    }

    if !settings_updates.is_empty() || !settings_deletes.is_empty() {
        let target = detection
            .settings_file
            .as_deref()
            .map(PathBuf::from)
            .unwrap_or_else(|| detect::expand(spec.settings_file[0]));
        let backup = collect::write_settings(&target, &settings_updates, &settings_deletes)?;
        tasks::emit_line(
            app,
            task_id,
            format!(
                "已写入 {} 的设置（新增/覆盖 {} 项、删除 {} 项），备份：{}",
                spec.name,
                settings_updates.len(),
                settings_deletes.len(),
                backup
                    .map(|path| path.to_string_lossy().to_string())
                    .unwrap_or_else(|| "原文件不存在，无需备份".into())
            ),
        );
        for (key, value) in &settings_updates {
            local.settings.insert(key.clone(), value.clone());
        }
        for key in &settings_deletes {
            local.settings.remove(key);
        }
    }

    Ok(())
}

fn run_apply(
    app: &AppHandle,
    task_id: &str,
    actions: Vec<ApplyAction>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let client = GiteeClient::new(require_config()?)?;
    tasks::emit_line(app, task_id, "读取云端快照…".into());
    let (cloud, _sha) = load_cloud(&client)?;
    let detections = detect::detect_all();

    let mut by_ide: BTreeMap<String, Vec<ApplyAction>> = BTreeMap::new();
    for action in actions {
        by_ide.entry(action.ide.clone()).or_default().push(action);
    }

    let mut failures: Vec<String> = Vec::new();
    for (ide, actions) in &by_ide {
        check_cancel(cancel)?;
        let Some(spec) = detect::spec_by_id(ide) else {
            failures.push(format!("未知 IDE：{ide}"));
            continue;
        };
        let Some(detection) = detections.iter().find(|d| d.id == *ide) else {
            failures.push(format!("{}：未检测到", spec.name));
            continue;
        };
        let cloud_profile = cloud.ides.get(ide).cloned().unwrap_or_default();
        let mut local = match collect::collect_profile(spec, detection) {
            Ok(profile) => profile,
            Err(error) => {
                tasks::emit_line(app, task_id, format!("跳过 {}：{error}", spec.name));
                failures.push(format!("{}：{error}", spec.name));
                continue;
            }
        };

        apply_extension_actions(
            app,
            task_id,
            spec,
            detection,
            &cloud_profile,
            actions,
            cancel,
            &mut failures,
        );
        if let Err(error) = apply_config_actions(
            app,
            task_id,
            spec,
            detection,
            &cloud_profile,
            &mut local,
            actions,
        ) {
            tasks::emit_line(app, task_id, format!("{}：{error}", spec.name));
            failures.push(format!("{}：{error}", spec.name));
        }
    }

    if failures.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "部分操作未完成（{} 项），详情见任务日志",
            failures.len()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso8601_handles_epoch_and_leap_day() {
        assert_eq!(iso8601_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso8601_utc(86_400), "1970-01-02T00:00:00Z");
        // 2000-02-29（闰年）
        assert_eq!(iso8601_utc(951_782_400), "2000-02-29T00:00:00Z");
    }

    #[test]
    fn iso8601_formats_time_of_day() {
        assert_eq!(iso8601_utc(3_661), "1970-01-01T01:01:01Z");
    }

    #[test]
    fn cli_summary_merges_stdout_and_stderr() {
        let output = crate::model::CliOutput {
            success: false,
            code: 1,
            stdout: "Installing extensions...\n".into(),
            stderr:
                "Extension 'demo.ext@1.0.0' not found.\nFailed Installing Extensions: demo.ext\n"
                    .into(),
        };
        let summary = cli_summary(&output);
        assert!(summary.contains("not found"), "摘要应包含真实原因：{summary}");
        assert!(summary.contains("Failed Installing"), "摘要应包含失败行：{summary}");
    }

    /// 真实 Gitee 链路验证（需网络与凭据，默认忽略）。
    /// 运行方式：设置 GITEE_TOKEN / GITEE_OWNER / GITEE_REPO 后执行
    /// cargo test --lib e2e_gitee_roundtrip -- --ignored --nocapture
    #[test]
    #[ignore]
    fn e2e_gitee_roundtrip() {
        let cfg = GiteeConfig {
            owner: std::env::var("GITEE_OWNER").expect("缺少 GITEE_OWNER"),
            repo: std::env::var("GITEE_REPO").expect("缺少 GITEE_REPO"),
            branch: std::env::var("GITEE_BRANCH").unwrap_or_else(|_| "master".into()),
            path: "latest.json".into(),
            token: std::env::var("GITEE_TOKEN").expect("缺少 GITEE_TOKEN"),
        };

        let detections = detect::detect_all();
        for item in &detections {
            println!(
                "[detect] {} installed={} ext={} mcp={} settings={} cli={:?}",
                item.name,
                item.installed,
                item.extension_count,
                item.mcp_count,
                item.settings_count,
                item.cli_path
            );
            for warning in &item.warnings {
                println!("[detect]   warn: {warning}");
            }
        }

        let ides: Vec<String> = detections
            .iter()
            .filter(|item| item.installed)
            .map(|item| item.id.clone())
            .collect();
        let (profiles, errors) = collect_local(&ides).expect("采集失败");
        for (ide, profile) in &profiles {
            println!("[collect] {ide}: {}", profile_stats(profile));
        }
        for error in &errors {
            println!("[collect] error: {error}");
        }

        let client = GiteeClient::new(cfg).expect("客户端初始化失败");
        println!("[gitee] verify: {}", client.verify_repo().expect("仓库验证失败"));
        let (cloud, sha) = load_cloud(&client).expect("读取云端失败");
        println!("[gitee] cloud exists={} ides={}", sha.is_some(), cloud.ides.len());

        let merged = merge::merge_snapshots(
            &cloud,
            profiles,
            Machine {
                machine: hostname(),
                user: username(),
            },
            now_iso8601(),
        );
        let text = serde_json::to_string_pretty(&merged).expect("序列化失败");
        client
            .put_snapshot(
                &text,
                sha.as_deref(),
                &format!("toolbox e2e from {}", hostname()),
            )
            .expect("上传失败");
        println!("[gitee] uploaded {} bytes", text.len());

        let (readback, _sha2) = client
            .get_snapshot()
            .expect("回读失败")
            .expect("上传后应能读回快照");
        let back: Snapshot = serde_json::from_str(&readback).expect("回读解析失败");
        assert_eq!(back.ides.len(), merged.ides.len());
        for (ide, profile) in &merged.ides {
            let remote = &back.ides[ide];
            assert_eq!(remote.extensions.len(), profile.extensions.len(), "{ide} 扩展数不一致");
            assert_eq!(remote.mcp_servers.len(), profile.mcp_servers.len(), "{ide} MCP 数不一致");
            assert_eq!(remote.settings.len(), profile.settings.len(), "{ide} 设置数不一致");
        }
        println!("[gitee] readback consistent");

        // 差异验证：刚上传的本地与云端应完全一致（diff 全空）。
        let detections_after = detect::detect_all();
        let mut diff_ides = 0;
        for spec in detect::IDES {
            let Some(detection) = detections_after.iter().find(|item| item.id == spec.id) else {
                continue;
            };
            if !detection.installed {
                continue;
            }
            let local = collect::collect_profile(spec, detection).expect("差异采集失败");
            let cloud_profile = back.ides.get(spec.id).cloned().unwrap_or_default();
            let diff = merge::diff_profile(spec.id, spec.name, &local, &cloud_profile);
            if !diff.is_empty() {
                println!(
                    "[diff] {}: only_local ext={} mcp={} set={} / only_cloud ext={} mcp={} set={} / value_diff mcp={} set={}",
                    spec.name,
                    diff.extensions_only_local.len(),
                    diff.mcp_only_local.len(),
                    diff.settings_only_local.len(),
                    diff.extensions_only_cloud.len(),
                    diff.mcp_only_cloud.len(),
                    diff.settings_only_cloud.len(),
                    diff.mcp_value_diff.len(),
                    diff.settings_value_diff.len()
                );
                diff_ides += 1;
            }
        }
        assert_eq!(diff_ides, 0, "上传后本地与云端应完全一致");
        println!("[diff] consistent (no differences)");
    }
}
