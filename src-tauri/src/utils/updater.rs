//! GitHub Releases 版本更新：查询最新发行版、选择平台资产、流式下载并启动安装。
//!
//! 发布约定、安全策略与 CI 流程见 `_design/GitHub_Release_更新方案.md`。

use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

use super::path_utils;

/// GitHub 仓库（owner/repo）。
/// 发布时可通过编译期环境变量指定：`SAYHI_GITHUB_REPO=owner/repo cargo build`
pub const GITHUB_REPO: &str = match option_env!("SAYHI_GITHUB_REPO") {
    Some(repo) if !repo.is_empty() => repo,
    _ => "fifzon/nachazip",
};

const USER_AGENT: &str = concat!("NachaZip-Updater/", env!("CARGO_PKG_VERSION"));
const API_TIMEOUT: Duration = Duration::from_secs(10);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_RELEASE_NOTES: usize = 2000;
const CHUNK_SIZE: usize = 64 * 1024;

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub release_url: String,
    pub release_name: String,
    pub published_at: Option<String>,
    pub release_notes: String,
    pub asset_name: Option<String>,
    pub asset_size: Option<u64>,
    pub asset_url: Option<String>,
    pub repo: String,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct DownloadedUpdate {
    pub version: String,
    pub file_path: String,
    pub file_name: String,
    pub is_installer: bool,
}

#[derive(Debug, Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProgress {
    pub downloaded: u64,
    pub total: u64,
    pub percent: u32,
}

#[derive(Debug, Deserialize)]
struct GitHubRelease {
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    html_url: String,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: Option<bool>,
    #[serde(default)]
    prerelease: Option<bool>,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Debug, Deserialize, Clone)]
struct GitHubAsset {
    name: String,
    #[serde(default)]
    size: u64,
    browser_download_url: String,
}

fn agent(timeout: Duration) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout(timeout)
        .user_agent(USER_AGENT)
        .build()
}

/// 去掉发布标签前缀 `v`/`V`，得到纯版本号。
pub fn normalize_version(tag: &str) -> String {
    tag.trim().trim_start_matches(['v', 'V']).to_string()
}

/// 数值段回退比较（用于非严格 semver 标签）。
fn compare_numeric(current: &str, latest: &str) -> std::cmp::Ordering {
    let nums = |s: &str| -> Vec<u64> {
        s.split(['.', '-', '+'])
            .map(|p| p.chars().take_while(|c| c.is_ascii_digit()).collect::<String>())
            .map(|p| p.parse::<u64>().unwrap_or(0))
            .collect()
    };
    let a = nums(current);
    let b = nums(latest);
    for i in 0..a.len().max(b.len()) {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        if x != y {
            return x.cmp(&y);
        }
    }
    std::cmp::Ordering::Equal
}

/// 判断 latest 是否新于 current；优先按 semver，解析失败时按数值段比较。
pub fn is_newer(current: &str, latest: &str) -> bool {
    let current = normalize_version(current);
    let latest = normalize_version(latest);
    match (
        semver::Version::parse(&current),
        semver::Version::parse(&latest),
    ) {
        (Ok(c), Ok(l)) => l > c,
        _ => compare_numeric(&current, &latest) == std::cmp::Ordering::Less,
    }
}

/// 计算资产与当前平台的匹配分；<=0 表示不适用。
fn asset_score(name: &str, os: &str, arch: &str) -> i32 {
    let lower = name.to_ascii_lowercase();
    // 排除校验文件、签名、更新清单等非安装包。
    if ["sha256", "checksum", ".sig", "latest.json", ".asc", ".txt"].iter().any(|t| lower.contains(t)) {
        return 0;
    }
    // 排除与当前系统明显不符的资产。
    let other_os: &[&str] = match os {
        "windows" => &["macos", "darwin", "linux", ".dmg", ".appimage", ".deb", "app.tar.gz"],
        "macos" => &["windows", "win-", "win_", "linux", ".exe", ".msi", ".appimage", ".deb"],
        _ => &["windows", "win-", "win_", "macos", "darwin", ".exe", ".msi", ".dmg"],
    };
    if other_os.iter().any(|t| lower.contains(t)) {
        return 0;
    }
    let os_ok = match os {
        "windows" => lower.contains("win") || lower.ends_with(".exe") || lower.ends_with(".msi"),
        "macos" => lower.contains("mac") || lower.contains("darwin") || lower.ends_with(".dmg") || lower.contains("app.tar.gz"),
        _ => lower.contains("linux") || lower.ends_with(".appimage") || lower.ends_with(".deb") || lower.ends_with(".tar.gz"),
    };
    if !os_ok {
        return 0;
    }

    // 架构匹配：不同架构的显式标记优先排除。
    let arch_tokens: (&[&str], &[&str]) = match arch {
        "x86_64" => (&["x64", "x86_64", "amd64"][..], &["arm64", "aarch64", "i686"][..]),
        "aarch64" => (&["arm64", "aarch64"][..], &["x64", "x86_64", "amd64", "i686"][..]),
        _ => (&["x86", "i686"][..], &["x64", "x86_64", "amd64", "arm64", "aarch64"][..]),
    };
    let has_ours = arch_tokens.0.iter().any(|t| lower.contains(t));
    let has_other = arch_tokens.1.iter().any(|t| lower.contains(t));
    if has_other && !has_ours {
        return 0;
    }

    let mut score = 10 + if has_ours { 20 } else { 0 };
    if os == "windows" {
        if lower.ends_with(".exe") && (lower.contains("setup") || lower.contains("nsis")) {
            score += 50;
        } else if lower.ends_with(".msi") {
            score += 40;
        } else if lower.ends_with(".exe") {
            score += 30;
        } else if lower.ends_with(".zip") {
            score += 10;
        } else {
            return 0;
        }
    } else if os == "macos" {
        if lower.ends_with(".dmg") {
            score += 40;
        } else if lower.contains("app.tar.gz") {
            score += 30;
        } else {
            return 0;
        }
    } else if lower.ends_with(".appimage") || lower.ends_with(".deb") {
        score += 30;
    } else {
        return 0;
    }
    score
}

/// 选择最适合当前 OS/架构的发行资产，返回其在列表中的下标。
fn pick_asset(assets: &[GitHubAsset], os: &str, arch: &str) -> Option<usize> {
    let mut best: Option<(i32, usize)> = None;
    for (i, asset) in assets.iter().enumerate() {
        let score = asset_score(&asset.name, os, arch);
        if score > 0 && best.map_or(true, |(s, _)| score > s) {
            best = Some((score, i));
        }
    }
    best.map(|(_, i)| i)
}

/// 查询 GitHub Releases 最新稳定版并与当前版本比较。
pub fn check_update() -> Result<UpdateInfo, String> {
    let url = format!("https://api.github.com/repos/{GITHUB_REPO}/releases/latest");
    let response = agent(API_TIMEOUT)
        .get(&url)
        .call()
        .map_err(|e| format!("无法访问 GitHub Releases：{e}"))?;
    let release: GitHubRelease = response
        .into_json()
        .map_err(|e| format!("解析 GitHub Releases 响应失败：{e}"))?;
    if release.draft.unwrap_or(false) || release.prerelease.unwrap_or(false) {
        return Err("最新发行版为预发布或草稿，已忽略".into());
    }
    let latest_version = normalize_version(&release.tag_name);
    let current_version = env!("CARGO_PKG_VERSION").to_string();
    let asset = pick_asset(&release.assets, std::env::consts::OS, std::env::consts::ARCH)
        .map(|i| &release.assets[i]);
    let body = release.body.unwrap_or_default().trim().to_string();
    let release_notes = if body.chars().count() > MAX_RELEASE_NOTES {
        format!("{}…", body.chars().take(MAX_RELEASE_NOTES).collect::<String>())
    } else {
        body
    };
    Ok(UpdateInfo {
        current_version: current_version.clone(),
        latest_version: latest_version.clone(),
        update_available: is_newer(&current_version, &latest_version),
        release_url: release.html_url,
        release_name: release.name.unwrap_or_else(|| format!("v{latest_version}")),
        published_at: release.published_at,
        release_notes,
        asset_name: asset.map(|a| a.name.clone()),
        asset_size: asset.map(|a| a.size),
        asset_url: asset.map(|a| a.browser_download_url.clone()),
        repo: GITHUB_REPO.to_string(),
    })
}

/// 仅允许从 GitHub 官方域下载更新，避免任意 URL 下载执行。
fn validate_download_url(url: &str) -> Result<(), String> {
    let ok = url.starts_with("https://github.com/")
        || url.starts_with("https://objects.githubusercontent.com/");
    if !ok || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("更新下载地址不合法（仅允许 GitHub HTTPS 链接）".into());
    }
    Ok(())
}

fn download_dir() -> Result<std::path::PathBuf, String> {
    let dir = dirs::data_local_dir()
        .ok_or("无法确定本地数据目录")?
        .join("NachaZip")
        .join("updates");
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建更新目录失败：{e}"))?;
    Ok(dir)
}

/// 流式下载更新资产，实时推送 `update-progress` 事件，并校验文件大小。
pub fn download_update(
    asset_url: &str,
    expected_size: Option<u64>,
    version: &str,
    app: &AppHandle,
    cancel: &AtomicBool,
) -> Result<DownloadedUpdate, String> {
    validate_download_url(asset_url)?;
    let raw_name = asset_url.rsplit('/').next().unwrap_or("update.bin");
    let safe_name: String = raw_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if safe_name.is_empty() || safe_name == "." || safe_name == ".." {
        return Err("更新文件名不合法".into());
    }
    let path = download_dir()?.join(&safe_name);
    if path.exists() {
        let _ = std::fs::remove_file(&path);
    }

    let response = agent(DOWNLOAD_TIMEOUT)
        .get(asset_url)
        .call()
        .map_err(|e| format!("下载更新失败：{e}"))?;
    let total = response
        .header("Content-Length")
        .and_then(|v| v.parse::<u64>().ok())
        .or(expected_size)
        .unwrap_or(0);
    let mut file = std::fs::File::create(&path).map_err(|e| format!("创建更新文件失败：{e}"))?;
    let mut reader = response.into_reader();
    let mut buf = [0u8; CHUNK_SIZE];
    let mut downloaded: u64 = 0;

    loop {
        if cancel.load(Ordering::SeqCst) {
            drop(file);
            let _ = std::fs::remove_file(&path);
            return Err("已取消更新下载".into());
        }
        let n = reader
            .read(&mut buf)
            .map_err(|e| format!("读取更新文件失败：{e}"))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])
            .map_err(|e| format!("写入更新文件失败：{e}"))?;
        downloaded += n as u64;
        if expected_size.map_or(false, |exp| downloaded > exp + 1024) {
            drop(file);
            let _ = std::fs::remove_file(&path);
            return Err("下载文件大小超出预期，已中止".into());
        }
        let display_total = total.max(expected_size.unwrap_or(0));
        let percent = if display_total > 0 {
            ((downloaded * 100 / display_total).min(100)) as u32
        } else {
            0
        };
        let _ = app.emit(
            "update-progress",
            UpdateProgress {
                downloaded,
                total: display_total,
                percent,
            },
        );
    }
    drop(file);
    if let Some(exp) = expected_size {
        if downloaded != exp {
            let _ = std::fs::remove_file(&path);
            return Err(format!(
                "下载文件大小不符（实际 {downloaded}，预期 {exp}），已删除"
            ));
        }
    }
    let lower = safe_name.to_ascii_lowercase();
    let is_installer = lower.ends_with(".exe") || lower.ends_with(".msi");
    Ok(DownloadedUpdate {
        version: version.to_string(),
        file_path: path.to_string_lossy().to_string(),
        file_name: safe_name,
        is_installer,
    })
}

/// 启动安装包，或打开便携包所在目录；只允许执行更新目录内的文件。
pub fn install_update(file_path: &str) -> Result<String, String> {
    let path = Path::new(file_path);
    if !path.is_file() {
        return Err("更新文件不存在".into());
    }
    let expected_dir = download_dir()?;
    let canonical = path
        .canonicalize()
        .map_err(|e| format!("无法解析更新文件路径：{e}"))?;
    if canonical.parent() != Some(expected_dir.as_path()) {
        return Err("更新文件路径不在下载目录中，拒绝执行".into());
    }
    let lower = canonical
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    #[cfg(windows)]
    if lower.ends_with(".exe") {
        std::process::Command::new(&canonical)
            .spawn()
            .map_err(|e| format!("启动安装程序失败：{e}"))?;
        return Ok("安装程序已启动，应用即将退出以完成更新".into());
    } else if lower.ends_with(".msi") {
        std::process::Command::new("msiexec")
            .arg("/i")
            .arg(&canonical)
            .spawn()
            .map_err(|e| format!("启动 MSI 安装失败：{e}"))?;
        return Ok("安装程序已启动，应用即将退出以完成更新".into());
    }

    #[cfg(not(windows))]
    if lower.ends_with(".dmg") || lower.ends_with(".appimage") || lower.ends_with(".deb") {
        let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
        std::process::Command::new(opener)
            .arg(&canonical)
            .spawn()
            .map_err(|e| format!("打开安装包失败：{e}"))?;
        return Ok("安装程序已启动，应用即将退出以完成更新".into());
    }

    if let Some(parent) = canonical.parent() {
        path_utils::open_folder_in_explorer(parent)?;
    }
    Ok("已打开更新目录，请解压便携包并替换程序文件".into())
}

/// 在系统默认浏览器中打开 GitHub 发布页。
pub fn open_release_page(url: &str) -> Result<(), String> {
    if !url.starts_with("https://github.com/")
        || url.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err("发布页地址不合法".into());
    }
    #[cfg(windows)]
    {
        std::process::Command::new("rundll32")
            .arg("url.dll,FileProtocolHandler")
            .arg(url)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(url)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(name: &str, size: u64) -> GitHubAsset {
        GitHubAsset {
            name: name.into(),
            size,
            browser_download_url: format!("https://github.com/o/r/releases/download/v1/{name}"),
        }
    }

    #[test]
    fn version_normalize_and_compare() {
        assert_eq!(normalize_version("  v1.2.3  "), "1.2.3");
        assert!(is_newer("0.1.0", "v0.2.0"));
        assert!(is_newer("0.1.0", "0.1.1"));
        assert!(!is_newer("0.2.0", "v0.1.9"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(is_newer("0.1.0", "v0.2"));
    }

    #[test]
    fn picks_windows_installer_over_portable_and_checksums() {
        let assets = vec![
            asset("latest.json", 100),
            asset("SayHi_Zip_0.2.0_aarch64-setup.exe", 1),
            asset("SayHi_Zip_0.2.0_x64-portable.zip", 2),
            asset("SayHi_Zip_0.2.0_x64-setup.exe", 3),
            asset("SayHi_Zip_0.2.0_x64-setup.exe.sha256", 4),
            asset("SayHi_Zip_0.2.0_macOS.dmg", 5),
        ];
        let idx = pick_asset(&assets, "windows", "x86_64").unwrap();
        assert_eq!(assets[idx].name, "SayHi_Zip_0.2.0_x64-setup.exe");
        let arm = pick_asset(&assets, "windows", "aarch64").unwrap();
        assert_eq!(assets[arm].name, "SayHi_Zip_0.2.0_aarch64-setup.exe");
        let mac = pick_asset(&assets, "macos", "aarch64").unwrap();
        assert_eq!(assets[mac].name, "SayHi_Zip_0.2.0_macOS.dmg");
    }

    /// 联网冒烟测试：验证 TLS 后端、GitHub API 可达性与 Release JSON 可解析。
    /// 不校验资产数量——目标仓库的 latest release 可能本身不带附件。
    #[test]
    #[ignore]
    fn github_api_smoke_test() {
        let url = "https://api.github.com/repos/tauri-apps/tauri/releases/latest";
        let resp = agent(API_TIMEOUT)
            .get(url)
            .call()
            .expect("应能访问 GitHub API");
        let release: GitHubRelease = resp.into_json().expect("应能解析 Release JSON");
        assert!(!release.tag_name.is_empty());
    }

    #[test]
    fn validates_download_url_host() {
        assert!(validate_download_url("https://github.com/o/r/releases/download/v1/a.exe").is_ok());
        assert!(validate_download_url("https://objects.githubusercontent.com/file.exe").is_ok());
        assert!(validate_download_url("http://github.com/a.exe").is_err());
        assert!(validate_download_url("https://evil.example/a.exe").is_err());
        assert!(validate_download_url("https://github.com/a b.exe").is_err());
    }
}
