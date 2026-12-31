//! Déclic : mesure la frappe en arrière-plan, uniquement dans les applications autorisées.
//! Hors de celles-ci, le clavier n'est pas écouté du tout.
#![cfg_attr(not(feature = "essai"), windows_subsystem = "windows")]

mod card;
mod field;
mod hotkey;
mod screen;
mod system;
mod widget;

use std::{
    cell::RefCell, ffi::c_void, fs, mem::size_of, path::{Path, PathBuf},
    sync::mpsc::{Sender, channel}, time::{Instant, SystemTime, UNIX_EPOCH},
};
use windows::{
    Win32::{
        Foundation::*,
        System::{LibraryLoader::GetModuleHandleW, SystemInformation::GetLocalTime, Threading::*},
        UI::{Accessibility::*, Input::{KeyboardAndMouse::*, *}, Shell::*, WindowsAndMessaging::*},
    },
    core::{HSTRING, PCWSTR, PWSTR, w},
};
use widget::Face;
use declic::{
    capture::{Gate, Key, Outcome, classify},
    day::{app_name, day_number},
    live::Live,
    policy::{self, Approved, Mode},
    propose::{self, Offers, Tally},
    stats::{Totals, wpm},
    keymap, store,
    words::{Book, Watch},
};

const SCREEN_ARG: &str = "--ecran";
/// Menu Démarrer : lance la mesure si besoin, et montre l'écran.
const OPEN_ARG: &str = "--ouvrir";
const ESSAI: bool = cfg!(feature = "essai");
const MSG_TRAY: u32 = WM_APP + 1;
const MSG_FIELD: u32 = WM_APP + 2;
/// L'écran demande les derniers chiffres.
const MSG_FLUSH: u32 = WM_APP + 3;
/// L'écran a changé les listes d'applications ou l'option des mots. Paramètre 1 : oublier les mots en mémoire.
const MSG_LISTS: u32 = WM_APP + 4;
/// Paramètre de `MSG_LISTS` : oublier aussi les chiffres pas encore écrits, avant d'effacer le journal.
const FORGET_ALL: usize = 2;
/// L'écran demande l'état, ou change la pause, le widget ou le raccourci. Rien d'autre ne se commande par message.
const MSG_STATE: u32 = WM_APP + 5;
/// Réponse à `MSG_STATE`.
const STATE_ALIVE: isize = 1;
const STATE_PAUSED: isize = 2;
const STATE_WIDGET: isize = 4;
const STATE_HOTKEY: isize = 8;
/// Nom de la fenêtre invisible qui mesure.
const NAME: PCWSTR = if ESSAI { w!("Declic-essai") } else { w!("Declic") };
const TIMER_CHECK: usize = 1;
const TIMER_SAVE: usize = 2;
const TIMER_WATCH: usize = 3;
const TIMER_IDLE: usize = 4;
const CHECK_MS: u32 = 500;
const SAVE_MS: u32 = 60_000;
/// Rythme du widget, comme le compteur de Monkeytype.
const WIDGET_MS: u64 = 1000;
/// Sans frappe confirmée depuis ce délai, le widget s'éteint.
const IDLE_MS: u32 = 2500;
/// Rythme d'écriture tant que l'écran est affiché.
const LIVE_MS: u32 = 500;
/// Windows omet parfois de signaler un changement de fenêtre : filet de sécurité.
const WATCH_MS: u32 = 2000;
/// Relecture des temps habituels, pour les mots difficiles.
const HABIT_MS: u64 = 10 * 60_000;
/// Jours de frappe qui font l'habitude.
const HABIT_DAYS: i64 = 60;
const VK_TAB_CODE: u16 = 0x09;

const CMD_APPROVE: usize = 1;
const CMD_DETAIL: usize = 2;
const CMD_PAUSE: usize = 3;
const CMD_FOLDER: usize = 4;
const CMD_QUIT: usize = 5;
const CMD_SCREEN: usize = 6;
const CMD_WIDGET: usize = 7;
const CMD_HOTKEY: usize = 8;

/// Application autorisée, au premier plan, dont le clavier est écouté.
struct Armed {
    window: isize,
    exe: String,
    mode: Mode,
    web: bool,
    focus_hook: HWINEVENTHOOK,
}

struct App {
    window: HWND,
    folder: PathBuf,
    approved: Approved,
    offers: Offers,
    tally: Tally,
    /// Chemin de l'application au premier plan, si elle peut être proposée.
    candidate: Option<String>,
    /// Dernier passage du compteur de temps.
    counted: u64,
    /// Application dont la carte est affichée.
    asking: Option<String>,
    paused: bool,
    armed: Option<Armed>,
    /// Dernière fenêtre évaluée.
    front: isize,
    /// Dernière application vue, pour le menu : (chemin, titre).
    seen: Option<(String, String)>,
    gate: Gate,
    totals: Totals,
    live: Live,
    /// Mots difficiles : absent tant que l'option est éteinte.
    words: Option<Watch>,
    /// Fil de la fenêtre mesurée, et sa disposition de clavier.
    thread: u32,
    keyboard: HKL,
    /// Dernière lecture des temps habituels.
    habit_at: u64,
    /// Le curseur a pu bouger depuis la dernière touche écrite.
    moved: bool,
    /// Dernier chiffre donné au widget.
    shown_at: u64,
    down: [bool; 256],
    checks: Sender<field::Request>,
    clock: Instant,
    save_timer: bool,
    save_error: Option<String>,
    icons: [HICON; 2],
    /// Le raccourci qui ouvre l'écran est accordé par Windows.
    hotkey: bool,
    taskbar_created: u32,
}

thread_local! { static APP: RefCell<Option<App>> = const { RefCell::new(None) }; }

fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok()?.as_mut().map(f))
}

impl App {
    fn now(&self) -> u64 {
        self.clock.elapsed().as_millis() as u64
    }

    fn journal(&self) -> PathBuf {
        self.folder.join("journal.db")
    }

    fn reload(&mut self) {
        // Fichier absent ou illisible : aucune application autorisée.
        (self.approved, self.offers) = propose::load(&self.folder);
        match (Book::load(&self.folder).on, self.words.is_some()) {
            (true, false) => self.words = Some(self.watch()),
            (false, true) => self.words = None,
            _ => {}
        }
        // Déjà réglé ailleurs, dans l'écran ou le menu : la carte n'a plus de question.
        if self.asking.as_ref().is_some_and(|e| self.approved.0.contains_key(e) || self.offers.refused.contains(e)) {
            self.asking = None;
            card::close();
        }
    }

    fn watch(&mut self) -> Watch {
        self.habit_at = self.now();
        let mut w = Watch::new(&screen::layout(self.keyboard));
        w.set_habit(store::habit(&self.journal(), self.totals.layout, local_day() - HABIT_DAYS).unwrap_or_default());
        w
    }

    /// Écrit les mots vus assez souvent, si l'option est toujours allumée.
    fn save_words(&mut self) {
        let Some(w) = &mut self.words else { return };
        let ready = w.take();
        if !ready.is_empty() {
            let mut book = Book::load(&self.folder);
            if !book.on {
                self.words = None;
                return;
            }
            book.merge(&ready);
            if book.save(&self.folder).is_err() {
                w.restore(ready);
            }
        }
        if self.clock.elapsed().as_millis() as u64 - self.habit_at > HABIT_MS {
            self.habit_at = self.now();
            if let (Ok(h), Some(w)) = (store::habit(&self.journal(), self.totals.layout, local_day() - HABIT_DAYS), &mut self.words) {
                w.set_habit(h);
            }
        }
    }

    /// Change les listes sur le disque, puis en mémoire.
    fn edit(&mut self, change: impl FnOnce(&mut Approved, &mut Offers)) -> bool {
        let done = propose::edit(&self.folder, change);
        self.reload();
        if let Err(e) = &done {
            alert(&format!("Impossible d'enregistrer la liste des applications : {e}"));
        }
        done.is_ok()
    }

    /// Compte le temps passé devant une application non mesurée, puis pose la question.
    fn count(&mut self) {
        let now = self.now();
        let gap = (now - self.counted).min(3 * WATCH_MS as u64);
        self.counted = now;
        let Some(path) = self.candidate.clone() else { return };
        let (exe, day) = (policy::exe_name(&path), local_day());
        if system::idle_ms() > propose::IDLE_MS || !self.offers.may_ask(&exe, day) || !system::quiet_desktop() {
            return;
        }
        if self.tally.add(&exe, day, gap) < ask_after() {
            return;
        }
        // Le titre a pu changer sans changer de fenêtre, par exemple vers un coffre.
        let front = unsafe { GetForegroundWindow() };
        let title = field::window_title(front);
        self.reload();
        let verdict = policy::judge_window(Some(&path), &title, false, self.paused, &self.approved);
        if !propose::eligible(&path, verdict) || !self.offers.may_ask(&exe, day) {
            return;
        }
        self.candidate = None;
        if system::known_game(&path) {
            return;
        }
        // Notée avant d'être posée : sans écriture possible, mieux vaut se taire que revenir sans cesse.
        if propose::edit(&self.folder, |_, o| o.ask(&exe, day)).is_err() {
            return;
        }
        self.reload();
        let detail = if policy::forced_counts(&exe) { "Vitesse seulement, jamais ton texte." } else { "Vitesse et touches lentes, jamais tes phrases." };
        if card::open(front, &app_name(&exe), detail).is_ok() {
            self.asking = Some(exe);
        }
    }

    /// Réponse à la carte.
    fn answer(&mut self, yes: bool) {
        let Some(exe) = self.asking.take() else { return };
        self.edit(|a, o| if yes { allow(a, o, &exe) } else { o.refuse(&exe) });
        self.look();
        notify_screen();
    }

    fn state(&self) -> isize {
        STATE_ALIVE | if self.paused { STATE_PAUSED } else { 0 } | if widget::is_open() { STATE_WIDGET } else { 0 } | if self.hotkey { STATE_HOTKEY } else { 0 }
    }

    /// Réévalue la fenêtre au premier plan : écoute, ou coupe l'écoute.
    fn look(&mut self) {
        let front = unsafe { GetForegroundWindow() };
        self.front = front.0 as isize;
        self.candidate = None;
        self.counted = self.now();
        let mut pid = 0;
        let thread = unsafe { GetWindowThreadProcessId(front, Some(&mut pid)) };
        if thread != 0 && pid == unsafe { GetCurrentProcessId() } {
            return self.disarm();
        }
        let path = process_path(pid);
        let title = field::window_title(front);
        let full = unsafe { SHQueryUserNotificationState() }.is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN);
        let verdict = policy::judge_window(path.as_deref(), &title, full, self.paused, &self.approved);
        if let Some(p) = &path {
            if !["explorer.exe", "declic.exe"].contains(&policy::exe_name(p).as_str()) && !policy::exe_name(p).ends_with("host.exe") {
                self.seen = Some((p.clone(), title));
            }
        }
        #[cfg(feature = "essai")]
        eprintln!("fenetre {} -> {verdict:?}", path.as_deref().map(policy::exe_name).unwrap_or_default());
        self.candidate = path.clone().filter(|p| propose::eligible(p, verdict) && self.offers.may_ask(&policy::exe_name(p), local_day()));
        // Un jeu ou un coffre passe devant : la question attendra.
        if verdict.is_err_and(|d| matches!(d, policy::Denied::Game | policy::Denied::Secrets)) {
            card::close();
        }
        let (Ok(mode), Some(path)) = (verdict, path) else { return self.disarm() };
        self.thread = thread;
        self.follow_keyboard();
        let exe = policy::exe_name(&path);
        if let Some(a) = &mut self.armed {
            if a.window == front.0 as isize && a.exe == exe {
                a.mode = mode;
                return;
            }
        }
        self.disarm();
        if !listen(self.window, true) {
            return;
        }
        let focus_hook = unsafe {
            SetWinEventHook(EVENT_OBJECT_FOCUS, EVENT_OBJECT_FOCUS, None, Some(on_event), pid, 0, WINEVENT_OUTOFCONTEXT)
        };
        let web = is_web(front);
        self.armed = Some(Armed { window: front.0 as isize, exe, mode, web, focus_hook });
        self.tray(NIM_MODIFY);
        self.rest();
    }

    fn disarm(&mut self) {
        self.forget();
        self.live.clear();
        self.down = [false; 256];
        if let Some(a) = self.armed.take() {
            listen(self.window, false);
            unsafe {
                let _ = UnhookWinEvent(a.focus_hook);
            }
            self.tray(NIM_MODIFY);
        }
        self.rest();
    }

    /// Widget au repos : la dernière vitesse, ou pourquoi rien n'est mesuré.
    fn rest(&mut self) {
        self.shown_at = 0;
        unsafe {
            let _ = KillTimer(self.window, TIMER_IDLE);
        }
        widget::set(match (&self.armed, self.paused) {
            (_, true) => Face::Off("en pause"),
            (None, _) => Face::Off("non mesuré"),
            _ => Face::Idle(self.live.speed()),
        });
    }

    /// Des touches viennent d'être confirmées.
    fn show_speed(&mut self) {
        if !widget::is_open() {
            return;
        }
        unsafe { SetTimer(self.window, TIMER_IDLE, IDLE_MS, None) };
        // Au premier chiffre ou une fois par seconde : lisible, et presque gratuit.
        let now = self.now();
        if self.shown_at == 0 || now - self.shown_at >= WIDGET_MS {
            self.shown_at = now;
            widget::set(Face::Writing(self.live.speed()));
        }
    }

    /// Des touches ont été oubliées : ne rien relier par-dessus le trou.
    fn break_chain(&mut self) {
        self.totals.break_chain();
        self.live.break_chain();
        if let Some(w) = &mut self.words {
            w.lose();
        }
    }

    /// Oublie les touches non confirmées.
    fn forget(&mut self) {
        self.gate.reset();
        self.break_chain();
        unsafe {
            let _ = KillTimer(self.window, TIMER_CHECK);
        }
    }

    /// La disposition peut changer sans changer de fenêtre (Win + Espace). Les touches pas encore
    /// confirmées sont oubliées, et rien ne relie ce qui précède à ce qui suit.
    fn follow_keyboard(&mut self) {
        let keyboard = keymap::of_thread(self.thread);
        if keyboard == self.keyboard {
            return;
        }
        self.forget();
        self.keyboard = keyboard;
        self.totals.layout = keymap::id(keyboard);
        // Les temps habituels aussi dépendent de la disposition.
        let journal = self.journal();
        if let Some(w) = &mut self.words {
            w.set_layout(&screen::layout(keyboard));
            w.set_habit(store::habit(&journal, self.totals.layout, local_day() - HABIT_DAYS).unwrap_or_default());
        }
    }

    fn check(&mut self) {
        let Some(a) = &self.armed else { return };
        let r = field::Request { window: a.window, generation: self.gate.generation(), asked: self.now(), web: a.web };
        let _ = self.checks.send(r);
    }

    fn raw_key(&mut self, k: &RAWKEYBOARD, injected: bool) {
        let vk = k.VKey;
        if vk >= 255 || (injected && !ESSAI) {
            return;
        }
        let up = k.Flags as u32 & RI_KEY_BREAK != 0;
        let repeated = std::mem::replace(&mut self.down[vk as usize], !up);
        if up || repeated {
            return;
        }
        // La fenêtre a pu changer avant que Windows nous prévienne.
        let front = unsafe { GetForegroundWindow() }.0 as isize;
        if self.armed.as_ref().is_none_or(|a| a.window != front) {
            return self.look();
        }
        self.follow_keyboard();
        // Un clic depuis la dernière touche, une flèche ou un raccourci : le curseur a pu changer de mot.
        let modifier = matches!(vk, 0x10..=0x12 | 0x14 | 0x5B | 0x5C | 0x90 | 0x91 | 0xA0..=0xA5);
        self.moved |= unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } & 1 != 0;
        let held = |v: VIRTUAL_KEY| unsafe { GetAsyncKeyState(v.0 as i32) } < 0;
        let altgr = held(VK_RMENU) && held(VK_CONTROL);
        if held(VK_LWIN) || held(VK_RWIN) || (!altgr && (held(VK_CONTROL) || held(VK_MENU))) {
            self.moved |= !modifier;
            return;
        }
        if vk == VK_TAB_CODE {
            return self.forget();
        }
        let Some(kind) = classify(vk) else {
            self.moved |= !modifier;
            return;
        };
        let was_empty = !self.gate.has_pending();
        let key = Key { t: self.now(), minute: utc_minute(), day: local_day(), vk: vk as u8, kind, moved: std::mem::take(&mut self.moved) };
        if self.gate.key(key) {
            self.check();
        }
        if was_empty {
            unsafe { SetTimer(self.window, TIMER_CHECK, CHECK_MS, None) };
        }
    }

    fn answered(&mut self, a: field::Answer) {
        match self.gate.checked(a.generation, a.asked, a.verdict, a.id) {
            Outcome::Nothing => {}
            Outcome::Dropped => self.break_chain(),
            Outcome::Commit(mut batch) => {
                if let Some(app) = &self.armed {
                    self.totals.add(&app.exe, app.mode, &batch);
                    self.live.add(&batch);
                    if let (Mode::Full, Some(w)) = (app.mode, &mut self.words) {
                        w.add(&batch);
                    }
                    self.schedule_save();
                    self.show_speed();
                }
                batch.iter_mut().for_each(|k| k.vk = 0);
                std::hint::black_box(&batch);
            }
        }
        if !self.gate.has_pending() {
            unsafe {
                let _ = KillTimer(self.window, TIMER_CHECK);
            }
        }
    }

    fn schedule_save(&mut self) {
        if !self.save_timer {
            self.save_timer = true;
            let wait = if self.save_error.is_none() && screen::visible().is_some() { LIVE_MS } else if ESSAI { 1000 } else { SAVE_MS };
            unsafe { SetTimer(self.window, TIMER_SAVE, wait, None) };
        }
    }

    fn save(&mut self) {
        unsafe {
            let _ = KillTimer(self.window, TIMER_SAVE);
        }
        self.save_timer = false;
        if self.totals.is_empty() {
            return;
        }
        let t = self.totals.take();
        self.save_error = store::save(&self.journal(), &t).err();
        if self.save_error.is_some() {
            self.totals.restore(t);
            self.schedule_save();
        } else {
            self.save_words();
            notify_screen();
        }
    }

    fn tray(&self, action: NOTIFY_ICON_MESSAGE) {
        let on = self.armed.is_some();
        let mut d = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.window,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: MSG_TRAY,
            hIcon: self.icons[on as usize],
            ..Default::default()
        };
        let tip = if self.paused { "Déclic : en pause" } else if on { "Déclic : mesure en cours" } else { "Déclic : clavier non écouté" };
        for (d, s) in d.szTip.iter_mut().zip(tip.encode_utf16()) {
            *d = s;
        }
        unsafe {
            let _ = Shell_NotifyIconW(action, &d);
        }
    }

    fn today(&mut self) -> String {
        self.save();
        if let Some(e) = &self.save_error {
            return format!("Écriture du journal impossible : {e}");
        }
        let t = unsafe { GetLocalTime() };
        let midnight = utc_minute() - (t.wHour as i64 * 60 + t.wMinute as i64);
        match store::since(&self.journal(), midnight) {
            Ok((keys, words, ms)) => format!("Aujourd'hui : {words} mots, {} mots/min", wpm(keys, ms)),
            Err(e) => format!("Journal illisible : {e}"),
        }
    }

    /// L'écran est un processus à part : sa mémoire disparaît avec lui.
    fn open_screen(&mut self) {
        self.save();
        // Sans ce passage de relais, Windows ouvrirait l'écran derrière les autres fenêtres.
        unsafe {
            let _ = SetForegroundWindow(self.window);
        }
        match std::env::current_exe().and_then(|e| std::process::Command::new(e).arg(SCREEN_ARG).spawn()) {
            Ok(child) => unsafe {
                let _ = AllowSetForegroundWindow(child.id());
            },
            Err(e) => alert(&format!("Impossible d'ouvrir l'écran : {e}")),
        }
    }

    fn command(&mut self, cmd: usize) {
        match cmd {
            CMD_APPROVE | CMD_DETAIL => {
                let Some((path, _)) = &self.seen else { return };
                let exe = policy::exe_name(path);
                self.edit(|a, o| match (cmd, a.0.get(&exe).copied()) {
                    (CMD_APPROVE, Some(_)) => {
                        a.0.remove(&exe);
                        o.refuse(&exe);
                    }
                    (CMD_APPROVE, None) => allow(a, o, &exe),
                    (_, Some(Mode::Full)) => { a.0.insert(exe, Mode::Counts); }
                    (_, Some(Mode::Counts)) => { a.0.insert(exe, Mode::Full); }
                    _ => {}
                });
            }
            CMD_SCREEN => self.open_screen(),
            CMD_PAUSE => {
                self.paused = !self.paused;
                self.tray(NIM_MODIFY);
            }
            CMD_WIDGET => {
                if let Err(e) = widget::toggle(self.window, &self.folder) {
                    alert(&format!("Impossible d'afficher la vitesse en direct : {e}"));
                }
                self.rest();
            }
            CMD_HOTKEY => match hotkey::toggle(self.window, &self.folder, self.hotkey) {
                Ok(works) => self.hotkey = works,
                Err(e) => alert(&format!("Impossible de garder ce réglage : {e}")),
            },
            CMD_FOLDER => open_folder(self.window, &self.folder),
            _ => {}
        }
        self.look();
        notify_screen();
    }
}

/// Autorise une application, avec le mode qui lui convient.
fn allow(a: &mut Approved, o: &mut Offers, exe: &str) {
    a.0.insert(exe.into(), policy::default_mode(exe));
    o.forget(exe);
}

/// La carte a reçu un clic. Appel direct : la réponse ne passe par aucun message.
fn answered(yes: bool) {
    with_app(|a| a.answer(yes));
}

/// Temps d'utilisation avant la question ; raccourci par les essais.
fn ask_after() -> u64 {
    #[cfg(feature = "essai")]
    if let Some(ms) = std::env::var("DECLIC_ESSAI_PROPOSER").ok().and_then(|v| v.parse().ok()) {
        return ms;
    }
    propose::ASK_MS
}

/// L'écran, s'il est affiché, relit ce qui vient de changer.
fn notify_screen() {
    if let Some(h) = screen::visible() {
        unsafe {
            let _ = PostMessageW(h, screen::MSG_REFRESH, WPARAM(0), LPARAM(0));
        }
    }
}

fn menu(window: HWND) {
    // L'emprunt de APP se termine avant l'affichage : le menu relance la boucle de messages.
    let Some((today, seen, paused)) = with_app(|a| {
        a.reload();
        let seen = a.seen.as_ref().map(|(path, title)| {
            (policy::exe_name(path), policy::judge_window(Some(path), title, false, false, &a.approved))
        });
        (a.today(), seen, a.paused)
    }) else { return };
    unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        let add = |flags: MENU_ITEM_FLAGS, id: usize, text: &str| {
            let _ = AppendMenuW(m, flags, id, &HSTRING::from(text));
        };
        let check = |on: bool| if on { MF_CHECKED } else { MF_UNCHECKED };
        add(MF_GRAYED, 0, &today);
        add(MF_STRING, CMD_SCREEN, "Voir ma journée");
        add(check(widget::is_open()), CMD_WIDGET, "Afficher ma vitesse en direct");
        add(MF_SEPARATOR, 0, "");
        if let Some((exe, verdict)) = &seen {
            match verdict {
                Err(d) if d.is_permanent() => add(MF_GRAYED, 0, &format!("{exe} : {}", d.label())),
                v => {
                    add(check(v.is_ok()), CMD_APPROVE, &format!("Mesurer dans {exe}"));
                    if v.is_ok() && !policy::forced_counts(exe) {
                        add(check(*v == Ok(Mode::Full)), CMD_DETAIL, "Avec le détail par touche");
                    }
                }
            }
            add(MF_SEPARATOR, 0, "");
        }
        add(check(paused), CMD_PAUSE, "Mettre en pause");
        add(MF_STRING, CMD_FOLDER, "Ouvrir le dossier des données");
        add(MF_STRING, CMD_QUIT, "Quitter");
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let _ = SetForegroundWindow(window);
        let cmd = TrackPopupMenu(m, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, p.x, p.y, 0, window, None);
        let _ = DestroyMenu(m);
        if cmd.0 as usize == CMD_QUIT {
            // Hors emprunt : la fermeture envoie WM_DESTROY aussitôt.
            let _ = DestroyWindow(window);
        } else {
            with_app(|a| a.command(cmd.0 as usize));
        }
    }
}

fn utc_minute() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64 / 60)
}

fn local_day() -> i64 {
    let t = unsafe { GetLocalTime() };
    day_number(t.wYear as i64, t.wMonth as i64, t.wDay as i64)
}

/// Active ou coupe la lecture du clavier (Raw Input : rien n'est intercepté ni ralenti).
fn listen(window: HWND, on: bool) -> bool {
    let d = RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: 6,
        dwFlags: if on { RIDEV_INPUTSINK } else { RIDEV_REMOVE },
        hwndTarget: if on { window } else { HWND::default() },
    };
    unsafe { RegisterRawInputDevices(&[d], size_of::<RAWINPUTDEVICE>() as u32) }.is_ok()
}

fn is_web(h: HWND) -> bool {
    let mut b = [0u16; 64];
    let n = unsafe { GetClassNameW(h, &mut b) }.max(0) as usize;
    let class = String::from_utf16_lossy(&b[..n]);
    class.starts_with("Chrome_WidgetWin") || class.starts_with("Mozilla")
}

fn process_path(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut b = [0u16; 1024];
        let mut n = b.len() as u32;
        let r = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n);
        let _ = CloseHandle(h);
        r.ok()?;
        Some(String::from_utf16_lossy(&b[..n as usize]))
    }
}

fn read_raw(l: LPARAM) -> Option<(RAWKEYBOARD, bool)> {
    let mut r = RAWINPUT::default();
    let mut n = size_of::<RAWINPUT>() as u32;
    let got = unsafe {
        GetRawInputData(HRAWINPUT(l.0 as *mut c_void), RID_INPUT, Some(&mut r as *mut _ as *mut c_void), &mut n, size_of::<RAWINPUTHEADER>() as u32)
    };
    if got == u32::MAX || r.header.dwType != RIM_TYPEKEYBOARD.0 {
        return None;
    }
    // Sans clavier d'origine : touche simulée par un logiciel (Espanso, Bitwarden...).
    Some((unsafe { r.data.keyboard }, r.header.hDevice.is_invalid()))
}

unsafe extern "system" fn on_event(_: HWINEVENTHOOK, event: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    with_app(|a| {
        if event == EVENT_SYSTEM_FOREGROUND {
            a.look();
        } else if a.gate.focus_moved() {
            a.check();
        }
    });
}

unsafe extern "system" fn on_message(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_INPUT => {
            if let Some((k, injected)) = read_raw(l) {
                with_app(|a| a.raw_key(&k, injected));
            }
        }
        MSG_FIELD => {
            let answer = *unsafe { Box::from_raw(l.0 as *mut field::Answer) };
            with_app(|a| a.answered(answer));
            return LRESULT(0);
        }
        WM_TIMER => {
            with_app(|a| match w.0 {
                TIMER_CHECK => a.check(),
                TIMER_SAVE => a.save(),
                TIMER_IDLE => a.rest(),
                _ if unsafe { GetForegroundWindow() }.0 as isize != a.front => a.look(),
                _ => a.count(),
            });
            return LRESULT(0);
        }
        MSG_LISTS => {
            with_app(|a| {
                if w.0 == 1 {
                    a.words = None;
                }
                if w.0 == FORGET_ALL {
                    a.forget();
                    let layout = a.totals.layout;
                    a.totals = Totals::default();
                    a.totals.layout = layout;
                    a.live.clear();
                    a.words = None;
                }
                a.reload();
                a.look();
            });
            return LRESULT(0);
        }
        MSG_STATE => {
            return LRESULT(with_app(|a| {
                if [CMD_PAUSE, CMD_WIDGET, CMD_HOTKEY].contains(&w.0) {
                    a.command(w.0);
                }
                a.state()
            }).unwrap_or(0));
        }
        MSG_FLUSH => {
            with_app(App::save);
            return LRESULT(0);
        }
        WM_HOTKEY => {
            with_app(App::open_screen);
            return LRESULT(0);
        }
        MSG_TRAY => {
            match l.0 as u32 {
                WM_LBUTTONUP => {
                    with_app(App::open_screen);
                }
                WM_RBUTTONUP => menu(h),
                _ => {}
            }
            return LRESULT(0);
        }
        WM_ENDSESSION if w.0 != 0 => {
            with_app(|a| a.save());
            return LRESULT(0);
        }
        WM_DESTROY => {
            with_app(|a| {
                a.disarm();
                a.save();
                a.tray(NIM_DELETE);
            });
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        _ => {
            // L'explorateur a redémarré : remettre l'icône.
            with_app(|a| if m == a.taskbar_created { a.tray(NIM_ADD) });
        }
    }
    unsafe { DefWindowProcW(h, m, w, l) }
}

/// Dessine le « D » : bleu quand le clavier est écouté, gris sinon.
fn icon(on: bool) -> HICON {
    const N: usize = 32;
    let color = if on { [0xF7, 0xA2, 0x7A] } else { [0x90, 0x8A, 0x86] };
    let points = [(8.5, 7.0), (15.0, 7.0), (20.5, 9.5), (24.0, 16.0), (20.5, 22.5), (15.0, 25.0), (8.5, 25.0), (8.5, 7.0f32)];
    let mut px = vec![0u8; N * N * 4];
    for y in 0..N {
        for x in 0..N {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let d = points.windows(2).map(|p| {
                let ((ax, ay), (bx, by)) = (p[0], p[1]);
                let (dx, dy) = (bx - ax, by - ay);
                let t = (((fx - ax) * dx + (fy - ay) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
                (fx - ax - t * dx).hypot(fy - ay - t * dy)
            }).fold(f32::MAX, f32::min);
            let a = (2.6 - d).clamp(0.0, 1.0);
            let i = (y * N + x) * 4;
            px[i..i + 3].copy_from_slice(&color);
            px[i + 3] = (a * 255.0) as u8;
        }
    }
    let mask = [0u8; N * N / 8];
    unsafe { CreateIcon(None, N as i32, N as i32, 1, 32, mask.as_ptr(), px.as_ptr()) }.unwrap_or_default()
}

fn alert(text: &str) {
    unsafe { MessageBoxW(None, &HSTRING::from(text), w!("Déclic"), MB_OK | MB_ICONWARNING) };
}

/// Ouvre le dossier des données dans l'Explorateur.
fn open_folder(window: HWND, folder: &Path) {
    unsafe { ShellExecuteW(window, w!("open"), &HSTRING::from(folder.as_os_str()), None, None, SW_SHOWNORMAL) };
}

fn data_folder() -> PathBuf {
    #[cfg(feature = "essai")]
    return std::env::var_os("DECLIC_ESSAI").expect("DECLIC_ESSAI : dossier de test requis").into();
    #[cfg(not(feature = "essai"))]
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Declic")
}

fn show_screen() -> windows::core::Result<()> {
    screen::run(&data_folder()).inspect_err(|e| alert(&format!("L'écran ne peut pas s'afficher : {e}")))
}

fn main() -> windows::core::Result<()> {
    if std::env::args().any(|a| a == SCREEN_ARG) {
        return show_screen();
    }
    unsafe {
        let _single = CreateMutexW(None, false, NAME)?;
        if GetLastError() == ERROR_ALREADY_EXISTS {
            // La mesure tourne déjà : la personne veut voir Déclic.
            return show_screen();
        }
        let folder = data_folder();
        if let Err(e) = fs::create_dir_all(&folder) {
            alert(&format!("Dossier de données inaccessible : {e}"));
            return Ok(());
        }
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: instance.into(), lpszClassName: NAME, ..Default::default() };
        RegisterClassW(&class);
        let window = CreateWindowExW(WINDOW_EX_STYLE(0), NAME, NAME, WS_OVERLAPPED, 0, 0, 0, 0, None, None, instance, None)?;

        let (checks, requests) = channel();
        let target = window.0 as isize;
        std::thread::Builder::new().stack_size(256 * 1024)
            .spawn(move || field::run(requests, target, MSG_FIELD))
            .expect("fil de contrôle");

        let mut app = App {
            window, folder, approved: Approved::default(), offers: Offers::default(), tally: Tally::default(), candidate: None, counted: 0, asking: None, paused: false, armed: None, front: 0, seen: None,
            gate: Gate::default(), totals: Totals::default(), live: Live::default(), words: None, thread: 0, keyboard: HKL::default(), habit_at: 0, moved: false, shown_at: 0, down: [false; 256], checks,
            clock: Instant::now(), save_timer: false, save_error: None, icons: [icon(false), icon(true)], hotkey: false,
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
        };
        app.reload();
        app.tray(NIM_ADD);
        widget::restore(window, &app.folder);
        app.hotkey = hotkey::restore(window, &app.folder);
        app.look();
        if std::env::args().any(|a| a == OPEN_ARG) {
            app.open_screen();
        }
        APP.with(|a| *a.borrow_mut() = Some(app));

        SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(on_event), 0, 0, WINEVENT_OUTOFCONTEXT);
        // Tolérance d'une seconde : Windows regroupe ce réveil avec d'autres.
        SetCoalescableTimer(window, TIMER_WATCH, WATCH_MS, None, 1000);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            DispatchMessageW(&m);
        }
    }
    Ok(())
}
