//! 哪吒压缩 / NachaZip Tauri 后端。
//!
//! 复用 GPUI 版成熟的 engine/、service/、config/、utils/、format/ 核心逻辑，
//! 通过 Tauri 命令层（commands.rs）向前端提供能力。
//! 前端通过 `invoke` 调用后端命令，后端通过 Tauri 事件推送进度。
//!
//! 采用 Tauri 官方模板的 lib + bin 结构：
//! - 本文件（库目标）承载全部应用逻辑，移动端（Android/iOS）构建依赖它；
//! - `main.rs` 仅是桌面端瘦入口，调用 `run()`。

#![allow(dead_code)]

mod app;
mod commands;
mod config;
mod engine;
mod format;
mod service;
mod utils;

use tauri::Manager;

pub use app::{AppState, DialogKind, FinishedEvent, LaunchAction, ProgressEvent, TaskEvent, TaskKind, TauriState, ViewMode};
pub use engine::EngineError;
pub use service::{bundle, compress, decompress, delete, repair};

/// 拆分命令行中的路径参数（兼容 `%*` 被整体包进引号的情况）。
fn parse_paths(args: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for arg in args {
        let trimmed = arg.trim();
        if trimmed.is_empty() {
            continue;
        }
        let unquoted = trimmed.trim_matches('"');
        if unquoted.contains("\" \"") {
            for part in unquoted.split("\" \"") {
                let p = part.trim().trim_matches('"');
                if !p.is_empty() {
                    out.push(p.to_string());
                }
            }
        } else if !unquoted.is_empty() {
            out.push(unquoted.to_string());
        }
    }
    out
}

/// 解析启动参数：Shell 右键菜单 / 文件关联（`--shell-compress`、`--shell-extract`、文件路径）。
fn parse_launch_action(args: &[String]) -> Option<LaunchAction> {
    if let Some(pos) = args.iter().position(|a| a == "--shell-compress") {
        let sources = parse_paths(&args[pos + 1..]);
        if !sources.is_empty() {
            return Some(LaunchAction::Compress { sources });
        }
        return None;
    }
    if let Some(pos) = args.iter().position(|a| a == "--shell-extract") {
        let rest = parse_paths(&args[pos + 1..]);
        if let Some(archive) = rest.into_iter().next() {
            return Some(LaunchAction::Extract { archive });
        }
        return None;
    }
    let positional: Vec<String> = args
        .iter()
        .filter(|a| !a.starts_with('-'))
        .cloned()
        .collect();
    if let Some(first) = parse_paths(&positional).into_iter().next() {
        return Some(LaunchAction::Open { archive: first });
    }
    None
}

/// 应用入口（桌面 bin 与移动端库目标共用）。
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let pending = parse_launch_action(&args);

    tauri::Builder::default()
        .manage(TauriState::default())
        .setup(move |app| {
            if let Some(action) = pending {
                if let Ok(mut slot) = app.state::<TauriState>().pending_launch.lock() {
                    *slot = Some(action);
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::list_archive,
            commands::list_nested_archive,
            commands::extract_archive,
            commands::compress_archive,
            commands::delete_entries,
            commands::test_archive,
            commands::repair_archive,
            commands::bundle_archive,
            commands::bundle_from_yaml,
            commands::detect_format,
            commands::is_split_volume,
            commands::archive_is_encrypted,
            commands::check_extract_conflicts,
            commands::path_exists,
            commands::source_stats,
            commands::get_system_icons,
            commands::cancel_task,
            commands::read_dir,
            commands::list_roots,
            commands::open_file_dialog,
            commands::open_folder_dialog,
            commands::save_file_dialog,
            commands::write_text_file,
            commands::open_in_explorer,
            commands::read_settings,
            commands::write_settings,
            commands::take_launch_action,
            commands::quit_app,
            commands::window_minimize,
            commands::window_toggle_maximize,
            commands::window_is_maximized,
            commands::window_close,
            commands::check_update,
            commands::download_update,
            commands::cancel_update,
            commands::install_update,
            commands::open_release_page,
        ])
        // Android/iOS 上由本插件提供系统文件选择（SAF）能力；桌面端对话框仍走 rfd
        .plugin(tauri_plugin_dialog::init())
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod launch_arg_tests {
    use super::*;

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn shell_compress_splits_individual_paths() {
        assert_eq!(
            parse_launch_action(&args(&["--shell-compress", r"C:\a\one.txt", r"C:\b\two.txt"])),
            Some(LaunchAction::Compress {
                sources: vec![r"C:\a\one.txt".to_string(), r"C:\b\two.txt".to_string()],
            })
        );
    }

    #[test]
    fn shell_compress_accepts_quoted_multi_path_argument() {
        assert_eq!(
            parse_launch_action(&args(&[
                "--shell-compress",
                r#""C:\with space\a.txt" "C:\b.txt""#
            ])),
            Some(LaunchAction::Compress {
                sources: vec![r"C:\with space\a.txt".to_string(), r"C:\b.txt".to_string()],
            })
        );
    }

    #[test]
    fn shell_compress_without_paths_is_ignored() {
        assert_eq!(parse_launch_action(&args(&["--shell-compress"])), None);
        assert_eq!(parse_launch_action(&args(&["--shell-compress", "   "])), None);
    }

    #[test]
    fn shell_extract_uses_first_archive() {
        assert_eq!(
            parse_launch_action(&args(&[
                "--shell-extract",
                r#"C:\dir with space\a.zip"#,
                r"C:\ignored.zip"
            ])),
            Some(LaunchAction::Extract {
                archive: r"C:\dir with space\a.zip".to_string(),
            })
        );
        assert_eq!(parse_launch_action(&args(&["--shell-extract"])), None);
    }

    #[test]
    fn positional_path_opens_archive() {
        assert_eq!(
            parse_launch_action(&args(&[r#"C:\dir with space\a.zip"#])),
            Some(LaunchAction::Open {
                archive: r"C:\dir with space\a.zip".to_string(),
            })
        );
    }

    #[test]
    fn positional_path_wins_after_unknown_flag() {
        // 未知开关被忽略，位置参数仍作为关联文件打开。
        assert_eq!(
            parse_launch_action(&args(&["--unknown-flag", "a.zip"])),
            Some(LaunchAction::Open {
                archive: "a.zip".to_string(),
            })
        );
        assert_eq!(parse_launch_action(&args(&["--unknown-flag"])), None);
    }

    #[test]
    fn parse_paths_trims_quotes_and_empty_parts() {
        assert_eq!(
            parse_paths(&args(&[r#""C:\a.txt""#, "  ", r#""C:\b.txt" "C:\c.txt""#])),
            vec![r"C:\a.txt".to_string(), r"C:\b.txt".to_string(), r"C:\c.txt".to_string()]
        );
    }
}
