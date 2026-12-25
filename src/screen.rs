//! L'écran « Aujourd'hui », dessiné par Windows (Direct2D) sans moteur web.
//! Il tourne dans un processus à part : fermer la fenêtre rend toute la mémoire.

use std::{cell::RefCell, collections::HashMap, ffi::c_void, path::{Path, PathBuf}};
use windows::{
    Foundation::Numerics::Matrix3x2,
    Win32::{
        Foundation::*,
        Graphics::{Direct2D::{Common::*, *}, DirectWrite::*, Dwm::*, Dxgi::Common::*, Gdi::*},
        System::{LibraryLoader::GetModuleHandleW, SystemInformation::GetLocalTime},
        UI::{Controls::WM_MOUSELEAVE, HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::{HSTRING, PCWSTR, Result, w},
};
use declic::{
    day::{self, KeyView, Raw, View, app_name, duration, number, words},
    policy::Approved,
    store,
};

const FONT: &[u8] = include_bytes!("../assets/RethinkSans.ttf");
const CLASS: PCWSTR = if crate::ESSAI { w!("Declic-ecran-essai") } else { w!("Declic-ecran") };
/// De nouveaux chiffres sont dans le journal.
pub const MSG_REFRESH: u32 = WM_APP + 1;
/// Taille de la maquette ; tout est mis à l'échelle de la fenêtre.
const W: f32 = 1280.0;
const H: f32 = 780.0;

/// Zone cliquable de l'icône dossier, plus large que le dessin.
const FOLDER: D2D_RECT_F = D2D_RECT_F { left: 1195.0, top: 26.0, right: 1239.0, bottom: 66.0 };

const GROUND: u32 = 0xC6D3CE;
const INK: u32 = 0x17302C;
const SOFT: u32 = 0x405A55;
const RULE: u32 = 0x9DB1AA;
const BLANK: u32 = 0xA9BBB5;
const BLANK_INK: u32 = 0x2E4742;
const EDGE: u32 = 0x7F958E;
const BAR: u32 = 0x5E7F77;
/// Fond et texte d'une touche, de rapide à très lente.
const LEVELS: [(u32, u32); 5] = [(0xF7FAF8, INK), (0xFBE3B4, INK), (0xF7B65C, INK), (0xE2711D, 0x1B0E05), (0x9E3208, 0xFFFFFF)];

/// Rangées du clavier par position physique : l'écran suit la disposition de l'utilisateur.
const ROWS: [(&[u32], f32, f32); 4] = [
    (&[0x29, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13], 0.0, 0.0),
    (&[0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x1B], 26.0, 26.0),
    (&[0x1E, 0x1F, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x2B], 43.0, 9.0),
    (&[0x56, 0x2C, 0x2D, 0x2E, 0x2F, 0x30, 0x31, 0x32, 0x33, 0x34, 0x35], 19.0, 104.0),
];

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Align {
    Left,
    Center,
    Right,
}

struct Ui {
    d2d: ID2D1Factory,
    write: IDWriteFactory5,
    loader: IDWriteInMemoryFontFileLoader,
    fonts: IDWriteFontCollection1,
    formats: HashMap<(u32, bool, Align), IDWriteTextFormat>,
    target: Option<ID2D1HwndRenderTarget>,
}

struct Screen {
    ui: Ui,
    folder: PathBuf,
    view: View,
    raw: Raw,
    any_app: bool,
    error: Option<String>,
    date: String,
    labels: HashMap<u8, String>,
    /// Touches dessinées : position dans la maquette et code.
    spots: Vec<(D2D_RECT_F, u8)>,
    hover: Option<u8>,
    on_folder: bool,
}

thread_local! { static SCREEN: RefCell<Option<Screen>> = const { RefCell::new(None) }; }

fn with<R>(f: impl FnOnce(&mut Screen) -> R) -> Option<R> {
    SCREEN.with(|s| s.try_borrow_mut().ok()?.as_mut().map(f))
}

/// Fenêtre de l'écran, si elle est ouverte et non réduite.
pub fn visible() -> Option<HWND> {
    unsafe { FindWindowW(CLASS, None).ok().filter(|h| !IsIconic(*h).as_bool()) }
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }
}

fn inside(r: &D2D_RECT_F, (x, y): (f32, f32)) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

/// Position de la souris dans la maquette.
fn point(h: HWND, l: LPARAM) -> Option<(f32, f32)> {
    let mut r = RECT::default();
    unsafe { GetClientRect(h, &mut r) }.ok()?;
    let (s, dx, dy) = fit(r.right as f32, r.bottom as f32);
    Some((((l.0 & 0xFFFF) as i16 as f32 - dx) / s, ((l.0 >> 16 & 0xFFFF) as i16 as f32 - dy) / s))
}

fn color(c: u32) -> D2D1_COLOR_F {
    let f = |s: u32| ((c >> s) & 255) as f32 / 255.0;
    D2D1_COLOR_F { r: f(16), g: f(8), b: f(0), a: 1.0 }
}

/// Caractère produit par une touche, selon la disposition du clavier.
fn label(vk: u32, scan: u32) -> String {
    let mut b = [0u16; 4];
    // 4 : ne modifie pas l'état du clavier (touches mortes).
    let n = unsafe { ToUnicodeEx(vk, scan, &[0; 256], &mut b, 4, GetKeyboardLayout(0)) };
    let s = String::from_utf16_lossy(&b[..n.unsigned_abs().min(1) as usize]);
    if s.is_ascii() { s.to_uppercase() } else { s }
}

impl Ui {
    fn new() -> Result<Ui> {
        unsafe {
            let d2d = D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let write: IDWriteFactory5 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_ISOLATED)?;
            let loader = write.CreateInMemoryFontFileLoader()?;
            write.RegisterFontFileLoader(&loader)?;
            let file = loader.CreateInMemoryFontFileReference(&write, FONT.as_ptr() as *const c_void, FONT.len() as u32, None)?;
            let set = write.CreateFontSetBuilder()?;
            set.AddFontFile(&file)?;
            let fonts = write.CreateFontCollectionFromFontSet(&set.CreateFontSet()?)?;
            Ok(Ui { d2d, write, loader, fonts, formats: HashMap::new(), target: None })
        }
    }

    fn target(&mut self, h: HWND) -> Result<ID2D1HwndRenderTarget> {
        if let Some(t) = &self.target {
            return Ok(t.clone());
        }
        let mut r = RECT::default();
        unsafe {
            GetClientRect(h, &mut r)?;
            // Rendu logiciel : l'image est fixe, inutile de réveiller la carte graphique.
            let t = self.d2d.CreateHwndRenderTarget(
                &D2D1_RENDER_TARGET_PROPERTIES {
                    r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                    pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_IGNORE },
                    dpiX: 96.0,
                    dpiY: 96.0,
                    ..Default::default()
                },
                &D2D1_HWND_RENDER_TARGET_PROPERTIES {
                    hwnd: h,
                    pixelSize: D2D_SIZE_U { width: r.right.max(1) as u32, height: r.bottom.max(1) as u32 },
                    presentOptions: D2D1_PRESENT_OPTIONS_NONE,
                },
            )?;
            t.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            self.target = Some(t.clone());
            Ok(t)
        }
    }

    fn format(&mut self, size: f32, bold: bool, align: Align) -> Result<IDWriteTextFormat> {
        let k = (size.to_bits(), bold, align);
        if let Some(f) = self.formats.get(&k) {
            return Ok(f.clone());
        }
        unsafe {
            let f = self.write.CreateTextFormat(
                w!("Rethink Sans"), &self.fonts,
                if bold { DWRITE_FONT_WEIGHT_SEMI_BOLD } else { DWRITE_FONT_WEIGHT_NORMAL },
                DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("fr-FR"),
            )?;
            f.SetTextAlignment(match align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            })?;
            if size > 40.0 {
                f.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, size * 1.12, size * 0.92)?;
            }
            self.formats.insert(k, f.clone());
            Ok(f)
        }
    }
}

impl Drop for Ui {
    fn drop(&mut self) {
        // DirectWrite plante si la police embarquée disparaît encore enregistrée.
        unsafe {
            let _ = self.write.UnregisterFontFileLoader(&self.loader);
        }
    }
}

/// Pinceau d'une image : dessine dans les coordonnées de la maquette.
struct Pen<'a> {
    ui: &'a mut Ui,
    t: ID2D1HwndRenderTarget,
    brush: ID2D1SolidColorBrush,
}

impl Pen<'_> {
    fn boxed(&self, r: D2D_RECT_F, radius: f32, c: u32) {
        unsafe {
            self.brush.SetColor(&color(c));
            self.t.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius }, &self.brush);
        }
    }

    fn rule(&self, x: f32, y: f32, w: f32) {
        self.boxed(rect(x, y, w, 1.0), 0.0, RULE);
    }

    /// Petite icône dossier, 24 × 19 : onglet, dos, puis rabat séparé par un filet du fond.
    fn folder(&self, x: f32, y: f32, c: u32) {
        self.boxed(rect(x, y, 11.0, 8.0), 2.5, c);
        self.boxed(rect(x, y + 3.0, 24.0, 16.0), 2.5, c);
        self.boxed(rect(x, y + 6.5, 24.0, 1.5), 0.0, GROUND);
    }

    #[allow(clippy::too_many_arguments)]
    fn text(&mut self, s: &str, x: f32, y: f32, w: f32, size: f32, bold: bool, align: Align, c: u32) -> Result<f32> {
        let f = self.ui.format(size, bold, align)?;
        let s: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            let layout = self.ui.write.CreateTextLayout(&s, &f, w, 1000.0)?;
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m)?;
            self.brush.SetColor(&color(c));
            self.t.DrawTextLayout(D2D_POINT_2F { x, y }, &layout, &self.brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
            Ok(m.height)
        }
    }

    /// Texte centré dans un cadre.
    fn cap(&mut self, s: &str, r: D2D_RECT_F, size: f32, bold: bool, c: u32) -> Result<()> {
        let y = (r.top + r.bottom) / 2.0 - size * 0.66;
        self.text(s, r.left, y, r.right - r.left, size, bold, Align::Center, c)?;
        Ok(())
    }
}

impl Screen {
    fn load(&mut self) {
        let t = unsafe { GetLocalTime() };
        let midnight = crate::utc_minute() - (t.wHour as i64 * 60 + t.wMinute as i64);
        let days = ["Dimanche", "Lundi", "Mardi", "Mercredi", "Jeudi", "Vendredi", "Samedi"];
        let months = ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"];
        let nth = if t.wDay == 1 { "er" } else { "" };
        self.date = format!("{} {}{nth} {}", days[t.wDayOfWeek as usize % 7], t.wDay, months[(t.wMonth as usize + 11) % 12]);
        let list = std::fs::read_to_string(self.folder.join("applications.txt")).unwrap_or_default();
        self.any_app = !Approved::parse(&list).0.is_empty();
        match store::day(&self.folder.join("journal.db"), midnight) {
            Ok(r) => {
                self.raw = r;
                self.error = None;
            }
            // On garde les derniers chiffres lus et on le dit.
            Err(e) => self.error = Some(e),
        }
        let labels = &self.labels;
        self.view = day::view(&self.raw, self.any_app, |vk| labels.get(&vk).cloned().unwrap_or("?".into()));
    }

    fn name(&self, vk: u8) -> String {
        self.labels.get(&vk).map_or("?".into(), |l| l.to_lowercase())
    }

    fn paint(&mut self, h: HWND) -> Result<()> {
        let t = self.ui.target(h)?;
        unsafe {
            let size = t.GetSize();
            let (scale, dx, dy) = fit(size.width, size.height);
            t.BeginDraw();
            t.Clear(Some(&color(GROUND)));
            t.SetTransform(&Matrix3x2 { M11: scale, M12: 0.0, M21: 0.0, M22: scale, M31: dx, M32: dy });
            let brush = t.CreateSolidColorBrush(&color(INK), None)?;
            let drawn = self.draw(t.clone(), brush);
            let ended = t.EndDraw(None, None);
            if ended.is_err() {
                self.ui.target = None;
            }
            drawn.and(ended)
        }
    }

    fn draw(&mut self, t: ID2D1HwndRenderTarget, brush: ID2D1SolidColorBrush) -> Result<()> {
        use Align::*;
        let v = self.view.clone();
        let hover = self.hover.and_then(|vk| Some((self.labels.get(&vk)?.clone(), v.keys.iter().find(|k| k.vk == vk)?.clone())));
        let pairs: Vec<_> = v.pairs.iter().map(|p| (format!("{} puis {}", self.name(p.0), self.name(p.1)), format!("{}\u{a0}ms", p.2))).collect();
        let mut p = Pen { ui: &mut self.ui, t, brush };

        // En-tête
        p.text(&self.date, 51.0, 36.0, 500.0, 17.0, false, Left, SOFT)?;
        let empty = v.total.keys == 0;
        p.text(&v.headline, 51.0, 62.0, if empty { 1100.0 } else { 800.0 }, 42.0, true, Left, INK)?;
        p.folder(1205.0, 37.0, if self.on_folder { INK } else { SOFT });
        if self.on_folder {
            p.text("Ouvrir le dossier des données", 785.0, 37.0, 405.0, 15.0, false, Right, INK)?;
        } else if let Some(e) = &self.error {
            p.text(&format!("Journal illisible pour le moment : {e}"), 581.0, 37.0, 609.0, 15.0, false, Right, 0x9E3208)?;
        }
        if empty {
            let help = if self.any_app {
                "La mesure démarre seule dès que tu écris dans une application autorisée."
            } else {
                "Va dans l’application où tu écris, fais un clic droit sur le « D » près de l’horloge, puis choisis « Mesurer dans… »."
            };
            p.text(help, 51.0, 122.0, 1100.0, 19.0, false, Left, SOFT)?;
        } else {
            let pace = match v.delta {
                Some(d) if d > 0 => format!("mots/min, {d} de plus"),
                Some(d) if d < 0 => format!("mots/min, {} de moins", -d),
                Some(_) => "mots/min, comme d’habitude".into(),
                None => "mots/min en moyenne".into(),
            };
            p.text(&number(v.total.speed()), 880.0, 98.0, 200.0, 34.0, true, Left, INK)?;
            p.text(&pace, 880.0, 140.0, 215.0, 16.0, false, Left, SOFT)?;
            p.text(&number(v.total.words), 1099.0, 98.0, 140.0, 34.0, true, Left, INK)?;
            p.text(&format!("mots en {}", duration(v.total.ms)), 1099.0, 140.0, 165.0, 16.0, false, Left, SOFT)?;
        }

        // Clavier
        self.spots.clear();
        for (i, (scans, left, right)) in ROWS.iter().enumerate() {
            let y = 193.0 + i as f32 * 71.0;
            let n = scans.len() as f32;
            let w = (864.0 - left - right - 7.0 * (n - 1.0)) / n;
            for (j, scan) in scans.iter().enumerate() {
                let vk = unsafe { MapVirtualKeyExW(*scan, MAPVK_VSC_TO_VK, GetKeyboardLayout(0)) } as u8;
                let r = rect(51.0 + left + j as f32 * (w + 7.0), y, w, 60.0);
                let text = self.labels.get(&vk).cloned().unwrap_or_default();
                match v.keys.iter().find(|k| k.vk == vk) {
                    Some(k) => {
                        let (bg, fg) = LEVELS[k.level];
                        p.boxed(rect(r.left, y + 4.0, w, 60.0), 7.0, if self.hover == Some(vk) { INK } else { EDGE });
                        p.boxed(r, 7.0, bg);
                        p.cap(&text, r, 22.0, true, fg)?;
                        self.spots.push((r, vk));
                    }
                    None => {
                        p.boxed(r, 7.0, BLANK);
                        p.cap(&text, r, 17.0, false, BLANK_INK)?;
                    }
                }
            }
        }
        match hover {
            Some((l, KeyView { ms, count, corrected, .. })) => {
                let fixes = match corrected { 0 => "jamais corrigée".into(), 1 => "corrigée 1 fois".into(), n => format!("corrigée {} fois", number(n)) };
                p.text(&format!("{l} : {ms}\u{a0}ms en moyenne, {} frappes, {fixes}.", number(count)), 51.0, 485.0, 860.0, 15.0, true, Left, INK)?;
            }
            None if v.keys.is_empty() => {
                p.text("Tes touches se coloreront après quelques paragraphes dans une application mesurée avec le détail par touche.", 51.0, 485.0, 860.0, 15.0, false, Left, SOFT)?;
            }
            None => {
                p.text("Temps pour atteindre chaque touche, depuis le début :", 51.0, 485.0, 420.0, 15.0, false, Left, SOFT)?;
                for (x, level, name) in [(452.0, 0, "rapide"), (540.0, 2, "moyen"), (630.0, 4, "lent")] {
                    p.boxed(rect(x, 487.0, 16.0, 16.0), 4.0, LEVELS[level].0);
                    p.text(name, x + 23.0, 485.0, 70.0, 15.0, false, Left, SOFT)?;
                }
            }
        }

        // Enchaînements lents
        p.text("À travailler", 959.0, 193.0, 270.0, 21.0, true, Left, INK)?;
        if pairs.is_empty() {
            p.rule(959.0, 231.0, 270.0);
            p.text("Tes enchaînements lents apparaîtront ici quand tu auras tapé les mêmes lettres assez souvent.", 959.0, 243.0, 270.0, 17.0, false, Left, SOFT)?;
        }
        for (i, (name, ms)) in pairs.iter().enumerate() {
            let y = 231.0 + i as f32 * 45.0;
            p.rule(959.0, y, 270.0);
            p.text(name, 959.0, y + 11.0, 180.0, 17.0, true, Left, INK)?;
            p.text(ms, 1129.0, y + 11.0, 100.0, 17.0, false, Right, SOFT)?;
        }
        if let Some(ms) = v.other_pairs {
            p.text(&format!("Tes autres enchaînements prennent {ms}\u{a0}ms en moyenne."), 959.0, 376.0, 270.0, 17.0, false, Left, SOFT)?;
        }

        // Journée
        p.text("Ta journée", 51.0, 537.0, 300.0, 21.0, true, Left, INK)?;
        let used = |h: &usize| self.raw.hours[*h].keys > 0;
        let from = (0..24).find(used).unwrap_or(8).min(8);
        let to = (0..24).rev().find(used).unwrap_or(17).max(17);
        let top = self.raw.hours.iter().map(|h| h.words).max().unwrap_or(0).max(1);
        let n = to - from + 1;
        let w = (793.0 - 8.0 * (n - 1) as f32) / n as f32;
        for h in from..=to {
            let s = self.raw.hours[h];
            let x = 51.0 + (h - from) as f32 * (w + 8.0);
            let bar = 3.0 + 88.0 * s.words as f32 / top as f32;
            let c = if s.keys == 0 { BLANK } else if s.words == top { INK } else { BAR };
            p.boxed(rect(x, 694.0 - bar, w, bar), 4.0f32.min(bar / 2.0), c);
            if s.keys > 0 {
                p.text(&s.speed().to_string(), x - 10.0, 694.0 - bar - 25.0, w + 20.0, 15.0, true, Center, INK)?;
            }
            if n <= 14 || (h - from) % 2 == 0 {
                p.text(&format!("{h}\u{a0}h"), x - 15.0, 700.0, w + 30.0, 14.0, false, Center, SOFT)?;
            }
        }
        p.text("Hauteur : mots écrits. Chiffre : mots/min.", 51.0, 728.0, 600.0, 15.0, false, Left, SOFT)?;

        // Applications
        p.text("Où tu as écrit", 889.0, 537.0, 340.0, 21.0, true, Left, INK)?;
        let apps = &self.raw.apps;
        let shown = if apps.len() > 4 { 3 } else { apps.len() };
        let mut lines: Vec<_> = apps[..shown].iter().map(|(a, s)| (app_name(a), format!("{} à {} mots/min", words(s.words), s.speed()))).collect();
        if apps.len() > shown {
            let n: u64 = apps[shown..].iter().map(|a| a.1.words).sum();
            lines.push((format!("{} autres", apps.len() - shown), words(n)));
        }
        if lines.is_empty() {
            p.rule(889.0, 574.0, 340.0);
            p.text("Aucune application aujourd’hui.", 889.0, 586.0, 340.0, 17.0, false, Left, SOFT)?;
        }
        for (i, (name, what)) in lines.iter().enumerate() {
            let y = 574.0 + i as f32 * 44.0;
            p.rule(889.0, y, 340.0);
            let name = if name.chars().count() > 15 { name.chars().take(14).chain(['…']).collect() } else { name.clone() };
            p.text(&name, 889.0, y + 10.0, 150.0, 17.0, true, Left, INK)?;
            p.text(what, 1010.0, y + 10.0, 219.0, 17.0, false, Right, SOFT)?;
        }
        Ok(())
    }

    fn at(&self, at: (f32, f32)) -> Option<u8> {
        self.spots.iter().find(|(r, _)| inside(r, at)).map(|s| s.1)
    }
}

/// Échelle et décalage pour centrer la maquette dans la fenêtre.
fn fit(w: f32, h: f32) -> (f32, f32, f32) {
    let s = (w / W).min(h / H).max(0.1);
    (s, (w - W * s) / 2.0, (h - H * s) / 2.0)
}

unsafe extern "system" fn on_message(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let redraw = || unsafe {
        let _ = InvalidateRect(h, None, false);
    };
    match m {
        WM_PAINT => {
            let _ = with(|s| s.paint(h));
            unsafe {
                let _ = ValidateRect(h, None);
            }
            return LRESULT(0);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_SIZE => {
            with(|s| {
                let size = D2D_SIZE_U { width: (l.0 & 0xFFFF).max(1) as u32, height: (l.0 >> 16 & 0xFFFF).max(1) as u32 };
                if s.ui.target.as_ref().is_some_and(|t| unsafe { t.Resize(&size) }.is_err()) {
                    s.ui.target = None;
                }
            });
            redraw();
        }
        WM_GETMINMAXINFO => {
            let i = unsafe { &mut *(l.0 as *mut MINMAXINFO) };
            i.ptMinTrackSize = POINT { x: 820, y: 540 };
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            let r = unsafe { &*(l.0 as *const RECT) };
            unsafe {
                let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            return LRESULT(0);
        }
        WM_MOUSEMOVE | WM_MOUSELEAVE => {
            let changed = with(|s| {
                let at = if m == WM_MOUSEMOVE { point(h, l) } else { None };
                let now = (at.and_then(|at| s.at(at)), at.is_some_and(|at| inside(&FOLDER, at)));
                let before = (s.hover, s.on_folder);
                (s.hover, s.on_folder) = now;
                before != now
            });
            if m == WM_MOUSEMOVE {
                let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                unsafe {
                    let _ = TrackMouseEvent(&mut t);
                }
            }
            if changed == Some(true) {
                redraw();
            }
        }
        WM_LBUTTONDOWN if point(h, l).is_some_and(|at| inside(&FOLDER, at)) => {
            // Hors emprunt : l'ouverture peut relancer la boucle de messages.
            if let Some(folder) = with(|s| s.folder.clone()) {
                crate::open_folder(h, &folder);
            }
        }
        // La minuterie sert au changement de jour ; pendant la frappe, la mesure prévient.
        WM_TIMER | MSG_REFRESH => {
            if !unsafe { IsIconic(h) }.as_bool() {
                with(Screen::load);
                redraw();
            }
        }
        WM_ACTIVATE if w.0 & 0xFFFF != 0 => {
            // Fait écrire les chiffres en attente ; la réponse arrive par MSG_REFRESH.
            unsafe {
                if let Ok(main) = FindWindowW(crate::NAME, None) {
                    let _ = PostMessageW(main, crate::MSG_FLUSH, WPARAM(0), LPARAM(0));
                }
            }
            with(Screen::load);
            redraw();
        }
        WM_KEYDOWN if w.0 as u16 == VK_ESCAPE.0 => unsafe {
            let _ = DestroyWindow(h);
        },
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { DefWindowProcW(h, m, w, l) }
}

pub fn run(folder: &Path) -> Result<()> {
    unsafe {
        if let Ok(h) = FindWindowW(CLASS, None) {
            if IsIconic(h).as_bool() {
                let _ = ShowWindow(h, SW_RESTORE);
            }
            let _ = SetForegroundWindow(h);
            return Ok(());
        }
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let mut labels = HashMap::new();
        for scan in ROWS.iter().flat_map(|r| r.0) {
            let vk = MapVirtualKeyExW(*scan, MAPVK_VSC_TO_VK, GetKeyboardLayout(0));
            labels.insert(vk as u8, label(vk, *scan));
        }
        let mut screen = Screen {
            ui: Ui::new()?, folder: folder.into(), view: View::default(), raw: Raw::default(), any_app: false,
            error: None, date: String::new(), labels, spots: vec![], hover: None, on_folder: false,
        };
        screen.load();
        SCREEN.with(|s| *s.borrow_mut() = Some(screen));

        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(on_message), hInstance: instance.into(), lpszClassName: CLASS,
            hCursor: LoadCursorW(None, IDC_ARROW)?, hIcon: crate::icon(true), ..Default::default()
        };
        RegisterClassW(&class);
        let mut area = RECT::default();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut area as *mut _ as *mut c_void), Default::default())?;
        let dpi = GetDpiForSystem() as f32 / 96.0;
        let (aw, ah) = ((area.right - area.left) as f32, (area.bottom - area.top) as f32);
        let k = dpi.min(aw * 0.94 / W).min(ah * 0.9 / H);
        let (cw, ch) = ((W * k) as i32, (H * k) as i32 + 40);
        let h = CreateWindowExW(
            WINDOW_EX_STYLE(0), CLASS, &HSTRING::from("Déclic, aujourd’hui"), WS_OVERLAPPEDWINDOW,
            area.left + (aw as i32 - cw) / 2, area.top + (ah as i32 - ch) / 2, cw, ch, None, None, instance, None,
        )?;
        // Barre de titre de la couleur du fond (Windows 11, sans effet avant).
        let bar = COLORREF((GROUND & 0xFF) << 16 | GROUND & 0xFF00 | GROUND >> 16);
        let _ = DwmSetWindowAttribute(h, DWMWA_CAPTION_COLOR, &bar as *const _ as *const c_void, 4);
        SetTimer(h, 1, 60_000, None);
        let _ = ShowWindow(h, SW_SHOW);
        let _ = SetForegroundWindow(h);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            DispatchMessageW(&m);
        }
        // Avant la fin du processus, tant que les bibliothèques sont encore là.
        drop(SCREEN.with(|s| s.borrow_mut().take()));
    }
    Ok(())
}
