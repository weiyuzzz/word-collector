// Word Collector — 主入口（Word Island 定制版）。
// 核心业务全部在本进程 Rust 侧完成：全局快捷键注册、键盘模拟复制、
// 剪贴板备份/恢复、登录/绑定、同步到 Word Island 采集箱、离线待发队列、
// 系统托盘、通知、配置持久化。
// 前端 UI 仅承载设置项展示与修改。
// 业务模块集中在 lib.rs（供二进制与集成测试共用）。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use word_collector::{autostart, collector, commands, config, state, store, tray};

use tauri::{Manager, WindowEvent};
use tauri_plugin_global_shortcut::{Builder as GlobalShortcutBuilder, ShortcutState};

fn main() {
    // 诊断模式：word-collector --test-capture
    // 不启动 UI/托盘，直接用真实配置执行一次完整采集管线并打印结果，
    // 便于排查（缺辅助功能权限 / 校验失败等）。
    // 注意：诊断模式只做采集 + 本地记录，不会自动同步（避免无人值守发词）。
    if std::env::args().any(|arg| arg == "--test-capture") {
        match collector::capture() {
            Ok(outcome) => {
                println!("OK 已采集: {}", outcome.word);
                let dir = store::data_dir();
                match store::record_word(
                    &store::words_path(&dir),
                    &outcome.word,
                    store::WordStatus::Local,
                ) {
                    Ok(_) => println!("   已记入本机列表（诊断模式不上传）"),
                    Err(err) => eprintln!("   记录本机列表失败: {err}"),
                }
            }
            Err(err) => {
                eprintln!("FAIL {err}");
                std::process::exit(1);
            }
        }
        return;
    }

    let config = config::Config::load();

    tauri::Builder::default()
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        // 真正的操作系统全局快捷键：macOS 走 Carbon RegisterEventHotKey，
        // Windows 走 RegisterHotKey，均在后台（无窗口/未聚焦）时生效。
        .plugin(
            GlobalShortcutBuilder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state() == ShortcutState::Pressed {
                        if let Err(err) = commands::perform_capture(app) {
                            eprintln!("[word-collector] 采集失败: {err}");
                        }
                    }
                })
                .build(),
        )
        .manage(state::AppState::new(config))
        .invoke_handler(tauri::generate_handler![
            commands::get_config,
            commands::update_settings,
            commands::get_auth_status,
            commands::login,
            commands::logout,
            commands::set_mode,
            commands::get_words,
            commands::flush_outbox,
            commands::set_shortcut,
            commands::check_shortcut_conflict,
            commands::capture_now,
            commands::pause_capture,
            commands::resume_capture,
            commands::get_runtime_status,
            commands::open_accessibility_settings,
        ])
        .setup(|app| {
            tray::create_tray(app.handle().clone())?;

            let handle = app.handle().clone();
            let state = app.state::<state::AppState>();
            let (shortcut, autostart) = {
                let guard = state.config.lock().unwrap();
                (guard.shortcut.clone(), guard.autostart)
            };
            if let Err(err) = commands::register_shortcut(&handle, &shortcut) {
                eprintln!("[word-collector] 全局快捷键注册失败: {err}");
                commands::emit_error(&handle, &format!("全局快捷键注册失败: {err}"));
            }
            // 配置里如果标记了开机启动，确保系统侧登记与之同步。
            if autostart {
                if let Err(err) = autostart::set_autostart(true) {
                    eprintln!("[word-collector] 开机启动登记失败: {err}");
                }
            }
            // 启动后在后台补发一次离线攒下的待同步单词（联网后自动补发）。
            {
                let handle = handle.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(3));
                    let state = handle.state::<state::AppState>();
                    match commands::flush_outbox(handle.clone(), state) {
                        Ok(report) if report.sent > 0 => {
                            eprintln!(
                                "[word-collector] 启动补发：已同步 {} 个单词",
                                report.sent
                            );
                        }
                        Ok(_) => {}
                        Err(err) => {
                            eprintln!("[word-collector] 启动补发失败（下次再试）: {err}");
                        }
                    }
                });
            }
            Ok(())
        })
        // 关闭设置窗口 = 隐藏窗口，进程与全局快捷键继续运行。
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
                #[cfg(target_os = "macos")]
                word_collector::platform::macos::set_dock_icon_visible(false);
            }
        })
        .run(tauri::generate_context!())
        .expect("Word Collector 启动失败");
}
