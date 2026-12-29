//! Les pages d'entraînement de l'écran : choix, trois exercices, résultat et objectif.

use super::{Align::*, BAR, BLANK, BLANK_INK, EDGE, INK, LEVELS, Page, Pen, Pick, SOFT, Screen, Spot, board, rect};
use declic::{
    glide::Glide,
    own,
    exercise::{self, Calm, Drill, Lang, Layout, Mark, Plan, Quote, Record, Round, Session, Spot as Target, Tallies},
    pace::Hard,
    keymap, store,
};
use std::{cell::Cell, collections::{HashMap, HashSet}, fs, path::{Path, PathBuf}};
use windows::{
    Win32::{Foundation::{BOOL, ERROR_CANCELLED, HWND}, System::Com::*, UI::Shell::{Common::COMDLG_FILTERSPEC, *}, Graphics::{Direct2D::{Common::*, D2D1_ANTIALIAS_MODE_ALIASED}, DirectWrite::*}, System::SystemInformation::GetTickCount, UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW}}},
    core::{Interface, Result, w},
};

const RED: u32 = LEVELS[4].0;
/// Texte à venir : plus clair que ce qui est tapé, mais lisible.
const NEXT: u32 = 0x55726B;
/// Caractères par ligne, pour que la plus large tienne.
const LINE: usize = 44;

#[derive(Default)]
pub struct Training {
    pub data: store::Training,
    pub session: Option<Session>,
    /// Dernier exercice terminé, et vitesse du précédent de la même sorte.
    result: Option<(Record, Option<u64>)>,
    /// Ses manches.
    rounds: Vec<Round>,
    /// Durée choisie dans les réglages.
    pub plan: Plan,
    /// Fin d'un exercice en pleine frappe : les touches qui suivent ne sont pas des raccourcis.
    pub calm: Option<Calm>,
    /// Mots qui ont résisté pendant cet exercice. Jamais écrits dans le journal.
    hard: Vec<Hard>,
    /// Exercices pas encore écrits dans le journal : (jour, exercice).
    unsaved: Vec<(i64, i64, Record)>,
    /// Objectif gardé faute d'une autre difficulté nette.
    no_other: bool,
    layout: Layout,
    /// Langue choisie, et ce que ses mots font travailler.
    lang: Lang,
    reach: HashSet<Target>,
    /// Son propre texte : l'emplacement du fichier, jamais son contenu.
    text: Option<PathBuf>,
    text_error: Option<String>,
    /// Dernière touche enfoncée : heure et code.
    down: (u64, u8),
    /// Dernière touche fausse, pour la montrer dans les mots difficiles.
    slip: bool,
    /// Barre sous la lettre à taper.
    glide: Cell<Glide>,
    /// Ligne où elle se trouve : début et fin dans le texte, place, taille.
    line: Cell<Option<((usize, usize), [f32; 3])>>,
    /// Windows réglé sans animations : la barre va droit au but.
    still: bool,
    /// Compte à rebours affiché : sans changement, rien n'est redessiné.
    shown: u64,
}

const FILE: &str = "exercices.txt";

/// Langue, fichier et durée gardés d'une fois à l'autre. Dans le doute, le français.
fn saved(folder: &Path) -> (Lang, Option<PathBuf>, Plan) {
    let s = fs::read_to_string(folder.join(FILE)).unwrap_or_default();
    let lang = if s.lines().any(|l| l.trim() == "langue = anglais") { Lang::English } else { Lang::French };
    let line = |name: &str| s.lines().find_map(|l| l.strip_prefix(name));
    (lang, line("texte = ").map(|p| p.trim().into()), Plan::read(line("durée = ").unwrap_or_default()))
}

/// Fenêtre de Windows elle-même : certains gestionnaires de fichiers la remplacent par la leur, que l'essai ne sait pas piloter
/// (`DECLIC_ESSAI_CHOIX` la garde).
#[cfg(feature = "essai")]
unsafe fn windows_dialog() -> Result<IFileOpenDialog> {
    use windows::{Win32::System::LibraryLoader::*, core::{GUID, HRESULT, s}};
    unsafe {
        let make = GetProcAddress(LoadLibraryW(w!("comdlg32.dll"))?, s!("DllGetClassObject")).ok_or_else(windows::core::Error::from_win32)?;
        let make: unsafe extern "system" fn(*const GUID, *const GUID, *mut *mut std::ffi::c_void) -> HRESULT = std::mem::transmute(make);
        let mut factory = None::<IClassFactory>;
        make(&FileOpenDialog, &IClassFactory::IID, &mut factory as *mut _ as *mut _).ok()?;
        factory.ok_or_else(windows::core::Error::empty)?.CreateInstance(None)
    }
}

/// Demande un fichier de texte ou un dossier. `Ok(None)` : annulé.
pub fn pick(owner: HWND, what: Pick) -> Result<Option<PathBuf>> {
    unsafe {
        // Déjà fait la fois d'avant : sans conséquence.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        #[cfg(not(feature = "essai"))]
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        #[cfg(feature = "essai")]
        let d = if std::env::var_os("DECLIC_ESSAI_CHOIX").is_some() { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)? } else { windows_dialog()? };
        // Le choix ne s'ajoute pas aux documents récents de Windows.
        let options = d.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_DONTADDTORECENT;
        if what == Pick::Text {
            d.SetTitle(w!("Choisis ton texte"))?;
            d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("Textes (*.txt, *.md)"), pszSpec: w!("*.txt;*.md") }])?;
            d.SetOptions(options | FOS_FILEMUSTEXIST)?;
        } else {
            d.SetTitle(w!("Où exporter tes données ?"))?;
            d.SetOptions(options | FOS_PICKFOLDERS)?;
        }
        match d.Show(owner) {
            Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => return Ok(None),
            shown => shown?,
        }
        let name = d.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = name.to_string();
        CoTaskMemFree(Some(name.0 as *const _));
        Ok(path.ok().map(PathBuf::from))
    }
}

/// Lit le texte sur place et le prépare pour ce clavier.
fn read_text(path: &Path, layout: &Layout) -> std::result::Result<Vec<String>, String> {
    let meta = fs::metadata(path).map_err(|_| "Ce fichier est introuvable. Choisis-en un autre.")?;
    if meta.len() > own::MAX_BYTES {
        return Err("Ce fichier est trop gros : 2 Mo au plus.".into());
    }
    let bytes = fs::read(path).map_err(|_| "Ce fichier ne s’ouvre pas. Il est peut-être utilisé ailleurs.")?;
    let text = own::decode(&bytes).ok_or("Ce fichier n’est pas un texte simple.")?;
    let keyboard = keymap::of_thread(0);
    // Les accents seuls demandent une touche morte puis l'espace. Les signes d'imprimerie (« ’ œ) cachés
    // derrière AltGr sont remplacés par leur forme courante ; `@`, `#` ou `€`, eux, se tapent bien ainsi.
    let can = |c: char| {
        let n = if "^¨`´~".contains(c) || c.is_whitespace() || c.is_control() || c as u32 > 0xFFFF { -1 } else { unsafe { VkKeyScanExW(c as u16, keyboard) } };
        layout.contains_key(&c) || (n != -1 && (c.is_ascii() || c == '€' || n >> 8 & 6 == 0))
    };
    let markdown = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("md"));
    let passages = own::passages(&text, markdown, can);
    if passages.is_empty() { Err("Ce fichier est trop court pour un exercice.".into()) } else { Ok(passages) }
}

fn now() -> u64 {
    unsafe { GetTickCount() as u64 }
}

/// Horloge fine du dessin, en millisecondes : celle des touches n'avance que toutes les 15 ms.
fn instant() -> f64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_secs_f64() * 1000.0
}

/// « Effets d'animation », dans les réglages d'accessibilité de Windows.
fn animations() -> bool {
    let mut on = BOOL(1);
    unsafe {
        let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut _ as *mut _), Default::default());
    }
    on.as_bool()
}

/// Touches de chaque caractère des textes, selon la disposition du clavier.
pub fn layout(keyboard: HKL) -> Layout {
    let scan = |c: char| unsafe {
        let n = VkKeyScanExW(c as u16, keyboard);
        // Avec Ctrl ou Alt (AltGr) : un raccourci de certaines dispositions, pas le geste habituel.
        (n != -1 && n >> 8 & 6 == 0).then_some(n as u8)
    };
    // La touche morte elle-même : `^` seul peut se trouver ailleurs, par exemple sur AltGr + 9.
    let dead_key = |c: char| (1..0x57u32).find_map(|code| unsafe {
        let vk = MapVirtualKeyExW(code, MAPVK_VSC_TO_VK, keyboard);
        [0u8, 0x80].into_iter().find_map(|shift| {
            let mut state = [0u8; 256];
            state[VK_SHIFT.0 as usize] = shift;
            let mut b = [0u16; 4];
            // 4 : ne modifie pas l'état du clavier.
            (vk != 0 && ToUnicodeEx(vk, code, &state, &mut b, 4, keyboard) < 0 && b[0] == c as u16).then_some(vk as u8)
        })
    });
    let mut l: Layout = ('a'..='z').chain('A'..='Z').chain("éèàùç'-,;:!?.âêîôûëïÔ".chars()).filter_map(|c| Some((c, (None, scan(c)?)))).collect();
    for (dead, pairs) in [
        ('^', ["âa", "êe", "îi", "ôo", "ûu", "ÔO"].as_slice()), ('¨', &["ëe", "ïi"]),
        // Claviers canadien, espagnol, allemand, américain international...
        ('`', &["àa", "èe", "ùu"]), ('´', &["ée"]), ('¸', &["çc"]), ('\'', &["ée", "çc"]), ('"', &["ëe", "ïi"]),
    ] {
        for p in pairs {
            let mut c = p.chars();
            if let (Some(whole), Some(base), Some(dead)) = (c.next(), c.next().and_then(scan), dead_key(dead)) {
                l.entry(whole).or_insert((Some(dead), base));
            }
        }
    }
    l
}

impl Screen {
    /// Change la langue des textes.
    pub fn speak(&mut self, lang: Lang) {
        self.save_choices(lang, self.training.text.clone());
        self.set_lang(lang);
    }

    fn save_choices(&mut self, lang: Lang, text: Option<PathBuf>) {
        let mut s = format!("langue = {}\n", if lang == Lang::English { "anglais" } else { "français" });
        if let Some(p) = text {
            s += &format!("texte = {}\n", p.display());
        }
        // La durée habituelle ne s'écrit pas : elle pourra changer pour ceux qui n'ont rien choisi.
        if self.training.plan != Plan::default() {
            s += &format!("durée = {}\n", self.training.plan.short());
        }
        if let Err(e) = fs::write(self.folder.join(FILE), s) {
            self.error = Some(format!("Choix non gardé : {e}"));
        }
    }

    /// Change la durée des exercices.
    pub fn last_for(&mut self, plan: Plan) {
        self.training.plan = plan;
        self.save_choices(self.training.lang, self.training.text.clone());
    }

    /// Réponse de la fenêtre de choix.
    pub fn picked(&mut self, answer: Result<Option<PathBuf>>) {
        match answer {
            Ok(Some(path)) => self.set_text(Some(path)),
            Ok(None) => {}
            Err(e) => {
                #[cfg(feature = "essai")]
                eprintln!("choix du fichier : {e:?}");
                self.training.text_error = Some(format!("La fenêtre de choix ne s’ouvre pas : {}", e.message()));
            }
        }
    }

    /// Choisit son propre texte, ou l'oublie. Un fichier illisible ne remplace pas le précédent.
    pub fn set_text(&mut self, path: Option<PathBuf>) {
        self.training.text_error = None;
        if let Some(Err(e)) = path.as_ref().map(|p| read_text(p, &self.training.layout)) {
            self.training.text_error = Some(e);
            return;
        }
        self.save_choices(self.training.lang, path.clone());
        self.training.text = path;
    }

    /// La disposition du clavier a changé : un exercice en cours s'arrête, sans être gardé.
    pub fn forget_layout(&mut self) {
        let t = &mut self.training;
        t.layout = Layout::new();
        t.reach = Default::default();
        t.data = Default::default();
        t.text_error = None;
        if t.session.take().is_some() || self.page == Page::Result {
            self.page = Page::Train;
        }
    }

    fn set_lang(&mut self, lang: Lang) {
        let t = &mut self.training;
        if t.layout.is_empty() {
            t.layout = layout(keymap::of_thread(0));
        }
        if t.reach.is_empty() || lang != t.lang {
            t.lang = lang;
            t.reach = lang.reach(&t.layout);
        }
    }

    pub fn load_training(&mut self) {
        let (lang, text, plan) = saved(&self.folder);
        self.set_lang(lang);
        self.training.text = text;
        self.training.plan = plan;
        let path = self.folder.join("journal.db");
        while let Some((day, layout, r)) = self.training.unsaved.first() {
            if let Err(e) = store::save_exercise(&path, *layout, *day, r) {
                self.error = Some(e);
                return;
            }
            self.training.unsaved.remove(0);
        }
        match store::training(&path, self.layout, self.today) {
            Ok(t) => self.training.data = t,
            Err(e) => self.error = Some(e),
        }
    }

    /// Lance un exercice tiré des difficultés connues.
    pub fn start(&mut self, drill: Drill) {
        self.load_training();
        let t = &mut self.training;
        let needs = exercise::needs(&t.data.daily, &t.data.drills);
        let mut s = match (drill, &t.text) {
            (Drill::Own, Some(path)) => match read_text(path, &t.layout) {
                Ok(p) => Session::own(&file_name(path), &p, t.layout.clone(), now()),
                Err(e) => {
                    t.text_error = Some(e);
                    return self.go(Page::Train);
                }
            },
            (Drill::Own, None) => return self.go(Page::Train),
            _ => Session::new(drill, t.lang, &needs, t.layout.clone(), now()),
        };
        t.text_error = None;
        // Le bilan garde ses trois minutes : il doit passer toutes les lettres en revue.
        s = s.lasting(if drill == Drill::Review { Plan::default() } else { t.plan });
        #[cfg(feature = "essai")]
        if let Some(ms) = std::env::var("DECLIC_ESSAI_MANCHE").ok().and_then(|v| v.parse().ok()) {
            s.set_round_ms(ms);
        }
        t.calm = None;
        s.past = t.data.drills.clone();
        t.session = Some(s);
        t.slip = false;
        t.glide.take();
        t.line.take();
        t.still = !animations();
        t.no_other = false;
        self.page = Page::Drill;
        self.hover = None;
        self.around = [None; 2];
    }

    /// Fin de l'exercice, au bout du temps ou avec Échap. Trop court, il n'est pas gardé.
    pub fn stop(&mut self) {
        let Some(s) = self.training.session.take() else { return };
        self.hover = None;
        self.training.no_other = false;
        self.today = crate::local_day();
        if s.worth_keeping() {
            let r = s.record();
            self.training.rounds = s.rounds();
            self.training.hard = s.hard();
            #[cfg(feature = "essai")]
            self.training.hard.iter().for_each(|h| eprintln!("difficile {} {h:?}", h.word));
            let before = self.training.data.last.iter().find(|l| l.0 == r.drill.kind(r.lang)).map(|l| l.1);
            self.training.unsaved.push((self.today, self.layout, r.clone()));
            self.training.result = Some((r, before));
            self.page = Page::Result;
        } else {
            self.page = Page::Train;
        }
        self.load_training();
    }

    pub fn next_goal(&mut self) {
        match store::next_goal(&self.folder.join("journal.db"), self.layout, self.today) {
            Ok(changed) => self.training.no_other = !changed,
            Err(e) => self.error = Some(e),
        }
        self.load_training();
    }

    /// Touche enfoncée pendant l'exercice.
    pub fn key_down(&mut self, t: u64, vk: u8) {
        self.training.down = (t, vk);
    }

    /// Touche morte : `^` ou `¨`.
    pub fn dead_key(&mut self) {
        let (t, vk) = self.training.down;
        if let Some(s) = &mut self.training.session {
            s.dead(t, vk);
        }
    }

    pub fn typed(&mut self, c: char) {
        let t = self.training.down.0;
        let Some(s) = &mut self.training.session else { return };
        let (at, paused) = (s.at(), s.resting());
        #[cfg(feature = "essai")]
        if !paused && s.text.get(at) != Some(&c) {
            eprintln!("{at} : attendu {:?}, reçu {c:?}, Maj {}, Verr {}", s.text.get(at), unsafe { GetKeyState(16) } < 0, unsafe { GetKeyState(20) } & 1);
        }
        match c {
            '\u{8}' => s.backspace(t),
            // Entre deux manches, Entrée lance la suivante.
            '\r' if s.resting() => { s.resume(t); }
            c if c.is_control() => return,
            c => s.char(t, c),
        }
        self.training.slip = c != '\u{8}' && !paused && s.at() == at;
        if s.done() {
            self.stop();
            self.training.calm = Some(Calm::new(t));
        } else if self.training.session.as_ref().is_some_and(|s| s.resting()) {
            self.training.settle();
        }
    }

    #[cfg(feature = "essai")]
    pub fn remaining(&self) -> String {
        self.training.session.as_ref().map_or(String::new(), |s| format!("{}|{}", if s.resting() { -2 } else { s.at() as i64 }, s.text[s.at()..].iter().take(40).collect::<String>()))
    }

    /// Fait avancer le compte à rebours ; indique s'il faut redessiner.
    pub fn tick(&mut self) -> bool {
        let Some(s) = &mut self.training.session else { return false };
        s.tick(now());
        let resting = s.resting();
        let left = s.left(now()).div_ceil(1000) + if resting { 10_000 } else { 0 };
        if s.done() {
            self.stop();
            self.training.calm = Some(Calm::new(now()));
            return true;
        }
        if resting {
            self.training.settle();
        }
        std::mem::replace(&mut self.training.shown, left) != left
    }
}

fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    if name.chars().count() > 44 { name.chars().take(43).chain(['…']).collect() } else { name.into() }
}

pub fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

fn name(t: &Target, labels: &HashMap<u8, String>) -> String {
    t.name(|vk| labels.get(&vk).cloned().unwrap_or("?".into()))
}

impl Pen<'_> {
    /// Texte sur plusieurs lignes ; renvoie sa hauteur.
    #[allow(clippy::too_many_arguments)]
    pub fn flow(&mut self, s: &str, x: f32, y: f32, w: f32, size: f32, bold: bool, c: u32) -> Result<f32> {
        self.text(s, x, y, w, size, bold, Left, c)?;
        let f = self.ui.format(size, bold, Left)?;
        let s: Vec<u16> = s.encode_utf16().collect();
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe { self.ui.write.CreateTextLayout(&s, &f, w, 1000.0)?.GetMetrics(&mut m)? };
        Ok(m.height)
    }

    /// Grande touche d'action.
    pub fn action(&mut self, s: &str, r: D2D_RECT_F, main: bool, lit: bool) -> Result<()> {
        self.boxed(D2D_RECT_F { top: r.top + 4.0, bottom: r.bottom + 4.0, ..r }, 8.0, if lit && !main { INK } else { EDGE });
        self.boxed(r, 8.0, if !main { LEVELS[0].0 } else if lit { SOFT } else { INK });
        self.cap(s, r, 18.0, true, if main { LEVELS[0].0 } else { INK })
    }

    /// Une ligne du texte à taper, avec ce qui est juste, faux et à venir.
    fn typed(&mut self, t: &Training, s: &Session, (from, to): (usize, usize), x: f32, y: f32, size: f32) -> Result<()> {
        let text: Vec<u16> = s.text[from..to].iter().map(|c| *c as u16).collect();
        let f = self.ui.format(size, true, Left)?;
        unsafe {
            let layout = self.ui.write.CreateTextLayout(&text, &f, 1230.0, 200.0)?;
            layout.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            let place = |i: usize| -> Result<(f32, DWRITE_HIT_TEST_METRICS)> {
                let (mut px, mut py, mut m) = (0.0, 0.0, DWRITE_HIT_TEST_METRICS::default());
                layout.HitTestTextPosition(i as u32, false, &mut px, &mut py, &mut m)?;
                Ok((x + px, m))
            };
            let typed = s.at().clamp(from, to) - from;
            for (color, wrong) in [(INK, false), (RED, true)] {
                let brush = self.t.CreateSolidColorBrush(&super::color(color), None)?;
                for i in (0..typed).filter(|i| (s.marks[from + i] == Mark::Wrong) == wrong) {
                    layout.SetDrawingEffect(&brush.cast::<windows::core::IUnknown>()?, DWRITE_TEXT_RANGE { startPosition: i as u32, length: 1 })?;
                    // Une faute sur un espace serait invisible.
                    if wrong && s.text[from + i] == ' ' {
                        let (px, m) = place(i)?;
                        self.boxed(rect(px + 1.0, y + size * 1.18, m.width - 2.0, 4.0), 2.0, RED);
                    }
                }
            }
            self.brush.SetColor(&super::color(NEXT));
            self.t.DrawTextLayout(D2D_POINT_2F { x, y }, &layout, &self.brush, Default::default());
            if (from..to).contains(&s.at()) {
                let (px, m) = place(typed)?;
                t.line.set(Some(((from, to), [x, y, size])));
                let to = [px, y + size * 1.18, m.width.max(size * 0.25)];
                let mut glide = t.glide.get();
                let [x, y, w] = if t.still { to } else { glide.toward(to, instant()) };
                t.glide.set(glide);
                self.boxed(rect(x, y, w, 4.0), 2.0, INK);
            }
        }
        Ok(())
    }
}

impl Training {
    /// Pause entre deux manches : plus de barre à faire glisser.
    fn settle(&mut self) {
        self.glide.take();
        self.line.take();
        self.slip = false;
    }

    pub fn advice(&self) -> Drill {
        advised(&self.data)
    }

    /// Dernier exercice terminé.
    pub fn finished(&self) -> Option<Drill> {
        self.result.as_ref().map(|r| r.0.drill)
    }

    pub fn has_text(&self) -> bool {
        self.text.is_some()
    }

    /// Bouton qui lance l'exercice conseillé.
    pub fn invite(&self) -> String {
        format!("S’entraîner {}", self.plan.label())
    }

    /// La barre bouge encore : il faut la redessiner.
    pub fn gliding(&self) -> bool {
        self.session.is_some() && self.glide.get().moving(instant())
    }

    /// L'objectif demande une touche absente des textes choisis.
    pub fn away(&self) -> bool {
        self.lang == Lang::English && self.data.goal.as_ref().is_some_and(|g| !self.reach.contains(&g.spot))
    }
}

fn clock(ms: u64) -> String {
    let s = ms.div_ceil(1000);
    format!("{}:{:02}", s / 60, s % 60)
}

/// L'exercice en cours.
pub fn draw_session(p: &mut Pen, t: &Training, labels: &HashMap<u8, String>) -> Result<()> {
    let Some(s) = &t.session else { return Ok(()) };
    let left = s.left(now());
    if s.resting() {
        return draw_pause(p, s);
    }
    let r = s.record();
    // Chaque manche repart de zéro ; l'objectif, lui, se mesure sur tout l'exercice.
    let round = if s.started() { s.rounds().last().copied().unwrap_or_default() } else { Round::default() };
    let speed = if round.ms >= 2000 { round.speed().to_string() } else { "–".into() };
    if matches!(s.drill, Drill::Quotes | Drill::Own) {
        return draw_quote(p, t, s, left, &speed);
    }
    p.text(&titled(s), 51.0, 36.0, 500.0, 17.0, false, Left, SOFT)?;
    let hint = if s.started() { "Échap pour arrêter" } else { "Le temps part à ta première touche. Échap pour arrêter" };
    p.text(&format!("{hint}  ·  {}", clock(left)), 629.0, 36.0, 600.0, 17.0, false, Right, SOFT)?;
    progress(p, s, s.round_ms().saturating_sub(left));
    let wants_space = s.expected() == Some((None, 0x20));
    if s.drill == Drill::Words {
        draw_word(p, s, t.slip, wants_space)?;
    } else {
        let lines = s.lines(0, s.text.len(), LINE);
        let i = lines.iter().position(|l| s.at() < l.1).unwrap_or(0);
        for (k, l) in lines[i..].iter().take(2).enumerate() {
            p.typed(t, s, *l, 51.0, 104.0 + k as f32 * 66.0, 44.0)?;
        }
        let (dead, vk) = s.expected().unwrap_or((None, 0));
        for (key, r) in board(208.0, 262.0) {
            let next = key == vk || Some(key) == dead;
            if next {
                p.boxed(D2D_RECT_F { top: r.top + 4.0, bottom: r.bottom + 4.0, ..r }, 7.0, EDGE);
            }
            p.boxed(r, 7.0, if next { INK } else { BLANK });
            p.cap(labels.get(&key).map_or("", |l| l), r, if next { 22.0 } else { 17.0 }, next, if next { LEVELS[0].0 } else { BLANK_INK })?;
        }
        space(p, rect(420.0, 550.0, 400.0, 38.0), wants_space)?;
    }
    let mut x = 208.0;
    let mut stats = vec![(speed, "mots/min".to_string(), 172.0), (format!("{}\u{a0}%", round.accuracy()), "de touches justes".into(), 220.0)];
    // L'objectif en cours, dès qu'il est assez tapé pour vouloir dire quelque chose.
    if let Some(g) = &t.data.goal {
        if let Some(v) = r.spots.get(&g.spot).filter(|v| v.count >= 3) {
            let on = if g.spot.second == 0 { "sur" } else { "de" };
            stats.push((format!("{}\u{a0}ms", v.mean()), format!("{on} {}, objectif {}\u{a0}ms", name(&g.spot, labels), g.target), 400.0));
        }
    }
    for (value, what, w) in &stats {
        p.text(value, x, 640.0, *w, 34.0, true, Left, INK)?;
        p.text(what, x, 684.0, *w, 16.0, false, Left, SOFT)?;
        x += w;
    }
    Ok(())
}

/// Nom de l'exercice, et manche en cours s'il y en a plusieurs.
fn titled(s: &Session) -> String {
    match s.round() {
        (_, 1) => s.drill.name().into(),
        (n, all) => format!("{}  ·  Manche {n} sur {all}", s.drill.name()),
    }
}

/// Temps passé : un trait par manche.
fn progress(p: &mut Pen, s: &Session, spent: u64) {
    let (now, all) = s.round();
    let w = (1178.0 - 8.0 * (all - 1) as f32) / all as f32;
    for i in 1..=all {
        let x = 51.0 + (i - 1) as f32 * (w + 8.0);
        p.boxed(rect(x, 66.0, w, 5.0), 2.5, BLANK);
        let part = if i < now { 1.0 } else if i == now { spent as f32 / s.round_ms() as f32 } else { continue };
        if part > 0.0 || i == 1 {
            p.boxed(rect(x, 66.0, (w * part).clamp(5.0, w), 5.0), 2.5, INK);
        }
    }
}

/// Une touche par manche, sa vitesse dessus ; la meilleure est foncée, celles à venir sont éteintes.
fn draw_rounds(p: &mut Pen, rounds: &[Round], all: usize, (x, y, w, h): (f32, f32, f32, f32), size: f32) -> Result<()> {
    let best = rounds.iter().map(Round::speed).max();
    for i in 0..all {
        let r = rect(x + i as f32 * (w + 12.0), y, w, h);
        match rounds.get(i) {
            Some(d) => {
                let (bg, fg) = if rounds.len() > 1 && Some(d.speed()) == best { (INK, LEVELS[0].0) } else { LEVELS[0] };
                p.boxed(D2D_RECT_F { top: r.top + 4.0, bottom: r.bottom + 4.0, ..r }, 8.0, EDGE);
                p.boxed(r, 8.0, bg);
                p.cap(&d.speed().to_string(), r, size, true, fg)?;
            }
            None => {
                p.boxed(r, 8.0, BLANK);
                p.cap(&(i + 1).to_string(), r, size, false, BLANK_INK)?;
            }
        }
    }
    Ok(())
}

/// Entre deux manches : le résultat tout de suite, et la suite quand on veut.
fn draw_pause(p: &mut Pen, s: &Session) -> Result<()> {
    let rounds = s.rounds();
    let (next, all) = s.round();
    let Some(last) = rounds.last() else { return Ok(()) };
    p.text(s.drill.name(), 51.0, 36.0, 500.0, 17.0, false, Left, SOFT)?;
    p.text("Échap pour arrêter là", 629.0, 36.0, 600.0, 17.0, false, Right, SOFT)?;
    progress(p, s, 0);
    let before = rounds.len().checked_sub(2).map(|i| last.speed() as i64 - rounds[i].speed() as i64);
    let title = match before {
        Some(d) if d > 0 => format!("{} mots/min, {d} de plus.", last.speed()),
        Some(d) if d < 0 => format!("{} mots/min, {} de moins.", last.speed(), -d),
        Some(_) => format!("{} mots/min, comme avant.", last.speed()),
        None => format!("{} mots/min pour commencer.", last.speed()),
    };
    p.text(&title, 51.0, 104.0, 1100.0, 42.0, true, Left, INK)?;
    let more = match all + 1 - next { 1 => "Plus qu’une manche.".into(), n => format!("Encore {n} manches.") };
    p.text(&format!("{}\u{a0}% de touches justes. {more}", last.accuracy()), 51.0, 166.0, 1100.0, 19.0, false, Left, SOFT)?;
    draw_rounds(p, &rounds, all as usize, (51.0, 236.0, 118.0, 118.0), 50.0)?;
    p.text("Mots/min de chaque manche.", 51.0, 376.0, 1100.0, 15.0, false, Left, SOFT)?;
    p.rule(51.0, 470.0, 1178.0);
    p.text("La suite, quand tu veux", 51.0, 488.0, 600.0, 21.0, true, Left, INK)?;
    if let Some(l) = s.lines(s.at(), s.quote().map_or(s.text.len(), |q| q.to), LINE).first() {
        p.text(&s.text[l.0..l.1].iter().collect::<String>(), 51.0, 536.0, 1178.0, 42.0, true, Left, NEXT)?;
    }
    p.text("Tape directement ce texte, ou appuie sur Espace. Le temps part à ta première lettre.", 51.0, 616.0, 1100.0, 17.0, false, Left, SOFT)?;
    Ok(())
}

/// Redessine la ligne à taper et sa barre, sans toucher au reste.
pub fn draw_line(p: &mut Pen, t: &Training) -> Result<()> {
    let (Some(s), Some((line, [x, y, size]))) = (&t.session, t.line.get()) else { return Ok(()) };
    if !(line.0..line.1).contains(&s.at()) {
        return Ok(());
    }
    unsafe {
        p.t.PushAxisAlignedClip(&rect(x - 10.0, y, 1240.0, size * 1.45), D2D1_ANTIALIAS_MODE_ALIASED);
        p.t.Clear(Some(&super::color(super::GROUND)));
        let drawn = p.typed(t, s, line, x, y, size);
        p.t.PopAxisAlignedClip();
        drawn
    }
}

fn space(p: &mut Pen, r: D2D_RECT_F, next: bool) -> Result<()> {
    if next {
        p.boxed(D2D_RECT_F { top: r.top + 4.0, bottom: r.bottom + 4.0, ..r }, 7.0, EDGE);
    }
    p.boxed(r, 7.0, if next { INK } else { BLANK });
    p.cap("espace", r, 16.0, next, if next { LEVELS[0].0 } else { BLANK_INK })
}

/// Un mot à la fois, une grande touche par lettre.
fn draw_word(p: &mut Pen, s: &Session, slip: bool, wants_space: bool) -> Result<()> {
    let (from, to) = s.word(s.at());
    let around = |r: std::ops::Range<usize>| s.text[r].iter().collect::<String>();
    let mut start = from.saturating_sub(1);
    for _ in 0..2 {
        start = s.word(start.saturating_sub(1)).0;
    }
    p.text(&around(start..from.saturating_sub(1)).replace(' ', "    "), 51.0, 150.0, 1178.0, 24.0, true, Center, EDGE)?;
    let mut end = to;
    for _ in 0..3 {
        end = s.word((end + 1).min(s.text.len())).1;
    }
    p.text(&around((to + 1).min(end)..end).replace(' ', "    "), 51.0, 480.0, 1178.0, 24.0, true, Center, NEXT)?;
    let n = (to - from) as f32;
    let w = ((1178.0 - 12.0 * (n - 1.0)) / n).min(118.0);
    let x0 = 640.0 - (n * (w + 12.0) - 12.0) / 2.0;
    for i in from..to {
        let r = rect(x0 + (i - from) as f32 * (w + 12.0), 226.0, w, 118.0);
        let c = s.text[i].to_string();
        let low = D2D_RECT_F { top: r.top + 6.0, bottom: r.bottom + 6.0, ..r };
        if i < s.at() {
            // Enfoncée ; orange si elle a été ratée une première fois.
            let (bg, fg) = LEVELS[if s.missed[i] { 2 } else { 0 }];
            p.boxed(low, 10.0, bg);
            p.cap(&c, low, 50.0, true, fg)?;
        } else if i == s.at() {
            p.boxed(D2D_RECT_F { top: r.top + 8.0, bottom: r.bottom + 8.0, ..r }, 10.0, EDGE);
            p.boxed(r, 10.0, if slip { RED } else { INK });
            p.cap(&c, r, 50.0, true, LEVELS[0].0)?;
        } else {
            p.boxed(r, 10.0, BLANK);
            p.cap(&c, r, 50.0, false, BLANK_INK)?;
        }
    }
    space(p, rect(440.0, 388.0, 400.0, 44.0), wants_space)
}

/// Le texte seul, pour écrire librement.
fn draw_quote(p: &mut Pen, t: &Training, s: &Session, left: u64, speed: &str) -> Result<()> {
    p.text(&clock(left), 51.0, 36.0, 200.0, 42.0, true, Left, INK)?;
    if let (n, all @ 2..) = s.round() {
        p.text(&format!("Manche {n} sur {all}"), 51.0, 88.0, 300.0, 17.0, false, Left, SOFT)?;
    }
    p.text(&format!("{speed} mots/min"), 929.0, 46.0, 300.0, 21.0, true, Right, INK)?;
    if let Some(Quote { author, from, to }) = s.quote() {
        // Un passage en capitales est bien plus large.
        let capitals = s.text[*from..*to].iter().filter(|c| c.is_uppercase()).count();
        let lines = s.lines(*from, *to, if capitals * 3 > to - from { 30 } else { LINE });
        let top = 370.0 - lines.len() as f32 * 32.0;
        for (i, l) in lines.iter().enumerate() {
            p.typed(t, s, *l, 140.0, top + i as f32 * 64.0, 42.0)?;
        }
        // Entre deux citations, l'espace fait passer à la suivante.
        let end = match s.drill { _ if s.at() < *to => "", Drill::Own => "  ·  Espace pour la suite", _ => "  ·  Espace pour la suivante" };
        p.text(&format!("{author}{end}"), 140.0, top + lines.len() as f32 * 64.0 + 20.0, 1000.0, 17.0, false, Left, SOFT)?;
    }
    p.text(if s.started() { "Échap pour arrêter" } else { "Le temps part à ta première touche et s’arrête quand tu t’arrêtes. Échap pour arrêter." }, 51.0, 728.0, 1178.0, 15.0, false, Center, SOFT)?;
    Ok(())
}

/// Exercice conseillé selon l'objectif.
fn advised(d: &store::Training) -> Drill {
    match &d.goal {
        Some(g) if g.spot.second != 0 => Drill::Links,
        Some(_) => Drill::Words,
        None if exercise::known(&d.daily, true) || exercise::known(&d.drills, false) => Drill::Quotes,
        None => Drill::Review,
    }
}

/// Choix de l'exercice.
pub fn draw_choice(p: &mut Pen, t: &Training, hover: Option<Spot>, spots: &mut Vec<(D2D_RECT_F, Spot)>, labels: &HashMap<u8, String>) -> Result<()> {
    let best = advised(&t.data);
    let needs = exercise::needs(&t.data.daily, &t.data.drills);
    let title = match best {
        Drill::Review => "Commence par un bilan : trois fois une minute.".into(),
        _ => format!("{}, à ta façon.", t.plan.words()),
    };
    p.text(&title, 51.0, 62.0, 1100.0, 42.0, true, Left, INK)?;
    p.text("Langue des textes", 51.0, 145.0, 170.0, 17.0, false, Left, SOFT)?;
    for (x, lang, label) in [(211.0, Lang::French, "Français"), (311.0, Lang::English, "Anglais")] {
        let r = rect(x, 142.0, 90.0, 28.0);
        p.button(label, r, t.lang == lang, hover == Some(Spot::Speak(lang)), true)?;
        spots.push((r, Spot::Speak(lang)));
    }
    // Seulement ce que les textes de cette langue peuvent travailler : pas de « é » en anglais.
    let mut needs = needs;
    needs.retain(|s, _| t.reach.contains(s));
    let list = |pair| exercise::worst(&needs, pair, 3).iter().map(|s| name(s, labels)).collect::<Vec<_>>();
    for (i, (drill, what, aim, none)) in [
        (Drill::Words, "Un mot à la fois, choisi pour tes touches lentes. Un mot raté ou hésitant revient un peu plus loin.", list(false), "Des mots variés, tant que tes touches lentes ne sont pas connues."),
        (Drill::Links, "Des suites de mots qui répètent tes enchaînements lents, y compris d’un mot au suivant. Le clavier te guide.", list(true), "Des mots variés, pour repérer tes enchaînements lents."),
        (Drill::Quotes, "Tu recopies de grands auteurs, sans aide et à ton rythme. Tu peux corriger tes fautes.", vec![], "Pour mettre tes progrès à l’épreuve."),
    ].into_iter().enumerate() {
        let x = 51.0 + i as f32 * 404.0;
        p.rule(x, 210.0, 370.0);
        p.text(drill.name(), x, 226.0, 370.0, 24.0, true, Left, INK)?;
        super::keyboard::cap(p, &(i + 1).to_string(), x + 342.0, 226.0)?;
        p.text(what, x, 266.0, 350.0, 17.0, false, Left, SOFT)?;
        let aim = if aim.is_empty() { none.into() } else { capital(&aim.join(", ")) };
        p.text(&aim, x, 366.0, 350.0, 17.0, true, Left, INK)?;
        if let Some(l) = t.data.last.iter().find(|l| l.0 == drill.kind(t.lang)) {
            p.text(&format!("La dernière fois : {} mots/min, {}\u{a0}% justes.", l.1, l.2), x, 424.0, 350.0, 15.0, false, Left, SOFT)?;
        }
        start_button(p, "Commencer", rect(x, 458.0, 200.0, 46.0), drill, drill == best, hover, spots)?;
    }
    p.rule(51.0, 566.0, 569.0);
    p.text("Bilan", 51.0, 582.0, 300.0, 24.0, true, Left, INK)?;
    super::keyboard::cap(p, "4", 592.0, 582.0)?;
    super::keyboard::cap(p, "5", 1201.0, 582.0)?;
    p.text("Toutes les lettres, pour mettre à jour ton prochain objectif.", 51.0, 616.0, 560.0, 17.0, false, Left, SOFT)?;
    start_button(p, "Faire le bilan", rect(51.0, 676.0, 200.0, 46.0), Drill::Review, best == Drill::Review, hover, spots)?;
    let x = 660.0;
    p.rule(x, 566.0, 569.0);
    p.text(Drill::Own.name(), x, 582.0, 300.0, 24.0, true, Left, INK)?;
    let last = t.data.last.iter().find(|l| l.0 == Drill::Own.kind(Lang::French)).map(|l| format!("La dernière fois : {} mots/min, {}\u{a0}% justes.", l.1, l.2));
    let mut left = x;
    if let Some(path) = &t.text {
        p.text(&file_name(path), x, 616.0, 569.0, 17.0, true, Left, INK)?;
        start_button(p, "Commencer", rect(x, 676.0, 200.0, 46.0), Drill::Own, false, hover, spots)?;
        left += 216.0;
    }
    match (&t.text_error, &t.text) {
        (Some(e), text) => p.text(e, x, if text.is_some() { 642.0 } else { 616.0 }, 569.0, 15.0, false, Left, RED)?,
        (_, Some(_)) => p.text(&last.unwrap_or("Déclic retient où est ce fichier, jamais ce qu’il contient.".into()), x, 642.0, 569.0, 15.0, false, Left, SOFT)?,
        _ => p.text("Un fichier .txt ou .md à recopier. Déclic n’en garde pas le contenu.", x, 616.0, 560.0, 17.0, false, Left, SOFT)?,
    };
    let more: &[(&str, f32, Spot)] = if t.text.is_some() { &[("Changer", 120.0, Spot::PickText), ("Oublier", 120.0, Spot::DropText)] } else { &[("Choisir un fichier", 200.0, Spot::PickText)] };
    for (label, w, spot) in more {
        let r = rect(left, 676.0, *w, 46.0);
        p.action(label, r, false, hover == Some(*spot))?;
        spots.push((r, *spot));
        left += w + 16.0;
    }
    p.text("Tes exercices sont gardés à part : ils ne changent ni ta vitesse du jour, ni ton historique.", 51.0, 746.0, 1100.0, 15.0, false, Left, SOFT)?;
    Ok(())
}

fn start_button(p: &mut Pen, s: &str, r: D2D_RECT_F, drill: Drill, main: bool, hover: Option<Spot>, spots: &mut Vec<(D2D_RECT_F, Spot)>) -> Result<()> {
    p.action(s, r, main, hover == Some(Spot::Start(drill)))?;
    spots.push((r, Spot::Start(drill)));
    Ok(())
}

/// Les mots qui ont résisté, et où.
fn draw_hard(p: &mut Pen, hard: &[Hard]) -> Result<()> {
    p.text("Les mots qui t’ont résisté", 51.0, 193.0, 370.0, 21.0, true, Left, INK)?;
    if hard.is_empty() {
        p.rule(51.0, 231.0, 370.0);
        p.flow("Aucun mot ne t’a freiné plus d’une fois.", 51.0, 243.0, 370.0, 17.0, false, SOFT)?;
    }
    for (i, h) in hard.iter().take(5).enumerate() {
        let y = 231.0 + i as f32 * 70.0;
        p.rule(51.0, y, 370.0);
        p.text(&capital(&h.word), 51.0, y + 10.0, 220.0, 19.0, true, Left, INK)?;
        if h.slower > 0 {
            p.text(&format!("{}\u{a0}% plus lent", h.slower), 241.0, y + 12.0, 180.0, 17.0, false, Right, SOFT)?;
        }
        let place = h.after.map(|n| format!("bloque après «\u{a0}{}\u{a0}»", h.word.chars().take(n).collect::<String>()));
        let missed = (h.missed > 0).then(|| format!("raté {} fois sur {}", h.missed, h.seen));
        let detail: Vec<String> = place.into_iter().chain(missed).collect();
        let detail = if detail.is_empty() { "sur tout le mot".into() } else { detail.join(", ") };
        p.text(&capital(&detail), 51.0, y + 38.0, 370.0, 15.0, false, Left, SOFT)?;
    }
    Ok(())
}

/// Résultat de l'exercice.
pub fn draw_result(p: &mut Pen, t: &Training, hover: Option<Spot>, spots: &mut Vec<(D2D_RECT_F, Spot)>, labels: &HashMap<u8, String>) -> Result<()> {
    let Some((r, before)) = &t.result else { return Ok(()) };
    let speed = r.speed();
    p.text(&format!("{speed}\u{a0}mots/min, et {}\u{a0}% de\u{a0}touches justes.", r.accuracy()), 51.0, 62.0, 1100.0, 42.0, true, Left, INK)?;
    let compared = match before.map(|b| speed as i64 - b as i64) {
        Some(d) if d > 0 => format!("{d} mots/min de plus que la dernière fois."),
        Some(d) if d < 0 => format!("{} mots/min de moins que la dernière fois.", -d),
        Some(_) => "La même vitesse que la dernière fois.".into(),
        None => "C’est ton premier exercice de ce type : il servira de repère.".into(),
    };
    p.text(&compared, 51.0, 122.0, 1100.0, 19.0, false, Left, SOFT)?;

    draw_hard(p, &t.hard)?;
    p.text("Tes touches lentes", 455.0, 193.0, 370.0, 21.0, true, Left, INK)?;
    let needs = exercise::needs(&Tallies::new(), &r.spots);
    let mut rows = exercise::worst(&needs, false, 4);
    rows.extend(exercise::worst(&needs, true, 4));
    if rows.is_empty() {
        p.rule(455.0, 231.0, 370.0);
        p.text("Rien de net sur cet exercice.", 455.0, 243.0, 370.0, 17.0, false, Left, SOFT)?;
    }
    for (i, s) in rows.iter().enumerate() {
        let y = 231.0 + i as f32 * 44.0;
        let v = r.spots.get(s).copied().unwrap_or_default();
        p.rule(455.0, y, 370.0);
        p.text(&capital(&name(s, labels)), 455.0, y + 10.0, 200.0, 17.0, true, Left, INK)?;
        let faults = match v.errors { 0 => String::new(), 1 => ", 1 faute".into(), n => format!(", {n} fautes") };
        p.text(&format!("{}\u{a0}ms{faults}", v.mean()), 645.0, y + 10.0, 180.0, 17.0, false, Right, SOFT)?;
    }
    draw_goal(p, t, 859.0, hover, spots, labels)?;
    // Une manche à peine commencée ne se compare pas aux autres.
    let rounds: Vec<Round> = t.rounds.iter().copied().filter(|r| r.ms >= 15_000 || crate::ESSAI).collect();
    if rounds.len() > 1 {
        p.text("Tes manches", 859.0, 556.0, 370.0, 21.0, true, Left, INK)?;
        p.rule(859.0, 594.0, 370.0);
        draw_rounds(p, &rounds, rounds.len(), (859.0, 612.0, 64.0, 52.0), 24.0)?;
        p.text("Mots/min. La plus rapide est foncée.", 859.0, 684.0, 370.0, 15.0, false, Left, SOFT)?;
    }
    start_button(p, "Recommencer", rect(51.0, 640.0, 200.0, 46.0), r.drill, false, hover, spots)?;
    let r = rect(267.0, 640.0, 200.0, 46.0);
    p.action("Autre exercice", r, false, hover == Some(Spot::Go(Page::Train)))?;
    spots.push((r, Spot::Go(Page::Train)));
    p.text("Entrée pour recommencer.", 51.0, 702.0, 400.0, 15.0, false, Left, SOFT)?;
    Ok(())
}

/// L'objectif, dans la colonne de droite.
pub fn draw_goal(p: &mut Pen, t: &Training, x: f32, hover: Option<Spot>, spots: &mut Vec<(D2D_RECT_F, Spot)>, labels: &HashMap<u8, String>) -> Result<()> {
    let w = 1229.0 - x;
    let d = &t.data;
    p.text("Ton objectif", x, 193.0, w, 21.0, true, Left, INK)?;
    p.rule(x, 231.0, w);
    let button = rect(x, 452.0, w, 46.0);
    let Some(g) = &d.goal else {
        let (text, name) = if advised(d) == Drill::Review {
            ("Un bilan de trois fois une minute passe toutes les lettres en revue, puis choisit ton premier objectif.", "Faire le bilan".to_string())
        } else {
            ("Aucune touche ne te freine nettement. Garde le rythme avec des citations.", t.invite())
        };
        p.text(text, x, 243.0, w, 17.0, false, Left, SOFT)?;
        return start_button(p, &name, button, advised(d), true, hover, spots);
    };
    let mut y = 243.0;
    y += 6.0 + p.flow(&format!("{} sous {}\u{a0}ms", capital(&name(&g.spot, labels)), g.target), x, y, w, 22.0, true, INK)?;
    let current = if g.daily { &d.everyday } else { &d.at_drill };
    let place = if g.daily { "dans ta frappe de tous les jours" } else { "à l’exercice" };
    let line = if current.count > 0 {
        format!("{}\u{a0}ms au départ, {}\u{a0}ms maintenant {place}.", g.start, current.mean())
    } else if g.daily {
        format!("{}\u{a0}ms au départ, {place}. Le progrès se mesure à partir de demain.", g.start)
    } else {
        format!("{}\u{a0}ms au départ, {place}.", g.start)
    };
    y += 10.0 + p.flow(&line, x, y, w, 15.0, false, SOFT)?;
    let done = if d.reached { 1.0 } else if current.count == 0 { 0.0 } else {
        (g.start as f32 - current.mean() as f32) / (g.start - g.target).max(1) as f32
    }.clamp(0.0, 1.0);
    p.boxed(rect(x, y, w, 8.0), 4.0, BLANK);
    if done > 0.0 {
        p.boxed(rect(x, y, (w * done).max(8.0), 8.0), 4.0, if d.reached { INK } else { BAR });
    }
    y += 18.0;
    // Le vrai juge : la frappe de tous les jours, quand elle a assez de détail.
    let enough = |t: &exercise::Tally| t.count >= declic::day::MIN_KEY_COUNT;
    let proof = match (g.daily, enough(&d.everyday), enough(&d.everyday_before)) {
        (true, ..) => String::new(),
        (_, true, true) => format!("Dans ta frappe de tous les jours : {}\u{a0}ms avant, {}\u{a0}ms maintenant.", d.everyday_before.mean(), d.everyday.mean()),
        (_, true, false) => format!("Dans ta frappe de tous les jours : {}\u{a0}ms.", d.everyday.mean()),
        _ => "Pas encore assez de détail dans ta frappe de tous les jours pour le confirmer.".into(),
    };
    let away = t.away() && !d.reached;
    let note = if away { "Les textes en anglais ne travaillent pas cet objectif : passe en français, ou change-le.".into() } else if t.no_other { "Aucune autre touche ne te freine nettement pour l’instant.".into() } else if d.reached { format!("Objectif atteint ! {proof}") } else { proof };
    p.text(&note, x, y, w, 15.0, d.reached, Left, if d.reached { INK } else { SOFT })?;
    // « Changer » en petit, en haut ; la grande touche sert à avancer.
    if d.reached {
        p.action("Objectif suivant", button, true, hover == Some(Spot::NextGoal))?;
        spots.push((button, Spot::NextGoal));
    } else {
        let r = rect(1229.0 - 78.0, 193.0, 78.0, 26.0);
        p.button("Changer", r, false, hover == Some(Spot::NextGoal), true)?;
        spots.push((r, Spot::NextGoal));
        start_button(p, &t.invite(), button, advised(d), true, hover, spots)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::w;

    /// Lit une vraie disposition de Windows, puis la retire si elle n'était pas déjà là.
    fn read(name: windows::core::PCWSTR) -> Layout {
        unsafe {
            let mut list = [HKL::default(); 64];
            let n = GetKeyboardLayoutList(Some(&mut list)) as usize;
            let k = LoadKeyboardLayoutW(name, KLF_NOTELLSHELL).unwrap();
            let l = layout(k);
            if !list[..n].contains(&k) {
                let _ = UnloadKeyboardLayout(k);
            }
            l
        }
    }

    #[test]
    fn accents_selon_la_disposition() {
        let (e, a, c) = (b'E', b'A', b'C');
        let french = read(w!("0000040c"));
        assert_eq!((french[&'é'], french[&'ê']), ((None, 0x32), (Some(0xDD), e)));
        // Américain simple : aucun accent, et `^` n'y est pas une touche morte.
        let us = read(w!("00000409"));
        assert!("éèàùçâêîôûëïÔ".chars().all(|c| !us.contains_key(&c)) && us.contains_key(&'w') && us.contains_key(&'\''));
        let international = read(w!("00020409"));
        assert_eq!((international[&'à'], international[&'ç']), ((Some(0xC0), a), (Some(0xDE), c)));
        let canadian = read(w!("00001009"));
        assert!(canadian[&'é'].0.is_none() && canadian[&'è'].0.is_some() && canadian[&'ç'].0.is_some());
        for l in [&french, &international, &canadian, &read(w!("0000080c")), &read(w!("0000100c"))] {
            assert!("éèàùçâêîôûëïÔ".chars().all(|c| l.contains_key(&c)));
        }
    }
}
