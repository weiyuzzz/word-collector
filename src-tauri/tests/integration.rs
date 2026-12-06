//! 端到端集成测试：验证完整采集管线
//! 备份剪贴板 → 触发复制 → 读取新文本 → 恢复剪贴板 → 校验（只采单字）→
//! 记入本机单词列表（words.json）。
//!
//! 与生产路径的唯一差别：macOS 的 CGEventPost 键盘注入需要用户在系统设置中
//! 手工授予辅助功能权限，无法在 CI/无头环境中完成；因此这里注入
//! “复制动作的等效结果”——用真实 OS 剪贴板写入同一个文本。
//! 其余所有环节（真实剪贴板读写与恢复、校验、真实文件系统写入）全部一致。
//!
//! Linux 注意：arboard 的 X11 选择权由 Clipboard 实例绑定的 server 线程
//! 提供，实例 drop 后如无 clipboard manager 接手则内容丢失；因此每个测试
//! 全程持有一个 Clipboard 实例（`HeldClipboard`），使 server 在采集管线
//! 内部的 Clipboard drop 后继续提供选择权，恢复断言才能成立。
//! 运行需要 X 服务：`Xvfb :99 & DISPLAY=:99 cargo test`。

use arboard::Clipboard;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use word_collector::collector::capture_with_copy_hook;
use word_collector::store::{self, WordStatus};

/// macOS 的 NSPasteboard 不允许并发剪贴板操作（会崩溃），
/// 测试间用互斥锁串行化所有剪贴板访问。
static CLIPBOARD_LOCK: Mutex<()> = Mutex::new(());

/// 测试全程持有的剪贴板实例（见文件头注释）。
struct HeldClipboard {
    clip: Clipboard,
}

impl HeldClipboard {
    fn new() -> Self {
        Self {
            clip: Clipboard::new().unwrap(),
        }
    }

    fn set(&mut self, text: &str) {
        self.clip.set_text(text).unwrap();
    }

    fn get(&mut self) -> String {
        self.clip.get_text().unwrap()
    }
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "word-collector-e2e-{}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn copy_hook(clip_text: &'static str) -> impl FnOnce() -> Result<(), String> {
    move || {
        // 等效于系统级 Cmd/Ctrl+C 的结果：真实写入 OS 剪贴板
        Clipboard::new()
            .unwrap()
            .set_text(clip_text)
            .map_err(|e| format!("{e}"))
    }
}

#[test]
fn full_pipeline_three_words_one_per_line() {
    let _guard = CLIPBOARD_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let mut held = HeldClipboard::new();
    let dir = temp_dir("three-words");
    let words_path = store::words_path(&dir);

    // 预置原剪贴板内容（哨兵）
    held.set("SENTINEL");

    let out = capture_with_copy_hook(copy_hook("mitigate")).expect("第一次采集应成功");
    assert_eq!(out.word, "mitigate");
    store::record_word(&words_path, &out.word, WordStatus::Pending).unwrap();

    let out = capture_with_copy_hook(copy_hook("comprehensive")).expect("第二次采集应成功");
    assert_eq!(out.word, "comprehensive");
    store::record_word(&words_path, &out.word, WordStatus::Pending).unwrap();

    let out = capture_with_copy_hook(copy_hook("sustainable")).expect("第三次采集应成功");
    assert_eq!(out.word, "sustainable");
    store::record_word(&words_path, &out.word, WordStatus::Pending).unwrap();

    let words = store::load_words(&words_path);
    let listed: Vec<&str> = words.iter().map(|e| e.word.as_str()).collect();
    assert_eq!(listed, ["mitigate", "comprehensive", "sustainable"]);
    assert!(words.iter().all(|e| e.status == WordStatus::Pending));

    // 采集后原剪贴板被安全恢复
    assert_eq!(held.get(), "SENTINEL");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn duplicate_word_is_recorded_twice_without_dedup() {
    // 采集时不去重：同一词采两次产生两行（去重只在导入词库时做）。
    let _guard = CLIPBOARD_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let mut held = HeldClipboard::new();
    let dir = temp_dir("dup");
    let words_path = store::words_path(&dir);
    held.set("SENTINEL");

    let first = capture_with_copy_hook(copy_hook("mitigate")).unwrap();
    store::record_word(&words_path, &first.word, WordStatus::Pending).unwrap();
    let again = capture_with_copy_hook(copy_hook("mitigate")).unwrap();
    store::record_word(&words_path, &again.word, WordStatus::Pending).unwrap();

    let words = store::load_words(&words_path);
    assert_eq!(words.len(), 2);
    assert_eq!(words[0].word, "mitigate");
    assert_eq!(words[1].word, "mitigate");
    assert_eq!(held.get(), "SENTINEL");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn phrase_is_rejected_and_clipboard_is_restored() {
    // 多词短语按服务端校验应被拒绝，且剪贴板仍恢复。
    let _guard = CLIPBOARD_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let mut held = HeldClipboard::new();
    let dir = temp_dir("phrase");
    let words_path = store::words_path(&dir);
    held.set("SENTINEL");

    let err = capture_with_copy_hook(copy_hook("state of the art")).unwrap_err();
    assert!(err.contains("单个英文单词"), "实际错误: {err}");

    // 拒绝后不产生任何记录
    assert!(store::load_words(&words_path).is_empty());
    assert_eq!(held.get(), "SENTINEL");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn no_new_copy_reports_error_and_keeps_clipboard_intact() {
    let _guard = CLIPBOARD_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let mut held = HeldClipboard::new();
    let dir = temp_dir("no-copy");
    let words_path = store::words_path(&dir);
    held.set("SENTINEL");

    // 模拟“什么都没选中”：复制动作没有改变剪贴板
    let err = capture_with_copy_hook(|| Ok(())).unwrap_err();
    assert!(err.contains("没有检测到新的复制内容"), "实际错误: {err}");

    // 剪贴板未被破坏
    assert_eq!(held.get(), "SENTINEL");
    // 没有写入任何记录
    assert!(store::load_words(&words_path).is_empty());

    let _ = fs::remove_dir_all(&dir);
}
