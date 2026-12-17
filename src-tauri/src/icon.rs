//! App artwork is optional. Return only 32×32 RGBA pixels for a live source.
//! The webview cannot supply a path. No icon lookup runs on the audio thread.
use std::{ffi::c_void, os::windows::ffi::OsStrExt, path::Path};
use windows::{
    core::PCWSTR,
    Win32::{
        Graphics::Gdi::*,
        Storage::FileSystem::GetDriveTypeW,
        UI::{
            Shell::ExtractIconExW,
            WindowsAndMessaging::{DestroyIcon, DrawIconEx, DI_NORMAL, HICON},
        },
    },
};

const SIDE: i32 = 32;
const BYTES: usize = (SIDE * SIDE * 4) as usize;

#[tauri::command]
pub async fn app_icon(id: String) -> tauri::ipc::Response {
    let pixels = tauri::async_runtime::spawn_blocking(move || {
        extract(&samehear_audio::application_image(&id)?)
    })
    .await
    .ok()
    .flatten()
    .unwrap_or_default();
    tauri::ipc::Response::new(pixels)
}

#[derive(Default)]
struct Surface {
    icon: HICON,
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            if !self.old.is_invalid() {
                SelectObject(self.dc, self.old);
            }
            if !self.dc.is_invalid() {
                let _ = DeleteDC(self.dc);
            }
            if !self.bmp.is_invalid() {
                let _ = DeleteObject(self.bmp.into());
            }
            if !self.icon.is_invalid() {
                let _ = DestroyIcon(self.icon);
            }
        }
    }
}

fn extract(path: &Path) -> Option<Vec<u8>> {
    let wide: Vec<_> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    if wide.len() < 5 || wide[1] != b':' as u16 || wide[2] != b'\\' as u16 {
        return None;
    }
    let drive = [wide[0], wide[1], wide[2], 0];
    let mut s = Surface::default();
    // A top-down 32-bit DIB has no row padding. Keep all handles in the
    // same scope as its storage, including on any GDI failure.
    unsafe {
        if GetDriveTypeW(PCWSTR(drive.as_ptr())) != 3 {
            return None;
        } // DRIVE_FIXED
        if ExtractIconExW(PCWSTR(wide.as_ptr()), 0, Some(&mut s.icon), None, 1) != 1
            || s.icon.is_invalid()
        {
            return None;
        }
        s.dc = CreateCompatibleDC(None);
        if s.dc.is_invalid() {
            return None;
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: SIDE,
                biHeight: -SIDE,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        s.bmp = CreateDIBSection(Some(s.dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        if bits.is_null() {
            return None;
        }
        s.old = SelectObject(s.dc, s.bmp.into());
        if s.old.is_invalid() {
            return None;
        }
        let draw = |color: u8| -> Option<Vec<u8>> {
            bits.write_bytes(color, BYTES);
            DrawIconEx(s.dc, 0, 0, s.icon, SIDE, SIDE, 0, None, DI_NORMAL).ok()?;
            GdiFlush().ok().ok()?;
            Some(std::slice::from_raw_parts(bits.cast::<u8>(), BYTES).to_vec())
        };
        let mut black = draw(0)?;
        let white = draw(255)?;
        // Drawing on both backgrounds handles old icon masks and modern
        // premultiplied-alpha icons without trusting the DIB's unused byte.
        for (p, q) in black
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(white.as_chunks::<4>().0.iter())
        {
            let alpha = 255 - q[1].saturating_sub(p[1]);
            p[3] = alpha;
            p.swap(0, 2);
            if alpha != 0 {
                for channel in &mut p[..3] {
                    *channel = (u32::from(*channel) * 255 / u32::from(alpha)).min(255) as u8;
                }
            }
        }
        black
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[3] > 0)
            .then_some(black)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_paths_and_stale_ids() {
        for invalid in [
            "C:\\Windows\\explorer.exe",
            "",
            "0-0000000000000000",
            "1-stale",
        ] {
            assert!(samehear_audio::application_image(invalid).is_none());
        }
        assert!(extract(Path::new(r"\\server\share\remote.exe")).is_none());
    }

    #[test]
    fn extracts_real_local_icon_with_transparency() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("icons/icon.ico");
        let pixels = extract(&path).unwrap();
        assert_eq!(pixels.len(), BYTES);
        assert!(pixels.as_chunks::<4>().0.iter().any(|p| p[3] == 0));
        assert!(pixels
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[3] == 255 && p[2] > p[0]));
    }
}
