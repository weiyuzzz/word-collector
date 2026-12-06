//! 采集管线：备份剪贴板 → 模拟 Cmd/Ctrl+C → 读取新文本 → 恢复剪贴板 →
//! 校验（只采单字）。全部在本进程内由 Rust + OS API 完成，
//! 不依赖浏览器选区、不打开任何窗口。
//!
//! Word Island 定制版（word-island 分支）：不再写 Obsidian Markdown，
//! 采集只返回校验通过的单词；落盘/同步由 [`crate::commands`] 按模式路由
//! （同步到采集箱 / 仅保存在本机），采集时不去重。

use std::time::Duration;

use arboard::{Clipboard, ImageData};

use crate::platform;

/// 剪贴板备份内容（文本或图片），用于采集后安全恢复。
enum Backup {
    Text(String),
    Image(ImageData<'static>),
}

#[derive(Debug)]
pub struct CaptureOutcome {
    pub word: String,
}

/// 执行一次完整采集（真实路径：OS 原生键盘模拟触发复制）。
pub fn capture() -> Result<CaptureOutcome, String> {
    capture_with_copy_hook(platform::simulate_copy)
}

/// 可注入“复制动作”的采集管线。生产路径传 `platform::simulate_copy`；
/// 集成测试注入等效的真实剪贴板写入，以便在无辅助功能权限的环境下
/// 验证备份/读取/恢复/校验全链路。
pub fn capture_with_copy_hook(
    copy_hook: impl FnOnce() -> Result<(), String>,
) -> Result<CaptureOutcome, String> {
    let mut clip = Clipboard::new().map_err(|e| format!("无法访问系统剪贴板: {e}"))?;

    // 1. 备份当前剪贴板（文本或图片内容都保留）。
    let backup: Option<Backup> = if let Ok(text) = clip.get().text() {
        Some(Backup::Text(text))
    } else {
        clip.get().image().ok().map(Backup::Image)
    };

    // 2. 用操作系统原生键盘模拟触发“复制”。
    copy_hook()?;

    // 3. 读取新复制的文本（部分应用响应复制有延迟，做带重试的轮询）。
    let mut new_text: Option<String> = None;
    for _ in 0..3 {
        std::thread::sleep(Duration::from_millis(180));
        match clip.get_text() {
            Ok(text) => {
                let is_unchanged = matches!(
                    &backup,
                    Some(Backup::Text(prev)) if *prev == text
                );
                if std::env::var("WORD_COLLECTOR_DIAG").is_ok() {
                    eprintln!("[diag] poll text={:?} unchanged={}", text, is_unchanged);
                }
                if !is_unchanged {
                    new_text = Some(text);
                    break;
                }
            }
            Err(err) => {
                // 剪贴板为空/内容非文本（如截图）时也会走这里；
                // 被其他进程短暂占用则靠重试缓解。
                if std::env::var("WORD_COLLECTOR_DIAG").is_ok() {
                    eprintln!("[diag] poll error: {err}");
                }
            }
        }
    }

    // 4. 安全恢复原剪贴板（无论后续成功与否都先恢复）。
    let restore_result = match backup {
        Some(Backup::Text(text)) => clip.set_text(&text),
        Some(Backup::Image(image)) => clip.set_image(image),
        None => clip.clear(),
    };
    if let Err(err) = restore_result {
        eprintln!("[word-collector] 恢复原剪贴板失败: {err}");
    }

    // 5. 校验文本是否为有效的英文单词（只采单字，对齐服务端校验）。
    let word = validate(new_text.ok_or("没有检测到新的复制内容：请先在应用中选中单词")?.as_str())?;

    Ok(CaptureOutcome { word })
}

/// 校验选中文本：只采单字——英文字母（含拉丁扩展）、连字符、撇号；
/// 含空格的多词短语会被拒绝（服务端同样会 400）。
/// 弯撇号 ’ 会统一归一为直撇号 ' 再返回。
fn validate(text: &str) -> Result<String, String> {
    let word = text.trim();
    if word.is_empty() {
        return Err("剪贴板中的文本为空".into());
    }
    if word.chars().count() > 64 {
        return Err("选中文本过长，仅支持单个英文单词".into());
    }
    if word.contains(['\n', '\r', '\t', ' ']) {
        return Err("仅支持单个英文单词，多词短语请逐词采集".into());
    }
    let valid_chars = word.chars().all(|c| {
        c.is_ascii_alphabetic()
            || ('\u{00c0}'..='\u{00ff}').contains(&c) // 拉丁扩展-1（如 é ü ñ）
            || ('\u{0100}'..='\u{017f}').contains(&c) // 拉丁扩展-A（如 ā ē ī）
            || matches!(c, '-' | '\'' | '\u{2019}')
    });
    if !valid_chars {
        return Err("仅支持英文单词（字母、连字符、撇号）".into());
    }
    if !word.chars().any(|c| c.is_alphabetic()) {
        return Err("选中文本中不包含英文字母".into());
    }
    Ok(word.replace('\u{2019}', "'"))
}

#[cfg(test)]
mod tests {
    use super::validate;

    #[test]
    fn accepts_single_words() {
        assert_eq!(validate("  mitigate ").unwrap(), "mitigate");
        assert_eq!(validate("state-of-the-art").unwrap(), "state-of-the-art");
        assert_eq!(validate("don't").unwrap(), "don't");
        // 弯撇号归一为直撇号。
        assert_eq!(validate("don’t").unwrap(), "don't");
        // 拉丁扩展字母。
        assert_eq!(validate("café").unwrap(), "café");
    }

    #[test]
    fn rejects_phrases_and_invalid_selections() {
        // 多词短语拒绝（与服务端校验对齐）。
        assert!(validate("state of the art").is_err());
        assert!(validate("hello world").is_err());
        assert!(validate("").is_err());
        assert!(validate("   ").is_err());
        assert!(validate("hello\nworld").is_err());
        assert!(validate("hello\tworld").is_err());
        assert!(validate("中文词语").is_err());
        assert!(validate("123456").is_err());
        assert!(validate("hello_world").is_err());
        assert!(validate("hello!").is_err());
        assert!(validate(&"a".repeat(65)).is_err());
    }
}
