//! 配置持久化：JSON 存放在系统配置目录
//! （macOS: ~/Library/Application Support/word-collector/config.json
//!  Windows: %APPDATA%/word-collector/config.json）。
//!
//! Word Island 定制版（word-island 分支）：已砍掉 Obsidian 相关字段
//! （vault_dir / target_file / dedup_enabled，见 [`Config`]）；旧 config.json
//! 里残留的这些字段会被 serde 默认忽略，不会炸。
//! 服务器地址是配置项（`serverUrl`），默认 Perez 的树莓派 Tailscale 地址；
//! 以后公网迁移只改这个地址 + 用 token 鉴权，绝不用 Tailscale 身份。
//! 应用令牌不存这里，只存系统钥匙串（见 [`crate::sync`]）。

use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub const DEFAULT_SHORTCUT: &str = "ctrl+alt+w";
/// 默认服务器地址：Perez 的树莓派 Tailscale 地址（登录/设置界面可改）。
pub const DEFAULT_SERVER_URL: &str = "http://100.104.168.34:3000";

/// 采集模式（二选一，按设备各自选择）。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SyncMode {
    /// 同步到 Word Island 采集箱（离线时先存本地待发队列，联网后补发）。
    #[default]
    Sync,
    /// 仅保存在本机列表，不上传。
    Local,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    /// Word Island 服务器地址（配置项，登录/设置界面可改）。
    pub server_url: String,
    /// 设备名（默认取 OS 名，用户可改；登录时作为 deviceName 上报）。
    pub device_name: String,
    /// 上次登录的用户名（仅用于展示与钥匙串账号区分，不含任何凭证）。
    pub username: Option<String>,
    /// 采集模式。
    pub mode: SyncMode,
    /// 规范化后的全局快捷键，如 "ctrl+alt+w"。
    pub shortcut: String,
    /// 开机自启动。
    pub autostart: bool,
    /// 系统通知开关。
    pub notifications_enabled: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            server_url: DEFAULT_SERVER_URL.to_string(),
            device_name: crate::sync::default_device_name(),
            username: None,
            mode: SyncMode::default(),
            shortcut: DEFAULT_SHORTCUT.to_string(),
            autostart: false,
            notifications_enabled: true,
        }
    }
}

impl Config {
    pub fn config_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("word-collector")
            .join("config.json")
    }

    pub fn load() -> Config {
        let path = Self::config_path();
        match fs::read_to_string(&path) {
            Ok(raw) => match serde_json::from_str(&raw) {
                Ok(cfg) => cfg,
                Err(err) => {
                    eprintln!(
                        "[word-collector] 配置文件解析失败（{}），使用默认配置: {err}",
                        path.display()
                    );
                    Config::default()
                }
            },
            Err(_) => Config::default(),
        }
    }

    pub fn save(&self) -> Result<(), String> {
        let path = Self::config_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("创建配置目录失败: {e}"))?;
        }
        let raw = serde_json::to_string_pretty(self).map_err(|e| format!("配置序列化失败: {e}"))?;
        fs::write(&path, raw).map_err(|e| format!("写入配置文件失败: {e}"))
    }

    pub fn shortcut_display(&self) -> String {
        display_shortcut(&self.shortcut)
    }
}

/// 校验并规范化用户输入的服务器地址：须以 http:// 或 https:// 开头，末尾斜杠去掉。
pub fn sanitize_server_url(input: &str) -> Result<String, String> {
    let url = input.trim().trim_end_matches('/').to_string();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("服务器地址须以 http:// 或 https:// 开头".into());
    }
    if url.len() <= "https://".len() {
        return Err("服务器地址不完整".into());
    }
    Ok(url)
}

/// 把 "Ctrl + Alt + W" / "cmd+space" 这类输入规范化为 "ctrl+alt+w" 形式，
/// 同时归一别名：cmd/command/win/super → meta，option/opt → alt，control → ctrl。
pub fn normalize_shortcut(input: &str) -> String {
    input
        .trim()
        .to_lowercase()
        .split('+')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|part| match part {
            "cmd" | "command" | "super" | "win" => "meta",
            "option" | "opt" => "alt",
            "control" => "ctrl",
            other => other,
        })
        .collect::<Vec<_>>()
        .join("+")
}

/// 按当前平台生成人类可读的快捷键展示文案。
pub fn display_shortcut(shortcut: &str) -> String {
    shortcut
        .split('+')
        .map(|part| match part {
            "ctrl" => {
                if cfg!(target_os = "macos") {
                    "⌃ Control".to_string()
                } else {
                    "Ctrl".to_string()
                }
            }
            "alt" => {
                if cfg!(target_os = "macos") {
                    "⌥ Option".to_string()
                } else {
                    "Alt".to_string()
                }
            }
            "shift" => {
                if cfg!(target_os = "macos") {
                    "⇧ Shift".to_string()
                } else {
                    "Shift".to_string()
                }
            }
            "meta" => {
                if cfg!(target_os = "macos") {
                    "⌘ Command".to_string()
                } else {
                    "Win".to_string()
                }
            }
            other => other.to_uppercase(),
        })
        .collect::<Vec<_>>()
        .join(" + ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_point_at_pi_server() {
        let cfg = Config::default();
        assert_eq!(cfg.server_url, DEFAULT_SERVER_URL);
        assert_eq!(cfg.mode, SyncMode::Sync);
        assert_eq!(cfg.username, None);
        assert!(!cfg.device_name.is_empty());
    }

    #[test]
    fn old_obsidian_config_still_parses() {
        // 从 Obsidian 原版升级上来的旧 config.json：多余字段被忽略，
        // 缺失的新字段取默认值，不会炸。
        let raw = r#"{
            "vaultDir": "/Users/x/Obsidian",
            "targetFile": "word-collector.md",
            "shortcut": "ctrl+alt+w",
            "dedupEnabled": true,
            "autostart": false,
            "notificationsEnabled": true
        }"#;
        let cfg: Config = serde_json::from_str(raw).unwrap();
        assert_eq!(cfg.server_url, DEFAULT_SERVER_URL);
        assert_eq!(cfg.mode, SyncMode::Sync);
        assert_eq!(cfg.shortcut, "ctrl+alt+w");
    }

    #[test]
    fn sanitize_server_url_trims_and_validates() {
        assert_eq!(
            sanitize_server_url("http://100.104.168.34:3000/").unwrap(),
            "http://100.104.168.34:3000"
        );
        assert_eq!(
            sanitize_server_url("  https://example.com  ").unwrap(),
            "https://example.com"
        );
        assert!(sanitize_server_url("100.104.168.34:3000").is_err());
        assert!(sanitize_server_url("https://").is_err());
        assert!(sanitize_server_url("").is_err());
    }

    #[test]
    fn normalize_handles_spaces_and_case() {
        assert_eq!(normalize_shortcut(" Ctrl + Alt + W "), "ctrl+alt+w");
        assert_eq!(normalize_shortcut("ctrl+alt+w"), "ctrl+alt+w");
        assert_eq!(normalize_shortcut("cmd+space"), "meta+space");
        assert_eq!(normalize_shortcut("control+option+w"), "ctrl+alt+w");
        assert_eq!(normalize_shortcut("Command+Shift+P"), "meta+shift+p");
    }

    #[test]
    fn display_shows_platform_friendly_text() {
        let shown = display_shortcut("ctrl+alt+w");
        assert!(shown.contains('W'));
        if cfg!(target_os = "macos") {
            assert!(shown.contains("⌃"));
        } else {
            assert!(shown.contains("Ctrl"));
        }
    }
}
