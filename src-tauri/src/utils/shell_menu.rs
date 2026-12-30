//! Windows 资源管理器右键菜单（HKCU 静态 Shell 动词，免管理员权限）。
//!
//! 注册在 `HKCU\Software\Classes` 下，使用独立动词名 `SayHiZip.*`，不覆盖其他软件的条目：
//! - `*\shell\SayHiZip.Compress` / `Directory\shell\SayHiZip.Compress`：
//!   压缩选中文件/文件夹，`MultiSelectModel=Player` + `%*` 一次传入同一进程；
//! - `Directory\Background\shell\SayHiZip.Compress.Folder`：目录空白处「压缩当前文件夹」；
//! - `*\shell\SayHiZip.Extract`：按 `AppliesTo` 仅在支持的压缩包扩展名上显示。
//!
//! 写入与状态分离：`ShellMenuBackend::Registry` 为生产实现（真实注册表），
//! `ShellMenuBackend::Memory` 为测试注入实现，避免单元测试污染真实 HKCU。

#[cfg(test)]
use std::collections::BTreeMap;
use std::path::Path;
#[cfg(test)]
use std::sync::{Arc, Mutex};

use crate::utils::file_assoc::ASSOC_EXTS;

/// 压缩动词键（所有文件）。
pub const STAR_COMPRESS_KEY: &str = r"*\shell\SayHiZip.Compress";
/// 压缩动词键（文件夹）。
pub const DIR_COMPRESS_KEY: &str = r"Directory\shell\SayHiZip.Compress";
/// 目录空白处压缩动词键。
pub const BG_COMPRESS_KEY: &str = r"Directory\Background\shell\SayHiZip.Compress.Folder";
/// 解压动词键（仅压缩包）。
pub const EXTRACT_KEY: &str = r"*\shell\SayHiZip.Extract";

/// 纯函数：压缩命令模板（`Player` 模型用 `%*` 一次性接收全部选中项）。
pub fn compress_command(exe: &Path) -> String {
    format!("\"{}\" --shell-compress \"%*\"", exe.display())
}

/// 纯函数：目录空白处压缩命令模板（`%V` 为当前目录）。
pub fn background_compress_command(exe: &Path) -> String {
    format!("\"{}\" --shell-compress \"%V\"", exe.display())
}

/// 纯函数：解压命令模板（单个压缩包）。
pub fn extract_command(exe: &Path) -> String {
    format!("\"{}\" --shell-extract \"%1\"", exe.display())
}

/// 纯函数：`AppliesTo` 扩展名过滤表达式，由 `ASSOC_EXTS` 单一数据源生成。
pub fn applies_to() -> String {
    ASSOC_EXTS
        .iter()
        .map(|ext| format!("System.FileExtension:=\".{ext}\""))
        .collect::<Vec<_>>()
        .join(" OR ")
}

/// 图标值：`"exe路径",0`。
fn icon_value(exe: &Path) -> String {
    format!("\"{}\",0", exe.display())
}

struct VerbSpec {
    key: &'static str,
    label: &'static str,
    multiselect: &'static str,
    command: String,
    applies_to: Option<String>,
}

fn specs(exe: &Path) -> Vec<VerbSpec> {
    vec![
        VerbSpec {
            key: STAR_COMPRESS_KEY,
            label: "压缩到哪吒压缩...",
            multiselect: "Player",
            command: compress_command(exe),
            applies_to: None,
        },
        VerbSpec {
            key: DIR_COMPRESS_KEY,
            label: "压缩到哪吒压缩...",
            multiselect: "Player",
            command: compress_command(exe),
            applies_to: None,
        },
        VerbSpec {
            key: BG_COMPRESS_KEY,
            label: "压缩当前文件夹...",
            multiselect: "Single",
            command: background_compress_command(exe),
            applies_to: None,
        },
        VerbSpec {
            key: EXTRACT_KEY,
            label: "解压到哪吒压缩...",
            multiselect: "Single",
            command: extract_command(exe),
            applies_to: Some(applies_to()),
        },
    ]
}

/// 右键菜单后端：生产读写注册表；测试用内存键值表。
#[derive(Clone)]
pub enum ShellMenuBackend {
    Registry,
    #[cfg(test)]
    Memory(Arc<Mutex<BTreeMap<String, String>>>),
    #[cfg(test)]
    Failing,
}

impl ShellMenuBackend {
    /// 写入 `HKCU\Software\Classes\{subkey}` 下的命名值（`None` 表示默认值）。
    fn write_value(&self, subkey: &str, name: Option<&str>, value: &str) -> Result<(), String> {
        match self {
            Self::Registry => registry::write_value(subkey, name, value),
            #[cfg(test)]
            Self::Memory(map) => {
                let mut map = map.lock().expect("右键菜单集合锁中毒");
                map.insert(format!("{subkey}|{}", name.unwrap_or("")), value.to_string());
                Ok(())
            }
            #[cfg(test)]
            Self::Failing => Err("模拟右键菜单注册表写入失败".to_string()),
        }
    }

    /// 读取指定命名值（`None` 表示默认值）；不存在时返回 None。
    fn read_value(&self, subkey: &str, name: Option<&str>) -> Option<String> {
        match self {
            Self::Registry => registry::read_value(subkey, name),
            #[cfg(test)]
            Self::Memory(map) => map
                .lock()
                .expect("右键菜单集合锁中毒")
                .get(&format!("{subkey}|{}", name.unwrap_or("")))
                .cloned(),
            #[cfg(test)]
            Self::Failing => None,
        }
    }

    /// 读取默认值；不存在时返回 None。
    fn read_default(&self, subkey: &str) -> Option<String> {
        self.read_value(subkey, None)
    }

    /// 删除动词子树（含 command 子键）。
    fn delete_tree(&self, subkey: &str) -> Result<(), String> {
        match self {
            Self::Registry => registry::delete_tree(subkey),
            #[cfg(test)]
            Self::Memory(map) => {
                let mut map = map.lock().expect("右键菜单集合锁中毒");
                let self_prefix = format!("{subkey}|");
                let child_prefix = format!("{subkey}\\");
                map.retain(|key, _| {
                    !key.starts_with(&self_prefix) && !key.starts_with(&child_prefix)
                });
                Ok(())
            }
            #[cfg(test)]
            Self::Failing => Err("模拟右键菜单注册表删除失败".to_string()),
        }
    }

    /// 安装/刷新全部右键动词（幂等）。
    pub fn install(&self) -> Result<(), String> {
        let exe = std::env::current_exe().map_err(|err| format!("无法定位程序路径: {err}"))?;
        let icon = icon_value(&exe);
        for spec in specs(&exe) {
            let verb = format!(r"Software\Classes\{}", spec.key);
            self.write_value(&verb, None, spec.label)?;
            self.write_value(&verb, Some("Icon"), &icon)?;
            self.write_value(&verb, Some("MultiSelectModel"), spec.multiselect)?;
            if let Some(applies) = spec.applies_to {
                self.write_value(&verb, Some("AppliesTo"), &applies)?;
            }
            self.write_value(
                &format!(r"{verb}\command"),
                None,
                &spec.command,
            )?;
        }
        Ok(())
    }

    /// 仅当 command 指向当前 exe 时清理对应动词，避免误删其他软件菜单。
    pub fn uninstall(&self) -> Result<(), String> {
        let exe = std::env::current_exe().map_err(|err| format!("无法定位程序路径: {err}"))?;
        let marker = exe.to_string_lossy().to_lowercase();
        let mut errors = Vec::new();
        for spec in specs(&exe) {
            let verb = format!(r"Software\Classes\{}", spec.key);
            let command = self.read_default(&format!(r"{verb}\command"));
            if command
                .as_deref()
                .is_some_and(|cmd| cmd.to_lowercase().contains(&marker))
            {
                if let Err(err) = self.delete_tree(&verb) {
                    errors.push(err);
                }
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("；"))
        }
    }

    /// 是否已安装指向当前 exe 的右键压缩项。
    pub fn is_installed(&self) -> bool {
        let Ok(exe) = std::env::current_exe() else {
            return false;
        };
        let marker = exe.to_string_lossy().to_lowercase();
        self.read_default(&format!(
            r"Software\Classes\{STAR_COMPRESS_KEY}\command"
        ))
        .is_some_and(|cmd| cmd.to_lowercase().contains(&marker))
    }
}

/// 生产入口：安装右键菜单。
pub fn install() -> Result<(), String> {
    ShellMenuBackend::Registry.install()
}

/// 生产入口：安全卸载右键菜单。
pub fn uninstall() -> Result<(), String> {
    ShellMenuBackend::Registry.uninstall()
}

/// 生产入口：探测右键菜单是否已安装。
pub fn is_installed() -> bool {
    ShellMenuBackend::Registry.is_installed()
}

/// 当前平台是否支持右键菜单注册（仅 Windows）。
pub fn supported() -> bool {
    cfg!(windows)
}

#[cfg(windows)]
mod registry {
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, REG_SZ, RegCloseKey, RegCreateKeyW,
        RegDeleteTreeW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    };

    const ERROR_SUCCESS: u32 = 0;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn read_value(subkey: &str, name: Option<&str>) -> Option<String> {
        unsafe {
            let subkey = wide(subkey);
            let name = name.map(wide);
            let name_ptr = name.as_ref().map(|v| v.as_ptr()).unwrap_or(std::ptr::null());
            let mut key: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_READ, &mut key)
                != ERROR_SUCCESS
            {
                return None;
            }
            let mut buffer = [0u16; 2048];
            let mut size = (buffer.len() * 2) as u32;
            let mut kind = 0u32;
            let code = RegQueryValueExW(
                key,
                name_ptr,
                std::ptr::null(),
                &mut kind,
                buffer.as_mut_ptr() as *mut u8,
                &mut size,
            );
            RegCloseKey(key);
            if code != ERROR_SUCCESS || kind != REG_SZ {
                return None;
            }
            let units = (size as usize / 2).min(buffer.len());
            let mut end = units;
            while end > 0 && buffer[end - 1] == 0 {
                end -= 1;
            }
            Some(String::from_utf16_lossy(&buffer[..end]))
        }
    }

    pub fn write_value(subkey: &str, name: Option<&str>, value: &str) -> Result<(), String> {
        unsafe {
            let subkey = wide(subkey);
            let mut key: HKEY = std::ptr::null_mut();
            let code = RegCreateKeyW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                &mut key,
            );
            if code != ERROR_SUCCESS {
                return Err(format!("创建注册表键失败（错误码 {code}）"));
            }
            let name = name.map(wide);
            let name_ptr = name.as_ref().map(|v| v.as_ptr()).unwrap_or(std::ptr::null());
            let data: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
            let code = RegSetValueExW(
                key,
                name_ptr,
                0,
                REG_SZ,
                data.as_ptr() as *const u8,
                (data.len() * 2) as u32,
            );
            RegCloseKey(key);
            if code != ERROR_SUCCESS {
                return Err(format!("写入注册表值失败（错误码 {code}）"));
            }
            Ok(())
        }
    }

    pub fn delete_tree(subkey: &str) -> Result<(), String> {
        unsafe {
            let subkey = wide(subkey);
            let code = RegDeleteTreeW(HKEY_CURRENT_USER, subkey.as_ptr());
            // 键不存在时视为已卸载。
            if code == ERROR_SUCCESS || code == 2 {
                Ok(())
            } else {
                Err(format!("删除注册表键失败（错误码 {code}）"))
            }
        }
    }
}

#[cfg(not(windows))]
mod registry {
    pub fn read_value(_subkey: &str, _name: Option<&str>) -> Option<String> {
        None
    }

    pub fn write_value(_subkey: &str, _name: Option<&str>, _value: &str) -> Result<(), String> {
        Err("右键菜单仅支持 Windows".to_string())
    }

    pub fn delete_tree(_subkey: &str) -> Result<(), String> {
        Err("右键菜单仅支持 Windows".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory_backend() -> ShellMenuBackend {
        ShellMenuBackend::Memory(Arc::new(Mutex::new(BTreeMap::new())))
    }

    /// 压缩命令保留 `%*`，并把 exe 路径加引号。
    #[test]
    fn compress_command_uses_player_star_star() {
        let exe = Path::new(r"C:\Program Files\SayHi Zip\sayhi_zip.exe");
        assert_eq!(
            compress_command(exe),
            r#""C:\Program Files\SayHi Zip\sayhi_zip.exe" --shell-compress "%*""#
        );
        assert_eq!(
            background_compress_command(exe),
            r#""C:\Program Files\SayHi Zip\sayhi_zip.exe" --shell-compress "%V""#
        );
        assert_eq!(
            extract_command(exe),
            r#""C:\Program Files\SayHi Zip\sayhi_zip.exe" --shell-extract "%1""#
        );
    }

    /// `AppliesTo` 覆盖全部已关联扩展名，且不改 .zip 默认程序。
    #[test]
    fn applies_to_covers_all_assoc_exts() {
        let expr = applies_to();
        for ext in ASSOC_EXTS {
            assert!(expr.contains(&format!("System.FileExtension:=\".{ext}\"")), "{expr}");
        }
        assert_eq!(expr.matches(" OR ").count(), ASSOC_EXTS.len() - 1);
    }

    /// 内存后端：安装 → 探测 → 卸载往返；卸载后不留键。
    #[test]
    fn memory_backend_install_uninstall_roundtrip() {
        let backend = memory_backend();
        assert!(!backend.is_installed());
        backend.install().expect("应能安装");
        assert!(backend.is_installed());
        {
            let map = backend.clone();
            let ShellMenuBackend::Memory(map) = map else { unreachable!() };
            let map = map.lock().unwrap();
            assert!(map.contains_key(&format!(r"Software\Classes\{EXTRACT_KEY}|AppliesTo")));
            assert!(map.contains_key(&format!(r"Software\Classes\{STAR_COMPRESS_KEY}|MultiSelectModel")));
            assert_eq!(
                map.get(&format!(r"Software\Classes\{STAR_COMPRESS_KEY}|MultiSelectModel"))
                    .map(String::as_str),
                Some("Player")
            );
        }
        backend.uninstall().expect("应能卸载");
        assert!(!backend.is_installed());
        let ShellMenuBackend::Memory(map) = backend else { unreachable!() };
        assert!(map.lock().unwrap().is_empty(), "卸载后不应残留键值");
    }

    /// 非本应用 exe 的 command 不应被卸载删除。
    #[test]
    fn uninstall_keeps_other_app_command() {
        let backend = memory_backend();
        backend.install().unwrap();
        let ShellMenuBackend::Memory(map) = &backend else { unreachable!() };
        map.lock().unwrap().insert(
            format!(r"Software\Classes\{STAR_COMPRESS_KEY}\command|"),
            r#""C:\Other\app.exe" --shell-compress "%*""#.to_string(),
        );
        backend.uninstall().unwrap();
        let map = map.lock().unwrap();
        assert!(
            map.contains_key(&format!(r"Software\Classes\{STAR_COMPRESS_KEY}\command|")),
            "不应删除其他软件的命令"
        );
    }

    /// 写入失败时向调用方返回可读错误。
    #[test]
    fn failing_backend_reports_error() {
        assert!(ShellMenuBackend::Failing.install().is_err());
    }

    /// 真实 HKCU 注册表往返（手动执行，不随常规测试跑）：
    /// `cargo test --bin sayhi_zip shell_menu_registry_roundtrip_manual -- --ignored`
    #[test]
    #[cfg(windows)]
    #[ignore = "写真实 HKCU 注册表，仅手动执行"]
    fn shell_menu_registry_roundtrip_manual() {
        let backend = ShellMenuBackend::Registry;
        let exe = std::env::current_exe().expect("定位测试 exe");
        let before = backend.is_installed();

        backend.install().expect("安装右键菜单应成功");
        assert!(backend.is_installed());
        assert_eq!(
            backend.read_value(
                &format!(r"Software\Classes\{STAR_COMPRESS_KEY}"),
                Some("MultiSelectModel")
            ),
            Some("Player".to_string())
        );
        assert_eq!(
            backend.read_value(
                &format!(r"Software\Classes\{EXTRACT_KEY}"),
                Some("AppliesTo")
            ),
            Some(applies_to())
        );
        assert_eq!(
            backend.read_default(&format!(r"Software\Classes\{STAR_COMPRESS_KEY}\command")),
            Some(compress_command(&exe))
        );

        backend.uninstall().expect("卸载右键菜单应成功");
        assert!(!backend.is_installed());
        assert_eq!(
            backend.read_default(&format!(r"Software\Classes\{STAR_COMPRESS_KEY}\command")),
            None
        );

        if before {
            backend.install().expect("恢复原有右键菜单");
        }
    }
}
