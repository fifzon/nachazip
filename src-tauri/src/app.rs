//! Tauri 后端应用状态与任务事件。
//!
//! 对齐 GPUI 版 app.rs 的状态模型，供 Tauri 命令层使用。

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::engine::{ArchiveEntry, ArchiveFormat};

/// 视图模式。
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ViewMode {
    /// 浏览已打开归档。
    Browse,
    /// 文件浏览器（压缩源选择）。
    #[default]
    Files,
}

/// 应用内对话框种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DialogKind {
    CompressSettings,
    CompressFolder,
    ExtractFolder,
    Settings,
    OverwritePolicy,
    DeleteConfirm,
    BundlePreview,
}

/// 任务类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TaskKind {
    Compress,
    Decompress,
    Test,
    Repair,
    Delete,
}

/// 任务进度事件（后端 -> 前端通过 Tauri 事件推送）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskEvent {
    pub kind: TaskKind,
    pub result: Result<String, String>,
}

/// 后端到前端的完成事件载荷。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FinishedEvent {
    pub task_id: String,
    pub kind: String,
    pub success: bool,
    pub message: String,
}

/// 后端到前端的进度事件载荷。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProgressEvent {
    pub task_id: String,
    pub kind: String,
    pub file: String,
    pub processed: u64,
    pub total: u64,
}

/// 启动时从命令行解析出的动作（文件关联 / Shell 右键菜单唤起）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LaunchAction {
    /// `--shell-compress <paths...>`：打开压缩设置对话框并预填源。
    Compress { sources: Vec<String> },
    /// `--shell-extract <archive>`：打开归档并弹出解压目录对话框。
    Extract { archive: String },
    /// 双击关联文件：直接打开归档。
    Open { archive: String },
}

/// 应用状态（Tauri 单例）。
#[derive(Default)]
pub struct AppState {
    pub mode: ViewMode,
    pub archive_path: Option<PathBuf>,
    pub entries: Vec<ArchiveEntry>,
    pub format: ArchiveFormat,
    pub dialog: Option<DialogKind>,
    pub message: Option<String>,
    pub status: String,
}

impl AppState {
    pub fn new() -> Self {
        Self {
            mode: ViewMode::Files,
            archive_path: None,
            entries: Vec::new(),
            format: ArchiveFormat::Zip,
            dialog: None,
            message: None,
            status: "就绪".to_string(),
        }
    }
}

/// 全局应用状态（Tauri 单例，存储在 AppHandle state 中）。
#[derive(Default)]
pub struct TauriState {
    /// 任务取消标志（长任务执行期间可置位）。
    pub cancel: Arc<AtomicBool>,
    /// 更新下载取消标志。
    pub update_cancel: Arc<AtomicBool>,
    /// 启动时命令行携带的动作，前端启动后通过 `take_launch_action` 取走。
    pub pending_launch: Mutex<Option<LaunchAction>>,
}
