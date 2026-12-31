//! Windows 文件关联（设置对话框「文件关联 / 取消关联」）。
//!
//! 写入 `HKCU\Software\Classes`（仅当前用户，无需管理员权限）：
//! - `.{ext}` 默认值 → 本应用 ProgID `SayHiZip.Archive`
//! - `SayHiZip.Archive\shell\open\command` → `"程序路径" "%1"`
//!
//! 平台调用与状态读写分离：生产用 `AssocBackend::Registry`（真实注册表），
//! 测试注入 `AssocBackend::Memory`（内存集合），避免用例污染真实注册表。

use std::path::Path;

#[cfg(test)]
use std::collections::HashSet;
#[cfg(test)]
use std::sync::{Arc, Mutex};

/// 可关联的扩展名（均为应用能自动识别并打开的格式；`.gz` 覆盖 `.tar.gz` 双扩展名）。
pub const ASSOC_EXTS: &[&str] = &["zip", "7z", "rar", "tar", "gz", "bz2", "xz", "tgz"];

/// 本应用的 ProgID（注册表 `Software\Classes` 下的类名）。
pub const PROG_ID: &str = "SayHiZip.Archive";

/// 当前平台是否支持文件关联（仅 Windows）。
pub fn supported() -> bool {
    cfg!(windows)
}

/// 纯函数：shell open 命令模板（`"程序路径" "%1"`），路径含空格时加引号。
pub fn open_command(exe: &Path) -> String {
    format!("\"{}\" \"%1\"", exe.display())
}

/// 文件关联后端：生产读写注册表，测试用内存集合。
#[derive(Clone)]
pub enum AssocBackend {
    /// 真实注册表（HKCU，仅当前用户）。
    Registry,
    /// 内存集合（测试用，共享句柄可直接断言）。
    #[cfg(test)]
    Memory(Arc<Mutex<HashSet<String>>>),
    /// 测试用：读取恒为未关联，写入恒失败（验证错误提示分支）。
    #[cfg(test)]
    Failing,
}

impl AssocBackend {
    /// 查询扩展名当前是否已关联到本应用。
    pub fn probe(&self, ext: &str) -> bool {
        match self {
            Self::Registry => registry::is_associated(ext),
            #[cfg(test)]
            Self::Memory(set) => set.lock().expect("文件关联集合锁中毒").contains(ext),
            #[cfg(test)]
            Self::Failing => false,
        }
    }

    /// 写入（on=true）或取消（on=false）单个扩展名的关联。
    pub fn apply(&self, ext: &str, on: bool) -> Result<(), String> {
        match self {
            Self::Registry => {
                if on {
                    registry::associate(ext)
                } else {
                    registry::disassociate(ext)
                }
            }
            #[cfg(test)]
            Self::Memory(set) => {
                let mut set = set.lock().expect("文件关联集合锁中毒");
                if on {
                    set.insert(ext.to_string());
                } else {
                    set.remove(ext);
                }
                Ok(())
            }
            #[cfg(test)]
            Self::Failing => Err("模拟注册表写入失败".to_string()),
        }
    }
}

/// Windows 注册表实现（HKCU，仅当前用户、免管理员）。
#[cfg(windows)]
mod registry {
    use super::{PROG_ID, open_command};
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ, RegCloseKey, RegCreateKeyW,
        RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    };
    #[cfg(test)]
    use windows_sys::Win32::System::Registry::RegDeleteKeyW;

    /// `RegOpenKeyExW`/`RegCreateKeyExW` 成功。
    const ERROR_SUCCESS: u32 = 0;
    /// 值不存在（取消关联时键已无默认值，视为成功）。
    const ERROR_FILE_NOT_FOUND: u32 = 2;

    /// 转 UTF-16 并补结尾 0。
    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// 读 `HKCU\Software\Classes\{subkey}` 的默认值（值名为空）。
    fn read_default(subkey: &str) -> Option<String> {
        unsafe {
            let subkey = wide(subkey);
            let mut key: HKEY = std::ptr::null_mut();
            if RegOpenKeyExW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                0,
                KEY_READ,
                &mut key,
            ) != ERROR_SUCCESS
            {
                return None;
            }
            let mut buffer = [0u16; 1024];
            let mut size = (buffer.len() * 2) as u32;
            let mut kind = 0u32;
            let code = RegQueryValueExW(
                key,
                std::ptr::null(),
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

    /// 写 `HKCU\Software\Classes\{subkey}` 的默认值（不存在的键自动创建）。
    fn write_default(subkey: &str, value: &str) -> Result<(), String> {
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
            let data: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
            let code = RegSetValueExW(
                key,
                std::ptr::null(),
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

    /// 删除 `HKCU\Software\Classes\{subkey}` 的默认值（键不存在视为成功）。
    fn delete_default(subkey: &str) -> Result<(), String> {
        unsafe {
            let subkey = wide(subkey);
            let mut key: HKEY = std::ptr::null_mut();
            let code = RegOpenKeyExW(
                HKEY_CURRENT_USER,
                subkey.as_ptr(),
                0,
                KEY_WRITE,
                &mut key,
            );
            if code != ERROR_SUCCESS {
                return Ok(());
            }
            let code = RegDeleteValueW(key, std::ptr::null());
            RegCloseKey(key);
            if code != ERROR_SUCCESS && code != ERROR_FILE_NOT_FOUND {
                return Err(format!("删除注册表值失败（错误码 {code}）"));
            }
            Ok(())
        }
    }

    /// 扩展名是否已关联到本应用（查当前用户的 `.ext` 默认值是否为本应用 ProgID）。
    pub fn is_associated(ext: &str) -> bool {
        read_default(&format!(r"Software\Classes\.{ext}")).as_deref() == Some(PROG_ID)
    }

    /// 通知 Shell 关联与图标已变更，资源管理器立即刷新（否则图标走缓存不更新）。
    fn notify_shell() {
        use windows_sys_shell::Win32::UI::Shell::{
            SHCNF_IDLIST, SHCNE_ASSOCCHANGED, SHCNE_UPDATEIMAGE, SHChangeNotify,
        };
        unsafe {
            SHChangeNotify(
                (SHCNE_ASSOCCHANGED | SHCNE_UPDATEIMAGE) as i32,
                SHCNF_IDLIST,
                std::ptr::null(),
                std::ptr::null(),
            );
        }
    }

    /// 关联扩展名：写 ProgID 定义（描述/图标/打开命令）并把 `.ext` 指向它。
    pub fn associate(ext: &str) -> Result<(), String> {
        let exe = std::env::current_exe().map_err(|err| format!("无法定位程序路径: {err}"))?;
        let icon = format!("\"{}\",0", exe.display());
        write_default(&format!(r"Software\Classes\{PROG_ID}"), "哪吒压缩 / NachaZip 压缩包")?;
        write_default(&format!(r"Software\Classes\{PROG_ID}\DefaultIcon"), &icon)?;
        write_default(
            &format!(r"Software\Classes\{PROG_ID}\shell\open\command"),
            &open_command(&exe),
        )?;
        write_default(&format!(r"Software\Classes\.{ext}"), PROG_ID)?;
        notify_shell();
        Ok(())
    }

    /// 取消关联：仅当默认值指向本应用时才删除，避免破坏其他程序的关联。
    pub fn disassociate(ext: &str) -> Result<(), String> {
        if !is_associated(ext) {
            return Ok(());
        }
        let result = delete_default(&format!(r"Software\Classes\.{ext}"));
        notify_shell();
        result
    }

    /// 删除整个键（仅手动往返测试的清理用）。
    #[cfg(test)]
    pub fn delete_key(subkey: &str) {
        unsafe {
            let subkey = wide(subkey);
            let _ = RegDeleteKeyW(HKEY_CURRENT_USER, subkey.as_ptr());
        }
    }
}

/// 非 Windows 平台：不支持文件关联。
#[cfg(not(windows))]
mod registry {
    pub fn is_associated(_ext: &str) -> bool {
        false
    }

    pub fn associate(_ext: &str) -> Result<(), String> {
        Err("文件关联仅支持 Windows".to_string())
    }

    pub fn disassociate(_ext: &str) -> Result<(), String> {
        Err("文件关联仅支持 Windows".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 打开命令必须把程序路径包进引号，并把文件路径作为 `%1` 传入。
    #[test]
    fn open_command_quotes_exe_and_passes_file_arg() {
        let exe = Path::new(r"C:\Program Files\SayHi Zip\sayhi_zip.exe");
        assert_eq!(
            open_command(exe),
            r#""C:\Program Files\SayHi Zip\sayhi_zip.exe" "%1""#
        );
    }

    /// 可关联扩展名去重且不带点（注册表键名拼接约定）。
    #[test]
    fn assoc_exts_are_unique_without_leading_dot() {
        let mut seen = std::collections::HashSet::new();
        for ext in ASSOC_EXTS {
            assert!(!ext.starts_with('.'), "扩展名不应带点: {ext}");
            assert!(seen.insert(*ext), "扩展名重复: {ext}");
        }
        assert!(!ASSOC_EXTS.is_empty());
    }

    /// 内存后端：写入 / 取消 / 查询往返一致（测试注入路径的行为）。
    #[test]
    fn memory_backend_apply_roundtrip() {
        let backend = AssocBackend::Memory(Arc::new(Mutex::new(HashSet::new())));
        assert!(!backend.probe("zip"));
        backend.apply("zip", true).unwrap();
        assert!(backend.probe("zip"));
        backend.apply("zip", false).unwrap();
        assert!(!backend.probe("zip"));
    }

    /// 真实注册表往返（手动执行，不随常规测试跑）：
    /// `cargo test --bin sayhi_zip registry_roundtrip -- --ignored`
    /// 只碰测试扩展名 `.sayhi_zip_test` 与本应用 ProgID，结束时清理扩展名键。
    #[test]
    #[cfg(windows)]
    #[ignore = "写真实 HKCU 注册表，仅手动执行"]
    fn registry_roundtrip_manual() {
        if !supported() {
            return;
        }
        let ext = "sayhi_zip_test";
        // 幂等：先清掉上次可能残留的关联。
        registry::disassociate(ext).expect("清理残留关联应成功");
        assert!(!registry::is_associated(ext), "清理后不应处于关联状态");

        registry::associate(ext).expect("应能写入注册表");
        assert!(registry::is_associated(ext), "关联后查询应命中");

        registry::disassociate(ext).expect("应能取消关联");
        assert!(!registry::is_associated(ext), "取消后查询应落空");

        // 清理测试期间创建的扩展名键（ProgID 键保留，供正式关联复用）。
        registry::delete_key(&format!(r"Software\Classes\.{ext}"));
    }
}
