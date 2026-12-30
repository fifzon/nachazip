//! 路径与系统目录工具。

use std::path::{Path, PathBuf};

/// 用户主目录。工具面保留（design.md §5.1 utils），供路径显示扩展使用。
#[allow(dead_code)]
pub fn home_dir() -> Option<PathBuf> {
    dirs::home_dir()
}

pub fn desktop_dir() -> Option<PathBuf> {
    dirs::desktop_dir()
}

pub fn documents_dir() -> Option<PathBuf> {
    dirs::document_dir()
}

pub fn downloads_dir() -> Option<PathBuf> {
    dirs::download_dir()
}

/// 显示路径（相对主目录时显示 `~`）。UI 路径栏扩展用（ui_design.md §3.3）。
#[allow(dead_code)]
pub fn display_path(path: &PathBuf) -> String {
    if let Some(home) = home_dir() {
        if let Ok(rest) = path.strip_prefix(&home) {
            return if rest.as_os_str().is_empty() {
                "~".to_string()
            } else {
                format!("~/{}", rest.display())
            };
        }
    }
    path.to_string_lossy().to_string()
}
/// 计算多个路径的公共上级文件夹。
///
/// - 单个路径：返回其父目录。
/// - 多个路径：返回所有路径的最长公共路径前缀（必须是目录）。
/// - 若无法计算（如不同盘符、空列表）：返回 None。
pub fn common_parent(paths: &[PathBuf]) -> Option<PathBuf> {
    let mut iter = paths.iter();
    let first = iter.next()?;
    let mut common = first.parent()?.to_path_buf();
    for p in iter {
        let parent = p.parent()?;
        common = common_ancestor(&common, &parent)?;
        if common.as_os_str().is_empty() {
            break;
        }
    }
    if common.as_os_str().is_empty() {
        None
    } else {
        Some(common)
    }
}

/// 两个路径的最长公共路径前缀。
fn common_ancestor(a: &Path, b: &Path) -> Option<PathBuf> {
    let mut iter_a = a.components();
    let mut iter_b = b.components();
    let mut common = PathBuf::new();
    loop {
        match (iter_a.next(), iter_b.next()) {
            (Some(ca), Some(cb)) if ca == cb => common.push(ca),
            _ => break,
        }
    }
    if common.as_os_str().is_empty() {
        None
    } else {
        Some(common)
    }
}

/// 用系统默认文件管理器打开文件夹。
///
/// - Windows: `explorer <path>`
/// - macOS: `open <path>`
/// - Linux: `xdg-open <path>`
pub fn open_folder_in_explorer(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Err(format!("文件夹不存在: {}", path.display()));
    }
    #[cfg(windows)]
    {
        std::process::Command::new("explorer")
            .arg(path)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(path)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(path)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}
