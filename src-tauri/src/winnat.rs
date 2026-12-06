use std::path::PathBuf;
use std::time::Duration;

use windows::core::w;
use windows::Win32::Foundation::ERROR_SERVICE_DOES_NOT_EXIST;
use windows::Win32::System::Services::{
    CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatus, SC_MANAGER_CONNECT,
    SERVICE_CONTINUE_PENDING, SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START_PENDING,
    SERVICE_STATUS,
};

use crate::cli;

/// 查询 WinNAT 服务状态：running / stopped / notFound / unknown
fn query_state() -> String {
    unsafe {
        let Ok(manager) = OpenSCManagerW(None, None, SC_MANAGER_CONNECT) else {
            return "unknown".into();
        };
        let service = OpenServiceW(manager, w!("winnat"), SERVICE_QUERY_STATUS);
        let _ = CloseServiceHandle(manager);
        let service = match service {
            Ok(handle) => handle,
            Err(error) if error.code() == ERROR_SERVICE_DOES_NOT_EXIST.to_hresult() => {
                return "notFound".into();
            }
            Err(_) => return "unknown".into(),
        };
        let mut status = SERVICE_STATUS::default();
        let result = QueryServiceStatus(service, &mut status);
        let _ = CloseServiceHandle(service);
        if result.is_err() {
            return "unknown".into();
        }
        match status.dwCurrentState {
            SERVICE_RUNNING | SERVICE_START_PENDING | SERVICE_CONTINUE_PENDING => "running".into(),
            _ => "stopped".into(),
        }
    }
}

fn net_exe() -> PathBuf {
    let system_root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    PathBuf::from(system_root).join("System32").join("net.exe")
}

fn restart() -> Result<String, String> {
    if !cli::is_admin() {
        return Err("重启 WinNAT 服务需要管理员权限，请以管理员身份重启 Toolbox".into());
    }
    let net = net_exe();
    // 服务已停止时 stop 会报 1062，属正常情况，直接忽略
    let _ = cli::run(&net, &["stop", "winnat"], Duration::from_secs(20));
    let start = cli::run(&net, &["start", "winnat"], Duration::from_secs(20))?;
    if start.success || query_state() == "running" {
        Ok("WinNAT 服务已重启，Docker 容器的端口映射需重启容器后恢复".into())
    } else {
        Err(format!("启动 winnat 服务失败（退出码 {}）", start.code))
    }
}

#[tauri::command]
pub fn winnat_status() -> Result<String, String> {
    Ok(query_state())
}

#[tauri::command]
pub async fn winnat_restart() -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(restart)
        .await
        .map_err(|error| format!("重启 WinNAT 服务失败：{error}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_valid_service_state() {
        let state = query_state();
        assert!(
            ["running", "stopped", "notFound", "unknown"].contains(&state.as_str()),
            "未知的服务状态：{state}"
        );
    }

    #[test]
    fn locates_net_exe() {
        assert!(net_exe().is_file(), "应能找到 net.exe");
    }
}
