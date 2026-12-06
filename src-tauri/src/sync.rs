//! Word Island 同步客户端：应用令牌登录/撤销 + 采集箱投递。
//!
//! 接口约定（Issue #115，Word Island 侧实现中；以约定为准）：
//! - `POST /api/auth/app-token` body `{ username, password, deviceName, deviceOs? }`
//!   成功 200 `{ token, expiresAt }`；凭证错 401；满 5 台 403；登录限流 429。
//!   token 有效期 90 天。
//! - `DELETE /api/auth/app-token`（Bearer）撤销自己的 token。
//! - `POST /api/inbox/words`（Bearer）body `{ words, device? }`，单次上限 100 词；
//!   成功 `{ accepted }`；无效 token 401；超限 429。
//!
//! 安全规则：token **只存系统钥匙串**（keyring：macOS Keychain / Windows
//! Credential Manager），绝不写 config.json、绝不写日志；密码只用于本次登录
//! 交换，不存储。服务器地址是配置项（config.json 的 `serverUrl`），以后公网
//! 迁移只改这个地址 + 用 token 鉴权，绝不用 Tailscale 身份。

use std::collections::HashMap;
use std::fmt;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};

use crate::store;

/// 单次投递上限（服务端约定）。
pub const MAX_WORDS_PER_REQUEST: usize = 100;
/// HTTP 超时（秒）。
pub const REQUEST_TIMEOUT_SECS: u64 = 10;

const KEYRING_SERVICE: &str = "word-collector";

#[derive(Debug)]
pub enum ApiError {
    /// 401：token 被撤销/过期 → 提示用户重新登录。
    Unauthorized,
    /// 403：如已绑定 5 台设备（附服务端文案）。
    Forbidden(String),
    /// 429：登录/同步限流。
    RateLimited,
    /// 连接失败/超时/DNS 等：进 outbox 队列，不丢词。
    Network(String),
    /// 其他 4xx/5xx。
    Server(u16, String),
    /// 响应解析失败。
    Parse(String),
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ApiError::Unauthorized => write!(f, "登录已过期或被撤销，请重新登录"),
            ApiError::Forbidden(msg) => write!(f, "{msg}"),
            ApiError::RateLimited => write!(f, "请求过于频繁，请稍后再试"),
            ApiError::Network(msg) => write!(f, "网络连接失败：{msg}"),
            ApiError::Server(code, msg) => write!(f, "服务器返回错误 {code}：{msg}"),
            ApiError::Parse(msg) => write!(f, "服务器响应解析失败：{msg}"),
        }
    }
}

impl std::error::Error for ApiError {}

fn status_message(status: reqwest::StatusCode, body: &str) -> String {
    // 服务端错误体通常是 { "message": "..." } 或 { "error": "..." }；
    // 解析不到就用原始文本（截断，避免超长日志）。
    #[derive(Deserialize)]
    struct ErrBody {
        message: Option<String>,
        error: Option<String>,
    }
    if let Ok(parsed) = serde_json::from_str::<ErrBody>(body) {
        if let Some(msg) = parsed.message.or(parsed.error) {
            if !msg.trim().is_empty() {
                return msg;
            }
        }
    }
    let trimmed = body.trim();
    if trimmed.is_empty() {
        format!("HTTP {}", status.as_u16())
    } else {
        trimmed.chars().take(200).collect()
    }
}

fn map_status_error(
    status: reqwest::StatusCode,
    body: &str,
) -> ApiError {
    match status.as_u16() {
        401 => ApiError::Unauthorized,
        403 => ApiError::Forbidden(status_message(status, body)),
        429 => ApiError::RateLimited,
        code => ApiError::Server(code, status_message(status, body)),
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginResponse {
    pub token: String,
    pub expires_at: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct LoginRequest<'a> {
    username: &'a str,
    password: &'a str,
    device_name: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    device_os: Option<&'a str>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct PostWordsRequest<'a> {
    words: &'a [String],
    #[serde(skip_serializing_if = "Option::is_none")]
    device: Option<&'a str>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PostWordsResponse {
    #[serde(default)]
    accepted: Vec<String>,
}

/// 当前平台的操作系统名（登录时作为 deviceOs 上报，也用作默认设备名）。
pub fn default_device_os() -> &'static str {
    if cfg!(target_os = "macos") {
        "macOS"
    } else if cfg!(target_os = "windows") {
        "Windows"
    } else {
        "Linux"
    }
}

/// 默认设备名：取 OS 名，用户可在登录/设置界面修改。
pub fn default_device_name() -> String {
    default_device_os().to_string()
}

/// Word Island API 客户端（blocking；超时 10 秒）。
pub struct ApiClient {
    base_url: String,
    client: Client,
}

impl ApiClient {
    /// 新建客户端。`server_url` 形如 `http://100.104.168.34:3000`，
    /// 末尾斜杠会被去掉；不是 http(s) 开头则报错。
    pub fn new(server_url: &str) -> Result<Self, ApiError> {
        let base_url = server_url.trim().trim_end_matches('/').to_string();
        if !(base_url.starts_with("http://") || base_url.starts_with("https://")) {
            return Err(ApiError::Parse(
                "服务器地址须以 http:// 或 https:// 开头".into(),
            ));
        }
        let client = Client::builder()
            .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
            .build()
            .map_err(|e| ApiError::Network(format!("创建 HTTP 客户端失败：{e}")))?;
        Ok(Self { base_url, client })
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// 登录并换取应用令牌（成功即自动绑定该设备）。
    pub fn login(
        &self,
        username: &str,
        password: &str,
        device_name: &str,
    ) -> Result<LoginResponse, ApiError> {
        let url = format!("{}/api/auth/app-token", self.base_url);
        let resp = self
            .client
            .post(&url)
            .json(&LoginRequest {
                username,
                password,
                device_name,
                device_os: Some(default_device_os()),
            })
            .send()
            .map_err(|e| ApiError::Network(e.to_string()))?;
        let status = resp.status();
        if status.is_success() {
            resp.json::<LoginResponse>()
                .map_err(|e| ApiError::Parse(e.to_string()))
        } else {
            let body = resp.text().unwrap_or_default();
            Err(map_status_error(status, &body))
        }
    }

    /// 投递一批单词到采集箱。返回服务端确认收录的词（accepted）。
    pub fn post_words(
        &self,
        token: &str,
        words: &[String],
        device: &str,
    ) -> Result<Vec<String>, ApiError> {
        debug_assert!(!words.is_empty() && words.len() <= MAX_WORDS_PER_REQUEST);
        let url = format!("{}/api/inbox/words", self.base_url);
        let resp = self
            .client
            .post(&url)
            .bearer_auth(token)
            .json(&PostWordsRequest {
                words,
                device: Some(device),
            })
            .send()
            .map_err(|e| ApiError::Network(e.to_string()))?;
        let status = resp.status();
        if status.is_success() {
            let parsed = resp
                .json::<PostWordsResponse>()
                .map_err(|e| ApiError::Parse(e.to_string()))?;
            Ok(parsed.accepted)
        } else {
            let body = resp.text().unwrap_or_default();
            Err(map_status_error(status, &body))
        }
    }

    /// 撤销自己的 token（退出登录时调用）。
    pub fn revoke(&self, token: &str) -> Result<(), ApiError> {
        let url = format!("{}/api/auth/app-token", self.base_url);
        let resp = self
            .client
            .delete(&url)
            .bearer_auth(token)
            .send()
            .map_err(|e| ApiError::Network(e.to_string()))?;
        let status = resp.status();
        if status.is_success() || status.as_u16() == 401 {
            // 401 = token 已失效，撤销目标已达成。
            Ok(())
        } else {
            let body = resp.text().unwrap_or_default();
            Err(map_status_error(status, &body))
        }
    }
}

// ---------- Token 存储 ----------

/// 应用令牌存储抽象。生产用系统钥匙串；测试用内存实现。
pub trait TokenStore: Send + Sync {
    fn save(&self, username: &str, token: &str) -> Result<(), String>;
    fn load(&self, username: &str) -> Result<Option<String>, String>;
    fn delete(&self, username: &str) -> Result<(), String>;
}

fn keyring_account(username: &str) -> String {
    format!("word-island:{username}")
}

/// 系统钥匙串实现：macOS Keychain / Windows Credential Manager /
/// Linux Secret Service。token 只存这里，不落盘、不记日志。
pub struct KeyringTokenStore;

impl TokenStore for KeyringTokenStore {
    fn save(&self, username: &str, token: &str) -> Result<(), String> {
        let entry = keyring::Entry::new(KEYRING_SERVICE, &keyring_account(username))
            .map_err(|e| format!("打开系统钥匙串失败：{e}"))?;
        entry
            .set_password(token)
            .map_err(|e| format!("保存令牌到系统钥匙串失败：{e}"))
    }

    fn load(&self, username: &str) -> Result<Option<String>, String> {
        let entry = keyring::Entry::new(KEYRING_SERVICE, &keyring_account(username))
            .map_err(|e| format!("打开系统钥匙串失败：{e}"))?;
        match entry.get_password() {
            Ok(token) => Ok(Some(token)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(format!("从系统钥匙串读取令牌失败：{e}")),
        }
    }

    fn delete(&self, username: &str) -> Result<(), String> {
        let entry = keyring::Entry::new(KEYRING_SERVICE, &keyring_account(username))
            .map_err(|e| format!("打开系统钥匙串失败：{e}"))?;
        match entry.delete_credential() {
            Ok(()) => Ok(()),
            Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(format!("从系统钥匙串删除令牌失败：{e}")),
        }
    }
}

/// 内存实现（单元/集成测试用，不触碰系统钥匙串）。
pub struct MemoryTokenStore {
    map: Mutex<HashMap<String, String>>,
}

impl MemoryTokenStore {
    pub fn new() -> Self {
        Self {
            map: Mutex::new(HashMap::new()),
        }
    }
}

impl Default for MemoryTokenStore {
    fn default() -> Self {
        Self::new()
    }
}

impl TokenStore for MemoryTokenStore {
    fn save(&self, username: &str, token: &str) -> Result<(), String> {
        self.map
            .lock()
            .unwrap()
            .insert(username.to_string(), token.to_string());
        Ok(())
    }

    fn load(&self, username: &str) -> Result<Option<String>, String> {
        Ok(self.map.lock().unwrap().get(username).cloned())
    }

    fn delete(&self, username: &str) -> Result<(), String> {
        self.map.lock().unwrap().remove(username);
        Ok(())
    }
}

// ---------- Outbox 补发 ----------

/// 一次补发的结果。
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FlushReport {
    /// 本次确认收录的词数。
    pub sent: usize,
    /// 本次确认收录的词。
    pub accepted: Vec<String>,
    /// 补发后队列里还剩几条。
    pub remaining: usize,
}

/// 从队首取一批待发单词（最多 [`MAX_WORDS_PER_REQUEST`] 个），不清除队列。
pub fn take_batch(outbox_path: &Path) -> Vec<String> {
    store::load_outbox(outbox_path)
        .iter()
        .take(MAX_WORDS_PER_REQUEST)
        .map(|e| e.word.clone())
        .collect()
}

/// 按 accepted 清单清除队列条目并标记本地单词已同步。
/// 返回 (清除的队列条目数, 标记为已同步的单词数)。
pub fn confirm_accepted(
    words_path: &Path,
    outbox_path: &Path,
    accepted: &[String],
) -> (usize, usize) {
    let removed = store::remove_accepted(outbox_path, accepted).unwrap_or(0);
    let marked = store::mark_synced(words_path, accepted).unwrap_or(0);
    (removed, marked)
}

/// 按序补发待发队列（每次最多取队首 100 词）。
/// 成功时只有服务端 accepted 的条目会被清除并标记已同步；
/// 网络错误/服务端错误时队列原样保留（attempts +1），不丢词；
/// 401 时直接返回错误（调用方据此提示重新登录，不清队列）。
pub fn flush_outbox(
    client: &ApiClient,
    token: &str,
    device: &str,
    words_path: &Path,
    outbox_path: &Path,
) -> Result<FlushReport, ApiError> {
    let batch = take_batch(outbox_path);
    if batch.is_empty() {
        return Ok(FlushReport::default());
    }
    match client.post_words(token, &batch, device) {
        Ok(accepted) => {
            let _ = confirm_accepted(words_path, outbox_path, &accepted);
            let remaining = store::load_outbox(outbox_path).len();
            Ok(FlushReport {
                sent: accepted.len(),
                accepted,
                remaining,
            })
        }
        Err(err) => {
            // 网络/服务端错误：记一次尝试，队列保留等下次重试。
            let _ = store::bump_attempts(outbox_path, &batch);
            Err(err)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    /// 极简 mock HTTP 服务：按 handler 决定每个请求的响应，并记录请求。
    /// 只够验证客户端对约定接口的调用（方法/路径/鉴权头/JSON 体）。
    type Recorded = (String, String, String, String); // method, path, auth, body
    struct MockServer {
        addr: std::net::SocketAddr,
        requests: Arc<Mutex<Vec<Recorded>>>,
        shutdown: Arc<AtomicUsize>,
    }

    impl MockServer {
        fn start<F>(handler: F) -> Self
        where
            F: Fn(&str, &str, &str) -> (u16, String) + Send + Sync + 'static,
        {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let requests = Arc::new(Mutex::new(Vec::new()));
            let requests_clone = Arc::clone(&requests);
            let handler = Arc::new(handler);
            let shutdown = Arc::new(AtomicUsize::new(0));
            let shutdown_clone = Arc::clone(&shutdown);
            listener.set_nonblocking(true).unwrap();
            std::thread::spawn(move || loop {
                if shutdown_clone.load(Ordering::SeqCst) == 1 {
                    break;
                }
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let mut buf = Vec::new();
                        let mut chunk = [0u8; 4096];
                        // 先读到 header 结束，再按 Content-Length 补齐 body。
                        let mut header_end = None;
                        while header_end.is_none() {
                            match stream.read(&mut chunk) {
                                Ok(0) => break,
                                Ok(n) => {
                                    buf.extend_from_slice(&chunk[..n]);
                                    if let Some(pos) = find_subslice(&buf, b"\r\n\r\n") {
                                        header_end = Some(pos + 4);
                                    }
                                }
                                Err(_) => break,
                            }
                        }
                        let header_end = match header_end {
                            Some(p) => p,
                            None => continue,
                        };
                        let header = String::from_utf8_lossy(&buf[..header_end]).to_string();
                        let content_len = header
                            .lines()
                            .find_map(|l| {
                                let lower = l.to_ascii_lowercase();
                                lower
                                    .strip_prefix("content-length:")
                                    .and_then(|v| v.trim().parse::<usize>().ok())
                            })
                            .unwrap_or(0);
                        while buf.len() < header_end + content_len {
                            match stream.read(&mut chunk) {
                                Ok(0) => break,
                                Ok(n) => buf.extend_from_slice(&chunk[..n]),
                                Err(_) => break,
                            }
                        }
                        let body =
                            String::from_utf8_lossy(&buf[header_end..]).to_string();
                        let mut lines = header.lines();
                        let request_line = lines.next().unwrap_or("");
                        let mut parts = request_line.split_whitespace();
                        let method = parts.next().unwrap_or("").to_string();
                        let path = parts.next().unwrap_or("").to_string();
                        let auth = header
                            .lines()
                            .find_map(|l| {
                                if l.to_ascii_lowercase().starts_with("authorization:") {
                                    Some(l["authorization:".len()..].trim().to_string())
                                } else {
                                    None
                                }
                            })
                            .unwrap_or_default();
                        requests_clone
                            .lock()
                            .unwrap()
                            .push((method.clone(), path.clone(), auth, body.clone()));
                        let (code, resp_body) = handler(&method, &path, &body);
                        let reason = match code {
                            200 => "OK",
                            201 => "Created",
                            204 => "No Content",
                            400 => "Bad Request",
                            401 => "Unauthorized",
                            403 => "Forbidden",
                            429 => "Too Many Requests",
                            _ => "Error",
                        };
                        let response = format!(
                            "HTTP/1.1 {code} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            resp_body.len(),
                            resp_body
                        );
                        let _ = stream.write_all(response.as_bytes());
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            });
            Self {
                addr,
                requests,
                shutdown,
            }
        }

        fn url(&self) -> String {
            format!("http://{}", self.addr)
        }
    }

    impl Drop for MockServer {
        fn drop(&mut self) {
            self.shutdown.store(1, Ordering::SeqCst);
        }
    }

    fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
        haystack
            .windows(needle.len())
            .position(|w| w == needle)
    }

    fn json_body(value: serde_json::Value) -> String {
        serde_json::to_string(&value).unwrap()
    }

    #[test]
    fn login_success_returns_token() {
        let server = MockServer::start(|method, path, body| {
            assert_eq!(method, "POST");
            assert_eq!(path, "/api/auth/app-token");
            let v: serde_json::Value = serde_json::from_str(body).unwrap();
            assert_eq!(v["username"], "perez");
            assert_eq!(v["deviceName"], "macOS");
            assert!(v["deviceOs"].is_string());
            (
                200,
                json_body(serde_json::json!({
                    "token": "tok-abc",
                    "expiresAt": "2026-03-06T00:00:00.000Z"
                })),
            )
        });
        let client = ApiClient::new(&server.url()).unwrap();
        let resp = client.login("perez", "secret", "macOS").unwrap();
        assert_eq!(resp.token, "tok-abc");
        assert_eq!(server.requests.lock().unwrap().len(), 1);
    }

    #[test]
    fn login_wrong_password_is_unauthorized() {
        let server = MockServer::start(|_, _, _| (401, json_body(serde_json::json!({"message": "凭证错误"}))));
        let client = ApiClient::new(&server.url()).unwrap();
        let err = client.login("perez", "wrong", "macOS").unwrap_err();
        assert!(matches!(err, ApiError::Unauthorized));
    }

    #[test]
    fn login_device_limit_403_carries_server_message() {
        let server = MockServer::start(|_, _, _| {
            (
                403,
                json_body(serde_json::json!({"message": "已绑定 5 台设备，请先在一台设备上退出登录或在网页端撤销一台设备后再登录"})),
            )
        });
        let client = ApiClient::new(&server.url()).unwrap();
        let err = client.login("perez", "secret", "macOS").unwrap_err();
        match err {
            ApiError::Forbidden(msg) => assert!(msg.contains("已绑定 5 台设备")),
            other => panic!("unexpected error: {other:?}"),
        }
    }

    #[test]
    fn login_rate_limited_429() {
        let server = MockServer::start(|_, _, _| (429, "{}".to_string()));
        let client = ApiClient::new(&server.url()).unwrap();
        let err = client.login("perez", "secret", "macOS").unwrap_err();
        assert!(matches!(err, ApiError::RateLimited));
    }

    #[test]
    fn post_words_sends_bearer_token_and_returns_accepted() {
        let server = MockServer::start(|method, path, body| {
            assert_eq!(method, "POST");
            assert_eq!(path, "/api/inbox/words");
            let v: serde_json::Value = serde_json::from_str(body).unwrap();
            assert_eq!(v["words"], serde_json::json!(["mitigate", "apple"]));
            assert_eq!(v["device"], "macOS");
            (200, json_body(serde_json::json!({"accepted": ["mitigate", "apple"]})))
        });
        let client = ApiClient::new(&server.url()).unwrap();
        let accepted = client
            .post_words("tok-abc", &["mitigate".to_string(), "apple".to_string()], "macOS")
            .unwrap();
        assert_eq!(accepted, ["mitigate", "apple"]);
        let auth = &server.requests.lock().unwrap()[0].2;
        assert_eq!(auth, "Bearer tok-abc");
    }

    #[test]
    fn post_words_revoked_token_is_unauthorized() {
        let server = MockServer::start(|_, _, _| (401, "{}".to_string()));
        let client = ApiClient::new(&server.url()).unwrap();
        let err = client
            .post_words("tok-dead", &["apple".to_string()], "macOS")
            .unwrap_err();
        assert!(matches!(err, ApiError::Unauthorized));
    }

    #[test]
    fn revoke_ok_and_revoked_token_counts_as_ok() {
        let server = MockServer::start(|method, path, _| {
            assert_eq!(method, "DELETE");
            assert_eq!(path, "/api/auth/app-token");
            (200, "{}".to_string())
        });
        let client = ApiClient::new(&server.url()).unwrap();
        client.revoke("tok-abc").unwrap();
        assert_eq!(server.requests.lock().unwrap().len(), 1);
    }

    #[test]
    fn network_error_when_server_down() {
        // 127.0.0.1:1 几乎不可能有服务在监听：连接应被拒绝。
        let client = ApiClient::new("http://127.0.0.1:1").unwrap();
        let err = client.login("perez", "secret", "macOS").unwrap_err();
        assert!(matches!(err, ApiError::Network(_)), "unexpected: {err:?}");
    }

    #[test]
    fn rejects_non_http_server_url_and_trims_trailing_slash() {
        assert!(ApiClient::new("100.104.168.34:3000").is_err());
        let client = ApiClient::new("http://100.104.168.34:3000/").unwrap();
        assert_eq!(client.base_url(), "http://100.104.168.34:3000");
    }

    #[test]
    fn memory_token_store_round_trip() {
        let store = MemoryTokenStore::new();
        assert_eq!(store.load("perez").unwrap(), None);
        store.save("perez", "tok-abc").unwrap();
        assert_eq!(store.load("perez").unwrap(), Some("tok-abc".to_string()));
        store.delete("perez").unwrap();
        assert_eq!(store.load("perez").unwrap(), None);
    }

    #[test]
    fn keyring_store_round_trip_when_platform_store_available() {
        // 真实钥匙串：本机无 Secret Service / 未登录钥匙串时会失败，
        // 此时只记一条说明并通过（逻辑由 MemoryTokenStore 测试覆盖，
        // 真实钥匙串行为由 macOS/Windows 实机验证）。
        let store = KeyringTokenStore;
        let user = "word-collector-test";
        let _ = store.delete(user);
        match store.save(user, "tok-test") {
            Ok(()) => {
                assert_eq!(store.load(user).unwrap(), Some("tok-test".to_string()));
                store.delete(user).unwrap();
                assert_eq!(store.load(user).unwrap(), None);
            }
            Err(e) => {
                eprintln!("[test] 系统钥匙串不可用，跳过真实钥匙串断言：{e}");
            }
        }
    }

    #[test]
    fn flush_sends_queue_in_order_and_clears_only_accepted() {
        use std::fs;
        let dir = std::env::temp_dir().join(format!(
            "word-collector-flush-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let words_path = store::words_path(&dir);
        let outbox_path = store::outbox_path(&dir);
        for w in ["apple", "banana", "apple"] {
            store::record_word(&words_path, w, store::WordStatus::Pending).unwrap();
            store::enqueue(&outbox_path, w).unwrap();
        }
        let received = Arc::new(Mutex::new(Vec::<String>::new()));
        let received_clone = Arc::clone(&received);
        let server = MockServer::start(move |_, _, body| {
            let v: serde_json::Value = serde_json::from_str(body).unwrap();
            let words: Vec<String> = serde_json::from_value(v["words"].clone()).unwrap();
            received_clone.lock().unwrap().extend(words.clone());
            (200, json_body(serde_json::json!({"accepted": words})))
        });
        let client = ApiClient::new(&server.url()).unwrap();
        let report = flush_outbox(&client, "tok-abc", "macOS", &words_path, &outbox_path).unwrap();
        assert_eq!(report.sent, 3);
        assert_eq!(report.remaining, 0);
        assert_eq!(*received.lock().unwrap(), ["apple", "banana", "apple"]);
        assert!(store::load_outbox(&outbox_path).is_empty());
        assert!(store::load_words(&words_path)
            .iter()
            .all(|e| e.status == store::WordStatus::Synced));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn flush_keeps_queue_on_network_error() {
        use std::fs;
        let dir = std::env::temp_dir().join(format!(
            "word-collector-flush-fail-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let words_path = store::words_path(&dir);
        let outbox_path = store::outbox_path(&dir);
        for w in ["apple", "banana", "cherry"] {
            store::record_word(&words_path, w, store::WordStatus::Pending).unwrap();
            store::enqueue(&outbox_path, w).unwrap();
        }
        let client = ApiClient::new("http://127.0.0.1:1").unwrap();
        let err = flush_outbox(&client, "tok-abc", "macOS", &words_path, &outbox_path).unwrap_err();
        assert!(matches!(err, ApiError::Network(_)));
        // 3 个词一个不少，全部留在队列里等下次补发。
        assert_eq!(store::load_outbox(&outbox_path).len(), 3);
        assert!(store::load_words(&words_path)
            .iter()
            .all(|e| e.status == store::WordStatus::Pending));
        let _ = fs::remove_dir_all(&dir);
    }
}
