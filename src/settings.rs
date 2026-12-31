//! La page Réglages : applications mesurées ou refusées, options de Déclic, dossier des données.

use super::{Align::*, Pick, BLANK, EDGE, INK, LEVELS, Page, Pen, RULE, SOFT, Screen, Spot, rect};
use crate::system;
use std::path::PathBuf;
use declic::{day::app_name, policy::{self, Approved, Denied, Mode}, propose::{self, Offers}, export, keymap, exercise::{PLANS, Plan}, store, words::Book};
use windows::{Win32::{Foundation::*, Graphics::Direct2D::Common::*, UI::{Shell::ShellExecuteW, WindowsAndMessaging::*}}, core::{Result, w}};

/// Colonne de gauche : haut et bas des deux listes, hauteur d'une ligne de chacune, et du titre des refusées.
const TOP: f32 = 208.0;
const BOTTOM: f32 = 736.0;
const APP: f32 = 62.0;
const REFUSED: f32 = 46.0;
const HEAD: f32 = 80.0;
/// Colonne de droite : hauteur d'une option.
const ROW: f32 = 58.0;

/// Lignes par page de chaque liste, et haut des refusées. Les applications prennent la place libre ;
/// jusqu'à trois refusées restent visibles en dessous.
fn pages(apps: usize, refused: usize) -> ([usize; 2], f32) {
    let below = if refused == 0 { 0.0 } else { HEAD + refused.min(3) as f32 * REFUSED };
    let lines = ((BOTTOM - TOP - below) / APP) as usize;
    // Sans application, l'explication prend la place de deux lignes.
    let y = TOP + if apps == 0 { 2 } else { apps.min(lines) } as f32 * APP;
    ([lines, ((BOTTOM - y - HEAD) / REFUSED).max(1.0) as usize], y)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act {
    Detail(usize),
    Remove(usize),
    Measure(usize),
    /// Page précédente ou suivante d'une liste.
    Turn(usize, bool),
    Widget,
    /// Raccourci qui ouvre Déclic de partout.
    Hotkey,
    Offer,
    Startup,
    Pause,
    /// Durée des exercices, par son rang dans `PLANS`.
    Length(usize),
    Folder,
    /// Mots difficiles : demander l'accord ou arrêter, accepter, effacer.
    Words,
    AgreeWords,
    EraseWords,
    /// Page des versions, dans le navigateur.
    Versions,
    Export,
    /// Tout effacer : demander, puis confirmer ou renoncer.
    Erase,
    Keep,
}

#[derive(Default)]
pub struct Settings {
    /// Exécutable, et ce qu'en disent les règles.
    apps: Vec<(String, std::result::Result<Mode, Denied>)>,
    refused: Vec<String>,
    /// Première ligne affichée de chaque liste.
    from: [usize; 2],
    offers: bool,
    /// Pause, widget et raccourci ; `None` : la mesure ne tourne pas.
    pub running: Option<(bool, bool, bool)>,
    /// Le raccourci est demandé, qu'il marche ou non.
    pub hotkey: bool,
    startup: Option<bool>,
    error: Option<String>,
    /// Bonne nouvelle, à la place de l'erreur.
    note: Option<String>,
    /// « Tout effacer » a été cliqué une fois : le second clic efface.
    sure: bool,
}

const VERSIONS: windows::core::PCWSTR = w!("https://github.com/thehautfil/Declic/releases");


impl Settings {
    /// En quittant la page : ni message, ni question restée ouverte.
    pub fn leave(&mut self) {
        (self.error, self.note, self.sure) = (None, None, false);
    }
}

/// Demande son état à la mesure, ou change la pause, le widget ou le raccourci.
fn ask(command: usize) -> Option<(bool, bool, bool)> {
    unsafe {
        let main = FindWindowW(crate::NAME, None).ok()?;
        let mut r = 0usize;
        SendMessageTimeoutW(main, crate::MSG_STATE, WPARAM(command), LPARAM(0), SMTO_ABORTIFHUNG, 1000, Some(&mut r));
        let has = |bit: isize| r as isize & bit != 0;
        has(crate::STATE_ALIVE).then(|| (has(crate::STATE_PAUSED), has(crate::STATE_WIDGET), has(crate::STATE_HOTKEY)))
    }
}

impl Screen {
    pub fn load_settings(&mut self) {
        // Les zones dessinées parlent de l'ancienne liste : un clic avant le prochain dessin se tromperait de ligne.
        self.spots.clear();
        self.load_words();
        let (approved, offers) = propose::load(&self.folder);
        let s = &mut self.settings;
        s.apps = approved.0.keys().map(|exe| (exe.clone(), policy::judge_window(Some(exe), "", false, false, &approved))).collect();
        s.apps.sort_by_key(|a| app_name(&a.0).to_lowercase());
        s.refused = offers.refused.iter().cloned().collect();
        s.refused.sort_by_key(|e| app_name(e).to_lowercase());
        s.offers = !offers.off;
        s.running = ask(0);
        s.hotkey = crate::hotkey::wanted(&self.folder);
        s.startup = system::startup(&self.folder);
        let (page, _) = pages(s.apps.len(), s.refused.len());
        for (from, (len, page)) in s.from.iter_mut().zip([(s.apps.len(), page[0]), (s.refused.len(), page[1])]) {
            *from = (*from).min(len.saturating_sub(1) / page * page);
        }
    }

    pub fn act(&mut self, act: Act) {
        self.settings.error = None;
        self.settings.note = None;
        let sure = std::mem::take(&mut self.settings.sure);
        match act {
            Act::Export => {
                self.pick = Some(Pick::Folder);
                return;
            }
            Act::Erase if sure => return self.erase_all(),
            Act::Erase => {
                self.settings.sure = true;
                return;
            }
            Act::Keep => return,
            // Arrêter est immédiat ; allumer passe par l'accord.
            Act::Words if self.words.book.on => {
                self.edit_words(false, false);
                return self.load_settings();
            }
            Act::Words => return self.go(Page::Consent),
            Act::AgreeWords => {
                self.edit_words(true, false);
                return self.go(if self.words.book.on { Page::Words } else { Page::Consent });
            }
            Act::EraseWords => {
                if std::mem::replace(&mut self.words.sure, true) {
                    let on = self.words.book.on;
                    self.edit_words(on, true);
                }
                return;
            }
            _ => {}
        }
        let folder = self.folder.clone();
        let target = match act {
            Act::Detail(i) | Act::Remove(i) => self.settings.apps.get(i).map(|a| a.0.clone()),
            Act::Measure(i) => self.settings.refused.get(i).cloned(),
            _ => None,
        };
        let mut edit = |change: &dyn Fn(&mut Approved, &mut Offers)| match propose::edit(&folder, change) {
            Ok(()) => unsafe {
                // Prise en compte tout de suite : une application retirée n'est plus écoutée.
                if let Ok(main) = FindWindowW(crate::NAME, None) {
                    let _ = PostMessageW(main, crate::MSG_LISTS, WPARAM(0), LPARAM(0));
                }
            },
            Err(e) => self.settings.error = Some(format!("Liste non enregistrée : {e}")),
        };
        match act {
            Act::Detail(_) => if let Some(exe) = target {
                edit(&|a, _| if let Some(m) = a.0.get_mut(&exe) { *m = if *m == Mode::Full { Mode::Counts } else { Mode::Full } });
            },
            Act::Remove(_) => if let Some(exe) = target {
                edit(&|a, o| {
                    a.0.remove(&exe);
                    o.refuse(&exe);
                });
            },
            Act::Measure(_) => if let Some(exe) = target {
                edit(&|a, o| crate::allow(a, o, &exe));
            },
            Act::Offer => edit(&|_, o| o.off = !o.off),
            Act::Turn(list, next) => {
                let page = pages(self.settings.apps.len(), self.settings.refused.len()).0[list];
                let from = &mut self.settings.from[list];
                *from = if next { *from + page } else { from.saturating_sub(page) };
            }
            Act::Widget => { ask(crate::CMD_WIDGET); }
            Act::Pause => { ask(crate::CMD_PAUSE); }
            Act::Hotkey => { ask(crate::CMD_HOTKEY); }
            Act::Startup => if let Some(on) = self.settings.startup {
                if let Err(e) = system::set_startup(!on) {
                    self.settings.error = Some(format!("Démarrage non modifié : {e}"));
                }
            },
            Act::Length(i) => self.last_for(PLANS[i]),
            Act::Folder => crate::open_folder(HWND::default(), &folder),
            // Déclic n'envoie rien : c'est le navigateur qui ouvre la page.
            Act::Versions if crate::ESSAI => eprintln!("versions : {}", unsafe { VERSIONS.to_string() }.unwrap_or_default()),
            Act::Versions => unsafe {
                ShellExecuteW(None, w!("open"), VERSIONS, None, None, SW_SHOWNORMAL);
            },
            Act::Words | Act::AgreeWords | Act::EraseWords | Act::Export | Act::Erase | Act::Keep => {}
        }
        self.load_settings();
    }

    /// Écrit les CSV dans le dossier choisi.
    pub fn export(&mut self, answer: Result<Option<PathBuf>>) {
        let parent = match answer {
            Ok(Some(p)) => p,
            Ok(None) => return,
            Err(e) => {
                self.settings.error = Some(format!("La fenêtre de choix ne s’ouvre pas : {}", e.message()));
                return;
            }
        };
        // Chaque touche porte le nom qu'elle a dans sa disposition, si Windows la connaît encore.
        let known: std::collections::HashMap<_, _> = keymap::installed().into_iter().chain([keymap::of_thread(0)])
            .map(|k| (keymap::id(k), (keymap::name(k), keymap::labels(k)))).collect();
        let label = |layout: i64, vk: u8| known.get(&layout).and_then(|k| k.1.get(&vk)).filter(|l| !l.is_empty()).cloned().unwrap_or(format!("touche {vk}"));
        let name = |layout: i64| known.get(&layout).map_or(format!("autre {:04x}", layout & 0xFFFF), |k| k.0.clone());
        let done = export::files(&self.folder.join("journal.db"), &Book::load(&self.folder), super::local_minute, self.layout, label, name)
            .and_then(|f| export::write(&parent, self.today, &f));
        match done {
            Ok(to) => self.settings.note = Some(format!("Exporté dans « {} ».", to.display())),
            Err(e) => self.settings.error = Some(format!("Export impossible : {e}")),
        }
    }

    /// Efface le journal, ses copies et les mots. Les applications et les réglages restent.
    fn erase_all(&mut self) {
        unsafe {
            if let Ok(main) = FindWindowW(crate::NAME, None) {
                let mut r = 0usize;
                // La mesure oublie d'abord ce qu'elle n'a pas encore écrit : sinon, elle le remettrait après.
                if SendMessageTimeoutW(main, crate::MSG_LISTS, WPARAM(crate::FORGET_ALL), LPARAM(0), SMTO_ABORTIFHUNG, 5000, Some(&mut r)).0 == 0 {
                    self.settings.error = Some("Rien n’est effacé : la mesure ne répond pas. Réessaie dans un instant.".into());
                    return;
                }
            }
        }
        let done = store::erase(&self.folder.join("journal.db"));
        self.edit_words(self.words.book.on, true);
        self.past = Default::default();
        self.training = Default::default();
        match done {
            Ok(()) => self.settings.note = Some("Tes données sont effacées. Tes applications et tes réglages n’ont pas changé.".into()),
            Err(e) => self.settings.error = Some(format!("Tout n’est pas effacé : {e}")),
        }
        self.load_settings();
    }
}

/// Interrupteur ; éteint et pâle s'il n'y a rien à régler.
pub fn switch(p: &Pen, x: f32, y: f32, on: bool, active: bool, lit: bool) {
    let r = rect(x, y, 46.0, 26.0);
    if lit {
        p.boxed(D2D_RECT_F { left: r.left - 2.0, top: r.top - 2.0, right: r.right + 2.0, bottom: r.bottom + 2.0 }, 15.0, EDGE);
    }
    p.boxed(r, 13.0, if on { INK } else { BLANK });
    p.dot(D2D_POINT_2F { x: x + if on { 33.0 } else { 13.0 }, y: y + 13.0 }, 10.0, if active { LEVELS[0].0 } else { RULE });
}

pub fn draw(p: &mut Pen, s: &Settings, book: &Book, plan: Plan, hover: Option<Spot>, spots: &mut Vec<(D2D_RECT_F, Spot)>) -> Result<()> {
    let on = |a: Act| hover == Some(Spot::Act(a));
    let measured = s.apps.iter().filter(|a| a.1.is_ok()).count();
    let title = match measured {
        0 => "Déclic ne mesure aucune application.".into(),
        1 => "Déclic mesure une application.".into(),
        n => format!("Déclic mesure {n} applications."),
    };
    p.text(&title, 51.0, 62.0, 1100.0, 42.0, true, Left, INK)?;
    if let Some(e) = &s.error {
        p.text(e, 51.0, 122.0, 1100.0, 15.0, false, Left, 0x9E3208)?;
    } else if let Some(n) = &s.note {
        p.text(n, 51.0, 122.0, 1178.0, 15.0, false, Left, SOFT)?;
    }

    let turn = |p: &mut Pen, spots: &mut Vec<(D2D_RECT_F, Spot)>, list: usize, y: f32, len: usize, page: usize| -> Result<()> {
        if len <= page {
            return Ok(());
        }
        for (i, name) in ["‹", "›"].into_iter().enumerate() {
            let r = rect(629.0 + i as f32 * 34.0, y, 28.0, 26.0);
            let active = if i == 0 { s.from[list] > 0 } else { s.from[list] + page < len };
            let act = Act::Turn(list, i == 1);
            p.button(name, r, false, on(act), active)?;
            if active {
                spots.push((r, Spot::Act(act)));
            }
        }
        Ok(())
    };

    let ([apps, refused], under) = pages(s.apps.len(), s.refused.len());

    // Applications mesurées
    p.text("Tes applications", 51.0, 167.0, 300.0, 21.0, true, Left, INK)?;
    turn(p, spots, 0, 168.0, s.apps.len(), apps)?;
    if s.apps.is_empty() {
        p.rule(51.0, 208.0, 640.0);
        let help = if s.offers {
            "Déclic te proposera les applications que tu utilises. Pour ne pas attendre : va dans l’application, puis clic droit sur le « D » près de l’horloge."
        } else {
            "Va dans l’application où tu écris, puis clic droit sur le « D » près de l’horloge."
        };
        p.text(help, 51.0, 220.0, 620.0, 17.0, false, Left, SOFT)?;
    } else {
        p.text("Détail par touche", 443.0, 172.0, 160.0, 15.0, false, Center, SOFT)?;
    }
    for (row, (i, (exe, verdict))) in s.apps.iter().enumerate().skip(s.from[0]).take(apps).enumerate() {
        let y = TOP + row as f32 * APP;
        let forced = policy::forced_counts(exe);
        p.rule(51.0, y, 640.0);
        p.text(&short(exe), 51.0, y + 10.0, 380.0, 17.0, true, Left, INK)?;
        let what = match verdict {
            Err(d) => sentence(d.label()),
            Ok(_) if forced => "Navigateur ou terminal : vitesse seulement".into(),
            Ok(Mode::Full) => "Vitesse et détail par touche".into(),
            Ok(Mode::Counts) => "Vitesse seulement".into(),
        };
        p.text(&what, 51.0, y + 33.0, 400.0, 15.0, false, Left, SOFT)?;
        if let (Ok(mode), false) = (verdict, forced) {
            switch(p, 500.0, y + 18.0, *mode == Mode::Full, true, on(Act::Detail(i)));
            spots.push((rect(494.0, y + 10.0, 58.0, 42.0), Spot::Act(Act::Detail(i))));
        }
        let r = rect(591.0, y + 17.0, 100.0, 28.0);
        p.button("Retirer", r, false, on(Act::Remove(i)), true)?;
        spots.push((r, Spot::Act(Act::Remove(i))));
    }

    // Refusées
    if !s.refused.is_empty() {
        p.rule(51.0, under, 640.0);
        p.text("Refusées", 51.0, under + 18.0, 300.0, 21.0, true, Left, INK)?;
        turn(p, spots, 1, under + 19.0, s.refused.len(), refused)?;
        p.text("Déclic ne les mesure pas, et ne les proposera plus.", 51.0, under + 50.0, 500.0, 15.0, false, Left, SOFT)?;
        for (row, (i, exe)) in s.refused.iter().enumerate().skip(s.from[1]).take(refused).enumerate() {
            let y = under + HEAD + row as f32 * REFUSED;
            p.rule(51.0, y, 640.0);
            p.text(&short(exe), 51.0, y + 12.0, 500.0, 17.0, true, Left, INK)?;
            let r = rect(591.0, y + 9.0, 100.0, 28.0);
            p.button("Mesurer", r, false, on(Act::Measure(i)), true)?;
            spots.push((r, Spot::Act(Act::Measure(i))));
        }
    }

    // Options
    p.text("Déclic", 770.0, 167.0, 300.0, 21.0, true, Left, INK)?;
    let stopped = "Déclic ne tourne pas en ce moment.";
    let running = |on: &str| if s.running.is_some() { on.to_string() } else { stopped.into() };
    for (i, (act, name, help, state)) in [
        (Act::Widget, "Vitesse en direct", running("La petite touche au-dessus des fenêtres."), s.running.map(|r| r.1)),
        (Act::Offer, "Proposer de nouvelles applications", "Une question par jour au plus, jamais pour un jeu.".into(), Some(s.offers)),
        (Act::Words, "Repérer mes mots difficiles", if book.on || book.words.is_empty() { "Des mots courants, vus 3 fois dans la journée." } else { "Arrêté. Clique pour reprendre, ou effacer tes mots." }.into(), Some(book.on)),
        (Act::Startup, "Démarrer avec Windows", if s.startup.is_some() { "Déclic se lance à l’ouverture de session." } else { "Lance d’abord installer.ps1." }.into(), s.startup),
        (Act::Pause, "Mettre en pause", running("Plus rien n’est mesuré, jusqu’à la reprise."), s.running.map(|r| r.0)),
    ].into_iter().enumerate() {
        // Quatrième ligne : la durée, qui a quatre choix au lieu d'un interrupteur.
        let y = 208.0 + (i + (i > 2) as usize) as f32 * ROW;
        p.rule(770.0, y, 459.0);
        p.text(name, 770.0, y + 7.0, 390.0, 17.0, true, Left, INK)?;
        p.text(&help, 770.0, y + 30.0, 390.0, 15.0, false, Left, SOFT)?;
        switch(p, 1183.0, y + 16.0, state == Some(true), state.is_some(), on(act));
        if state.is_some() {
            spots.push((rect(770.0, y + 3.0, 459.0, ROW - 5.0), Spot::Act(act)));
        }
    }
    let y = 208.0 + 3.0 * ROW;
    p.rule(770.0, y, 459.0);
    p.text("Durée d’un exercice", 770.0, y + 7.0, 220.0, 17.0, true, Left, INK)?;
    p.text("Manches × minutes.", 770.0, y + 30.0, 220.0, 15.0, false, Left, SOFT)?;
    for (i, choice) in PLANS.into_iter().enumerate() {
        let r = rect(995.0 + i as f32 * 60.0, y + 15.0, 54.0, 28.0);
        p.button(&choice.short(), r, choice == plan, on(Act::Length(i)), true)?;
        spots.push((r, Spot::Act(Act::Length(i))));
    }
    p.rule(770.0, 558.0, 459.0);

    p.text("Tes données", 770.0, 580.0, 300.0, 21.0, true, Left, INK)?;
    p.text(if s.sure { "Effacer vitesses, touches, exercices et mots ? C’est définitif." } else { "Elles restent sur ce PC : des totaux, jamais tes phrases." }, 770.0, 612.0, 459.0, 15.0, false, Left, SOFT)?;
    let buttons: &[(&str, f32, Act)] = if s.sure {
        &[("Oui, tout effacer", 170.0, Act::Erase), ("Annuler", 110.0, Act::Keep)]
    } else {
        &[("Ouvrir le dossier", 160.0, Act::Folder), ("Exporter en CSV", 150.0, Act::Export), ("Tout effacer", 125.0, Act::Erase)]
    };
    let mut x = 770.0;
    for (name, w, act) in buttons {
        let r = rect(x, 644.0, *w, 34.0);
        p.button(name, r, s.sure && *act == Act::Erase, on(*act), true)?;
        spots.push((r, Spot::Act(*act)));
        x += w + 12.0;
    }
    p.rule(770.0, 700.0, 459.0);
    p.text(concat!("Version ", env!("CARGO_PKG_VERSION")), 770.0, 720.0, 300.0, 15.0, false, Left, SOFT)?;
    let r = rect(949.0, 712.0, 118.0, 34.0);
    p.button("Raccourcis", r, false, hover == Some(Spot::Go(Page::Shortcuts)), true)?;
    spots.push((r, Spot::Go(Page::Shortcuts)));
    let r = rect(1079.0, 712.0, 150.0, 34.0);
    p.button("Voir les versions", r, false, on(Act::Versions), true)?;
    spots.push((r, Spot::Act(Act::Versions)));
    Ok(())
}

fn short(exe: &str) -> String {
    let name = app_name(exe);
    if name.chars().count() > 34 { name.chars().take(33).chain(['…']).collect() } else { name }
}

fn sentence(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

/// Roue dentée des réglages.
pub fn gear(p: &Pen, r: D2D_RECT_F, lit: bool) {
    p.boxed(D2D_RECT_F { top: r.top + 3.0, bottom: r.bottom + 3.0, ..r }, 6.0, if lit { INK } else { EDGE });
    p.boxed(r, 6.0, LEVELS[0].0);
    let (x, y) = ((r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0);
    for i in 0..4 {
        let (sin, cos) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
        p.line(D2D_POINT_2F { x: x - 8.5 * cos, y: y - 8.5 * sin }, D2D_POINT_2F { x: x + 8.5 * cos, y: y + 8.5 * sin }, 3.4);
    }
    p.dot(D2D_POINT_2F { x, y }, 6.2, INK);
    p.dot(D2D_POINT_2F { x, y }, 2.6, LEVELS[0].0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listes_dans_la_place_libre() {
        assert_eq!(pages(6, 0).0[0], 8, "six applications, aucune refusée : une seule page");
        assert_eq!(pages(9, 4), ([5, 3], 518.0));
        for apps in 0..30 {
            for refused in 0..30 {
                let ([a, r], y) = pages(apps, refused);
                assert!(a >= 5 && y + if refused == 0 { 0.0 } else { HEAD + refused.min(r) as f32 * REFUSED } <= BOTTOM);
                assert!(r >= refused.min(3).max(1), "jamais une page de zéro ligne");
            }
        }
    }
}
