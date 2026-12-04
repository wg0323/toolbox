use std::path::Path;
use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

use crate::cli::CREATE_NO_WINDOW;

/// 删除旧链接。只处理链接本身，绝不删除真实目录里的内容。
pub fn remove_link(link: &Path) -> Result<(), String> {
    match std::fs::symlink_metadata(link) {
        Err(_) => Ok(()),
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                std::fs::remove_dir(link)
                    .map_err(|e| format!("删除旧链接失败（{}）：{e}", link.display()))
            } else if meta.is_dir() {
                Err(format!(
                    "{} 已存在且不是链接，请先手动处理后再切换",
                    link.display()
                ))
            } else {
                Err(format!("{} 已存在同名文件，请先手动处理", link.display()))
            }
        }
    }
}

/// 用目录 junction（mklink /J）建立链接，用户目录内无需管理员权限。
pub fn ensure_junction(link: &Path, target: &Path) -> Result<(), String> {
    if !target.is_dir() {
        return Err(format!("目标目录不存在：{}", target.display()));
    }
    if let Some(parent) = link.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建链接父目录失败：{e}"))?;
    }
    remove_link(link)?;
    let mut cmd = Command::new("cmd");
    cmd.args(["/C", "mklink", "/J"]).arg(link).arg(target);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let output = cmd
        .output()
        .map_err(|e| format!("创建目录链接失败：{e}"))?;
    if !output.status.success() {
        let text = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "创建目录链接失败（{} -> {}）：{}。若目录被占用请先结束相关进程",
            link.display(),
            target.display(),
            text.trim()
        ));
    }
    Ok(())
}
