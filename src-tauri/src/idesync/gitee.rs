use std::time::Duration;

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use serde_json::Value;

use super::model::GiteeConfig;

const API_BASE: &str = "https://gitee.com/api/v5";

pub struct GiteeClient {
    cfg: GiteeConfig,
    client: reqwest::blocking::Client,
}

impl GiteeClient {
    pub fn new(cfg: GiteeConfig) -> Result<Self, String> {
        if !cfg.is_configured() {
            return Err("尚未配置 Gitee 仓库或私人令牌".into());
        }
        let client = reqwest::blocking::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(20))
            .user_agent("Toolbox/0.1")
            .build()
            .map_err(|e| format!("初始化网络客户端失败：{e}"))?;
        Ok(Self { cfg, client })
    }

    fn contents_url(&self) -> String {
        format!(
            "{API_BASE}/repos/{}/{}/contents/{}",
            self.cfg.owner.trim(),
            self.cfg.repo.trim(),
            self.cfg.path.trim()
        )
    }

    fn net_error(&self, action: &str, error: &reqwest::Error) -> String {
        let hint = if error.is_timeout() {
            "请求超时"
        } else if error.is_connect() {
            "无法连接 gitee.com"
        } else {
            "请求失败"
        };
        format!("{action}失败（{hint}）：{error}")
    }

    fn error_from_response(&self, action: &str, response: reqwest::blocking::Response) -> String {
        let status = response.status();
        let body = response.text().unwrap_or_default();
        let message = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|value| value.get("message").and_then(|v| v.as_str()).map(str::to_string))
            .unwrap_or(body);
        match status.as_u16() {
            401 | 403 => format!("{action}失败：令牌无效或权限不足（需 projects 权限）。{message}"),
            404 => format!("{action}失败：仓库或文件不存在。{message}"),
            409 => format!("{action}失败：云端已被其他机器更新，请重新同步后再试。{message}"),
            code => format!("{action}失败（HTTP {code}）：{message}"),
        }
    }

    /// 验证仓库与令牌可用，返回仓库全名与默认分支说明。
    pub fn verify_repo(&self) -> Result<String, String> {
        let url = format!(
            "{API_BASE}/repos/{}/{}?access_token={}",
            self.cfg.owner.trim(),
            self.cfg.repo.trim(),
            self.cfg.token.trim()
        );
        let response = self
            .client
            .get(&url)
            .send()
            .map_err(|e| self.net_error("验证仓库", &e))?;
        if !response.status().is_success() {
            return Err(self.error_from_response("验证仓库", response));
        }
        let value: Value = response
            .json()
            .map_err(|e| format!("解析仓库信息失败：{e}"))?;
        let full_name = value
            .get("full_name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let private = value
            .get("private")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if !private {
            return Err("该仓库不是私有仓库：云端快照会包含 MCP 配置中的密钥，请改用私有仓库".into());
        }
        Ok(full_name)
    }

    /// 读取云端快照：返回 (内容, sha)。文件不存在时返回 None。
    pub fn get_snapshot(&self) -> Result<Option<(String, String)>, String> {
        let url = format!(
            "{}?access_token={}&ref={}",
            self.contents_url(),
            self.cfg.token.trim(),
            self.cfg.branch.trim()
        );
        let response = self
            .client
            .get(&url)
            .send()
            .map_err(|e| self.net_error("读取云端快照", &e))?;

        if response.status().as_u16() == 404 {
            return Ok(None);
        }
        if !response.status().is_success() {
            return Err(self.error_from_response("读取云端快照", response));
        }

        let value: Value = response
            .json()
            .map_err(|e| format!("解析云端快照响应失败：{e}"))?;
        let sha = value
            .get("sha")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let content = value
            .get("content")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .replace(['\n', '\r'], "");
        let bytes = BASE64
            .decode(content)
            .map_err(|e| format!("解码云端快照内容失败：{e}"))?;
        let text = String::from_utf8(bytes).map_err(|e| format!("云端快照不是有效的 UTF-8 文本：{e}"))?;
        Ok(Some((text, sha)))
    }

    /// 写入云端快照：文件不存在时用 POST 新建（空仓库/新文件 PUT 必须带 sha 会 400），
    /// 已存在时用 PUT 携带 sha 更新；内容以 base64 提交。
    pub fn put_snapshot(&self, content: &str, sha: Option<&str>, message: &str) -> Result<(), String> {
        let mut body = serde_json::json!({
            "access_token": self.cfg.token.trim(),
            "content": BASE64.encode(content),
            "message": message,
            "branch": self.cfg.branch.trim(),
        });
        let sha = sha.filter(|value| !value.is_empty());
        let (action, request) = match sha {
            Some(sha) => {
                body["sha"] = Value::String(sha.to_string());
                (
                    "更新云端快照",
                    self.client.put(self.contents_url()).json(&body),
                )
            }
            None => (
                "新建云端快照",
                self.client.post(self.contents_url()).json(&body),
            ),
        };
        let response = request
            .send()
            .map_err(|e| self.net_error(action, &e))?;
        if !response.status().is_success() {
            return Err(self.error_from_response(action, response));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_roundtrip_of_snapshot_text() {
        let text = r#"{"schema":1,"ides":{"vscode":{"extensions":[]}}}"#;
        let encoded = BASE64.encode(text);
        let decoded = BASE64.decode(encoded).unwrap();
        assert_eq!(String::from_utf8(decoded).unwrap(), text);
    }

    #[test]
    fn unconfigured_client_is_rejected() {
        let result = GiteeClient::new(GiteeConfig::default());
        assert!(result.is_err());
    }
}
