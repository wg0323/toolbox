use std::path::PathBuf;

use crate::cli;

use super::model::IdeDetection;

/// 一个 IDE 的探测规格：路径候选按顺序取第一个存在的。
/// 候选路径支持 %USERPROFILE% / %APPDATA% / %LOCALAPPDATA% 占位符与 ~/ 前缀。
pub struct IdeSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub extensions_dir: &'static [&'static str],
    pub mcp_file: &'static [&'static str],
    pub settings_file: &'static [&'static str],
    pub cli: &'static [&'static str],
    /// MCP 配置文件里服务器列表的根键：VSCode 为 `servers`，其余 IDE 为 `mcpServers`。
    pub mcp_key: &'static str,
}

pub const IDES: &[IdeSpec] = &[
    IdeSpec {
        id: "vscode",
        name: "VSCode",
        extensions_dir: &["%USERPROFILE%/.vscode/extensions"],
        mcp_file: &["%APPDATA%/Code/User/mcp.json"],
        settings_file: &["%APPDATA%/Code/User/settings.json"],
        cli: &["code.cmd"],
        mcp_key: "servers",
    },
    IdeSpec {
        id: "cursor",
        name: "Cursor",
        extensions_dir: &["%USERPROFILE%/.cursor/extensions"],
        mcp_file: &["%USERPROFILE%/.cursor/mcp.json"],
        settings_file: &["%APPDATA%/Cursor/User/settings.json"],
        cli: &["cursor.cmd"],
        mcp_key: "mcpServers",
    },
    IdeSpec {
        id: "qoder-cn",
        name: "Qoder CN",
        extensions_dir: &[
            "%USERPROFILE%/.qoder-cn/extensions",
            "%USERPROFILE%/.qoder/extensions",
        ],
        // 实测候选：Qoder CN 的 MCP 配置落在 ~/.qoder/mcp.json（国际版目录被 CN 复用）。
        mcp_file: &[
            "%USERPROFILE%/.qoder-cn/mcp.json",
            "%USERPROFILE%/.qoder/mcp.json",
            "%APPDATA%/QoderCN/SharedClientCache/mcp.json",
        ],
        settings_file: &[
            "%USERPROFILE%/.qoder-cn/settings.json",
            "%APPDATA%/QoderCN/User/settings.json",
            "%APPDATA%/Qoder/User/settings.json",
        ],
        cli: &["qoder-cn.cmd"],
        mcp_key: "mcpServers",
    },
    IdeSpec {
        id: "codebuddy",
        name: "CodeBuddy",
        extensions_dir: &[
            "%USERPROFILE%/.codebuddycn/extensions",
            "%USERPROFILE%/.codebuddy/extensions",
        ],
        // 官方文档：用户级 MCP 配置在 ~/.codebuddy/mcp.json；CN 版目录作为兜底候选。
        mcp_file: &[
            "%USERPROFILE%/.codebuddy/mcp.json",
            "%USERPROFILE%/.codebuddycn/mcp.json",
        ],
        settings_file: &[
            "%APPDATA%/CodeBuddyCN/User/settings.json",
            "%APPDATA%/CodeBuddy/User/settings.json",
        ],
        cli: &[
            "buddycn.cmd",
            "codebuddy.cmd",
            "%LOCALAPPDATA%/Programs/CodeBuddy CN/bin/buddycn.cmd",
            "C:/Program Files/CodeBuddy CN/bin/buddycn.cmd",
            "D:/Program Files/CodeBuddy CN/bin/buddycn.cmd",
            "%LOCALAPPDATA%/Programs/CodeBuddy/bin/buddycn.cmd",
        ],
        mcp_key: "mcpServers",
    },
];

pub fn expand(pattern: &str) -> PathBuf {
    let mut text = pattern.to_string();
    for (var, placeholder) in [
        ("USERPROFILE", "%USERPROFILE%"),
        ("APPDATA", "%APPDATA%"),
        ("LOCALAPPDATA", "%LOCALAPPDATA%"),
    ] {
        if let Ok(value) = std::env::var(var) {
            text = text.replace(placeholder, &value);
        }
    }
    if let Some(rest) = text.strip_prefix("~/") {
        if let Ok(home) = std::env::var("USERPROFILE") {
            text = format!("{home}\\{}", rest.replace('/', "\\"));
        }
    }
    PathBuf::from(text.replace('/', "\\"))
}

pub fn first_existing(candidates: &[&str]) -> Option<PathBuf> {
    candidates
        .iter()
        .map(|pattern| expand(pattern))
        .find(|path| path.exists())
}

fn find_in_path(name: &str, fallbacks: &[&str]) -> Option<PathBuf> {
    if let Some(path) = cli::find_tool(name, &[]) {
        return Some(path);
    }
    for pattern in fallbacks {
        let path = expand(pattern);
        if path.is_file() {
            return Some(path);
        }
    }
    None
}

pub fn spec_by_id(id: &str) -> Option<&'static IdeSpec> {
    IDES.iter().find(|spec| spec.id == id)
}

/// 探测单个 IDE 的路径与 CLI，并统计条目数。
pub fn detect_one(spec: &IdeSpec) -> IdeDetection {
    let extensions_dir = first_existing(spec.extensions_dir);
    let mcp_file = first_existing(spec.mcp_file);
    let settings_file = first_existing(spec.settings_file);
    let cli_path = find_in_path(spec.cli[0], &spec.cli[1..]);

    let mut warnings = Vec::new();
    if extensions_dir
        .as_deref()
        .map(|dir| !dir.join("extensions.json").is_file())
        .unwrap_or(false)
    {
        warnings.push("扩展目录存在但缺少 extensions.json，扩展清单可能不完整".to_string());
    }
    if cli_path.is_none() {
        warnings.push("未探测到 CLI：可以同步清单，但无法自动安装/卸载扩展".to_string());
    }

    let extension_count = extensions_dir
        .as_deref()
        .map(|dir| super::collect::count_extensions(dir))
        .unwrap_or(0);
    let mcp_count = mcp_file
        .as_deref()
        .map(|file| super::collect::count_mcp(file, spec.mcp_key))
        .unwrap_or(0);
    let settings_count = settings_file
        .as_deref()
        .map(|file| super::collect::count_settings(file))
        .unwrap_or(0);

    IdeDetection {
        id: spec.id.to_string(),
        name: spec.name.to_string(),
        installed: extensions_dir.is_some() || mcp_file.is_some() || settings_file.is_some(),
        extensions_dir: extensions_dir.map(|path| path.to_string_lossy().to_string()),
        mcp_file: mcp_file.map(|path| path.to_string_lossy().to_string()),
        settings_file: settings_file.map(|path| path.to_string_lossy().to_string()),
        cli_path: cli_path.map(|path| path.to_string_lossy().to_string()),
        extension_count,
        mcp_count,
        settings_count,
        warnings,
    }
}

pub fn detect_all() -> Vec<IdeDetection> {
    IDES.iter().map(detect_one).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expand_replaces_user_profile() {
        // SAFETY：测试内单线程设置环境变量，不影响其他线程读取。
        unsafe { std::env::set_var("USERPROFILE", "C:\\Users\\tester") };
        let path = expand("%USERPROFILE%/.vscode/extensions");
        assert_eq!(path.to_string_lossy(), "C:\\Users\\tester\\.vscode\\extensions");
    }

    #[test]
    fn expand_handles_tilde_prefix() {
        // SAFETY：测试内单线程设置环境变量，不影响其他线程读取。
        unsafe { std::env::set_var("USERPROFILE", "C:\\Users\\tester") };
        let path = expand("~/.cursor/mcp.json");
        assert_eq!(path.to_string_lossy(), "C:\\Users\\tester\\.cursor\\mcp.json");
    }

    #[test]
    fn specs_use_expected_mcp_keys() {
        assert_eq!(spec_by_id("vscode").unwrap().mcp_key, "servers");
        for id in ["cursor", "qoder-cn", "codebuddy"] {
            assert_eq!(spec_by_id(id).unwrap().mcp_key, "mcpServers");
        }
    }
}
