//! Vitesse en direct : une petite touche toujours au premier plan, que l'on déplace à la souris.
//! Elle ne prend jamais le focus. Dessinée en GDI dans le processus de mesure, pour ne presque rien coûter.

use crate::screen::{BLANK, BLANK_INK, EDGE, FONT, INK, SOFT};
use std::{cell::RefCell, ffi::c_void, mem::size_of, path::{Path, PathBuf}};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::*, Input::KeyboardAndMouse::{ReleaseCapture, SetCapture}, WindowsAndMessaging::*},
    },
    core::{HSTRING, PCWSTR, Result, w},
};

const CLASS: PCWSTR = if crate::ESSAI { w!("Declic-widget-essai") } else { w!("Declic-widget") };
/// Taille à 100 %, et épaisseur du bord de la touche.
const W: i32 = 124;
const H: i32 = 74;
const LIP: i32 = 4;
/// Dessiné plus grand puis réduit : GDI ne lisse pas les formes.
pub const SCALE: i32 = 3;
const LIT: u32 = 0xF7FAF8;

/// Ce que montre la touche.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Face {
    /// Écriture en cours ; `None` tant que le chiffre n'est pas fiable.
    Writing(Option<u64>),
    /// En attente, avec la dernière vitesse.
    Idle(Option<u64>),
    /// Rien n'est mesuré ici.
    Off(&'static str),
}

struct State {
    window: HWND,
    /// Fenêtre de mesure : elle reçoit les clics, comme ceux de l'icône.
    main: HWND,
    file: PathBuf,
    face: Face,
    /// Point saisi, dans la fenêtre, et si elle a bougé.
    grab: Option<(POINT, bool)>,
    font: HANDLE,
}

thread_local! { static STATE: RefCell<Option<State>> = const { RefCell::new(None) }; }

fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok()?.as_mut().map(f))
}

/// Réglage gardé dans `widget.txt` : affiché ou non, et position.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
struct Setting {
    shown: bool,
    at: Option<(i32, i32)>,
}

fn read(file: &Path) -> Setting {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let mut words = text.split_whitespace();
    let shown = words.next() == Some("visible");
    let mut number = || words.next()?.parse().ok();
    Setting { shown, at: number().zip(number()) }
}

fn write(file: &Path, s: Setting) {
    let at = s.at.map_or(String::new(), |(x, y)| format!(" {x} {y}"));
    // Sans écriture possible, le widget marche quand même : il oublie juste sa place.
    let _ = std::fs::write(file, format!("{}{at}\n", if s.shown { "visible" } else { "masque" }));
}

fn file(folder: &Path) -> PathBuf {
    folder.join("widget.txt")
}

pub fn is_open() -> bool {
    with(|_| ()).is_some()
}

/// Place occupée à l'écran.
pub fn area() -> Option<RECT> {
    let window = with(|s| s.window)?;
    let mut r = RECT::default();
    unsafe { GetWindowRect(window, &mut r) }.ok().map(|_| r)
}

/// Rouvre le widget s'il était affiché la dernière fois.
pub fn restore(main: HWND, folder: &Path) {
    if read(&file(folder)).shown {
        let _ = open(main, folder);
    }
}

pub fn toggle(main: HWND, folder: &Path) -> Result<()> {
    let Some(window) = with(|s| s.window) else { return open(main, folder) };
    let path = file(folder);
    write(&path, Setting { shown: false, ..read(&path) });
    unsafe { DestroyWindow(window) }
}

/// Change l'affichage ; ne redessine que si quelque chose a changé.
pub fn set(face: Face) {
    let window = with(|s| (std::mem::replace(&mut s.face, face) != face).then_some(s.window)).flatten();
    if let Some(h) = window {
        unsafe {
            let _ = InvalidateRect(h, None, false);
            // Lu par direct.py.
            #[cfg(feature = "essai")]
            let _ = SetWindowTextW(h, &HSTRING::from(format!("{face:?}")));
        }
    }
}

fn open(main: HWND, folder: &Path) -> Result<()> {
    let path = file(folder);
    unsafe {
        // Net sur chaque écran, sans changer le reste du processus de mesure.
        let old = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let result = create(main, path);
        SetThreadDpiAwarenessContext(old);
        result
    }
}

unsafe fn create(main: HWND, path: PathBuf) -> Result<()> {
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(on_message), hInstance: instance.into(), lpszClassName: CLASS,
            style: CS_DBLCLKS, hCursor: LoadCursorW(None, IDC_SIZEALL)?, ..Default::default()
        };
        RegisterClassW(&class);
        let window = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, CLASS, &HSTRING::from("Déclic, vitesse en direct"),
            WS_POPUP, 0, 0, W, H, None, None, instance, None,
        )?;
        let corners = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(window, DWMWA_WINDOW_CORNER_PREFERENCE, &corners as *const _ as *const c_void, 4);
        let count = 0u32;
        let font = AddFontMemResourceEx(FONT.as_ptr() as *const c_void, FONT.len() as u32, None, &count);
        let at = read(&path).at;
        write(&path, Setting { shown: true, at });
        STATE.with(|s| *s.borrow_mut() = Some(State { window, main, file: path, face: Face::Idle(None), grab: None, font }));
        place(window, at);
        let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
        Ok(())
    }
}

/// Pose la fenêtre à sa place, ou en bas à droite si l'écran où elle était a disparu.
fn place(h: HWND, at: Option<(i32, i32)>) {
    unsafe {
        let size = |m: HMONITOR| {
            let (mut x, mut y) = (96, 96);
            let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y);
            (W * x as i32 / 96, H * x as i32 / 96)
        };
        let known = at.map(|(x, y)| (POINT { x: x + 20, y: y + 20 }, x, y))
            .map(|(p, x, y)| (MonitorFromPoint(p, MONITOR_DEFAULTTONULL), x, y))
            .filter(|k| !k.0.is_invalid());
        let monitor = known.map_or_else(|| MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY), |k| k.0);
        let (w, hh) = size(monitor);
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(monitor, &mut i);
        let r = i.rcWork;
        let (x, y) = known.map_or((r.right - w - 24, r.bottom - hh - 24), |k| (k.1, k.2));
        // Toujours entier à l'écran, donc toujours rattrapable.
        let (x, y) = (x.min(r.right - w).max(r.left), y.min(r.bottom - hh).max(r.top));
        let _ = SetWindowPos(h, HWND_TOPMOST, x, y, w, hh, SWP_NOACTIVATE);
    }
}

pub fn ink(c: u32) -> COLORREF {
    COLORREF((c & 0xFF) << 16 | c & 0xFF00 | c >> 16)
}

pub unsafe fn fill(dc: HDC, r: RECT, c: u32) {
    unsafe {
        let b = CreateSolidBrush(ink(c));
        FillRect(dc, &r, b);
        let _ = DeleteObject(b);
    }
}

pub unsafe fn text(dc: HDC, s: &str, r: RECT, size: i32, face: PCWSTR, c: u32, align: DRAW_TEXT_FORMAT) {
    unsafe {
        let f = CreateFontW(-size, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET.0 as u32, 0, 0, ANTIALIASED_QUALITY.0 as u32, 0, face);
        let old = SelectObject(dc, f);
        SetTextColor(dc, ink(c));
        SetBkMode(dc, TRANSPARENT);
        let mut s: Vec<u16> = s.encode_utf16().collect();
        let mut r = r;
        DrawTextW(dc, &mut s, &mut r, align | DT_VCENTER | DT_SINGLELINE | DT_NOCLIP);
        SelectObject(dc, old);
        let _ = DeleteObject(f);
    }
}

unsafe fn paint(h: HWND, face: Face) {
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

        // Allumée pendant l'écriture, éteinte sinon, comme les touches de l'écran.
        let (number, label, lit) = match face {
            Face::Writing(n) => (n, "mots/min", true),
            Face::Idle(n) => (n, "mots/min", false),
            Face::Off(why) => (None, why, false),
        };
        let number = number.map_or("–".into(), |n| n.to_string());
        let (bg, fg, soft) = if lit { (LIT, INK, SOFT) } else { (BLANK, BLANK_INK, BLANK_INK) };
        fill(dc, RECT { left: 0, top: 0, right: w, bottom: hh }, EDGE);
        fill(dc, RECT { left: 0, top: 0, right: w, bottom: hh - px(LIP) }, bg);
        let row = |top: i32, bottom: i32| RECT { left: 0, top: px(top), right: w, bottom: px(bottom) };
        text(dc, &number, row(5, 45), px(34), w!("Rethink Sans SemiBold"), fg, DT_CENTER);
        text(dc, label, row(44, 62), px(13), w!("Rethink Sans"), soft, DT_CENTER);

        SetStretchBltMode(screen, HALFTONE);
        let _ = SetBrushOrgEx(screen, 0, 0, None);
        let _ = StretchBlt(screen, 0, 0, r.right, r.bottom, dc, 0, 0, w, hh, SRCCOPY);
        SelectObject(dc, old);
        let _ = DeleteObject(bitmap);
        let _ = DeleteDC(dc);
        let _ = EndPaint(h, &ps);
    }
}

pub fn mouse(l: LPARAM) -> POINT {
    POINT { x: (l.0 & 0xFFFF) as i16 as i32, y: (l.0 >> 16 & 0xFFFF) as i16 as i32 }
}

unsafe extern "system" fn on_message(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_PAINT => {
                paint(h, with(|s| s.face).unwrap_or(Face::Idle(None)));
                return LRESULT(0);
            }
            WM_ERASEBKGND => return LRESULT(1),
            // L'application où l'on écrit garde le focus, donc la mesure continue.
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_LBUTTONDOWN => {
                with(|s| s.grab = Some((mouse(l), false)));
                SetCapture(h);
                return LRESULT(0);
            }
            WM_MOUSEMOVE => {
                if let Some((from, moved)) = with(|s| s.grab).flatten() {
                    let p = mouse(l);
                    // Un clic qui tremble n'est pas un déplacement.
                    if moved || (p.x - from.x).abs() + (p.y - from.y).abs() > 3 {
                        with(|s| s.grab = Some((from, true)));
                        let mut r = RECT::default();
                        let _ = GetWindowRect(h, &mut r);
                        let _ = SetWindowPos(h, HWND_TOPMOST, r.left + p.x - from.x, r.top + p.y - from.y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
                    }
                }
                return LRESULT(0);
            }
            WM_LBUTTONUP => {
                let _ = ReleaseCapture();
                return LRESULT(0);
            }
            WM_CAPTURECHANGED => {
                if with(|s| s.grab.take()).flatten().is_some_and(|g| g.1) {
                    let mut r = RECT::default();
                    let _ = GetWindowRect(h, &mut r);
                    place(h, Some((r.left, r.top)));
                    let _ = GetWindowRect(h, &mut r);
                    with(|s| write(&s.file, Setting { shown: true, at: Some((r.left, r.top)) }));
                }
                return LRESULT(0);
            }
            // Mêmes gestes que sur l'icône « D », traités par la fenêtre de mesure.
            WM_RBUTTONUP | WM_LBUTTONDBLCLK => {
                if let Some(main) = with(|s| s.main) {
                    let click = if m == WM_RBUTTONUP { WM_RBUTTONUP } else { WM_LBUTTONUP };
                    let _ = PostMessageW(main, crate::MSG_TRAY, WPARAM(0), LPARAM(click as isize));
                }
                return LRESULT(0);
            }
            WM_DPICHANGED => {
                let r = &*(l.0 as *const RECT);
                let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                let _ = InvalidateRect(h, None, false);
                return LRESULT(0);
            }
            // Un écran a été débranché ou a changé de taille.
            WM_DISPLAYCHANGE => {
                let mut r = RECT::default();
                let _ = GetWindowRect(h, &mut r);
                place(h, Some((r.left, r.top)));
            }
            #[cfg(feature = "essai")]
            MSG_ESSAI => {
                set(match w.0 { 0 => Face::Writing(Some(l.0 as u64)), 1 => Face::Idle(Some(l.0 as u64)), 2 => Face::Writing(None), 3 => Face::Off("non mesuré"), _ => Face::Off("en pause") });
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

/// Réservé aux essais : impose un affichage, sans simuler de touches.
#[cfg(feature = "essai")]
const MSG_ESSAI: u32 = WM_APP + 9;
