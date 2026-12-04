use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde::Serialize;
use tauri::{AppHandle, Emitter};

/// 记录进行中的原生任务（下载 / 安装）的取消标记。
pub struct Tasks(Mutex<HashMap<String, Arc<AtomicBool>>>);

impl Tasks {
    pub fn new() -> Self {
        Self(Mutex::new(HashMap::new()))
    }

    pub fn register(&self, task_id: &str) -> Arc<AtomicBool> {
        let flag = Arc::new(AtomicBool::new(false));
        self.0
            .lock()
            .unwrap()
            .insert(task_id.to_string(), flag.clone());
        flag
    }

    pub fn finish(&self, task_id: &str) {
        self.0.lock().unwrap().remove(task_id);
    }

    pub fn cancel(&self, task_id: &str) -> Result<(), String> {
        let flag = self.0.lock().unwrap().get(task_id).cloned();
        match flag {
            Some(flag) => {
                flag.store(true, Ordering::SeqCst);
                Ok(())
            }
            None => Err("任务不存在或已结束".into()),
        }
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct TaskEvent {
    task_id: String,
    kind: String,
    stream: String,
    line: Option<String>,
    code: Option<i32>,
    message: Option<String>,
}

pub fn emit_line(app: &AppHandle, task_id: &str, line: String) {
    let _ = app.emit(
        "task://event",
        TaskEvent {
            task_id: task_id.to_string(),
            kind: "line".into(),
            stream: "stdout".into(),
            line: Some(line),
            code: None,
            message: None,
        },
    );
}

pub fn emit_finish(app: &AppHandle, task_id: &str, result: Result<(), String>) {
    let event = match result {
        Ok(()) => TaskEvent {
            task_id: task_id.to_string(),
            kind: "done".into(),
            stream: String::new(),
            line: None,
            code: Some(0),
            message: None,
        },
        Err(message) => TaskEvent {
            task_id: task_id.to_string(),
            kind: "error".into(),
            stream: String::new(),
            line: None,
            code: None,
            message: Some(message),
        },
    };
    let _ = app.emit("task://event", event);
}
