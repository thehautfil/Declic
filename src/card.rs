//! La question « Mesurer dans… ? » : une petite carte en bas à droite, faite comme le widget.
//! Elle ne prend jamais le focus : aucune touche ne peut y répondre, seulement un clic.

use crate::{screen::{EDGE, FONT, GROUND, INK, SOFT}, widget::{self, SCALE, fill, ink, mouse, text}};
use std::{cell::RefCell, ffi::c_void, mem::size_of};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::{LibraryLoader::GetModuleHandleW, SystemInformation::GetTickCount64},
        UI::{HiDpi::*, WindowsAndMessaging::*},
    },
    core::{HSTRING, PCWSTR, Result, w},
};

const CLASS: PCWSTR = if crate::ESSAI { w!("Declic-carte-essai") } else { w!("Declic-carte") };
const W: i32 = 326;
const H: i32 = 158;
const LIP: i32 = 4;
const LIT: u32 = 0xF7FAF8;
/// « Oui » puis « Non ».
const BUTTONS: [RECT; 2] = [RECT { left: 20, top: 88, right: 158, bottom: 130 }, RECT { left: 168, top: 88, right: 306, bottom: 130 }];
/// Sans réponse, la carte s'en va seule.
const LIFE_MS: u32 = 25_000;
/// La carte peut apparaître sous la souris : un clic déjà parti ne compte pas.
const GUARD_MS: u64 = 600;

struct State {
    window: HWND,
    title: String,
    detail: &'static str,
    born: u64,
    /// Bouton enfoncé.
    down: Option<usize>,
    font: HANDLE,
}

thread_local! { static STATE: RefCell<Option<State>> = const { RefCell::new(None) }; }

fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok()?.as_mut().map(f))
}

/// Pose la question, sur l'écran où se trouve `front`.
pub fn open(front: HWND, name: &str, detail: &'static str) -> Result<()> {
    close();
    unsafe {
        let old = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let result = create(front, format!("Mesurer dans {name}\u{a0}?"), detail);
        SetThreadDpiAwarenessContext(old);
        result
    }
}

pub fn close() {
    if let Some(h) = with(|s| s.window) {
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
}

unsafe fn create(front: HWND, title: String, detail: &'static str) -> Result<()> {
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(on_message), hInstance: instance.into(), lpszClassName: CLASS,
            hCursor: LoadCursorW(None, IDC_ARROW)?, ..Default::default()
        };
        RegisterClassW(&class);
        let (x, y, w, h) = place(front);
        let window = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, CLASS, &HSTRING::from(&title),
            WS_POPUP, x, y, w, h, None, None, instance, None,
        )?;
        let corners = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(window, DWMWA_WINDOW_CORNER_PREFERENCE, &corners as *const _ as *const c_void, 4);
        let count = 0u32;
        let font = AddFontMemResourceEx(FONT.as_ptr() as *const c_void, FONT.len() as u32, None, &count);
        STATE.with(|s| *s.borrow_mut() = Some(State { window, title, detail, born: GetTickCount64(), down: None, font }));
        SetTimer(window, 1, LIFE_MS, None);
        let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
        Ok(())
    }
}

/// En bas à droite, sans couvrir le widget.
fn place(front: HWND) -> (i32, i32, i32, i32) {
    unsafe {
        let monitor = MonitorFromWindow(front, MONITOR_DEFAULTTOPRIMARY);
        let (mut dpi, mut _y) = (96, 96);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut _y);
        let px = |v: i32| v * dpi as i32 / 96;
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(monitor, &mut i);
        let (r, w, h) = (i.rcWork, px(W), px(H));
        let (mut x, mut y) = (r.right - w - px(24), r.bottom - h - px(24));
        if let Some(o) = widget::area().filter(|o| o.left < x + w && o.right > x && o.top < y + h && o.bottom > y) {
            // Au-dessus s'il y a la place, sinon à gauche.
            if o.top - h - px(12) >= r.top { y = o.top - h - px(12) } else { x = o.left - w - px(12) }
        }
        (x.max(r.left), y.max(r.top), w, h)
    }
}

unsafe fn round(dc: HDC, r: RECT, radius: i32, c: u32) {
    unsafe {
        let brush = CreateSolidBrush(ink(c));
        let old = (SelectObject(dc, brush), SelectObject(dc, GetStockObject(NULL_PEN)));
        let _ = RoundRect(dc, r.left, r.top, r.right, r.bottom, radius * 2, radius * 2);
        SelectObject(dc, old.0);
        SelectObject(dc, old.1);
        let _ = DeleteObject(brush);
    }
}

unsafe fn paint(h: HWND, title: &str, detail: &str, down: Option<usize>) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let screen = BeginPaint(h, &mut ps);
        let mut r = RECT::default();
        let _ = GetClientRect(h, &mut r);
        let (w, hh) = (r.right * SCALE, r.bottom * SCALE);
        let dc = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, w, hh);
        let old = SelectObject(dc, bitmap);
        let px = |v: i32| v * w / W;
        let at = |r: RECT, dy: i32| RECT { left: px(r.left), top: px(r.top + dy), right: px(r.right), bottom: px(r.bottom + dy) };

        fill(dc, RECT { left: 0, top: 0, right: w, bottom: hh }, EDGE);
        fill(dc, RECT { left: 0, top: 0, right: w, bottom: hh - px(LIP) }, GROUND);
        let left = DT_LEFT | DT_END_ELLIPSIS;
        text(dc, title, at(RECT { left: 20, top: 14, right: 306, bottom: 46 }, 0), px(21), w!("Rethink Sans SemiBold"), INK, left);
        text(dc, detail, at(RECT { left: 20, top: 46, right: 310, bottom: 72 }, 0), px(14), w!("Rethink Sans"), SOFT, left);
        for (i, (b, name)) in BUTTONS.into_iter().zip(["Oui", "Non"]).enumerate() {
            let (bg, fg) = if i == 0 { (INK, LIT) } else { (LIT, INK) };
            let pressed = down == Some(i);
            if !pressed {
                round(dc, at(b, 4), px(8), EDGE);
            }
            let face = at(b, if pressed { 3 } else { 0 });
            round(dc, face, px(8), bg);
            text(dc, name, face, px(17), w!("Rethink Sans SemiBold"), fg, DT_CENTER);
        }

        SetStretchBltMode(screen, HALFTONE);
        let _ = SetBrushOrgEx(screen, 0, 0, None);
        let _ = StretchBlt(screen, 0, 0, r.right, r.bottom, dc, 0, 0, w, hh, SRCCOPY);
        SelectObject(dc, old);
        let _ = DeleteObject(bitmap);
        let _ = DeleteDC(dc);
        let _ = EndPaint(h, &ps);
    }
}

/// Bouton sous la souris.
fn button(h: HWND, l: LPARAM) -> Option<usize> {
    let mut r = RECT::default();
    unsafe { GetClientRect(h, &mut r) }.ok()?;
    let p = mouse(l);
    let (x, y) = (p.x * W / r.right.max(1), p.y * W / r.right.max(1));
    BUTTONS.iter().position(|b| x >= b.left && x < b.right && y >= b.top && y < b.bottom + LIP)
}

unsafe extern "system" fn on_message(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_PAINT => {
                if let Some((title, detail, down)) = with(|s| (s.title.clone(), s.detail, s.down)) {
                    paint(h, &title, detail, down);
                    return LRESULT(0);
                }
            }
            WM_ERASEBKGND => return LRESULT(1),
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_MOUSEMOVE => {
                // On la lit : elle attend.
                SetTimer(h, 1, LIFE_MS, None);
                SetCursor(LoadCursorW(None, if button(h, l).is_some() { IDC_HAND } else { IDC_ARROW }).unwrap_or_default());
                return LRESULT(0);
            }
            WM_LBUTTONDOWN => {
                with(|s| if GetTickCount64() - s.born >= GUARD_MS { s.down = button(h, l) });
                let _ = InvalidateRect(h, None, false);
                return LRESULT(0);
            }
            WM_LBUTTONUP => {
                // Appuyer ailleurs puis glisser sur un bouton n'est pas une réponse.
                let answer = with(|s| s.down.take()).flatten().filter(|d| button(h, l) == Some(*d));
                let _ = InvalidateRect(h, None, false);
                if let Some(i) = answer {
                    let _ = DestroyWindow(h);
                    crate::answered(i == 0);
                }
                return LRESULT(0);
            }
            WM_TIMER => {
                let _ = DestroyWindow(h);
                return LRESULT(0);
            }
            WM_DESTROY => {
                if let Some(s) = STATE.with(|s| s.borrow_mut().take()) {
                    let _ = RemoveFontMemResourceEx(s.font);
                }
                return LRESULT(0);
            }
            _ => {}
        }
        DefWindowProcW(h, m, w, l)
    }
}
