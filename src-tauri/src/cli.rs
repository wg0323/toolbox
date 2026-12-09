use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::model::CliOutput;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn run(program: &PathBuf, args: &[&str], timeout: Duration) -> Result<CliOutput, String> {
    run_with_cancel(program, args, timeout, None)
}

pub fn run_with_cancel(
    program: &PathBuf,
    args: &[&str],
    timeout: Duration,
    cancel: Option<&AtomicBool>,
) -> Result<CliOutput, String> {
    if !program.is_file() {
        return Err(format!("找不到可执行文件：{}", program.display()));
    }

    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    wait_output(cmd, &program.display().to_string(), timeout, cancel)
}

/// 通过 `cmd.exe /c` 执行完整命令行，用于 .cmd 包装器（如 code.cmd / qoder-cn.cmd）。
#[cfg(windows)]
pub fn run_cmd_line(
    cmdline: &str,
    timeout: Duration,
    cancel: Option<&AtomicBool>,
) -> Result<CliOutput, String> {
    let comspec =
        std::env::var("COMSPEC").unwrap_or_else(|_| "C:\\Windows\\System32\\cmd.exe".to_string());
    let mut cmd = Command::new(comspec);
    cmd.arg("/c");
    {
        use std::os::windows::process::CommandExt as _;
        cmd.raw_arg(cmdline);
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    wait_output(cmd, cmdline, timeout, cancel)
}

fn wait_output(
    mut cmd: Command,
    label: &str,
    timeout: Duration,
    cancel: Option<&AtomicBool>,
) -> Result<CliOutput, String> {
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("启动 {label} 失败：{e}"))?;

    let mut out_pipe = child.stdout.take().ok_or("无法读取标准输出")?;
    let mut err_pipe = child.stderr.take().ok_or("无法读取标准错误")?;

    let out_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = out_pipe.read_to_end(&mut buf);
        buf
    });
    let err_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = err_pipe.read_to_end(&mut buf);
        buf
    });

    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if cancel
                    .map(|flag| flag.load(Ordering::SeqCst))
                    .unwrap_or(false)
                {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = out_handle.join();
                    let _ = err_handle.join();
                    return Err("任务已取消".into());
                }
                if started.elapsed() > timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = out_handle.join();
                    let _ = err_handle.join();
                    return Err(format!("命令执行超时（{} 秒）", timeout.as_secs()));
                }
                std::thread::sleep(Duration::from_millis(40));
            }
            Err(e) => {
                let _ = child.kill();
                return Err(format!("等待进程失败：{e}"));
            }
        }
    };

    let stdout = decode(&out_handle.join().unwrap_or_default());
    let stderr = decode(&err_handle.join().unwrap_or_default());

    Ok(CliOutput {
        success: status.success(),
        code: status.code().unwrap_or(-1),
        stdout,
        stderr,
    })
}

pub fn decode(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).to_string()
}

pub fn find_tool(exe: &str, fallbacks: &[String]) -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let candidate = dir.join(exe);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    for raw in fallbacks {
        let candidate = PathBuf::from(raw);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

pub fn jvms_path() -> Option<PathBuf> {
    find_tool("jvms.exe", &["C:\\jvms\\jvms.exe".to_string()])
}

pub fn nvm_path() -> Option<PathBuf> {
    let appdata = std::env::var("APPDATA").unwrap_or_default();
    find_tool("nvm.exe", &[format!("{appdata}\\nvm\\nvm.exe")])
}

pub fn is_admin() -> bool {
    #[cfg(windows)]
    unsafe {
        windows::Win32::UI::Shell::IsUserAnAdmin().as_bool()
    }
    #[cfg(not(windows))]
    false
}

pub fn read_link(path: &str) -> Option<String> {
    std::fs::read_link(path)
        .ok()
        .map(|target| target.to_string_lossy().to_string())
}
