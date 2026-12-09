mod cli;
mod idesync;
mod jdk;
mod model;
mod node;
mod ports;
mod runtime;
mod tasks;
mod winnat;

use runtime::layout::{self, Tool};
use tasks::Tasks;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[tauri::command]
fn app_env() -> model::AppEnv {
    let jdk = layout::resolve(Tool::Jdk);
    let node = layout::resolve(Tool::Node);
    model::AppEnv {
        is_admin: cli::is_admin(),
        jvms_path: cli::jvms_path().map(|path| path.to_string_lossy().to_string()),
        nvm_path: cli::nvm_path().map(|path| path.to_string_lossy().to_string()),
        java_home: runtime::env::read_user_env("JAVA_HOME")
            .or_else(|| runtime::env::read_machine_env("JAVA_HOME"))
            .or_else(|| std::env::var("JAVA_HOME").ok())
            .filter(|value| !value.trim().is_empty()),
        nvm_symlink: runtime::env::read_user_env("NVM_SYMLINK")
            .or_else(|| runtime::env::read_machine_env("NVM_SYMLINK"))
            .or_else(|| std::env::var("NVM_SYMLINK").ok())
            .filter(|value| !value.trim().is_empty()),
        jdk_mode: jdk.mode.as_str().to_string(),
        node_mode: node.mode.as_str().to_string(),
        jdk_store: jdk
            .store
            .map(|path| path.to_string_lossy().to_string()),
        node_store: node
            .store
            .map(|path| path.to_string_lossy().to_string()),
    }
}

#[tauri::command]
fn restart_as_admin(app: tauri::AppHandle) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let escaped = exe.to_string_lossy().replace('\'', "''");
    let mut cmd = std::process::Command::new("powershell");
    cmd.args([
        "-NoProfile",
        "-WindowStyle",
        "Hidden",
        "-Command",
        &format!("Start-Process -FilePath '{escaped}' -Verb RunAs"),
    ]);
    #[cfg(windows)]
    cmd.creation_flags(cli::CREATE_NO_WINDOW);
    cmd.spawn()
        .map_err(|e| format!("无法启动提权进程：{e}"))?;
    app.exit(0);
    Ok(())
}

#[tauri::command]
fn open_path(path: String) -> Result<(), String> {
    std::process::Command::new("explorer.exe")
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("无法打开目录：{e}"))
}

#[tauri::command]
fn task_cancel(state: tauri::State<Tasks>, task_id: String) -> Result<(), String> {
    state.cancel(&task_id)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(Tasks::new())
        .invoke_handler(tauri::generate_handler![
            app_env,
            restart_as_admin,
            open_path,
            task_cancel,
            runtime::runtime_init,
            jdk::jdk_status,
            jdk::jdk_switch,
            jdk::jdk_remote,
            jdk::jdk_install,
            jdk::jdk_remove,
            jdk::jdk_pick_zip,
            jdk::jdk_import_zip,
            jdk::jdk_source,
            jdk::jdk_source_set,
            node::node_status,
            node::node_switch,
            node::node_remote,
            node::node_install,
            node::node_uninstall,
            node::node_mirror,
            node::node_mirror_set,
            ports::ports_list,
            ports::port_kill,
            winnat::winnat_status,
            winnat::winnat_restart,
            idesync::ide_sync_detect,
            idesync::ide_sync_config_get,
            idesync::ide_sync_config_set,
            idesync::ide_sync_test_connection,
            idesync::ide_sync_cloud_status,
            idesync::ide_sync_diff,
            idesync::ide_sync_upload,
            idesync::ide_sync_apply,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
