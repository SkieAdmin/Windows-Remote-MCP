use anyhow::{ensure, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use std::{
    mem::{size_of, zeroed},
    ptr::null_mut,
};
use windows_remote_mcp::{Action, Reply};
use windows_sys::Win32::{
    Foundation::POINT,
    Graphics::Gdi::*,
    UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

pub fn init() {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

fn cursor() -> Result<POINT> {
    let mut pt = POINT { x: 0, y: 0 };
    ensure!(unsafe { GetCursorPos(&mut pt) } != 0, "Cursor unavailable");
    Ok(pt)
}

pub fn execute(action: Action) -> Result<Reply> {
    let (width, height) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    ensure!(width > 0 && height > 0, "No active primary display");
    match action {
        Action::Status {} => {
            let pt = cursor()?;
            Ok(Reply::Text(
                serde_json::json!({"width":width,"height":height,"x":pt.x,"y":pt.y}).to_string(),
            ))
        }
        Action::MoveMouse { x, y } | Action::Click { x, y } => {
            ensure!(
                (0..width).contains(&x) && (0..height).contains(&y),
                "Outside primary display"
            );
            ensure!(unsafe { SetCursorPos(x, y) } != 0, "Mouse move failed");
            let pt = cursor()?;
            ensure!((pt.x, pt.y) == (x, y), "Cursor moved or was constrained");
            if matches!(action, Action::Click { .. }) {
                let events = [MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP].map(|flags| {
                    let mut event: INPUT = unsafe { zeroed() };
                    event.r#type = INPUT_MOUSE;
                    event.Anonymous.mi.dwFlags = flags;
                    event
                });
                ensure!(
                    unsafe { SendInput(2, events.as_ptr(), size_of::<INPUT>() as i32) } == 2,
                    "Windows blocked mouse input"
                );
                Ok(Reply::Text(format!("Clicked ({x}, {y})")))
            } else {
                Ok(Reply::Text(format!("Moved to ({x}, {y})")))
            }
        }
        Action::Screenshot {} => capture(width, height),
    }
}

fn capture(w: i32, h: i32) -> Result<Reply> {
    let pixels = w as usize * h as usize;
    ensure!(pixels <= 16_000_000, "Display too large for capture");
    let mut bytes = vec![0u8; pixels * 4];
    // GDI requires deselecting the bitmap before reading or deleting it.
    unsafe {
        let screen = GetDC(null_mut());
        ensure!(!screen.is_null(), "Screen unavailable");
        let dc = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        let mut rows = 0;
        if !dc.is_null() && !bitmap.is_null() {
            let old = SelectObject(dc, bitmap);
            if !old.is_null() {
                let copied = BitBlt(dc, 0, 0, w, h, screen, 0, 0, SRCCOPY | CAPTUREBLT);
                SelectObject(dc, old);
                if copied != 0 {
                    let mut info: BITMAPINFO = zeroed();
                    info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
                    info.bmiHeader.biWidth = w;
                    info.bmiHeader.biHeight = -h;
                    info.bmiHeader.biPlanes = 1;
                    info.bmiHeader.biBitCount = 32;
                    rows = GetDIBits(
                        dc,
                        bitmap,
                        0,
                        h as u32,
                        bytes.as_mut_ptr().cast(),
                        &mut info,
                        DIB_RGB_COLORS,
                    );
                }
            }
        }
        if !bitmap.is_null() {
            DeleteObject(bitmap);
        }
        if !dc.is_null() {
            DeleteDC(dc);
        }
        ReleaseDC(null_mut(), screen);
        ensure!(rows == h, "Screen capture failed");
    }
    // Pack Windows BGRX into RGB in place.
    for i in 0..pixels {
        let rgb = [bytes[i * 4 + 2], bytes[i * 4 + 1], bytes[i * 4]];
        bytes[i * 3..i * 3 + 3].copy_from_slice(&rgb);
    }
    let mut data = Vec::new();
    let mut png = png::Encoder::new(&mut data, w as u32, h as u32);
    png.set_color(png::ColorType::Rgb);
    png.set_depth(png::BitDepth::Eight);
    png.set_compression(png::Compression::Fast);
    png.write_header()?.write_image_data(&bytes[..pixels * 3])?;
    ensure!(
        data.len() <= 23 * 1024 * 1024,
        "Screenshot exceeds transfer limit"
    );
    Ok(Reply::Image(STANDARD.encode(data)))
}
