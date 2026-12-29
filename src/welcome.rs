//! L'accueil du premier lancement : ce que Déclic garde, où mesurer, puis un point de départ.

use super::{Align::*, BLANK, INK, LEVELS, Page, Pen, SOFT, Screen, Spot, board, rect, settings::switch};
use crate::field;
use declic::{day::app_name, exercise::Drill, policy::{self, Approved}, propose};
use std::{collections::{HashMap, HashSet}, ffi::c_void, fs, path::Path};
use windows::{
    Win32::{Foundation::*, Graphics::{Direct2D::Common::*, Dwm::*}, UI::WindowsAndMessaging::*},
    core::Result,
};

/// Lignes de la liste, sur deux colonnes.
const SHOWN: usize = 8;

#[derive(Default)]
pub struct Welcome {
    /// Applications ouvertes, la plus récente d'abord. Lues en mémoire, jamais écrites.
    apps: Vec<String>,
    /// Tout est éteint au départ : chacun choisit.
    chosen: HashSet<String>,
    error: Option<String>,
}

/// Premier lancement : ni liste d'applications, ni journal. La liste est créée en quittant l'accueil.
pub fn needed(folder: &Path) -> bool {
    !["applications.txt", "journal.db"].iter().any(|f| folder.join(f).exists())
}

/// Applications ouvertes que l'on peut mesurer, selon les mêmes règles que la carte « Mesurer dans… ? ».
fn open_apps() -> Vec<String> {
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        let out = unsafe { &mut *(l.0 as *mut Vec<HWND>) };
        let mut hidden = 0u32;
        unsafe {
            // Windows garde des fenêtres d'applications endormies, « visibles » mais masquées.
            let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut hidden as *mut _ as *mut c_void, 4);
            if IsWindowVisible(h).as_bool() && hidden == 0 && GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 == 0 {
                out.push(h);
            }
        }
        TRUE
    }
    let mut windows: Vec<HWND> = vec![];
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut windows as *mut _ as isize));
    }
    let mut out: Vec<String> = vec![];
    for h in windows {
        let title = field::window_title(h);
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
        let Some(path) = crate::process_path(pid).filter(|_| !title.is_empty()) else { continue };
        let exe = policy::exe_name(&path);
        if !out.contains(&exe) && propose::eligible(&path, policy::judge_window(Some(&path), &title, false, false, &Approved::default())) {
            out.push(exe);
        }
    }
    out.truncate(SHOWN);
    out
}

impl Screen {
    pub fn load_welcome(&mut self) {
        // Les zones dessinées parlent de l'ancienne liste.
        self.spots.clear();
        let mut apps = open_apps();
        // Une application déjà choisie reste affichée, même fermée entre-temps.
        apps.extend(self.welcome.chosen.iter().filter(|c| !apps.contains(c)).cloned().collect::<Vec<_>>());
        apps.truncate(SHOWN);
        self.welcome.apps = apps;
    }

    pub fn choose_app(&mut self, i: usize) {
        let w = &mut self.welcome;
        let Some(exe) = w.apps.get(i) else { return };
        if !w.chosen.remove(exe) {
            w.chosen.insert(exe.clone());
        }
    }

    /// Enregistre les applications choisies, puis passe à la suite.
    pub fn keep_apps(&mut self) {
        let (list, w) = (self.folder.join("applications.txt"), &mut self.welcome);
        let kept = propose::edit(&self.folder, |a, o| {
            for exe in &w.apps {
                if !w.chosen.contains(exe) {
                    a.0.remove(exe);
                } else if !a.0.contains_key(exe) {
                    crate::allow(a, o, exe);
                }
            }
        }).and_then(|_| if list.exists() { Ok(()) } else { fs::write(&list, Approved::default().to_text()) });
        match kept {
            Ok(()) => {
                w.error = None;
                unsafe {
                    if let Ok(main) = FindWindowW(crate::NAME, None) {
                        let _ = PostMessageW(main, crate::MSG_LISTS, WPARAM(0), LPARAM(0));
                    }
                }
                self.go(Page::Welcome(3));
            }
            Err(e) => w.error = Some(format!("Choix non enregistré : {e}")),
        }
    }
}

pub fn draw(p: &mut Pen, step: u8, w: &Welcome, hover: Option<Spot>, spots: &mut Vec<(D2D_RECT_F, Spot)>, labels: &HashMap<u8, String>) -> Result<()> {
    for i in 0..3 {
        p.boxed(rect(1049.0 + i as f32 * 62.0, 44.0, 56.0, 6.0), 3.0, if i < step { INK } else { BLANK });
    }
    let (title, sub) = match step {
        1 => ("Déclic regarde comment tu tapes.", "Pas ce que tu écris. Tout reste sur ce PC, sans aucun envoi."),
        2 => ("Où veux-tu mesurer ta frappe ?", "Voici tes applications ouvertes. Déclic n’écoute que celles que tu allumes."),
        _ => ("Trois fois une minute pour ton point de départ.", "Le bilan passe toutes les lettres en revue, puis choisit ton premier objectif."),
    };
    p.text(title, 51.0, 62.0, 1100.0, 42.0, true, Left, INK)?;
    p.text(sub, 51.0, 124.0, 1100.0, 19.0, false, Left, SOFT)?;
    let buttons = match step {
        1 => {
            let columns = [
                (51.0, "Ce qui est gardé", [
                    ("Ta vitesse", "Des totaux par minute : touches, mots, temps."),
                    ("Tes touches lentes", "Le temps moyen par touche et par paire de touches."),
                    ("Le nom de l’application", "Pour voir où tu écris."),
                ]),
                (660.0, "Ce qui ne l’est jamais", [
                    ("Tes phrases", "Une option, éteinte, peut compter quelques mots courants."),
                    ("Tes mots de passe", "Dans le doute, rien n’est compté."),
                    ("Tes jeux", "Déclic ne les écoute pas."),
                ]),
            ];
            for (x, title, rows) in columns {
                p.text(title, x, 193.0, 569.0, 21.0, true, Left, INK)?;
                for (i, (name, what)) in rows.into_iter().enumerate() {
                    let y = 231.0 + i as f32 * 76.0;
                    p.rule(x, y, 569.0);
                    p.text(name, x, y + 14.0, 569.0, 17.0, true, Left, INK)?;
                    p.text(what, x, y + 40.0, 569.0, 15.0, false, Left, SOFT)?;
                }
            }
            vec![("Continuer", 240.0, Spot::Go(Page::Welcome(2)))]
        }
        2 => {
            for (i, exe) in w.apps.iter().enumerate() {
                let (x, y) = (51.0 + (i % 2) as f32 * 609.0, 193.0 + (i / 2) as f32 * 72.0);
                let spot = Spot::App(i);
                p.rule(x, y, 569.0);
                p.text(&app_name(exe), x, y + 13.0, 480.0, 17.0, true, Left, INK)?;
                p.text(if policy::forced_counts(exe) { "Navigateur ou terminal : vitesse seulement" } else { "Vitesse et touches lentes" }, x, y + 38.0, 480.0, 15.0, false, Left, SOFT)?;
                switch(p, x + 523.0, y + 23.0, w.chosen.contains(exe), true, hover == Some(spot));
                spots.push((rect(x, y + 3.0, 569.0, 66.0), spot));
            }
            if w.apps.is_empty() {
                p.rule(51.0, 193.0, 1178.0);
                p.text("Aucune application à proposer pour le moment. Ouvre celle où tu écris, puis reviens ici.", 51.0, 207.0, 1100.0, 17.0, false, Left, SOFT)?;
            }
            p.text("Il en manque une ? Déclic te la proposera quand tu l’utiliseras. Tu peux changer d’avis dans les réglages.", 51.0, 512.0, 1178.0, 15.0, false, Left, SOFT)?;
            if let Some(e) = &w.error {
                p.text(e, 51.0, 560.0, 1100.0, 15.0, false, Left, 0x9E3208)?;
            }
            vec![(if w.chosen.is_empty() { "Continuer sans choisir" } else { "Continuer" }, 260.0, Spot::KeepApps), ("Retour", 200.0, Spot::Go(Page::Welcome(1)))]
        }
        _ => {
            // Un exemple, toujours le même.
            for (i, (vk, r)) in board(51.0, 193.0).into_iter().enumerate() {
                let (bg, fg) = LEVELS[match i { 15 | 28 | 40 => 1, 11 | 22 | 44 => 2, 14 | 41 => 3, 36 => 4, _ => 0 }];
                p.boxed(D2D_RECT_F { top: r.top + 4.0, bottom: r.bottom + 4.0, ..r }, 7.0, super::EDGE);
                p.boxed(r, 7.0, bg);
                p.cap(labels.get(&vk).map_or("", |l| l), r, 22.0, true, fg)?;
            }
            p.text("Un exemple.", 959.0, 193.0, 270.0, 21.0, true, Left, INK)?;
            p.rule(959.0, 231.0, 270.0);
            p.text("Plus une touche est rouge, plus elle te ralentit. Ton clavier se colorera à mesure que tu écris.", 959.0, 243.0, 270.0, 17.0, false, Left, SOFT)?;
            p.text("Déclic reste ensuite près de l’horloge, sous l’icône « D », parfois cachée sous la flèche ^. Un clic rouvre cet écran.", 51.0, 512.0, 1178.0, 15.0, false, Left, SOFT)?;
            vec![("Faire le bilan", 240.0, Spot::Start(Drill::Review)), ("Plus tard", 200.0, Spot::Go(Page::Today)), ("Retour", 200.0, Spot::Go(Page::Welcome(2)))]
        }
    };
    let mut x = 51.0;
    for (i, (name, width, spot)) in buttons.into_iter().enumerate() {
        let r = rect(x, 600.0, width, 46.0);
        p.action(name, r, i == 0, hover == Some(spot))?;
        spots.push((r, spot));
        x += width + 16.0;
    }
    Ok(())
}
