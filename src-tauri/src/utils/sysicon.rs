//! 系统文件/文件夹图标：通过 Windows Shell 的 SHGetFileInfoW 获取 HICON，
//! 再转成 PNG data URL 供前端三棵树（文件夹树、文件树、压缩文件树）显示。

use std::collections::HashMap;

use serde::Deserialize;

#[derive(Debug, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct SystemIconRequest {
    pub key: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub is_dir: bool,
    /// 文件夹展开态使用系统「打开的文件夹」图标。
    #[serde(default)]
    pub open: bool,
    /// true：按文件名/扩展名取图标（SHGFI_USEFILEATTRIBUTES），无需文件真实存在于磁盘。
    #[serde(default)]
    pub by_name: bool,
}

#[cfg(windows)]
pub fn get_system_icons(requests: &[SystemIconRequest]) -> HashMap<String, String> {
    win::get_system_icons(requests)
}

#[cfg(not(windows))]
pub fn get_system_icons(_requests: &[SystemIconRequest]) -> HashMap<String, String> {
    HashMap::new()
}

#[cfg(windows)]
mod win {
    use super::SystemIconRequest;
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    use std::collections::HashMap;
    use std::ffi::{c_void, OsStr};
    use std::mem::{size_of, zeroed};
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::null_mut;
    use windows_sys_shell::Win32::{
        Graphics::Gdi::*,
        Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL},
        UI::{Shell::*, WindowsAndMessaging::*},
    };

    /// 1bpp 掩码 DIB 需要至少两个调色板项（黑/白）。
    #[repr(C)]
    struct BitmapInfo1bpp {
        header: BITMAPINFOHEADER,
        colors: [RGBQUAD; 2],
    }

    struct GdiObj(HGDIOBJ);
    impl Drop for GdiObj {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { DeleteObject(self.0) };
            }
        }
    }

    struct Dc(HDC);
    impl Drop for Dc {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { DeleteDC(self.0) };
            }
        }
    }

    fn bitmap_info_32(width: usize, height: usize) -> BITMAPINFO {
        let mut bmi: BITMAPINFO = unsafe { zeroed() };
        bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = width as i32;
        // 负高度表示自顶向下，省去翻转。
        bmi.bmiHeader.biHeight = -(height as i32);
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;
        bmi
    }

    fn bitmap_dims(hbm: HBITMAP) -> Option<(usize, usize)> {
        let mut bm: BITMAP = unsafe { zeroed() };
        if unsafe {
            GetObjectW(
                hbm as HGDIOBJ,
                size_of::<BITMAP>() as i32,
                &mut bm as *mut BITMAP as *mut c_void,
            )
        } == 0
        {
            return None;
        }
        if bm.bmWidth <= 0 || bm.bmHeight <= 0 || bm.bmWidth > 256 || bm.bmHeight > 512 {
            return None;
        }
        Some((bm.bmWidth as usize, bm.bmHeight as usize))
    }

    /// 以 32bpp 自顶向下读取位图（BGRA）；对调色板位图 GDI 会自动转换。
    fn read_bgra32(hdc: HDC, hbm: HBITMAP, width: usize, height: usize) -> Option<Vec<u8>> {
        let mut bmi = bitmap_info_32(width, height);
        let mut buf = vec![0u8; width * height * 4];
        let lines = unsafe {
            GetDIBits(
                hdc,
                hbm,
                0,
                height as u32,
                buf.as_mut_ptr().cast::<c_void>(),
                &mut bmi as *mut BITMAPINFO,
                DIB_RGB_COLORS,
            )
        };
        if lines as usize != height {
            return None;
        }
        Some(buf)
    }

    /// 以 1bpp 自顶向下读取图标 AND/XOR 掩码（MSB 在前，行按 4 字节对齐）。
    fn read_mask1(hdc: HDC, hbm: HBITMAP, width: usize, height: usize) -> Option<Vec<u8>> {
        let mut info: BitmapInfo1bpp = unsafe { zeroed() };
        info.header.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.header.biWidth = width as i32;
        info.header.biHeight = -(height as i32);
        info.header.biPlanes = 1;
        info.header.biBitCount = 1;
        info.header.biCompression = BI_RGB;
        info.colors[1] = RGBQUAD {
            rgbBlue: 255,
            rgbGreen: 255,
            rgbRed: 255,
            rgbReserved: 0,
        };
        let stride = (width + 31) / 32 * 4;
        let mut buf = vec![0u8; stride * height];
        let lines = unsafe {
            GetDIBits(
                hdc,
                hbm,
                0,
                height as u32,
                buf.as_mut_ptr().cast::<c_void>(),
                &mut info.header as *mut BITMAPINFOHEADER as *mut BITMAPINFO,
                DIB_RGB_COLORS,
            )
        };
        if lines as usize != height {
            return None;
        }
        Some(buf)
    }

    fn mask_bit(mask: &[u8], stride: usize, row: usize, col: usize) -> u8 {
        match mask.get(row * stride + col / 8) {
            Some(&byte) => (byte >> (7 - (col % 8))) & 1,
            None => 0,
        }
    }

    fn hicon_to_png(hicon: HICON) -> Option<Vec<u8>> {
        let mut info: ICONINFO = unsafe { zeroed() };
        if unsafe { GetIconInfo(hicon, &mut info) } == 0 || info.hbmMask.is_null() {
            return None;
        }
        let _mask_guard = GdiObj(info.hbmMask as HGDIOBJ);
        let _color_guard = GdiObj(info.hbmColor as HGDIOBJ);

        let (width, height) = bitmap_dims(if info.hbmColor.is_null() {
            info.hbmMask
        } else {
            info.hbmColor
        })?;
        let (_, mask_height) = bitmap_dims(info.hbmMask)?;
        if info.hbmColor.is_null() && mask_height < height * 2 {
            return None;
        }

        let hdc = Dc(unsafe { CreateCompatibleDC(null_mut()) });
        if hdc.0.is_null() {
            return None;
        }
        let stride = (width + 31) / 32 * 4;
        let mask_rows = mask_height.min(height * 2);
        let mask = read_mask1(hdc.0, info.hbmMask, width, mask_rows)?;
        let mut rgba = vec![0u8; width * height * 4];

        if !info.hbmColor.is_null() {
            let bgra = read_bgra32(hdc.0, info.hbmColor, width, height)?;
            let has_alpha = bgra.chunks_exact(4).any(|p| p[3] != 0);
            // 掩码为双倍高时，后半部分才是 AND 掩码；单倍高时整个掩码即 AND 掩码。
            let and_offset = if mask_rows >= height * 2 { height } else { 0 };
            for y in 0..height {
                for x in 0..width {
                    let i = (y * width + x) * 4;
                    let and_bit = mask_bit(&mask, stride, and_offset + y, x);
                    let alpha = if and_bit != 0 {
                        0
                    } else if has_alpha {
                        bgra[i + 3]
                    } else {
                        255
                    };
                    let (mut r, mut g, mut b) = (bgra[i + 2], bgra[i + 1], bgra[i]);
                    if alpha == 0 {
                        (r, g, b) = (0, 0, 0);
                    } else if has_alpha && alpha < 255 {
                        // GetDIBits 可能返回预乘 alpha，反预乘以避免半透明边缘发黑。
                        let unpremul =
                            |c: u8| ((c as u32 * 255 + alpha as u32 / 2) / alpha as u32).min(255) as u8;
                        r = unpremul(r);
                        g = unpremul(g);
                        b = unpremul(b);
                    }
                    rgba[i] = r;
                    rgba[i + 1] = g;
                    rgba[i + 2] = b;
                    rgba[i + 3] = alpha;
                }
            }
        } else {
            // 单色图标：掩码前半为 XOR，后半为 AND（1 表示透明）。
            for y in 0..height {
                for x in 0..width {
                    let i = (y * width + x) * 4;
                    let xor_bit = mask_bit(&mask, stride, y, x);
                    let and_bit = mask_bit(&mask, stride, height + y, x);
                    let (r, g, b, a) = if and_bit != 0 {
                        (0, 0, 0, 0)
                    } else if xor_bit != 0 {
                        (0, 0, 0, 255)
                    } else {
                        (255, 255, 255, 255)
                    };
                    rgba[i] = r;
                    rgba[i + 1] = g;
                    rgba[i + 2] = b;
                    rgba[i + 3] = a;
                }
            }
        }

        let mut png_buf = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut png_buf, width as u32, height as u32);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().ok()?;
            writer.write_image_data(&rgba).ok()?;
        }
        Some(png_buf)
    }

    #[cfg(test)]
    fn decode_data_url(url: &str) -> Option<(u32, u32)> {
        let b64 = url.strip_prefix("data:image/png;base64,")?;
        let bytes = STANDARD.decode(b64).ok()?;
        let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        let reader = decoder.read_info().ok()?;
        let info = reader.info();
        Some((info.width, info.height))
    }

    #[test]
    fn returns_system_folder_and_file_icons() {
        let reqs = vec![
            SystemIconRequest {
                key: "folder".into(),
                path: "C:\\".into(),
                is_dir: true,
                open: false,
                by_name: true,
            },
            SystemIconRequest {
                key: "folder-open".into(),
                path: "C:\\".into(),
                is_dir: true,
                open: true,
                by_name: true,
            },
            SystemIconRequest {
                key: "zip".into(),
                path: "sample.zip".into(),
                is_dir: false,
                open: false,
                by_name: true,
            },
            SystemIconRequest {
                key: "txt".into(),
                path: "notes.txt".into(),
                is_dir: false,
                open: false,
                by_name: true,
            },
        ];
        let icons = get_system_icons(&reqs);
        assert_eq!(icons.len(), reqs.len(), "应返回全部系统图标");
        for (key, url) in &icons {
            let dims = decode_data_url(url).unwrap_or_else(|| panic!("{key} 不是合法 PNG data URL"));
            assert!(dims.0 >= 8 && dims.1 >= 8, "{key} 图标尺寸异常: {dims:?}");
        }
    }

    fn icon_data_url(req: &SystemIconRequest) -> Option<String> {
        if req.path.is_empty() {
            return None;
        }
        let wide: Vec<u16> = OsStr::new(&req.path)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut flags = SHGFI_ICON | SHGFI_SMALLICON;
        if req.open {
            flags |= SHGFI_OPENICON;
        }
        if req.by_name {
            flags |= SHGFI_USEFILEATTRIBUTES;
        }
        let attrs = if req.is_dir {
            FILE_ATTRIBUTE_DIRECTORY
        } else {
            FILE_ATTRIBUTE_NORMAL
        };
        let mut info: SHFILEINFOW = unsafe { zeroed() };
        let ok = unsafe {
            SHGetFileInfoW(
                wide.as_ptr(),
                attrs,
                &mut info,
                size_of::<SHFILEINFOW>() as u32,
                flags,
            )
        };
        if ok == 0 || info.hIcon.is_null() {
            return None;
        }
        let png = hicon_to_png(info.hIcon);
        unsafe { DestroyIcon(info.hIcon) };
        let png = png?;
        Some(format!("data:image/png;base64,{}", STANDARD.encode(png)))
    }

    pub fn get_system_icons(requests: &[SystemIconRequest]) -> HashMap<String, String> {
        let mut out = HashMap::new();
        for req in requests {
            if out.contains_key(&req.key) {
                continue;
            }
            if let Some(url) = icon_data_url(req) {
                out.insert(req.key.clone(), url);
            }
        }
        out
    }
}
