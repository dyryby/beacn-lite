//! Small pictures for assigned apps, devices, and the system master.
//!
//! Windows reads the icon from the running executable when it can. Every
//! other case draws a letter badge so a chip still has a mark.

use crate::config::SlotTarget;
use crate::icons::Sprite;
use std::collections::HashMap;
use std::sync::Mutex;

static CACHE: Mutex<Option<HashMap<String, Sprite>>> = Mutex::new(None);

pub fn sprite_for(target: &SlotTarget) -> Sprite {
    let key = target.key();
    if let Ok(mut guard) = CACHE.lock() {
        let cache = guard.get_or_insert_with(HashMap::new);
        if let Some(sprite) = cache.get(&key) {
            return sprite.clone();
        }
        let sprite = load_uncached(target);
        cache.insert(key, sprite.clone());
        return sprite;
    }
    load_uncached(target)
}

fn load_uncached(target: &SlotTarget) -> Sprite {
    match target {
        SlotTarget::Master => glyph_badge("S", [208, 138, 58]),
        SlotTarget::Device { name, .. } => {
            let letter = first_letter(if name.is_empty() { "D" } else { name });
            glyph_badge(&letter, [90, 150, 196])
        }
        SlotTarget::Application { exe, name } => {
            #[cfg(windows)]
            if let Some(sprite) = windows_icon::for_exe(exe) {
                return sprite;
            }
            let label = if name.is_empty() { exe.as_str() } else { name };
            glyph_badge(&first_letter(label), color_for(exe))
        }
        SlotTarget::Unassigned => glyph_badge("?", [120, 126, 138]),
    }
}

fn first_letter(text: &str) -> String {
    text.chars()
        .find(|ch| ch.is_ascii_alphanumeric())
        .map(|ch| ch.to_ascii_uppercase().to_string())
        .unwrap_or_else(|| "?".into())
}

fn color_for(exe: &str) -> [u8; 3] {
    let lower = exe.to_ascii_lowercase();
    if lower.contains("discord") {
        [88, 101, 242]
    } else if lower.contains("spotify") {
        [30, 185, 84]
    } else if lower.contains("chrome") {
        [66, 133, 244]
    } else if lower.contains("firefox") {
        [255, 113, 57]
    } else {
        let mut hash = 0u32;
        for byte in lower.bytes() {
            hash = hash.wrapping_mul(33).wrapping_add(u32::from(byte));
        }
        [
            80 + (hash & 0x5f) as u8,
            80 + ((hash >> 8) & 0x5f) as u8,
            90 + ((hash >> 16) & 0x5f) as u8,
        ]
    }
}

/// 32×32 rounded badge with a letter. Used when no real icon is available.
pub fn glyph_badge(letter: &str, color: [u8; 3]) -> Sprite {
    let size = 32u32;
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let radius = 7.0f32;
    for y in 0..size {
        for x in 0..size {
            let inside = rounded_rect_contains(x as f32 + 0.5, y as f32 + 0.5, size as f32, radius);
            let i = ((y * size + x) * 4) as usize;
            if inside {
                rgba[i] = color[0];
                rgba[i + 1] = color[1];
                rgba[i + 2] = color[2];
                rgba[i + 3] = 255;
            }
        }
    }
    draw_letter(&mut rgba, size, letter);
    Sprite {
        width: size,
        height: size,
        rgba,
    }
}

fn rounded_rect_contains(x: f32, y: f32, size: f32, radius: f32) -> bool {
    let min = 1.0;
    let max = size - 1.0;
    if x < min || y < min || x > max || y > max {
        return false;
    }
    let cx = if x < min + radius {
        min + radius
    } else if x > max - radius {
        max - radius
    } else {
        x
    };
    let cy = if y < min + radius {
        min + radius
    } else if y > max - radius {
        max - radius
    } else {
        y
    };
    let dx = x - cx;
    let dy = y - cy;
    dx * dx + dy * dy <= radius * radius + 0.4
}

fn draw_letter(rgba: &mut [u8], size: u32, letter: &str) {
    let glyph = letter_bits(letter.chars().next().unwrap_or('?'));
    let scale = 2u32;
    let gw = 5 * scale;
    let gh = 7 * scale;
    let ox = (size - gw) / 2;
    let oy = (size - gh) / 2;
    for row in 0..7 {
        for col in 0..5 {
            if glyph[row] & (1 << (4 - col)) == 0 {
                continue;
            }
            for dy in 0..scale {
                for dx in 0..scale {
                    let x = ox + col as u32 * scale + dx;
                    let y = oy + row as u32 * scale + dy;
                    let i = ((y * size + x) * 4) as usize;
                    rgba[i] = 255;
                    rgba[i + 1] = 255;
                    rgba[i + 2] = 255;
                    rgba[i + 3] = 255;
                }
            }
        }
    }
}

fn letter_bits(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        'A' => [
            0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'B' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110,
        ],
        'C' => [
            0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110,
        ],
        'D' => [
            0b11110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11110,
        ],
        'E' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111,
        ],
        'F' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        'G' => [
            0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110,
        ],
        'H' => [
            0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'I' => [
            0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        'J' => [
            0b00111, 0b00010, 0b00010, 0b00010, 0b00010, 0b10010, 0b01100,
        ],
        'K' => [
            0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001,
        ],
        'L' => [
            0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111,
        ],
        'M' => [
            0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001,
        ],
        'N' => [
            0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001,
        ],
        'O' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        'P' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        'Q' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101,
        ],
        'R' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001,
        ],
        'S' => [
            0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        'T' => [
            0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        'U' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        'V' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100,
        ],
        'W' => [
            0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b10101, 0b01010,
        ],
        'X' => [
            0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001,
        ],
        'Y' => [
            0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        'Z' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111,
        ],
        '0' => [
            0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110,
        ],
        '1' => [
            0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        '2' => [
            0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111,
        ],
        '3' => [
            0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        '4' => [
            0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
        ],
        '5' => [
            0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110,
        ],
        '6' => [
            0b01110, 0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110,
        ],
        '7' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ],
        '8' => [
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ],
        '9' => [
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110,
        ],
        _ => [
            0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b00000, 0b00100,
        ],
    }
}

#[cfg(windows)]
mod windows_icon {
    use super::Sprite;
    use crate::audio::exe_names_match;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Graphics::Gdi::{
        DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HGDIOBJ,
    };
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_SMALLICON};
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};

    pub fn for_exe(exe: &str) -> Option<Sprite> {
        let path = process_path(exe)?;
        unsafe { icon_from_path(&path) }
    }

    fn process_path(exe: &str) -> Option<String> {
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
            let mut entry = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut found = None;
            if Process32FirstW(snapshot, &mut entry).is_ok() {
                loop {
                    let name = utf16_z(&entry.szExeFile);
                    if exe_names_match(&name, exe) {
                        if let Some(path) = full_path(entry.th32ProcessID) {
                            found = Some(path);
                            break;
                        }
                    }
                    if Process32NextW(snapshot, &mut entry).is_err() {
                        break;
                    }
                }
            }
            let _ = CloseHandle(snapshot);
            found
        }
    }

    unsafe fn full_path(pid: u32) -> Option<String> {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        let queried = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(handle);
        queried.ok()?;
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        if path.is_empty() {
            None
        } else {
            Some(path)
        }
    }

    unsafe fn icon_from_path(path: &str) -> Option<Sprite> {
        let wide: Vec<u16> = std::ffi::OsStr::new(path)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut info = SHFILEINFOW::default();
        let ok = SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            windows::Win32::Storage::FileSystem::FILE_FLAGS_AND_ATTRIBUTES(0),
            Some(&mut info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_SMALLICON,
        );
        if ok == 0 || info.hIcon.is_invalid() {
            return None;
        }
        let sprite = hicon_to_sprite(info.hIcon);
        let _ = DestroyIcon(info.hIcon);
        sprite
    }

    unsafe fn hicon_to_sprite(icon: HICON) -> Option<Sprite> {
        let mut info = ICONINFO::default();
        GetIconInfo(icon, &mut info).ok()?;
        let sprite = bitmap_to_sprite(info.hbmColor);
        if !info.hbmColor.is_invalid() {
            let _ = DeleteObject(HGDIOBJ(info.hbmColor.0));
        }
        if !info.hbmMask.is_invalid() {
            let _ = DeleteObject(HGDIOBJ(info.hbmMask.0));
        }
        sprite
    }

    unsafe fn bitmap_to_sprite(bitmap: windows::Win32::Graphics::Gdi::HBITMAP) -> Option<Sprite> {
        if bitmap.is_invalid() {
            return None;
        }
        let mut bmp = BITMAP::default();
        let got = GetObjectW(
            HGDIOBJ(bitmap.0),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bmp as *mut _ as *mut _),
        );
        if got == 0 || bmp.bmWidth <= 0 || bmp.bmHeight <= 0 {
            return None;
        }
        let width = bmp.bmWidth as u32;
        let height = bmp.bmHeight as u32;
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0 as u32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bgra = vec![0u8; (width * height * 4) as usize];
        let hdc = GetDC(None);
        let lines = GetDIBits(
            hdc,
            bitmap,
            0,
            height,
            Some(bgra.as_mut_ptr() as *mut _),
            &mut info,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, hdc);
        if lines == 0 {
            return None;
        }
        let mut rgba = vec![0u8; bgra.len()];
        let mut opaque = false;
        for (src, dst) in bgra.chunks_exact(4).zip(rgba.chunks_exact_mut(4)) {
            dst[0] = src[2];
            dst[1] = src[1];
            dst[2] = src[0];
            dst[3] = src[3];
            if src[3] != 0 {
                opaque = true;
            }
        }
        if !opaque {
            for pixel in rgba.chunks_exact_mut(4) {
                if pixel[0] != 0 || pixel[1] != 0 || pixel[2] != 0 {
                    pixel[3] = 255;
                }
            }
        }
        Some(Sprite {
            width,
            height,
            rgba,
        })
    }

    fn utf16_z(buf: &[u16]) -> String {
        let len = buf.iter().position(|ch| *ch == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..len])
    }

    #[allow(dead_code)]
    fn _keep_handle(_: HANDLE) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SlotTarget;

    #[test]
    fn letter_badge_is_square_and_visible() {
        let sprite = glyph_badge("D", [88, 101, 242]);
        assert_eq!((sprite.width, sprite.height), (32, 32));
        assert_eq!(sprite.rgba.len(), 32 * 32 * 4);
        assert!(sprite.rgba.chunks(4).any(|px| px[3] == 255));
        assert!(sprite.rgba.chunks(4).any(|px| px[0] == 255 && px[1] == 255));
    }

    #[test]
    fn master_and_app_targets_get_sprites() {
        let master = sprite_for(&SlotTarget::Master);
        let discord = sprite_for(&SlotTarget::Application {
            exe: "discord.exe".into(),
            name: "Discord".into(),
        });
        assert_eq!(master.width, 32);
        assert_eq!(discord.width, 32);
        assert_ne!(master.rgba, discord.rgba);
    }
}
