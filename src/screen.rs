//! L'écran « Aujourd'hui », les jours passés et l'historique, dessinés par Windows (Direct2D) sans moteur web.
//! Il tourne dans un processus à part : fermer la fenêtre rend toute la mémoire.

#[path = "keyboard.rs"]
mod keyboard;
#[path = "settings.rs"]
mod settings;
#[path = "training.rs"]
mod training;
#[path = "weekly.rs"]
mod weekly;
#[path = "welcome.rs"]
mod welcome;
#[path = "wordbook.rs"]
mod wordbook;

pub use training::layout;

use std::{cell::RefCell, collections::HashMap, ffi::c_void, path::{Path, PathBuf}};
use windows::{
    Foundation::Numerics::Matrix3x2,
    Win32::{
        Foundation::*,
        Graphics::{Direct2D::{Common::*, *}, DirectWrite::*, Dwm::*, Dxgi::Common::*, Gdi::*},
        System::{LibraryLoader::GetModuleHandleW, Time::*},
        UI::{Controls::WM_MOUSELEAVE, HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::{HSTRING, PCWSTR, Result, w},
};
use declic::{
    day::{self, KeyView, Range, Raw, View, app_name, civil, day_number, duration, long_date, number, short_date, words},
    exercise::{Drill, Lang},
    history::{self, MONTH, Point, SPAN, Trend, YEAR},
    policy::Approved,
    keymap, store,
};

pub static FONT: &[u8] = include_bytes!("../assets/RethinkSans.ttf");
const CLASS: PCWSTR = if crate::ESSAI { w!("Declic-ecran-essai") } else { w!("Declic-ecran") };
/// De nouveaux chiffres sont dans le journal.
pub const MSG_REFRESH: u32 = WM_APP + 1;
/// Compte à rebours de l'exercice.
const TIMER_DRILL: usize = 2;
/// Glissement de la barre sous la lettre.
const TIMER_GLIDE: usize = 3;
/// Taille de la maquette ; tout est mis à l'échelle de la fenêtre.
const W: f32 = 1280.0;
const H: f32 = 780.0;

pub const GROUND: u32 = 0xC6D3CE;
pub const INK: u32 = 0x17302C;
pub const SOFT: u32 = 0x405A55;
const RULE: u32 = 0x9DB1AA;
pub const BLANK: u32 = 0xA9BBB5;
pub const BLANK_INK: u32 = 0x2E4742;
pub const EDGE: u32 = 0x7F958E;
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

/// Ce que demande la fenêtre de choix de Windows : un texte, ou un dossier où exporter.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pick {
    Text,
    Folder,
}

/// Ce qui est affiché. Sans date, la page suit le jour en cours.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Page {
    Today,
    Day(i64),
    History { year: bool, end: Option<i64> },
    /// Semaine commençant ce lundi ; sans date, la dernière.
    Week(Option<i64>),
    /// Choix d'un exercice, exercice en cours, puis résultat.
    Train,
    Drill,
    Result,
    Settings,
    /// Mots difficiles, et l'accord demandé avant de les repérer.
    Words,
    Consent,
    /// Liste des raccourcis du clavier.
    Shortcuts,
    /// Accueil du premier lancement : étape 1, 2 ou 3.
    Welcome(u8),
}

/// Ce qui réagit à la souris.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Spot {
    Key(u8),
    Go(Page),
    /// Jour ou semaine de la courbe, par son rang.
    Point(usize),
    Start(Drill),
    NextGoal,
    /// Langue des textes d'exercice.
    Speak(Lang),
    /// Accueil : allumer une application, puis garder les choix.
    App(usize),
    KeepApps,
    /// Son propre texte : choisir le fichier, ou l'oublier.
    PickText,
    DropText,
    Act(settings::Act),
}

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
    /// Disposition du clavier dont on montre les mesures, voir `keymap`.
    layout: i64,
    page: Page,
    /// Jour de la dernière lecture.
    today: i64,
    past: store::Past,
    history: history::View,
    training: training::Training,
    settings: settings::Settings,
    words: wordbook::Wordbook,
    welcome: welcome::Welcome,
    weekly: weekly::Weekly,
    /// Une fenêtre de choix à ouvrir, demandée par un clic.
    pick: Option<Pick>,
    /// Pages voisines, pour les flèches.
    around: [Option<Page>; 2],
    /// Zones actives, en coordonnées de la maquette.
    spots: Vec<(D2D_RECT_F, Spot)>,
    hover: Option<Spot>,
    /// Le bouton « survolé » est visé au clavier, à cette place.
    keys: bool,
    place: Option<D2D_RECT_F>,
    /// Dernière place de la souris : Windows annonce aussi des mouvements immobiles.
    mouse: isize,
    /// Page d'où l'on a ouvert les raccourcis.
    back: Page,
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

/// Minute UTC d'une heure locale, avec l'heure d'été ou d'hiver de ce jour-là.
fn utc_minute(day: i64, hour: u16) -> i64 {
    let (y, m, d) = civil(day);
    let local = SYSTEMTIME { wYear: y as u16, wMonth: m as u16, wDay: d as u16, wHour: hour, ..Default::default() };
    let mut t = SYSTEMTIME::default();
    match unsafe { TzSpecificLocalTimeToSystemTime(None, &local, &mut t) } {
        Ok(()) => minutes(&t),
        Err(_) => day * 1440 + hour as i64 * 60,
    }
}

fn minutes(t: &SYSTEMTIME) -> i64 {
    day_number(t.wYear as i64, t.wMonth as i64, t.wDay as i64) * 1440 + t.wHour as i64 * 60 + t.wMinute as i64
}

fn local_day(minute: i64) -> i64 {
    local_minute(minute).div_euclid(1440)
}

fn local_minute(minute: i64) -> i64 {
    let (y, m, d) = civil(minute.div_euclid(1440));
    let of_day = minute.rem_euclid(1440) as u16;
    let utc = SYSTEMTIME { wYear: y as u16, wMonth: m as u16, wDay: d as u16, wHour: of_day / 60, wMinute: of_day % 60, ..Default::default() };
    let mut t = SYSTEMTIME::default();
    match unsafe { SystemTimeToTzSpecificLocalTime(None, &utc, &mut t) } {
        Ok(()) => minutes(&t),
        Err(_) => minute,
    }
}

fn range(day: i64) -> Range {
    Range { day, start: utc_minute(day, 0), end: utc_minute(day + 1, 0), clock: utc_minute(day, 12) - 720 }
}

fn color(c: u32) -> D2D1_COLOR_F {
    let f = |s: u32| ((c >> s) & 255) as f32 / 255.0;
    D2D1_COLOR_F { r: f(16), g: f(8), b: f(0), a: 1.0 }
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
                    // Le reste de la page reste en place quand une seule ligne change.
                    presentOptions: D2D1_PRESENT_OPTIONS_RETAIN_CONTENTS,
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
            Ok(m.width)
        }
    }

    fn line(&self, a: D2D_POINT_2F, b: D2D_POINT_2F, width: f32) {
        unsafe {
            self.brush.SetColor(&color(INK));
            self.t.DrawLine(a, b, &self.brush, width, None);
        }
    }

    fn dot(&self, p: D2D_POINT_2F, radius: f32, c: u32) {
        unsafe {
            self.brush.SetColor(&color(c));
            self.t.FillEllipse(&D2D1_ELLIPSE { point: p, radiusX: radius, radiusY: radius }, &self.brush);
        }
    }

    /// Petite touche cliquable : enfoncée quand sa page est affichée, éteinte sans page à ouvrir.
    fn button(&mut self, s: &str, r: D2D_RECT_F, on: bool, lit: bool, active: bool) -> Result<()> {
        let (bg, fg) = if on { (INK, LEVELS[0].0) } else if active { LEVELS[0] } else { (BLANK, BLANK_INK) };
        if active && !on {
            self.boxed(D2D_RECT_F { top: r.top + 3.0, bottom: r.bottom + 3.0, ..r }, 6.0, if lit { INK } else { EDGE });
        }
        self.boxed(r, 6.0, bg);
        self.cap(s, r, 14.0, true, fg)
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
        self.today = crate::local_day();
        let today = self.today;
        let day = match self.page {
            Page::History { year, end } => return self.load_history(year, end.unwrap_or(today)),
            Page::Week(monday) => {
                self.error = None;
                return self.load_week(monday);
            }
            // Rien à relire pendant l'exercice.
            Page::Drill => return,
            Page::Train | Page::Result => {
                self.error = None;
                self.around = [None; 2];
                self.date = if self.page == Page::Train { "Exercices" } else { "Exercice terminé" }.into();
                return self.load_training();
            }
            Page::Settings => {
                self.error = None;
                self.around = [None; 2];
                self.date = "Réglages".into();
                return self.load_settings();
            }
            Page::Words | Page::Consent => {
                self.error = None;
                self.around = [None; 2];
                self.date = if self.page == Page::Words { "Tes mots difficiles" } else { "Réglages" }.into();
                return self.load_words();
            }
            Page::Shortcuts => {
                self.load_settings();
                self.error = None;
                self.around = [None; 2];
                self.date = "Raccourcis".into();
                return;
            }
            Page::Welcome(step) => {
                self.error = None;
                self.around = [None; 2];
                self.date = format!("Bienvenue, étape {step} sur 3");
                return self.load_welcome();
            }
            Page::Day(d) if d < today => d,
            _ => {
                self.page = Page::Today;
                today
            }
        };
        let past = day < today;
        self.date = long_date(day, today);
        let list = std::fs::read_to_string(self.folder.join("applications.txt")).unwrap_or_default();
        self.any_app = !Approved::parse(&list).0.is_empty();
        match store::day(&self.folder.join("journal.db"), self.layout, &range(day), past, &mut self.past) {
            Ok(r) => {
                self.raw = r;
                self.error = None;
            }
            // On garde les derniers chiffres lus et on le dit.
            Err(e) => self.error = Some(e),
        }
        let labels = &self.labels;
        self.view = day::view(&self.raw, self.any_app, past, |vk| labels.get(&vk).cloned().unwrap_or("?".into()));
        let go = |d| if d < today { Page::Day(d) } else { Page::Today };
        self.around = [
            self.raw.earlier.map(|m| go(local_day(m))),
            past.then(|| self.raw.later.map_or(Page::Today, |m| go(local_day(m)))),
        ];
        if !past {
            self.load_words();
            self.load_training();
        }
    }

    fn load_history(&mut self, year: bool, end: i64) {
        let days: Vec<i64> = (end - SPAN + 1..=end + 1).map(|d| utc_minute(d, 0)).collect();
        match store::history(&self.folder.join("journal.db"), self.layout, &days, end) {
            Ok((mut raw, first)) => {
                self.error = None;
                raw.first = first.map(local_day);
                let labels = &self.labels;
                self.history = history::view(&raw, year, end, self.today, |vk| labels.get(&vk).cloned().unwrap_or("?".into()));
                let step = if year { YEAR } else { MONTH };
                let next = end + step;
                self.around = [
                    raw.first.filter(|f| *f < self.history.start).map(|_| Page::History { year, end: Some(end - step) }),
                    (end < self.today).then_some(Page::History { year, end: (next < self.today).then_some(next) }),
                ];
            }
            Err(e) => self.error = Some(e),
        }
        let start = if self.history.points.is_empty() { end } else { self.history.start };
        let (from, to) = (civil(start), civil(end));
        let with_year = |d: i64, show: bool| if show { format!("{} {}", short_date(d), civil(d).0) } else { short_date(d) };
        self.date = format!("Du {} au {}", with_year(start, from.0 != to.0), with_year(end, from.0 != to.0 || to.0 != civil(self.today).0));
    }

    /// La disposition du clavier a pu changer : autres étiquettes, autres mesures.
    fn follow_keyboard(&mut self) {
        let keyboard = keymap::of_thread(0);
        self.labels = keymap::labels(keyboard);
        self.layout = keymap::id(keyboard);
        self.hover = None;
        self.forget_layout();
        self.load();
    }

    /// Change de page. Une page déjà affichée n'est pas relue.
    fn go(&mut self, page: Page) {
        if page != self.page {
            if page == Page::Shortcuts {
                self.back = self.page;
            }
            self.page = page;
            self.hover = None;
            self.words.sure = false;
            self.settings.leave();
            self.load();
        }
    }

    fn click(&mut self, at: (f32, f32)) {
        self.keys = false;
        if let Some(spot) = self.at(at) {
            self.activate(spot);
        }
    }

    /// Fait ce que promet un bouton, à la souris comme au clavier.
    fn activate(&mut self, spot: Spot) {
        match spot {
            Spot::Go(page) => self.go(page),
            Spot::Point(i) => {
                let Some(p) = self.history.points.get(i).copied() else { return };
                // Une semaine s'ouvre au milieu d'un mois, un jour sur sa journée.
                self.go(if p.from == p.to && !matches!(self.page, Page::History { year: true, .. }) {
                    if p.from < self.today { Page::Day(p.from) } else { Page::Today }
                } else {
                    let end = p.from + 18;
                    Page::History { year: false, end: (end < self.today).then_some(end) }
                });
            }
            Spot::Start(drill) => self.start(drill),
            Spot::NextGoal => {
                self.next_goal();
                if matches!(self.page, Page::Week(_)) {
                    self.load();
                }
            }
            Spot::Speak(lang) => self.speak(lang),
            Spot::App(i) => self.choose_app(i),
            Spot::KeepApps => self.keep_apps(),
            // La fenêtre de choix s'ouvre hors d'ici : l'écran doit rester libre pendant ce temps.
            Spot::PickText => self.pick = Some(Pick::Text),
            Spot::DropText => self.set_text(None),
            Spot::Act(act) => self.act(act),
            Spot::Key(_) => {}
        }
    }

    fn name(&self, vk: u8) -> String {
        self.labels.get(&vk).map_or("?".into(), |l| l.to_lowercase())
    }

    fn paint(&mut self, h: HWND) -> Result<()> {
        self.paint_with(h, |s, t, brush| unsafe {
            t.Clear(Some(&color(GROUND)));
            s.draw(t.clone(), brush.clone())?;
            // La page a changé sous le bouton visé : elle se redessine avec le bon.
            if s.refocus() {
                t.Clear(Some(&color(GROUND)));
                s.draw(t.clone(), brush.clone())?;
            }
            s.ring(&t, &brush);
            Ok(())
        })
    }

    /// La seule ligne à taper, pendant que sa barre glisse.
    fn paint_line(&mut self, h: HWND) -> Result<()> {
        if self.page != Page::Drill {
            return Ok(());
        }
        self.paint_with(h, |s, t, brush| training::draw_line(&mut Pen { ui: &mut s.ui, t, brush }, &s.training))
    }

    fn paint_with(&mut self, h: HWND, draw: impl FnOnce(&mut Screen, ID2D1HwndRenderTarget, ID2D1SolidColorBrush) -> Result<()>) -> Result<()> {
        let t = self.ui.target(h)?;
        unsafe {
            let size = t.GetSize();
            let (scale, dx, dy) = fit(size.width, size.height);
            t.BeginDraw();
            t.SetTransform(&Matrix3x2 { M11: scale, M12: 0.0, M21: 0.0, M22: scale, M31: dx, M32: dy });
            let brush = t.CreateSolidColorBrush(&color(INK), None)?;
            let drawn = draw(self, t.clone(), brush);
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
        let on = |s: Spot| self.hover == Some(s);
        let hover = self.hover.and_then(|s| if let Spot::Key(vk) = s { Some(vk) } else { None }).and_then(|vk| Some((self.labels.get(&vk)?.clone(), v.keys.iter().find(|k| k.vk == vk)?.clone())));
        let pairs: Vec<_> = v.pairs.iter().map(|p| (format!("{} puis {}", self.name(p.0), self.name(p.1)), format!("{}\u{a0}ms", p.2))).collect();
        let mut p = Pen { ui: &mut self.ui, t, brush };

        // En-tête
        self.spots.clear();
        if self.page == Page::Drill {
            return training::draw_session(&mut p, &self.training, &self.labels);
        }
        let turns = matches!(self.page, Page::Today | Page::Day(_) | Page::History { .. } | Page::Week(_));
        // Les flèches avant la date : elles restent au même endroit, sous le curseur, d'un jour à l'autre.
        p.text(&self.date, if turns { 127.0 } else { 51.0 }, 36.0, 500.0, 17.0, false, Left, SOFT)?;
        if let Page::Welcome(step) = self.page {
            return welcome::draw(&mut p, step, &self.welcome, self.hover, &mut self.spots, &self.labels);
        }
        for (i, name) in ["‹", "›"].into_iter().enumerate().filter(|_| turns) {
            let r = rect(51.0 + i as f32 * 34.0, 34.0, 28.0, 26.0);
            let to = self.around[i].map(Spot::Go);
            p.button(name, r, false, to.is_some_and(on), to.is_some())?;
            self.spots.extend(to.map(|s| (r, s)));
        }
        let week = matches!(self.page, Page::Week(_));
        let shown = match self.page { Page::History { year, .. } => Some(year), _ => None };
        let mut left = 1229.0;
        if self.page == Page::Today {
            let r = rect(left - 30.0, 34.0, 30.0, 26.0);
            settings::gear(&p, r, on(Spot::Go(Page::Settings)));
            self.spots.push((r, Spot::Go(Page::Settings)));
            left -= 38.0;
        }
        for (name, w, page, pressed) in [
            ("Aujourd’hui", 104.0, Page::Today, false),
            ("1 an", 58.0, Page::History { year: true, end: None }, shown == Some(true)),
            ("30 jours", 80.0, Page::History { year: false, end: None }, shown == Some(false)),
            ("Historique", 100.0, Page::History { year: false, end: None }, false),
            ("S’entraîner", 104.0, Page::Train, false),
            ("Tes mots", 90.0, Page::Words, false),
            ("Ta semaine", 100.0, Page::Week(None), matches!(self.page, Page::Week(_))),
        ] {
            // Le jour même, un seul bouton ; dans l'historique, le choix de la période.
            if match name { "Ta semaine" => shown.is_none() && !week && self.page != Page::Today, "Aujourd’hui" => self.page == Page::Today, "Historique" => shown.is_some() || !turns || week, "S’entraîner" => !matches!(self.page, Page::Today | Page::Words), "Tes mots" => self.page != Page::Today || !self.words.book.on, _ => shown.is_none() && !week } {
                continue;
            }
            left -= w;
            let r = rect(left, 34.0, w, 26.0);
            p.button(name, r, pressed, on(Spot::Go(page)), true)?;
            self.spots.push((r, Spot::Go(page)));
            left -= 8.0;
        }
        if let Some(e) = &self.error {
            p.text(&format!("Journal illisible pour le moment : {e}"), left - 505.0, 37.0, 500.0, 15.0, false, Right, 0x9E3208)?;
        }
        if shown.is_some() {
            return draw_history(&mut p, &self.history, self.hover, &mut self.spots, &self.labels);
        }
        match self.page {
            Page::Week(_) => return weekly::draw(&mut p, &self.weekly, &self.training, self.today, self.hover, &mut self.spots, &self.labels),
            Page::Train => return training::draw_choice(&mut p, &self.training, self.hover, &mut self.spots, &self.labels),
            Page::Settings => return settings::draw(&mut p, &self.settings, &self.words.book, self.training.plan, self.hover, &mut self.spots),
            Page::Words => return wordbook::draw(&mut p, &self.words, self.hover, &mut self.spots),
            Page::Consent => return wordbook::draw_consent(&mut p, &self.words, self.hover, &mut self.spots),
            Page::Shortcuts => return keyboard::draw(&mut p, self.words.book.on, &self.settings, self.hover, &mut self.spots),
            Page::Result => return training::draw_result(&mut p, &self.training, self.hover, &mut self.spots, &self.labels),
            _ => {}
        }
        let past = self.page != Page::Today;
        let empty = v.total.keys == 0;
        p.text(&v.headline, 51.0, 62.0, if empty { 1100.0 } else { 800.0 }, 42.0, true, Left, INK)?;
        if empty {
            let help = if past {
                ""
            } else if self.any_app {
                "La mesure démarre seule dès que tu écris dans une application autorisée."
            } else {
                "Va dans l’application où tu écris, fais un clic droit sur le « D » près de l’horloge, puis choisis « Mesurer dans… ». Déclic te la proposera aussi de lui-même."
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
        for (vk, r) in board(51.0, 193.0) {
            let text = self.labels.get(&vk).cloned().unwrap_or_default();
            match v.keys.iter().find(|k| k.vk == vk) {
                Some(k) => {
                    let (bg, fg) = LEVELS[k.level];
                    p.boxed(D2D_RECT_F { top: r.top + 4.0, bottom: r.bottom + 4.0, ..r }, 7.0, if on(Spot::Key(vk)) { INK } else { EDGE });
                    p.boxed(r, 7.0, bg);
                    p.cap(&text, r, 22.0, true, fg)?;
                    self.spots.push((r, Spot::Key(vk)));
                }
                None => {
                    p.boxed(r, 7.0, BLANK);
                    p.cap(&text, r, 17.0, false, BLANK_INK)?;
                }
            }
        }
        match hover {
            Some((l, KeyView { ms, count, corrected, .. })) => {
                let fixes = match corrected { 0 => "jamais corrigée".into(), 1 => "corrigée 1 fois".into(), n => format!("corrigée {} fois", number(n)) };
                p.text(&format!("{l} : {ms}\u{a0}ms en moyenne, {} frappes, {fixes}.", number(count)), 51.0, 485.0, 860.0, 15.0, true, Left, INK)?;
            }
            None if v.keys.is_empty() => {
                p.text(if self.raw.elsewhere && !past { "Pas encore de détail avec cette disposition du clavier. Celui de l’autre est gardé." } else if past { "Pas assez de détail par touche ce jour-là." } else { "Tes touches se coloreront après quelques paragraphes dans une application mesurée avec le détail par touche." }, 51.0, 485.0, 860.0, 15.0, false, Left, SOFT)?;
            }
            None => {
                p.text(if past { "Temps pour atteindre chaque touche, ce jour-là :" } else { "Temps pour atteindre chaque touche, depuis le début :" }, 51.0, 485.0, 420.0, 15.0, false, Left, SOFT)?;
                for (x, level, name) in [(452.0, 0, "rapide"), (540.0, 2, "moyen"), (630.0, 4, "lent")] {
                    p.boxed(rect(x, 487.0, 16.0, 16.0), 4.0, LEVELS[level].0);
                    p.text(name, x + 23.0, 485.0, 70.0, 15.0, false, Left, SOFT)?;
                }
            }
        }

        // Aujourd'hui, l'objectif ; un jour passé, ses enchaînements lents.
        if past {
            p.text("Tes enchaînements lents", 959.0, 193.0, 270.0, 21.0, true, Left, INK)?;
            if pairs.is_empty() {
                p.rule(959.0, 231.0, 270.0);
                p.text("Aucun enchaînement assez fréquent ce jour-là.", 959.0, 243.0, 270.0, 17.0, false, Left, SOFT)?;
            }
            for (i, (name, ms)) in pairs.iter().enumerate() {
                let y = 231.0 + i as f32 * 45.0;
                p.rule(959.0, y, 270.0);
                p.text(name, 959.0, y + 11.0, 180.0, 17.0, true, Left, INK)?;
                p.text(ms, 1129.0, y + 11.0, 100.0, 17.0, false, Right, SOFT)?;
            }
            if let Some(ms) = v.other_pairs {
                p.text(&format!("Tes autres enchaînements ont pris {ms}\u{a0}ms en moyenne."), 959.0, 376.0, 270.0, 17.0, false, Left, SOFT)?;
            }
        } else {
            training::draw_goal(&mut p, &self.training, 959.0, self.hover, &mut self.spots, &self.labels)?;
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
            p.text(if past { "Aucune application ce jour-là." } else { "Aucune application aujourd’hui." }, 889.0, 586.0, 340.0, 17.0, false, Left, SOFT)?;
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

    fn at(&self, at: (f32, f32)) -> Option<Spot> {
        self.spots.iter().find(|(r, _)| inside(r, at)).map(|s| s.1)
    }
}

/// Courbe de vitesse posée sur une rangée de touches, une par jour ou par semaine,
/// puis ce qui progresse et ce qui résiste.
fn draw_history(p: &mut Pen, v: &history::View, hover: Option<Spot>, spots: &mut Vec<(D2D_RECT_F, Spot)>, labels: &HashMap<u8, String>) -> Result<()> {
    use Align::*;
    p.text(&v.headline, 51.0, 62.0, if v.help.is_some() { 1100.0 } else { 800.0 }, 42.0, true, Left, INK)?;
    if let Some(help) = &v.help {
        p.text(help, 51.0, 122.0, 1100.0, 19.0, false, Left, SOFT)?;
    } else if v.total.keys > 0 {
        let (speed, name) = if v.recent.ms >= 60_000 { (v.recent.speed(), "mots/min sur 7 jours") } else { (v.total.speed(), "mots/min en moyenne") };
        p.text(&number(speed), 880.0, 98.0, 200.0, 34.0, true, Left, INK)?;
        p.text(name, 880.0, 140.0, 215.0, 16.0, false, Left, SOFT)?;
        p.text(&number(v.total.words), 1064.0, 98.0, 160.0, 34.0, true, Left, INK)?;
        p.text(if v.points.len() > 40 { "mots en 52 semaines" } else { "mots en 30 jours" }, 1064.0, 140.0, 185.0, 16.0, false, Left, SOFT)?;
    }
    if v.points.is_empty() {
        return Ok(());
    }

    // Courbe
    let (x0, top, bottom) = (95.0, 200.0, 392.0);
    let step = 1134.0 / v.points.len() as f32;
    let speeds: Vec<u64> = v.points.iter().filter_map(Point::speed).collect();
    let (lo, hi, tick) = history::axis(speeds.iter().min().copied().unwrap_or(40), speeds.iter().max().copied().unwrap_or(60));
    let y = |s: u64| bottom - (s - lo) as f32 / (hi - lo) as f32 * (bottom - top);
    for s in (lo..=hi).step_by(tick as usize) {
        p.rule(x0, y(s), 1134.0);
        if !speeds.is_empty() {
            p.text(&s.to_string(), 41.0, y(s) - 9.0, 42.0, 14.0, false, Right, SOFT)?;
        }
    }
    let weekly = v.points.len() > 40;
    let at: Vec<_> = v.points.iter().enumerate().filter_map(|(i, q)| Some((i, D2D_POINT_2F { x: x0 + (i as f32 + 0.5) * step, y: y(q.speed()?) }))).collect();
    let over = match hover { Some(Spot::Point(i)) => Some(i), _ => None };
    if let Some((_, q)) = at.iter().find(|a| Some(a.0) == over) {
        p.boxed(rect(q.x - 0.5, q.y, 1.0, 412.0 - q.y), 0.0, EDGE);
    }
    for w in at.windows(2) {
        p.line(w[0].1, w[1].1, 2.5);
    }
    for (i, q) in &at {
        p.dot(*q, if weekly { 3.5 } else { 4.5 }, INK);
        if over == Some(*i) {
            p.dot(*q, 7.0, INK);
            p.dot(*q, 4.0, LEVELS[0].0);
        }
    }
    let gap = if weekly { 2.0 } else { 3.0 };
    let mut next = 0.0;
    for (i, q) in v.points.iter().enumerate() {
        let x = x0 + i as f32 * step;
        let r = rect(x + gap, 412.0, step - 2.0 * gap, 36.0);
        let d = civil(q.from).2;
        let name = if weekly { String::new() } else { d.to_string() };
        if q.sum.keys > 0 {
            p.boxed(D2D_RECT_F { top: r.top + 3.0, bottom: r.bottom + 3.0, ..r }, 5.0, if over == Some(i) { INK } else { EDGE });
            p.boxed(r, 5.0, LEVELS[0].0);
            p.cap(&name, r, 14.0, true, INK)?;
            spots.push((rect(x, top - 10.0, step, 262.0), Spot::Point(i)));
        } else {
            p.boxed(r, 5.0, BLANK);
            p.cap(&name, r, 14.0, false, BLANK_INK)?;
        }
        // Mois : au début, puis à chaque premier du mois, sans se chevaucher.
        let turns = civil(q.to).1 != civil(q.from - 1).1;
        let soon = i == 0 && v.points.iter().skip(1).take(3).any(|n| civil(n.to).1 != civil(n.from - 1).1);
        if (turns || i == 0) && !soon && x >= next {
            let (_, m, _) = civil(q.to);
            let short = ["janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc."];
            next = x + 8.0 + p.text(short[m as usize - 1], x + gap, 456.0, 90.0, 14.0, false, Left, SOFT)?;
        }
    }
    match over.and_then(|i| v.points.get(i)) {
        Some(q) => {
            let when = if weekly { format!("Semaine du {}", short_date(q.from)) } else { long_date(q.from, q.from) };
            let what = match q.speed() { Some(s) => format!("{s}\u{a0}mots/min, "), None => String::new() };
            p.text(&format!("{when} : {what}{} en {}.", words(q.sum.words), duration(q.sum.ms)), 51.0, 485.0, 1100.0, 15.0, true, Left, INK)?;
        }
        None if v.total.keys == 0 => {}
        None => {
            p.text(if weekly { "Vitesse en mots/min, semaine par semaine. Clique sur une semaine pour voir ses jours." } else { "Vitesse en mots/min, jour par jour. Clique sur un jour pour le revoir." }, 51.0, 485.0, 1100.0, 15.0, false, Left, SOFT)?;
        }
    }

    // Évolution
    let none = if v.compared {
        ["Pas de progrès net sur ces 7 jours.", "Aucune touche ne résiste."]
    } else {
        ["Tes progrès apparaîtront ici après une à deux semaines d’écriture dans une application mesurée avec le détail par touche.",
         "Tes touches lentes qui ne bougent pas apparaîtront ici."]
    };
    for (x, title, rows, none) in [(51.0, "Ce qui progresse", &v.better, none[0]), (680.0, "Ce qui résiste", &v.stuck, none[1])] {
        p.text(title, x, 537.0, 300.0, 21.0, true, Left, INK)?;
        if rows.is_empty() {
            p.rule(x, 574.0, 549.0);
            p.text(none, x, 586.0, 549.0, 17.0, false, Left, SOFT)?;
        }
        for (i, t) in rows.iter().enumerate() {
            draw_trend(p, x, 574.0 + i as f32 * 38.0, t, labels)?;
        }
    }
    if v.compared {
        p.text("Temps moyen sur 7 jours, comparé aux 4 semaines d’avant.", 51.0, 735.0, 900.0, 15.0, false, Left, SOFT)?;
    }
    Ok(())
}

fn draw_trend(p: &mut Pen, x: f32, y: f32, t: &Trend, labels: &HashMap<u8, String>) -> Result<()> {
    p.rule(x, y, 549.0);
    let (bg, fg) = LEVELS[t.level];
    for (i, vk) in [t.first, t.second].into_iter().filter(|vk| *vk != 0).enumerate() {
        let r = rect(x + i as f32 * 34.0, y + 5.0, 28.0, 26.0);
        p.boxed(D2D_RECT_F { top: r.top + 3.0, bottom: r.bottom + 3.0, ..r }, 5.0, EDGE);
        p.boxed(r, 5.0, bg);
        p.cap(labels.get(&vk).map_or("?", |l| l), r, 15.0, true, fg)?;
    }
    p.text(&format!("{}\u{a0}ms, puis {}\u{a0}ms", t.before, t.now), x + 90.0, y + 8.0, 300.0, 17.0, false, Align::Left, SOFT)?;
    let change = match t.change() { 0 => "stable".into(), c if c < 0 => format!("−{}\u{a0}ms", -c), c => format!("+{c}\u{a0}ms") };
    p.text(&change, x + 399.0, y + 8.0, 150.0, 17.0, true, Align::Right, INK)?;
    Ok(())
}

/// Touches du clavier et leur place, à partir du coin en haut à gauche.
fn board(x: f32, y: f32) -> Vec<(u8, D2D_RECT_F)> {
    ROWS.iter().enumerate().flat_map(|(i, (scans, left, right))| {
        let n = scans.len() as f32;
        let w = (864.0 - left - right - 7.0 * (n - 1.0)) / n;
        scans.iter().enumerate().map(move |(j, scan)| {
            let vk = unsafe { MapVirtualKeyExW(*scan, MAPVK_VSC_TO_VK, keymap::of_thread(0)) } as u8;
            (vk, rect(x + left + j as f32 * (w + 7.0), y + i as f32 * 71.0, w, 60.0))
        })
    }).collect()
}

/// Échelle et décalage pour centrer la maquette dans la fenêtre.
fn fit(w: f32, h: f32) -> (f32, f32, f32) {
    let s = (w / W).min(h / H).max(0.1);
    (s, (w - W * s) / 2.0, (h - H * s) / 2.0)
}

#[cfg(feature = "essai")]
thread_local!(static TITLE: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) });

fn drilling() -> bool {
    with(|s| s.page == Page::Drill) == Some(true)
}

/// Suite d'un clic ou d'une touche : fenêtre de choix à ouvrir, compte à rebours à lancer.
fn follow_up(h: HWND) {
    let redraw = || unsafe {
        let _ = InvalidateRect(h, None, false);
    };
    if let Some(what) = with(|s| s.pick.take()).flatten() {
        redraw();
        let answer = training::pick(h, what);
        with(|s| match what {
            Pick::Text => s.picked(answer),
            Pick::Folder => s.export(answer),
        });
    }
    if drilling() {
        unsafe { SetTimer(h, TIMER_DRILL, 250, None) };
    }
    redraw();
}

unsafe extern "system" fn on_message(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let redraw = || unsafe {
        let _ = InvalidateRect(h, None, false);
    };
    match m {
        WM_PAINT => {
            let _ = with(|s| s.paint(h));
            // Lu par exercice.py : ce qui reste à taper.
            #[cfg(feature = "essai")]
            if let Some(t) = with(|s| if s.page != Page::Drill && std::env::var_os("DECLIC_ESSAI_PAGE").is_some() { format!("{:?} {:?}", s.page, s.hover.filter(|_| s.keys)) } else { s.remaining() }) {
                TITLE.with(|last| if *last.borrow() != t {
                    unsafe {
                        let _ = SetWindowTextW(h, &HSTRING::from(t.as_str()));
                    }
                    *last.borrow_mut() = t;
                });
            }
            unsafe {
                let _ = ValidateRect(h, None);
            }
            if with(|s| s.training.gliding()) == Some(true) {
                unsafe { SetTimer(h, TIMER_GLIDE, 10, None) };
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
                if if m == WM_MOUSEMOVE { std::mem::replace(&mut s.mouse, l.0) == l.0 } else { s.keys } {
                    return false;
                }
                let ring = std::mem::take(&mut s.keys);
                let at = if m == WM_MOUSEMOVE { point(h, l) } else { None };
                let now = at.and_then(|at| s.at(at));
                std::mem::replace(&mut s.hover, now) != now || ring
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
        WM_LBUTTONDOWN => {
            if let Some(at) = point(h, l) {
                with(|s| s.click(at));
            }
            follow_up(h);
        }
        WM_SETCURSOR if l.0 as u32 & 0xFFFF == HTCLIENT && with(|s| s.hover.is_some_and(|s| !matches!(s, Spot::Key(_)))) == Some(true) => {
            unsafe {
                SetCursor(LoadCursorW(None, IDC_HAND).unwrap_or_default());
            }
            return LRESULT(1);
        }
        // Exercice : l'heure vient de la touche enfoncée, la lettre du message qui suit.
        // Une touche maintenue se répète : seule la correction en profite.
        WM_KEYDOWN | WM_CHAR | WM_DEADCHAR if w.0 as u16 != VK_ESCAPE.0 && drilling() => {
            let held = l.0 >> 30 & 1 == 1;
            let changed = with(|s| {
                match m {
                    WM_KEYDOWN => s.key_down(unsafe { GetMessageTime() } as u32 as u64, w.0 as u8),
                    WM_DEADCHAR if !held => s.dead_key(),
                    WM_CHAR if !held || w.0 == 8 => s.typed(char::from_u32(w.0 as u32).unwrap_or('\0')),
                    _ => {}
                }
                if s.page != Page::Drill {
                    s.load();
                }
            });
            if m != WM_KEYDOWN && changed.is_some() {
                redraw();
            }
            return LRESULT(0);
        }
        // Pendant le glissement, seule la ligne à taper est redessinée. Les touches passent toujours avant.
        WM_TIMER if w.0 == TIMER_GLIDE => {
            if with(|s| s.paint_line(h).is_ok() && s.training.gliding()) != Some(true) {
                unsafe {
                    let _ = KillTimer(h, TIMER_GLIDE);
                }
            }
        }
        WM_TIMER if w.0 == TIMER_DRILL => {
            if drilling() {
                let changed = with(|s| {
                    let changed = s.tick();
                    if s.page != Page::Drill {
                        s.load();
                    }
                    changed
                });
                if changed == Some(true) {
                    redraw();
                }
            } else {
                unsafe {
                    let _ = KillTimer(h, TIMER_DRILL);
                }
            }
        }
        WM_KEYDOWN if [VK_LEFT.0, VK_RIGHT.0, VK_UP.0, VK_DOWN.0].contains(&(w.0 as u16)) => {
            let (x, y) = match VIRTUAL_KEY(w.0 as u16) { VK_LEFT => (-1, 0), VK_RIGHT => (1, 0), VK_UP => (0, -1), _ => (0, 1) };
            with(|s| s.arrow(x, y));
            redraw();
        }
        WM_KEYDOWN if w.0 as u16 == VK_TAB.0 => {
            with(|s| s.tab(unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0));
            redraw();
        }
        // Raccourcis : à la lettre, pas à la touche enfoncée. Sinon, la lettre qui suit entrerait dans l'exercice lancé.
        // Une touche maintenue ne compte qu'une fois ; avec Ctrl ou Alt, ce n'est pas pour nous.
        WM_CHAR => {
            let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
            if l.0 >> 30 & 1 == 0 && !down(VK_CONTROL) && !down(VK_MENU) {
                let vk = unsafe { MapVirtualKeyW((l.0 >> 16 & 0xFF) as u32, MAPVK_VSC_TO_VK) } as u8;
                with(|s| s.shortcut(unsafe { GetMessageTime() } as u32 as u64, char::from_u32(w.0 as u32).unwrap_or('\0'), vk));
                follow_up(h);
            }
            return LRESULT(0);
        }
        // La minuterie sert au changement de jour ; pendant la frappe, la mesure prévient.
        WM_TIMER | MSG_REFRESH => {
            // En direct, seules la page du jour et les réglages changent.
            if !unsafe { IsIconic(h) }.as_bool() && (m == WM_TIMER || with(|s| matches!(s.page, Page::Today | Page::Settings | Page::Words)) == Some(true)) {
                with(Screen::load);
                redraw();
            }
        }
        WM_INPUTLANGCHANGE => {
            with(Screen::follow_keyboard);
            redraw();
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
        // Échap revient d'un pas : exercice, choix, écran du jour, puis ferme.
        WM_KEYDOWN if w.0 as u16 == VK_ESCAPE.0 => {
            let back = with(|s| {
                match s.page {
                    Page::Drill => {
                        s.stop();
                        s.load();
                    }
                    Page::Train | Page::Result | Page::Settings | Page::Words | Page::Day(_) | Page::History { .. } | Page::Week(_) => s.go(Page::Today),
                    Page::Shortcuts => s.go(s.back),
                    Page::Consent => s.go(Page::Settings),
                    Page::Welcome(step @ 2..) => s.go(Page::Welcome(step - 1)),
                    _ => return false,
                }
                true
            });
            if back == Some(true) {
                redraw();
            } else {
                unsafe {
                    let _ = DestroyWindow(h);
                }
            }
        }
        WM_DESTROY => {
            // Fenêtre fermée en plein exercice : il est gardé s'il est assez long.
            with(Screen::stop);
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
        let keyboard = keymap::of_thread(0);
        let mut screen = Screen {
            ui: Ui::new()?, folder: folder.into(), view: View::default(), raw: Raw::default(), any_app: false,
            error: None, date: String::new(), labels: keymap::labels(keyboard), layout: keymap::id(keyboard), spots: vec![], hover: None, keys: false, place: None, mouse: -1, back: Page::Today,
            page: if welcome::needed(folder) { Page::Welcome(1) } else { Page::Today }, today: 0, past: Default::default(), history: Default::default(), training: Default::default(), settings: Default::default(), words: Default::default(), welcome: Default::default(), weekly: Default::default(), pick: None, around: [None; 2],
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
            WINDOW_EX_STYLE(0), CLASS, &HSTRING::from("Déclic"), WS_OVERLAPPEDWINDOW,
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
            // Produit les lettres, accents compris, pour les exercices.
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        // Avant la fin du processus, tant que les bibliothèques sont encore là.
        drop(SCREEN.with(|s| s.borrow_mut().take()));
    }
    Ok(())
}
