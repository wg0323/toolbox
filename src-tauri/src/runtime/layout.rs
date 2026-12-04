use std::path::{Path, PathBuf};

use crate::cli;
use crate::runtime::config;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Jdk,
    Node,
}

impl Tool {
    pub fn as_str(self) -> &'static str {
        match self {
            Tool::Jdk => "jdk",
            Tool::Node => "node",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Managed,
    TakeoverJvms,
    TakeoverNvm,
    BrokenJvms,
    BrokenNvm,
    None,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Managed => "managed",
            Mode::TakeoverJvms => "takeover-jvms",
            Mode::TakeoverNvm => "takeover-nvm",
            Mode::BrokenJvms => "broken-jvms",
            Mode::BrokenNvm => "broken-nvm",
            Mode::None => "none",
        }
    }
}

pub fn local_app_data() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

pub fn app_data() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

pub fn app_config_dir() -> Option<PathBuf> {
    app_data().map(|dir| dir.join("com.toolbox.app"))
}

pub fn runtime_root() -> Option<PathBuf> {
    local_app_data().map(|dir| dir.join("Toolbox").join("runtime"))
}

pub fn managed_store(tool: Tool) -> Option<PathBuf> {
    runtime_root().map(|dir| dir.join(tool.as_str()).join("store"))
}

pub fn managed_current(tool: Tool) -> Option<PathBuf> {
    runtime_root().map(|dir| dir.join(tool.as_str()).join("current"))
}

pub fn downloads_dir() -> Option<PathBuf> {
    local_app_data().map(|dir| dir.join("Toolbox").join("downloads"))
}

pub fn count_versions(store: &Path) -> usize {
    std::fs::read_dir(store)
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .filter(|entry| entry.path().is_dir())
                .count()
        })
        .unwrap_or(0)
}

/// 读取 nvm 的 settings.txt，返回 (root, path)。
pub fn nvm_settings() -> (Option<PathBuf>, Option<PathBuf>) {
    let Some(base) = app_data().map(|dir| dir.join("nvm")) else {
        return (None, None);
    };
    let text = std::fs::read_to_string(base.join("settings.txt")).unwrap_or_default();
    let mut root = None;
    let mut link = None;
    for line in text.lines() {
        let line = line.trim();
        if let Some(value) = line.strip_prefix("root:") {
            root = Some(PathBuf::from(value.trim()));
        } else if let Some(value) = line.strip_prefix("path:") {
            link = Some(PathBuf::from(value.trim()));
        }
    }
    (root, link)
}

pub fn jvms_store() -> PathBuf {
    cli::jvms_path()
        .and_then(|exe| exe.parent().map(|dir| dir.join("store")))
        .unwrap_or_else(|| PathBuf::from(r"C:\jvms\store"))
}

pub fn nvm_store() -> PathBuf {
    let (root, _) = nvm_settings();
    root.or_else(|| app_data().map(|dir| dir.join("nvm")))
        .unwrap_or_else(|| PathBuf::from(r"C:\nvm4w"))
}

fn java_home() -> Option<PathBuf> {
    std::env::var_os("JAVA_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn nvm_symlink_env() -> Option<PathBuf> {
    std::env::var_os("NVM_SYMLINK")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn path_is_stale(path: &Path) -> bool {
    match std::fs::symlink_metadata(path) {
        Err(_) => true,
        Ok(meta) => meta.file_type().is_symlink() && std::fs::metadata(path).is_err(),
    }
}

pub(crate) fn decide_jdk(managed: bool, has_jvms: bool, java_home: Option<&Path>, broken_store: bool) -> Mode {
    if managed {
        return Mode::Managed;
    }
    if has_jvms {
        return Mode::TakeoverJvms;
    }
    if java_home.map(path_is_stale).unwrap_or(false) || broken_store {
        return Mode::BrokenJvms;
    }
    Mode::None
}

pub(crate) fn decide_node(
    managed: bool,
    has_nvm: bool,
    settings_exists: bool,
    symlink_env: bool,
    broken_store: bool,
) -> Mode {
    if managed {
        return Mode::Managed;
    }
    if has_nvm {
        return Mode::TakeoverNvm;
    }
    if settings_exists || symlink_env || broken_store {
        return Mode::BrokenNvm;
    }
    Mode::None
}

pub struct Resolved {
    pub mode: Mode,
    pub store: Option<PathBuf>,
    pub link: Option<PathBuf>,
}

pub fn resolve(tool: Tool) -> Resolved {
    let config = config::load();
    match tool {
        Tool::Jdk => {
            let managed = config.jdk_mode.as_deref() == Some("managed");
            let store = jvms_store();
            let mode = decide_jdk(
                managed,
                cli::jvms_path().is_some(),
                java_home().as_deref(),
                count_versions(&store) > 0,
            );
            let link = java_home().unwrap_or_else(|| PathBuf::from(r"C:\Program Files\jdk"));
            let (store, link) = match mode {
                Mode::Managed => (managed_store(Tool::Jdk), managed_current(Tool::Jdk)),
                Mode::None => (None, None),
                _ => (Some(store), Some(link)),
            };
            Resolved { mode, store, link }
        }
        Tool::Node => {
            let managed = config.node_mode.as_deref() == Some("managed");
            let (_, path) = nvm_settings();
            let store = nvm_store();
            let settings_exists = app_data()
                .map(|dir| dir.join("nvm").join("settings.txt").is_file())
                .unwrap_or(false);
            let mode = decide_node(
                managed,
                cli::nvm_path().is_some(),
                settings_exists,
                nvm_symlink_env().is_some(),
                count_versions(&store) > 0,
            );
            let mut link = path.or_else(nvm_symlink_env);
            if link.is_none() {
                link = Some(PathBuf::from(r"C:\nvm4w\nodejs"));
            }
            let (store, link) = match mode {
                Mode::Managed => (managed_store(Tool::Node), managed_current(Tool::Node)),
                Mode::None => (None, None),
                _ => (Some(store), link),
            };
            Resolved { mode, store, link }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn managed_wins_over_takeover() {
        assert_eq!(decide_jdk(true, true, None, false), Mode::Managed);
        assert_eq!(decide_node(true, true, true, true, true), Mode::Managed);
    }

    #[test]
    fn takeover_when_tool_present() {
        assert_eq!(decide_jdk(false, true, None, false), Mode::TakeoverJvms);
        assert_eq!(decide_node(false, true, false, false, false), Mode::TakeoverNvm);
    }

    #[test]
    fn broken_when_leftovers_exist() {
        assert_eq!(decide_jdk(false, false, Some(Path::new(r"C:\missing\jdk")), false), Mode::BrokenJvms);
        assert_eq!(decide_jdk(false, false, None, true), Mode::BrokenJvms);
        assert_eq!(decide_node(false, false, true, false, false), Mode::BrokenNvm);
        assert_eq!(decide_node(false, false, false, true, false), Mode::BrokenNvm);
        assert_eq!(decide_node(false, false, false, false, true), Mode::BrokenNvm);
    }

    #[test]
    fn none_when_clean() {
        assert_eq!(decide_jdk(false, false, None, false), Mode::None);
        assert_eq!(decide_node(false, false, false, false, false), Mode::None);
    }

    #[test]
    fn mode_strings_are_stable() {
        assert_eq!(Mode::TakeoverJvms.as_str(), "takeover-jvms");
        assert_eq!(Mode::BrokenNvm.as_str(), "broken-nvm");
        assert_eq!(Mode::None.as_str(), "none");
    }
}
