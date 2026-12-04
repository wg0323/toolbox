pub mod config;
pub mod download;
pub mod env;
pub mod layout;
pub mod link;

use layout::Tool;

pub fn require_admin(action: &str) -> Result<(), String> {
    if crate::cli::is_admin() {
        Ok(())
    } else {
        Err(format!(
            "{action}需要管理员权限：接管 jvms / nvm 的版本链接位于受保护目录。请点击右上角以管理员身份重启。"
        ))
    }
}

fn parse_tool(kind: &str) -> Result<Tool, String> {
    match kind {
        "jdk" => Ok(Tool::Jdk),
        "node" => Ok(Tool::Node),
        _ => Err("未知的运行时类型".into()),
    }
}

#[tauri::command]
pub fn runtime_init(kind: String) -> Result<(), String> {
    let tool = parse_tool(&kind)?;
    env::init_managed(tool)
}
