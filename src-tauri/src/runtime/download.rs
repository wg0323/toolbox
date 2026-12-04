use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};
use tauri::AppHandle;

use crate::tasks;

fn client() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .connect_timeout(Duration::from_secs(20))
        .user_agent("Toolbox/0.1")
        .build()
        .map_err(|e| format!("初始化网络客户端失败：{e}"))
}

fn net_error(url: &str, error: &reqwest::Error) -> String {
    let hint = if error.is_timeout() {
        "请求超时"
    } else if error.is_connect() {
        "无法连接"
    } else {
        "请求失败"
    };
    format!("{hint}：{url}（{error}）。网络受限时可切换下载源后重试")
}

pub fn fetch_text(url: &str) -> Result<String, String> {
    let response = client()?
        .get(url)
        .timeout(Duration::from_secs(30))
        .send()
        .map_err(|e| net_error(url, &e))?;
    let response = response.error_for_status().map_err(|e| net_error(url, &e))?;
    response
        .text()
        .map_err(|e| format!("读取响应失败（{url}）：{e}"))
}

pub fn fetch_json<T: DeserializeOwned>(url: &str) -> Result<T, String> {
    let text = fetch_text(url)?;
    serde_json::from_str(&text).map_err(|e| format!("解析响应失败（{url}）：{e}"))
}

/// 下载文件并返回 sha256 十六进制摘要。进度通过 task 事件按行上报。
pub fn download(
    app: &AppHandle,
    task_id: &str,
    url: &str,
    dest: &Path,
    cancel: &AtomicBool,
) -> Result<String, String> {
    if let Some(dir) = dest.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("创建下载目录失败：{e}"))?;
    }
    let name = dest
        .file_name()
        .map(|value| value.to_string_lossy().to_string())
        .unwrap_or_else(|| "安装包".to_string());
    tasks::emit_line(app, task_id, format!("下载 {name}…"));

    let mut last_error = String::new();
    for attempt in 0..3 {
        if attempt > 0 {
            if cancel.load(Ordering::SeqCst) {
                return Err("任务已取消".into());
            }
            tasks::emit_line(
                app,
                task_id,
                format!("下载中断，正在重试（{}/3）…", attempt + 1),
            );
            std::thread::sleep(Duration::from_secs(1));
        }
        match download_once(app, task_id, url, dest, cancel, &name) {
            Ok(hash) => return Ok(hash),
            Err(error) => {
                let _ = std::fs::remove_file(dest);
                if cancel.load(Ordering::SeqCst) {
                    return Err("任务已取消".into());
                }
                last_error = error;
            }
        }
    }
    Err(format!(
        "{last_error}。已自动重试 3 次仍失败，可切换下载源后重试"
    ))
}

fn download_once(
    app: &AppHandle,
    task_id: &str,
    url: &str,
    dest: &Path,
    cancel: &AtomicBool,
    name: &str,
) -> Result<String, String> {
    let response = client()?
        .get(url)
        .header(reqwest::header::ACCEPT_ENCODING, "identity")
        .timeout(Duration::from_secs(1200))
        .send()
        .map_err(|e| net_error(url, &e))?;
    let mut response = response.error_for_status().map_err(|e| net_error(url, &e))?;
    let total = response.content_length().unwrap_or(0);
    let mut file = std::fs::File::create(dest).map_err(|e| format!("创建下载文件失败：{e}"))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    let mut written: u64 = 0;
    let started = Instant::now();
    let mut last_report = Instant::now();
    let mut last_percent: Option<u64> = None;

    loop {
        if cancel.load(Ordering::SeqCst) {
            return Err("任务已取消".into());
        }
        let size = response
            .read(&mut buffer)
            .map_err(|e| format!("读取下载数据失败：{e}"))?;
        if size == 0 {
            break;
        }
        file.write_all(&buffer[..size])
            .map_err(|e| format!("写入下载文件失败：{e}"))?;
        hasher.update(&buffer[..size]);
        written += size as u64;
        if last_report.elapsed() >= Duration::from_millis(300) {
            let percent = if total > 0 {
                written * 100 / total
            } else {
                written / (2 * 1024 * 1024)
            };
            if last_percent != Some(percent) {
                let line = if total > 0 {
                    format!("下载 {name} {percent}%")
                } else {
                    format!("下载 {name} {:.1} MB", written as f64 / 1048576.0)
                };
                tasks::emit_line(app, task_id, line);
                last_percent = Some(percent);
            }
            last_report = Instant::now();
        }
    }
    let _ = file.flush();
    drop(file);

    let elapsed = started.elapsed().as_secs_f64().max(0.1);
    tasks::emit_line(
        app,
        task_id,
        format!(
            "下载完成：{:.1} MB，用时 {:.1} 秒",
            written as f64 / 1048576.0,
            elapsed
        ),
    );
    Ok(format!("{:x}", hasher.finalize()))
}

/// 解压 zip 到临时目录，返回唯一的顶层目录。
pub fn extract_zip(archive: &Path, dest: &Path) -> Result<PathBuf, String> {
    if dest.exists() {
        std::fs::remove_dir_all(dest).map_err(|e| format!("清理临时目录失败：{e}"))?;
    }
    std::fs::create_dir_all(dest).map_err(|e| format!("创建解压目录失败：{e}"))?;

    let file = std::fs::File::open(archive).map_err(|e| format!("打开压缩包失败：{e}"))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("解析压缩包失败：{e}"))?;
    for index in 0..zip.len() {
        let mut entry = zip
            .by_index(index)
            .map_err(|e| format!("读取压缩包条目失败：{e}"))?;
        let Some(relative) = entry.enclosed_name() else {
            continue;
        };
        let output = dest.join(relative);
        if entry.is_dir() {
            std::fs::create_dir_all(&output).map_err(|e| format!("创建目录失败：{e}"))?;
        } else {
            if let Some(parent) = output.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败：{e}"))?;
            }
            let mut target =
                std::fs::File::create(&output).map_err(|e| format!("写入文件失败：{e}"))?;
            std::io::copy(&mut entry, &mut target)
                .map_err(|e| format!("解压文件失败：{e}"))?;
        }
    }

    let mut roots: Vec<PathBuf> = std::fs::read_dir(dest)
        .map_err(|e| format!("读取解压目录失败：{e}"))?
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.path())
        .collect();
    roots.sort();
    if roots.len() == 1 {
        Ok(roots.remove(0))
    } else {
        Err("压缩包结构异常：未找到唯一的顶层目录".into())
    }
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// 把解压出的版本目录移入 store。Windows 上刚解压的目录可能被杀毒软件或资源管理器
/// 短暂占用，直接 rename 会报 os error 5，这里重试并回退到复制。
pub fn move_dir(from: &Path, to: &Path) -> Result<(), String> {
    let mut last_error = None;
    for attempt in 0..5 {
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(error) => {
                last_error = Some(error);
                std::thread::sleep(Duration::from_millis(200 * (attempt + 1) as u64));
            }
        }
    }
    if copy_dir(from, to).is_ok() {
        let _ = std::fs::remove_dir_all(from);
        return Ok(());
    }
    Err(format!(
        "移动到版本目录失败：{}。目标可能被杀毒软件或资源管理器占用，请关闭占用后重试（目标：{}）",
        last_error
            .map(|error| error.to_string())
            .unwrap_or_default(),
        to.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_directory_or_falls_back_to_copy() {
        let base = std::env::temp_dir().join(format!("toolbox-move-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let source = base.join("source");
        let target = base.join("target");
        std::fs::create_dir_all(source.join("bin")).unwrap();
        std::fs::write(source.join("bin").join("java.exe"), b"stub").unwrap();
        move_dir(&source, &target).unwrap();
        assert!(target.join("bin").join("java.exe").is_file());
        assert!(!source.exists());
        let _ = std::fs::remove_dir_all(&base);
    }
}
