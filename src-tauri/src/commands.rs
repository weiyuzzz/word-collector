//! Tauri 命令层 + 采集/通知/事件广播的共享入口。
//! 全局快捷键与托盘都调用 perform_capture；设置界面通过命令读写配置、
//! 登录/退出、模式切换、查看本地列表、手动补发。

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_notification::NotificationExt;

use crate::autostart;
use crate::collector;
use crate::config::{normalize_shortcut, sanitize_server_url, Config, SyncMode};
use crate::platform;
use crate::shortcut_conflict;
use crate::state::AppState;
use crate::store::{self, WordEntry, WordStatus};
use crate::sync::{self, ApiClient, ApiError, FlushReport, KeyringTokenStore, TokenStore};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeStatus {
    pub paused: bool,
    pub collected: usize,
    pub last_error: Option<String>,
    pub shortcut_display: String,
    pub accessibility_granted: bool,
    pub mode: SyncMode,
    pub pending_count: usize,
    pub needs_relogin: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthStatus {
    pub logged_in: bool,
    pub username: Option<String>,
    pub device_name: String,
    pub server_url: String,
    /// 最近一次成功联系过服务器（登录或同步 2xx）。界面只显示 连接/未连接。
    pub connected: bool,
    pub needs_relogin: bool,
    pub pending_count: usize,
}

fn emit_event(
    app: &AppHandle,
    kind: &str,
    word: Option<&str>,
    sync_status: Option<&str>,
    message: Option<&str>,
    total: usize,
) {
    let _ = app.emit(
        "collector-event",
        serde_json::json!({
            "kind": kind,
            "word": word,
            "syncStatus": sync_status,
            "message": message,
            "total": total,
        }),
    );
}

pub fn emit_error(app: &AppHandle, message: &str) {
    emit_event(app, "error", None, None, Some(message), 0);
}

fn emit_status_changed(app: &AppHandle) {
    let _ = app.emit("status-changed", serde_json::json!({}));
}

fn notify(app: &AppHandle, title: &str, body: &str) {
    let _ = app.notification().builder().title(title).body(body).show();
}

fn pending_count() -> usize {
    let dir = store::data_dir();
    store::load_outbox(&store::outbox_path(&dir)).len()
}

/// 从系统钥匙串读当前登录用户的 token（没有则返回 None；绝不记日志）。
fn load_token(state: &AppState) -> Result<Option<String>, String> {
    let username = state.config.lock().unwrap().username.clone();
    match username {
        Some(name) => KeyringTokenStore.load(&name),
        None => Ok(None),
    }
}

/// 补发待发队列（带 store 锁的文件操作分段加锁，网络请求本身不持锁）。
/// 返回 Ok 时已按 accepted 清单清除并标记；Err(Unauthorized) 表示需重新登录。
fn flush_outbox_inner(state: &AppState) -> Result<FlushReport, ApiError> {
    let cfg = state.config.lock().unwrap().clone();
    if cfg.mode == SyncMode::Local {
        // 本机模式：不发送，只汇报剩余数。
        return Ok(FlushReport {
            sent: 0,
            accepted: vec![],
            remaining: pending_count(),
        });
    }
    let token = match load_token(state) {
        Ok(Some(token)) => token,
        Ok(None) => return Err(ApiError::Unauthorized),
        Err(e) => return Err(ApiError::Parse(e)),
    };
    let client = ApiClient::new(&cfg.server_url)?;
    let dir = store::data_dir();
    let words_path = store::words_path(&dir);
    let outbox_path = store::outbox_path(&dir);

    let batch = {
        let _guard = state.acquire_store_lock();
        sync::take_batch(&outbox_path)
    };
    if batch.is_empty() {
        return Ok(FlushReport::default());
    }
    match client.post_words(&token, &batch, &cfg.device_name) {
        Ok(accepted) => {
            {
                let _guard = state.acquire_store_lock();
                let _ = sync::confirm_accepted(&words_path, &outbox_path, &accepted);
            }
            state.set_last_contact_ok(true);
            state.set_needs_relogin(false);
            Ok(FlushReport {
                sent: accepted.len(),
                accepted,
                remaining: pending_count(),
            })
        }
        Err(err) => {
            if matches!(err, ApiError::Unauthorized) {
                state.set_needs_relogin(true);
                state.set_last_contact_ok(false);
            } else if matches!(err, ApiError::Network(_)) {
                state.set_last_contact_ok(false);
                let _guard = state.acquire_store_lock();
                let _ = store::bump_attempts(&outbox_path, &batch);
            }
            Err(err)
        }
    }
}

/// 采集总入口：全局快捷键、托盘、设置界面“立即采集”全部走这里。
/// 路由：同步模式 + 已登录 → 记待同步 + 进 outbox + 立即尝试补发；
/// 未登录/离线 → 记待同步 + 进 outbox（不丢词，等联网补发）；
/// 本机模式 → 只记仅本地。
pub fn perform_capture(app: &AppHandle) -> Result<String, String> {
    let state = app.state::<AppState>();
    if state.is_paused() {
        let msg = "采集已暂停";
        emit_event(app, "error", None, None, Some(msg), state.collected());
        return Err(msg.into());
    }

    let cfg = state.config.lock().unwrap().clone();

    // 串行化采集：快速连按快捷键时避免两个管线并发争抢剪贴板。
    let _capture_guard = state.acquire_capture_lock();

    match collector::capture() {
        Ok(outcome) => {
            let total = state.record_collected();
            state.set_last_error(None);
            let word = outcome.word;

            let (sync_status, title, body) = if cfg.mode == SyncMode::Local {
                {
                    let _guard = state.acquire_store_lock();
                    let dir = store::data_dir();
                    if let Err(e) =
                        store::record_word(&store::words_path(&dir), &word, WordStatus::Local)
                    {
                        eprintln!("[word-collector] 记录单词失败: {e}");
                    }
                }
                ("local", "已保存到本机", format!("“{word}” 已保存到本机列表"))
            } else {
                // 同步模式：先落本地 + 进队列（不丢词），再尝试立即补发。
                {
                    let _guard = state.acquire_store_lock();
                    let dir = store::data_dir();
                    if let Err(e) = store::record_word(
                        &store::words_path(&dir),
                        &word,
                        WordStatus::Pending,
                    ) {
                        eprintln!("[word-collector] 记录单词失败: {e}");
                    }
                    if let Err(e) = store::enqueue(&store::outbox_path(&dir), &word) {
                        eprintln!("[word-collector] 单词进入待发队列失败: {e}");
                    }
                }
                match flush_outbox_inner(&state) {
                    Ok(report) if report.accepted.iter().any(|w| w == &word) => (
                        "synced",
                        "已同步到采集箱",
                        format!("“{word}” 已同步到 Word Island 采集箱"),
                    ),
                    Ok(_) => (
                        "pending",
                        "已保存，待同步",
                        format!("“{word}” 已保存，联网后自动同步"),
                    ),
                    Err(ApiError::Unauthorized) => (
                        "pending",
                        "请重新登录",
                        format!("“{word}” 已保存；登录已过期，请重新登录后同步"),
                    ),
                    Err(_) => (
                        "pending",
                        "已保存，待同步",
                        format!("“{word}” 已保存（网络不可用），联网后自动同步"),
                    ),
                }
            };

            if cfg.notifications_enabled {
                notify(app, title, &body);
            }
            emit_event(
                app,
                "captured",
                Some(&word),
                Some(sync_status),
                None,
                total,
            );
            Ok(word)
        }
        Err(err) => {
            state.set_last_error(Some(err.clone()));
            if cfg.notifications_enabled {
                notify(app, "采集失败", &err);
            }
            emit_event(app, "error", None, None, Some(&err), state.collected());
            Err(err)
        }
    }
}

pub fn toggle_pause(app: &AppHandle) -> bool {
    let state = app.state::<AppState>();
    let paused = !state.is_paused();
    state.set_paused(paused);
    emit_status_changed(app);
    paused
}

pub fn show_settings(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    crate::platform::macos::set_dock_icon_visible(true);
    if let Some(window) = app.get_webview_window("settings") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// 注册（或替换）操作系统全局快捷键。旧快捷键会被注销。
pub fn register_shortcut(app: &AppHandle, shortcut: &str) -> Result<(), String> {
    use std::str::FromStr;
    use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};

    let parsed =
        Shortcut::from_str(shortcut).map_err(|err| format!("无效的快捷键 \"{shortcut}\": {err}"))?;
    let manager = app.global_shortcut();
    manager
        .unregister_all()
        .map_err(|err| format!("注销旧快捷键失败: {err}"))?;
    manager
        .register(parsed)
        .map_err(|err| format!("注册快捷键失败: {err}"))?;
    Ok(())
}

fn auth_status_of(state: &AppState) -> AuthStatus {
    let cfg = state.config.lock().unwrap().clone();
    let logged_in = match load_token(state) {
        Ok(Some(_)) => cfg.username.is_some(),
        _ => false,
    };
    AuthStatus {
        logged_in,
        username: cfg.username,
        device_name: cfg.device_name,
        server_url: cfg.server_url,
        connected: logged_in && state.last_contact_ok(),
        needs_relogin: state.needs_relogin(),
        pending_count: pending_count(),
    }
}

// ---------- Tauri 命令 ----------

#[tauri::command]
pub fn get_config(state: State<AppState>) -> Config {
    state.config.lock().unwrap().clone()
}

#[tauri::command]
pub fn get_auth_status(state: State<AppState>) -> AuthStatus {
    auth_status_of(&state)
}

/// 登录并自动绑定本设备：换取应用令牌存系统钥匙串，密码不存储。
/// 成功后立即尝试补发离线期间攒下的待同步单词（失败也不影响登录结果）。
#[tauri::command]
pub fn login(
    app: AppHandle,
    state: State<AppState>,
    username: String,
    password: String,
    device_name: Option<String>,
    server_url: Option<String>,
) -> Result<AuthStatus, String> {
    let username = username.trim().to_string();
    if username.is_empty() {
        return Err("请输入用户名".into());
    }
    if password.is_empty() {
        return Err("请输入密码".into());
    }

    let (server_url, device_name) = {
        let mut guard = state.config.lock().unwrap();
        if let Some(url) = server_url {
            let url = url.trim();
            if !url.is_empty() {
                guard.server_url = sanitize_server_url(url)?;
            }
        }
        if let Some(name) = device_name {
            let name = name.trim();
            if !name.is_empty() {
                guard.device_name = name.to_string();
            }
        }
        guard.save()?;
        (guard.server_url.clone(), guard.device_name.clone())
    };

    let client = ApiClient::new(&server_url).map_err(|e| e.to_string())?;
    let resp = client
        .login(&username, &password, &device_name)
        .map_err(|e| match e {
            ApiError::Unauthorized => "用户名或密码错误".to_string(),
            other => other.to_string(),
        })?;
    // 令牌只存系统钥匙串；密码此刻起不再使用。
    KeyringTokenStore
        .save(&username, &resp.token)
        .map_err(|e| format!("登录成功，但保存令牌失败：{e}"))?;
    {
        let mut guard = state.config.lock().unwrap();
        guard.username = Some(username);
        guard.save()?;
    }
    state.set_needs_relogin(false);
    state.set_last_contact_ok(true);
    // 登录后补发离线攒下的词；失败只记日志，不影响登录成功。
    if let Err(e) = flush_outbox_inner(&state) {
        eprintln!("[word-collector] 登录后补发失败（下次再试）: {e}");
    }
    emit_status_changed(&app);
    Ok(auth_status_of(&state))
}

/// 退出登录：先调服务端撤销自己的 token（尽力而为），再删本地钥匙串里的 token。
#[tauri::command]
pub fn logout(app: AppHandle, state: State<AppState>) -> Result<AuthStatus, String> {
    let cfg = state.config.lock().unwrap().clone();
    if let Some(username) = &cfg.username {
        if let Ok(Some(token)) = load_token(&state) {
            if let Ok(client) = ApiClient::new(&cfg.server_url) {
                if let Err(e) = client.revoke(&token) {
                    // 撤销失败（如离线）只记日志：本地 token 照常清除，
                    // 服务端 token 会在 90 天后过期。
                    eprintln!("[word-collector] 服务端撤销令牌失败: {e}");
                }
            }
        }
        KeyringTokenStore.delete(username)?;
    }
    {
        let mut guard = state.config.lock().unwrap();
        guard.username = None;
        guard.save()?;
    }
    state.set_needs_relogin(false);
    state.set_last_contact_ok(false);
    emit_status_changed(&app);
    Ok(auth_status_of(&state))
}

/// 切换采集模式（按设备各自选择；切到同步模式后立即尝试补发）。
#[tauri::command]
pub fn set_mode(
    app: AppHandle,
    state: State<AppState>,
    mode: SyncMode,
) -> Result<Config, String> {
    {
        let mut guard = state.config.lock().unwrap();
        guard.mode = mode;
        guard.save()?;
    }
    if mode == SyncMode::Sync {
        if let Err(e) = flush_outbox_inner(&state) {
            eprintln!("[word-collector] 切换模式后补发失败（下次再试）: {e}");
        }
    }
    emit_status_changed(&app);
    Ok(state.config.lock().unwrap().clone())
}

/// 本机单词列表（按采集时间升序，即加入顺序）。
#[tauri::command]
pub fn get_words(state: State<AppState>) -> Vec<WordEntry> {
    let _guard = state.acquire_store_lock();
    let dir = store::data_dir();
    store::load_words(&store::words_path(&dir))
}

/// 手动立即补发待发队列。
#[tauri::command]
pub fn flush_outbox(app: AppHandle, state: State<AppState>) -> Result<FlushReport, String> {
    let report = flush_outbox_inner(&state).map_err(|e| match e {
        ApiError::Unauthorized => "尚未登录或登录已过期，请先登录".to_string(),
        ApiError::Network(_) => "网络不可用，单词已保存在待同步队列，联网后自动补发".to_string(),
        other => other.to_string(),
    })?;
    emit_status_changed(&app);
    Ok(report)
}

#[tauri::command]
pub fn update_settings(
    app: AppHandle,
    state: State<AppState>,
    notifications_enabled: Option<bool>,
    autostart: Option<bool>,
    server_url: Option<String>,
    device_name: Option<String>,
) -> Result<Config, String> {
    let mut guard = state.config.lock().unwrap();
    if let Some(v) = notifications_enabled {
        guard.notifications_enabled = v;
    }
    if let Some(v) = autostart {
        if v != guard.autostart {
            // 系统侧登记失败时直接报错，不落配置。
            autostart::set_autostart(v)?;
            guard.autostart = v;
        }
    }
    if let Some(v) = server_url {
        let v = v.trim();
        if !v.is_empty() {
            guard.server_url = sanitize_server_url(v)?;
        }
    }
    if let Some(v) = device_name {
        let v = v.trim();
        if !v.is_empty() {
            guard.device_name = v.to_string();
        }
    }
    guard.save()?;
    drop(guard);
    emit_status_changed(&app);
    Ok(state.config.lock().unwrap().clone())
}

#[tauri::command]
pub fn check_shortcut_conflict(shortcut: String) -> shortcut_conflict::ConflictReport {
    shortcut_conflict::check(&shortcut)
}

#[tauri::command]
pub fn set_shortcut(app: AppHandle, state: State<AppState>, shortcut: String) -> Result<Config, String> {
    let normalized = normalize_shortcut(&shortcut);
    if normalized.is_empty() {
        return Err("快捷键不能为空".into());
    }
    // 冲突检测：与系统操作/高频编辑键冲突的组合直接拒绝保存。
    let report = shortcut_conflict::check(&normalized);
    if report.level == "blocked" {
        return Err(
            report
                .message
                .unwrap_or_else(|| "该快捷键与系统/高频快捷键冲突".into()),
        );
    }
    // 先注册验证，成功才落配置。
    register_shortcut(&app, &normalized)?;
    {
        let mut guard = state.config.lock().unwrap();
        guard.shortcut = normalized;
        guard.save()?;
    }
    emit_status_changed(&app);
    Ok(state.config.lock().unwrap().clone())
}

#[tauri::command]
pub fn capture_now(app: AppHandle) -> Result<String, String> {
    perform_capture(&app)
}

#[tauri::command]
pub fn pause_capture(app: AppHandle) -> Result<(), String> {
    let state = app.state::<AppState>();
    state.set_paused(true);
    emit_status_changed(&app);
    Ok(())
}

#[tauri::command]
pub fn resume_capture(app: AppHandle) -> Result<(), String> {
    let state = app.state::<AppState>();
    state.set_paused(false);
    state.set_last_error(None);
    emit_status_changed(&app);
    Ok(())
}

#[tauri::command]
pub fn get_runtime_status(state: State<AppState>) -> RuntimeStatus {
    let cfg = state.config.lock().unwrap().clone();
    RuntimeStatus {
        paused: state.is_paused(),
        collected: state.collected(),
        last_error: state.last_error(),
        shortcut_display: cfg.shortcut_display(),
        accessibility_granted: platform::accessibility_granted(),
        mode: cfg.mode,
        pending_count: pending_count(),
        needs_relogin: state.needs_relogin(),
    }
}

#[tauri::command]
pub fn open_accessibility_settings() -> Result<(), String> {
    platform::open_accessibility_settings()
}
