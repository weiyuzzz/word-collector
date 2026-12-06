//! 本地单词列表 + 离线待发队列（outbox）。
//!
//! 两个 JSON 文件，与 config.json 同目录
//! （macOS: `~/Library/Application Support/word-collector/`，
//!  Windows: `%APPDATA%/word-collector/`）：
//! - `words.json`：全部已采集单词（本机列表），每条含状态：已同步 / 待同步 / 仅本地。
//! - `outbox.json`：待发队列（FIFO）。断网时采集的词先进这里，联网后按序补发，
//!   只有服务端确认（2xx + accepted 清单）后才清除对应条目。
//!
//! 采集时不去重：同一词采两次产生两条记录、两次发送（去重只在 Word Island
//! 导入词库时做）。

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// 单词同步状态（前端按此显示小标签）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WordStatus {
    /// 已收到服务端确认。
    Synced,
    /// 在待发队列里，等联网补发。
    Pending,
    /// 仅保存在本机模式下采集的词，不发送。
    Local,
}

impl WordStatus {
    pub fn label(self) -> &'static str {
        match self {
            WordStatus::Synced => "已同步",
            WordStatus::Pending => "待同步",
            WordStatus::Local => "仅本地",
        }
    }
}

/// 本机单词列表的一行。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WordEntry {
    pub word: String,
    pub status: WordStatus,
    /// 采集时刻（Unix 秒）。
    pub captured_at: u64,
}

/// 待发队列的一条（按入队顺序发送）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutboxEntry {
    pub word: String,
    pub captured_at: u64,
    /// 已尝试发送次数（仅用于展示/诊断，不决定是否重试）。
    pub attempts: u32,
}

pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// 配置/数据目录：`config.json` 所在的目录。
pub fn data_dir() -> PathBuf {
    crate::config::Config::config_path()
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn words_path(data_dir: &Path) -> PathBuf {
    data_dir.join("words.json")
}

pub fn outbox_path(data_dir: &Path) -> PathBuf {
    data_dir.join("outbox.json")
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Vec<T> {
    match fs::read_to_string(path) {
        Ok(raw) => match serde_json::from_str(&raw) {
            Ok(list) => list,
            Err(err) => {
                eprintln!(
                    "[word-collector] 本地数据解析失败（{}），视为空列表: {err}",
                    path.display()
                );
                Vec::new()
            }
        },
        Err(_) => Vec::new(),
    }
}

fn write_json<T: Serialize>(path: &Path, value: &[T]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建数据目录失败: {e}"))?;
    }
    let raw = serde_json::to_string_pretty(value).map_err(|e| format!("序列化本地数据失败: {e}"))?;
    fs::write(path, raw).map_err(|e| format!("写入本地数据失败（{}）: {e}", path.display()))
}

// ---------- 单词列表 ----------

pub fn load_words(path: &Path) -> Vec<WordEntry> {
    read_json(path)
}

pub fn save_words(path: &Path, words: &[WordEntry]) -> Result<(), String> {
    write_json(path, words)
}

/// 追加一条采集记录（不去重，同一词采两次产生两行）。
pub fn record_word(path: &Path, word: &str, status: WordStatus) -> Result<WordEntry, String> {
    let mut words = load_words(path);
    let entry = WordEntry {
        word: word.to_string(),
        status,
        captured_at: now_unix(),
    };
    words.push(entry.clone());
    save_words(path, &words)?;
    Ok(entry)
}

/// 按服务端 accepted 清单，把本地列表里最早的、状态为待同步的同名单词
/// 逐个标记为已同步（accepted 有几个同名就标几个，不多标）。
pub fn mark_synced(path: &Path, accepted: &[String]) -> Result<usize, String> {
    if accepted.is_empty() {
        return Ok(0);
    }
    let mut words = load_words(path);
    let mut marked = 0;
    for word in accepted {
        if let Some(entry) = words
            .iter_mut()
            .find(|e| e.status == WordStatus::Pending && e.word == *word)
        {
            entry.status = WordStatus::Synced;
            marked += 1;
        }
    }
    if marked > 0 {
        save_words(path, &words)?;
    }
    Ok(marked)
}

// ---------- 待发队列 ----------

pub fn load_outbox(path: &Path) -> Vec<OutboxEntry> {
    read_json(path)
}

pub fn save_outbox(path: &Path, queue: &[OutboxEntry]) -> Result<(), String> {
    write_json(path, queue)
}

/// 词进入待发队列尾部（按序补发的顺序来源）。
pub fn enqueue(path: &Path, word: &str) -> Result<(), String> {
    let mut queue = load_outbox(path);
    queue.push(OutboxEntry {
        word: word.to_string(),
        captured_at: now_unix(),
        attempts: 0,
    });
    save_outbox(path, &queue)
}

/// 按 accepted 清单从队列头部起逐条清除：accepted 有几个同名就删几条
/// （最先入队的先删），保证“同一词采两次 → 发两次”的顺序语义。
pub fn remove_accepted(path: &Path, accepted: &[String]) -> Result<usize, String> {
    if accepted.is_empty() {
        return Ok(0);
    }
    let mut queue = load_outbox(path);
    let mut removed = 0;
    for word in accepted {
        if let Some(pos) = queue.iter().position(|e| e.word == *word) {
            queue.remove(pos);
            removed += 1;
        }
    }
    if removed > 0 {
        save_outbox(path, &queue)?;
    }
    Ok(removed)
}

/// 发送失败时尝试次数 +1（仅诊断用，不影响重试）。
pub fn bump_attempts(path: &Path, words: &[String]) -> Result<(), String> {
    let mut queue = load_outbox(path);
    let mut changed = false;
    for word in words {
        for entry in queue.iter_mut().filter(|e| e.word == *word) {
            entry.attempts = entry.attempts.saturating_add(1);
            changed = true;
        }
    }
    if changed {
        save_outbox(path, &queue)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "word-collector-store-{}-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn queue_keeps_insertion_order() {
        let dir = temp_dir("order");
        let path = outbox_path(&dir);
        enqueue(&path, "apple").unwrap();
        enqueue(&path, "banana").unwrap();
        enqueue(&path, "apple").unwrap();
        let queue = load_outbox(&path);
        let words: Vec<&str> = queue.iter().map(|e| e.word.as_str()).collect();
        assert_eq!(words, ["apple", "banana", "apple"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn remove_accepted_drops_earliest_first_and_keeps_rest() {
        let dir = temp_dir("remove");
        let path = outbox_path(&dir);
        for w in ["apple", "banana", "apple", "cherry"] {
            enqueue(&path, w).unwrap();
        }
        // 服务端只确认了第一个 apple 和 cherry。
        let removed = remove_accepted(&path, &["apple".to_string(), "cherry".to_string()]).unwrap();
        assert_eq!(removed, 2);
        let queue = load_outbox(&path);
        let words: Vec<&str> = queue.iter().map(|e| e.word.as_str()).collect();
        assert_eq!(words, ["banana", "apple"]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn remove_accepted_with_duplicates_removes_one_per_acceptance() {
        let dir = temp_dir("dup-remove");
        let path = outbox_path(&dir);
        enqueue(&path, "apple").unwrap();
        enqueue(&path, "apple").unwrap();
        // 只确认了一个 apple，另一个必须留在队列里等下次补发。
        remove_accepted(&path, &["apple".to_string()]).unwrap();
        assert_eq!(load_outbox(&path).len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn record_and_mark_synced_marks_earliest_pending_only() {
        let dir = temp_dir("mark");
        let path = words_path(&dir);
        record_word(&path, "apple", WordStatus::Pending).unwrap();
        record_word(&path, "apple", WordStatus::Pending).unwrap();
        record_word(&path, "banana", WordStatus::Pending).unwrap();
        let marked = mark_synced(&path, &["apple".to_string()]).unwrap();
        assert_eq!(marked, 1);
        let words = load_words(&path);
        assert_eq!(words[0].status, WordStatus::Synced);
        assert_eq!(words[1].status, WordStatus::Pending);
        assert_eq!(words[2].status, WordStatus::Pending);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_or_corrupt_files_read_as_empty() {
        let dir = temp_dir("corrupt");
        let path = words_path(&dir);
        assert!(load_words(&path).is_empty());
        fs::write(&path, "{not json").unwrap();
        assert!(load_words(&path).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn status_labels_match_ui() {
        assert_eq!(WordStatus::Synced.label(), "已同步");
        assert_eq!(WordStatus::Pending.label(), "待同步");
        assert_eq!(WordStatus::Local.label(), "仅本地");
    }
}
