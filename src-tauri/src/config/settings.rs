//! 用户设置持久化（`config.yaml`）。
//!
//! 采用绿色软件风格：配置文件 `config.yaml` 放在「软件所在文件夹」（可执行文件所在目录），
//! 与 exe 一起移动即可带走设置。所有设置项（外观主题、默认压缩格式、默认压缩等级、
//! 默认文件夹、文件关联结果）在设置对话框点击「保存」时一次性写入；写入失败时由调用方提示。

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::engine::ArchiveFormat;

/// 配置文件名（位于软件所在文件夹）。
pub const CONFIG_FILE: &str = "config.yaml";

/// 外观主题设置（与 `AppState.dark_override` 互转；彩色主题均为浅色系）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeSetting {
    /// 跟随系统（`dark_override = None`）。
    System,
    /// 浅色（`Some(false)`）。
    Light,
    /// 深色（`Some(true)`）。
    Dark,
    /// 浅蓝主题本色。
    LightBlue,
    /// 浅绿主题本色。
    LightGreen,
    /// 浅红主题本色。
    LightRed,
    /// 浅青主题本色。
    LightCyan,
    /// 浅橙主题本色。
    LightOrange,
}

impl Default for ThemeSetting {
    fn default() -> Self {
        Self::System
    }
}

/// 界面语言设置（前端按此切换中 / 英双语）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LanguageSetting {
    /// 简体中文。
    Zh,
    /// English.
    En,
}

impl Default for LanguageSetting {
    fn default() -> Self {
        Self::Zh
    }
}

impl LanguageSetting {
    /// 配置枚举 → 前端语言代码。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Zh => "zh",
            Self::En => "en",
        }
    }

    /// 解析前端传来的语言代码；未知值回退中文。
    pub fn parse(value: &str) -> Self {
        match value.trim().to_lowercase().as_str() {
            "en" | "en-us" => Self::En,
            _ => Self::Zh,
        }
    }
}

impl ThemeSetting {
    /// `dark_override` → 配置枚举。
    pub fn from_override(value: Option<bool>) -> Self {
        match value {
            None => Self::System,
            Some(false) => Self::Light,
            Some(true) => Self::Dark,
        }
    }

    /// 配置枚举 → `dark_override`。
    pub fn to_override(self) -> Option<bool> {
        match self {
            Self::System => None,
            Self::Light
            | Self::LightBlue
            | Self::LightGreen
            | Self::LightRed
            | Self::LightCyan
            | Self::LightOrange => Some(false),
            Self::Dark => Some(true),
        }
    }
}

/// `config.yaml` 中保存的全部设置。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// 外观主题：system / light / dark / light_blue / light_green / light_red / light_cyan / light_orange。
    pub theme: ThemeSetting,
    /// 界面语言：zh（哪吒压缩）/ en（NachaZip），默认中文。
    pub language: LanguageSetting,
    /// 默认压缩格式（标准扩展名：zip / tar / tar.gz / tar.bz2 / tar.xz / 7z）。
    pub default_format: String,
    /// 默认压缩等级（0-9）。
    pub default_level: u32,
    /// 默认文件夹；None 或路径失效时回退到软件所在文件夹。
    pub default_folder: Option<PathBuf>,
    /// 文件关联操作后实际已关联到本应用的扩展名列表。
    pub file_associations: Vec<String>,
    /// 是否启用资源管理器右键菜单（HKCU 静态 Shell 动词）。
    pub shell_menu: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: ThemeSetting::System,
            language: LanguageSetting::Zh,
            default_format: ArchiveFormat::Zip.extension().to_string(),
            default_level: 6,
            default_folder: None,
            file_associations: Vec::new(),
            shell_menu: false,
        }
    }
}

impl Settings {
    /// 默认文件夹实际路径：配置值存在且为目录时采用，否则回退到软件所在文件夹。
    pub fn resolved_default_folder(&self) -> PathBuf {
        self.default_folder
            .as_ref()
            .filter(|path| path.is_dir())
            .cloned()
            .unwrap_or_else(app_dir)
    }

    /// 默认压缩格式：解析失败或只读格式（RAR）回退 ZIP。
    pub fn resolved_default_format(&self) -> ArchiveFormat {
        ArchiveFormat::parse_str(&self.default_format)
            .filter(|format| format.supports_write())
            .unwrap_or(ArchiveFormat::Zip)
    }

    /// 默认压缩等级：限制在 0-9。
    pub fn resolved_default_level(&self) -> u32 {
        self.default_level.min(9)
    }
}

/// 软件所在文件夹（可执行文件所在目录）。
pub fn app_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|parent| parent.to_path_buf()))
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_default())
}

/// 配置文件 `config.yaml` 的完整路径（位于软件所在文件夹）。
pub fn config_path() -> PathBuf {
    app_dir().join(CONFIG_FILE)
}

/// 从指定配置文件读取设置；文件不存在、为空或 YAML 非法时返回默认设置。
pub fn load_settings_from(file: &Path) -> Settings {
    std::fs::read_to_string(file)
        .ok()
        .and_then(|text| serde_yaml::from_str::<Settings>(&text).ok())
        .unwrap_or_default()
}

/// 把设置写入指定配置文件（覆盖，YAML 格式；父目录不存在时自动创建）。
pub fn save_settings_to(file: &Path, settings: &Settings) -> io::Result<()> {
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let yaml = serde_yaml::to_string(settings)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    std::fs::write(file, yaml)
}

/// 读取软件所在文件夹的 `config.yaml`。
pub fn load_settings() -> Settings {
    load_settings_from(&config_path())
}

/// 读取默认文件夹：取自 `config.yaml`，否则为软件所在文件夹（测试用便捷入口）。
#[cfg(test)]
pub fn load_default_folder() -> PathBuf {
    load_settings().resolved_default_folder()
}

/// 仅更新 `config.yaml` 中的默认文件夹（保留其余设置项；测试用恢复配置）。
#[cfg(test)]
pub fn save_default_folder(folder: &Path) -> io::Result<()> {
    let mut settings = load_settings();
    settings.default_folder = Some(folder.to_path_buf());
    save_settings_to(&config_path(), &settings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_write_round_trip_with_chinese_path() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.yaml");
        let folder = dir.path().join("中文目录");
        std::fs::create_dir_all(&folder).unwrap();
        let settings = Settings {
            theme: ThemeSetting::Dark,
            language: LanguageSetting::En,
            default_format: "7z".to_string(),
            default_level: 9,
            default_folder: Some(folder.clone()),
            file_associations: vec!["zip".to_string(), "7z".to_string()],
            shell_menu: true,
        };

        save_settings_to(&file, &settings).unwrap();
        let loaded = load_settings_from(&file);
        assert_eq!(loaded, settings);
        assert_eq!(loaded.resolved_default_folder(), folder);
        assert_eq!(loaded.resolved_default_format(), ArchiveFormat::Sevenz);
        assert_eq!(loaded.resolved_default_level(), 9);
        // YAML 文本可读，字段名为蛇形命名。
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("theme: dark"), "主题应写为 dark：{text}");
        assert!(text.contains("language: en"), "语言应写为 en：{text}");
        assert!(text.contains("default_format: 7z"), "格式应写入：{text}");
        assert!(text.contains("file_associations:"), "应写入关联列表：{text}");
        assert!(text.contains("shell_menu: true"), "应写入右键菜单开关：{text}");
    }

    #[test]
    fn missing_or_invalid_file_falls_back_to_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.yaml");
        assert_eq!(load_settings_from(&file), Settings::default());
        assert_eq!(
            load_settings_from(&file).resolved_default_folder(),
            app_dir(),
            "无配置时默认文件夹应回退到软件所在文件夹"
        );

        std::fs::write(&file, "theme: [unclosed").unwrap();
        assert_eq!(load_settings_from(&file), Settings::default());

        // 路径不存在的默认文件夹回退到软件所在文件夹；只读格式回退 ZIP。
        let stale = Settings {
            default_format: "rar".to_string(),
            default_level: 99,
            default_folder: Some(dir.path().join("不存在")),
            ..Settings::default()
        };
        save_settings_to(&file, &stale).unwrap();
        let loaded = load_settings_from(&file);
        assert_eq!(loaded.resolved_default_folder(), app_dir());
        assert_eq!(loaded.resolved_default_format(), ArchiveFormat::Zip);
        assert_eq!(loaded.resolved_default_level(), 9);
    }

    #[test]
    fn partial_yaml_uses_defaults_for_missing_fields() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.yaml");
        std::fs::write(&file, "theme: light\ndefault_level: 3\n").unwrap();
        let loaded = load_settings_from(&file);
        assert_eq!(loaded.theme, ThemeSetting::Light);
        assert_eq!(loaded.default_level, 3);
        assert_eq!(loaded.default_format, "zip", "缺省默认格式应为 zip");
        assert_eq!(loaded.language, LanguageSetting::Zh, "缺省语言应为中文");
        assert_eq!(LanguageSetting::parse("en"), LanguageSetting::En);
        assert_eq!(LanguageSetting::parse("zh"), LanguageSetting::Zh);
        assert_eq!(LanguageSetting::En.as_str(), "en");
        assert_eq!(loaded.default_folder, None);
        assert!(loaded.file_associations.is_empty());
        assert!(!loaded.shell_menu, "缺省不应启用右键菜单");
        assert_eq!(ThemeSetting::from_override(Some(true)), ThemeSetting::Dark);
        assert_eq!(ThemeSetting::Dark.to_override(), Some(true));
        assert_eq!(ThemeSetting::System.to_override(), None);
    }

    #[test]
    fn tinted_themes_round_trip_and_are_light() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.yaml");
        for (theme, name) in [
            (ThemeSetting::LightBlue, "light_blue"),
            (ThemeSetting::LightGreen, "light_green"),
            (ThemeSetting::LightRed, "light_red"),
            (ThemeSetting::LightCyan, "light_cyan"),
            (ThemeSetting::LightOrange, "light_orange"),
        ] {
            let settings = Settings {
                theme,
                ..Settings::default()
            };
            save_settings_to(&file, &settings).unwrap();
            let loaded = load_settings_from(&file);
            assert_eq!(loaded.theme, theme, "{name} 应正确回读");
            assert_eq!(theme.to_override(), Some(false), "{name} 应为浅色系");
            assert!(
                std::fs::read_to_string(&file)
                    .unwrap()
                    .contains(&format!("theme: {name}")),
                "config.yaml 应写入 {name}"
            );
        }
    }
}
