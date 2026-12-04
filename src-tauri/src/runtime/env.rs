use std::path::PathBuf;

use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE, REG_EXPAND_SZ, REG_SZ};
use winreg::{RegKey, RegValue};

use crate::runtime::layout::Tool;
use crate::runtime::{config, layout, link};

fn env_key() -> Result<RegKey, String> {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags("Environment", KEY_READ | KEY_WRITE)
        .map_err(|e| format!("打开用户环境变量失败：{e}"))
}

fn decode_sz(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    let end = units
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

pub fn read_user_env(name: &str) -> Option<String> {
    let key = env_key().ok()?;
    let raw = key.get_raw_value(name).ok()?;
    if raw.vtype == REG_SZ || raw.vtype == REG_EXPAND_SZ {
        let text = decode_sz(&raw.bytes);
        if text.trim().is_empty() {
            None
        } else {
            Some(text)
        }
    } else {
        None
    }
}

pub fn read_machine_env(name: &str) -> Option<String> {
    let key = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(
            r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
            KEY_READ,
        )
        .ok()?;
    let raw = key.get_raw_value(name).ok()?;
    if raw.vtype == REG_SZ || raw.vtype == REG_EXPAND_SZ {
        let text = decode_sz(&raw.bytes);
        if text.trim().is_empty() {
            None
        } else {
            Some(text)
        }
    } else {
        None
    }
}

pub fn write_user_env(name: &str, value: &str) -> Result<(), String> {
    let key = env_key()?;
    let vtype = key
        .get_raw_value(name)
        .map(|raw| raw.vtype)
        .unwrap_or(REG_SZ);
    let mut bytes: Vec<u8> = value
        .encode_utf16()
        .flat_map(|unit| unit.to_le_bytes())
        .collect();
    bytes.extend_from_slice(&[0, 0]);
    key.set_raw_value(
        name,
        &RegValue {
            bytes: bytes.into(),
            vtype,
        },
    )
    .map_err(|e| format!("写入用户环境变量 {name} 失败：{e}"))
}

fn normalize_entry(value: &str) -> String {
    value
        .trim()
        .trim_end_matches(['\\', '/'])
        .to_ascii_lowercase()
}

fn lookup_var(name: &str) -> Option<String> {
    let upper = name.to_ascii_uppercase();
    read_user_env(&upper)
        .or_else(|| read_machine_env(&upper))
        .or_else(|| std::env::var(&upper).ok())
        .filter(|value| !value.is_empty())
}

fn expand_with<F: Fn(&str) -> Option<String>>(entry: &str, lookup: F) -> Option<String> {
    let mut current = entry.to_string();
    for _ in 0..3 {
        if !current.contains('%') {
            return Some(current);
        }
        let mut output = String::new();
        let mut rest = current.as_str();
        loop {
            let Some(start) = rest.find('%') else {
                output.push_str(rest);
                break;
            };
            let Some(end_relative) = rest[start + 1..].find('%') else {
                return None;
            };
            let end = start + 1 + end_relative;
            let name = &rest[start + 1..end];
            if name.is_empty() {
                return None;
            }
            let Some(value) = lookup(name) else {
                return None;
            };
            output.push_str(&rest[..start]);
            output.push_str(&value);
            rest = &rest[end + 1..];
        }
        current = output;
    }
    if current.contains('%') {
        None
    } else {
        Some(current)
    }
}

fn expand_entry(entry: &str) -> Option<String> {
    expand_with(entry, lookup_var)
}

/// 按注册表中的系统 PATH + 用户 PATH（新进程实际拿到的顺序）解析可执行文件，
/// 避免应用进程 PATH 是启动时快照，导致“改完环境变量必须重启应用”。
pub fn effective_path_dirs() -> Vec<PathBuf> {
    let mut raw = String::new();
    if let Some(machine_path) = read_machine_env("Path") {
        raw.push_str(&machine_path);
    }
    if let Some(user_path) = read_user_env("Path") {
        if !raw.is_empty() && !raw.ends_with(';') {
            raw.push(';');
        }
        raw.push_str(&user_path);
    }
    raw.split(';')
        .map(|item| item.trim().trim_matches('"').trim())
        .filter(|item| !item.is_empty())
        .filter_map(expand_entry)
        .map(PathBuf::from)
        .collect()
}

pub fn find_tool_effective(exe: &str, fallbacks: &[String]) -> Option<PathBuf> {
    for dir in effective_path_dirs() {
        let candidate = dir.join(exe);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    crate::cli::find_tool(exe, fallbacks)
}

pub fn path_contains(path_value: &str, entry: &str) -> bool {
    let target = normalize_entry(entry);
    path_value
        .split(';')
        .map(normalize_entry)
        .any(|item| !item.is_empty() && item == target)
}

pub fn append_user_path(entry: &str) -> Result<(), String> {
    let current = read_user_env("Path").unwrap_or_default();
    if path_contains(&current, entry) {
        return Ok(());
    }
    let separator = if current.trim().is_empty() || current.trim_end().ends_with(';') {
        ""
    } else {
        ";"
    };
    write_user_env("Path", &format!("{current}{separator}{entry}"))
}

pub fn current_entry(tool: Tool) -> Option<String> {
    let current = layout::managed_current(tool)?;
    let path = match tool {
        Tool::Jdk => current.join("bin"),
        Tool::Node => current,
    };
    Some(path.to_string_lossy().to_string())
}

pub fn refresh_process_env(tool: Tool) {
    if tool == Tool::Jdk {
        if let Some(current) = layout::managed_current(Tool::Jdk) {
            unsafe {
                std::env::set_var("JAVA_HOME", &current);
            }
        }
    }
    if let Some(entry) = current_entry(tool) {
        let path = std::env::var("PATH").unwrap_or_default();
        if !path_contains(&path, &entry) {
            unsafe {
                std::env::set_var("PATH", format!("{path};{entry}"));
            }
        }
    }
}

pub fn broadcast_change() {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
    };
    let text: Vec<u16> = "Environment\0".encode_utf16().collect();
    let mut result = 0usize;
    unsafe {
        let _ = SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(text.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            1000,
            Some(&mut result),
        );
    }
}

pub fn init_steps(tool: Tool) -> Vec<String> {
    let store = layout::managed_store(tool)
        .map(|path| path.display().to_string())
        .unwrap_or_default();
    let current = layout::managed_current(tool)
        .map(|path| path.display().to_string())
        .unwrap_or_default();
    let mut steps = vec![format!("创建运行时目录 {store}（store 与 current 链接）")];
    match tool {
        Tool::Jdk => steps.push(format!(
            "写入用户环境变量 JAVA_HOME={current}，并在 PATH 中追加 {current}\\bin"
        )),
        Tool::Node => steps.push(format!("在用户环境变量 PATH 中追加 {current}")),
    }
    steps.push("不修改系统级环境变量；其他已打开的程序需重启后生效".into());
    steps
}

fn path_entries() -> Vec<String> {
    read_user_env("Path")
        .map(|value| {
            value
                .split(';')
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

pub fn legacy_issues(tool: Tool) -> Vec<String> {
    let mut issues = Vec::new();
    let current = layout::managed_current(tool)
        .map(|path| path.display().to_string())
        .unwrap_or_default();
    let entries = path_entries();
    match tool {
        Tool::Jdk => {
            if let Some(home) = read_user_env("JAVA_HOME") {
                if normalize_entry(&home) != normalize_entry(&current) {
                    issues.push(format!("JAVA_HOME 当前为 {home}，初始化后将改写为 {current}"));
                }
            }
            for entry in entries {
                let low = entry.to_ascii_lowercase();
                if low.contains("jvms")
                    || low.ends_with("program files\\jdk")
                    || low.ends_with("program files\\jdk\\bin")
                {
                    issues.push(format!("PATH 中包含旧 JDK 条目（{entry}），初始化不会删除"));
                }
            }
            let store = layout::jvms_store();
            let count = layout::count_versions(&store);
            if count > 0 {
                issues.push(format!(
                    "检测到 {count} 个旧 JDK 版本目录（{}），不会被自动导入",
                    store.display()
                ));
            }
        }
        Tool::Node => {
            if let Some(symlink) = read_user_env("NVM_SYMLINK") {
                issues.push(format!("NVM_SYMLINK 当前为 {symlink}，初始化后不再使用该变量"));
            }
            for entry in entries {
                let low = entry.to_ascii_lowercase();
                if low.contains("nvm")
                    || low.ends_with("program files\\nodejs")
                    || low.ends_with("nvm4w\\nodejs")
                {
                    issues.push(format!("PATH 中包含旧 Node 条目（{entry}），初始化不会删除"));
                }
            }
            let store = layout::nvm_store();
            let count = layout::count_versions(&store);
            if count > 0 {
                issues.push(format!(
                    "检测到 {count} 个旧 Node 版本目录（{}），不会被自动导入",
                    store.display()
                ));
            }
        }
    }
    issues
}

pub fn init_managed(tool: Tool) -> Result<(), String> {
    let store = layout::managed_store(tool).ok_or("无法定位 LOCALAPPDATA 目录")?;
    let current = layout::managed_current(tool).ok_or("无法定位 LOCALAPPDATA 目录")?;
    std::fs::create_dir_all(&store).map_err(|e| format!("创建版本目录失败：{e}"))?;
    if !current.exists() {
        link::ensure_junction(&current, &store)?;
    }
    if tool == Tool::Jdk {
        write_user_env("JAVA_HOME", &current.to_string_lossy())?;
    }
    let entry = current_entry(tool).ok_or("无法计算环境变量路径")?;
    append_user_path(&entry)?;
    refresh_process_env(tool);
    broadcast_change();
    let mut config = config::load();
    match tool {
        Tool::Jdk => config.jdk_mode = Some("managed".into()),
        Tool::Node => config.node_mode = Some("managed".into()),
    }
    config::save(&config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_path_entries_case_insensitively() {
        let path = r"C:\Windows;C:\Tools\Node\;D:\bin";
        assert!(path_contains(path, r"c:\tools\node"));
        assert!(path_contains(path, r"C:\Tools\Node\"));
        assert!(!path_contains(path, r"C:\Tools"));
    }

    #[test]
    fn expands_environment_references() {
        let lookup = |name: &str| match name {
            "JAVA_HOME" => Some(r"C:\jdk".to_string()),
            _ => None,
        };
        assert_eq!(
            expand_with(r"%JAVA_HOME%\bin", &lookup).as_deref(),
            Some(r"C:\jdk\bin")
        );
        assert_eq!(
            expand_with(r"C:\plain\bin", &lookup).as_deref(),
            Some(r"C:\plain\bin")
        );
        assert!(expand_with(r"%UNKNOWN%\bin", &lookup).is_none());
    }

    #[test]
    fn empty_path_never_matches() {
        assert!(!path_contains("", r"C:\Tools"));
        assert!(!path_contains(";;", r"C:\Tools"));
    }
}
