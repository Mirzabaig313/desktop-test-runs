//! Q7: a picture of the screen, and how much of it has the icon's colour.

use std::fs;

use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleBitmap,
    CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC,
    SRCCOPY, SelectObject,
};
use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
use windows_core::{Error, Result};

use crate::{log, told};

/// Writes the screen into `name` and says what is on it.
pub fn take(prefix: &str, name: &str) {
    let (width, height) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    let pixels = copy(width, height);
    told(&format!("{prefix} screen {name} {width}x{height}"), &pixels);
    let Ok(pixels) = pixels else { return };
    // Blue, green, red: the icon's magenta, with room for a blend.
    let (dots, _) = pixels.as_chunks::<4>();
    let is_ours = |p: &&[u8; 4]| p[0] > 230 && p[1] < 30 && p[2] > 230;
    let ours = dots.iter().filter(is_ours).count();
    let blank = dots.iter().all(|p| p[..3] == dots[0][..3]);
    log(&format!(
        "{prefix} screen {name}: {ours} magenta pixels, one colour only: {blank}"
    ));
    let mut file = Vec::with_capacity(pixels.len() + 54);
    file.extend(b"BM");
    for value in [pixels.len() as u32 + 54, 0, 54, 40] {
        file.extend(value.to_le_bytes());
    }
    for value in [width, -height, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
        file.extend(value.to_le_bytes());
    }
    file.extend(pixels);
    // Outside the probe's folder, which goes at the end, and only where a run asks for pictures.
    if let Some(pictures) = std::env::var_os("NOTICE_PROBE_PICTURES") {
        let written = fs::write(std::path::Path::new(&pictures).join(name), file);
        log(&format!(
            "{prefix} screen {name} written: {}",
            written.is_ok()
        ));
    }
}

/// The screen's pixels from the top, four bytes each.
fn copy(width: i32, height: i32) -> Result<Vec<u8>> {
    let mut pixels = vec![0_u8; width.max(0) as usize * height.max(0) as usize * 4];
    if pixels.is_empty() {
        return Err(Error::empty());
    }
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe {
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, width, height);
        let before = SelectObject(memory, bitmap.into());
        let copied = BitBlt(
            memory,
            0,
            0,
            width,
            height,
            Some(screen),
            0,
            0,
            SRCCOPY | CAPTUREBLT,
        );
        SelectObject(memory, before);
        let data = Some(pixels.as_mut_ptr().cast());
        let lines = GetDIBits(
            memory,
            bitmap,
            0,
            height as u32,
            data,
            &mut info,
            DIB_RGB_COLORS,
        );
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(memory);
        ReleaseDC(None, screen);
        copied?;
        if lines != height {
            return Err(Error::from_thread());
        }
    }
    Ok(pixels)
}
