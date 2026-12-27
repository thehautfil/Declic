//! La page « Tes mots » et l'accord demandé avant d'allumer l'option.

use super::{Align::*, EDGE, INK, LEVELS, Page, Pen, SOFT, Screen, Spot, rect, settings::Act};
use declic::words::{self, Book, Hard, MIN_A_DAY};
use windows::{
    Win32::{Foundation::*, Graphics::Direct2D::Common::*, UI::WindowsAndMessaging::*},
    core::Result,
};

#[derive(Default)]
pub struct Wordbook {
    pub book: Book,
    hard: Vec<Hard>,
    families: Vec<(&'static str, usize, usize)>,
    /// « Effacer » a été cliqué une fois : le second clic efface.
    pub sure: bool,
    error: Option<String>,
}

impl Screen {
    pub fn load_words(&mut self) {
        let w = &mut self.words;
        w.book = Book::load(&self.folder);
        w.hard = words::hard(&w.book);
        w.families = words::families(&w.book);
    }

    /// Change l'option ou efface les mots, puis prévient la mesure.
    pub fn edit_words(&mut self, on: bool, erase: bool) {
        let folder = self.folder.clone();
        let change = || {
            let mut b = Book::load(&folder);
            b.on = on;
            if erase {
                b.words.clear();
            }
            b.save(&folder)
        };
        let mut done = change();
        unsafe {
            if let Ok(main) = FindWindowW(crate::NAME, None) {
                let mut r = 0usize;
                SendMessageTimeoutW(main, crate::MSG_LISTS, WPARAM((erase || !on) as usize), LPARAM(0), SMTO_ABORTIFHUNG, 2000, Some(&mut r));
                // La mesure a pu écrire juste entre les deux : elle ne le peut plus, on repasse.
                done = done.and(change());
            }
        }
        self.words.sure = false;
        self.words.error = done.err().map(|e| format!("Mots non modifiés : {e}"));
        self.load_words();
    }
}

fn count(n: usize) -> String {
    if n == 1 { "1 mot courant".into() } else { format!("{n} mots courants") }
}

/// Mot écrit en touches, la lettre qui bloque en couleur.
fn keys(p: &mut Pen, h: &Hard, x: f32, y: f32) -> Result<()> {
    let n = h.word.chars().count() as f32;
    let w = 34.0f32.min((500.0 - 5.0 * (n - 1.0)) / n);
    for (i, c) in h.word.chars().enumerate() {
        let r = rect(x + i as f32 * (w + 5.0), y, w, 36.0);
        let level = if h.at != Some(i) { 0 } else { match h.slower { 0..=29 => 2, 30..=59 => 3, _ => 4 } };
        p.boxed(D2D_RECT_F { top: r.top + 3.0, bottom: r.bottom + 3.0, ..r }, 6.0, EDGE);
        p.boxed(r, 6.0, LEVELS[level].0);
        p.cap(&c.to_string(), r, 20.0, true, LEVELS[level].1)?;
    }
    Ok(())
}

fn headline(w: &Wordbook) -> String {
    let Some(h) = w.hard.first() else {
        return if w.book.words.is_empty() { "Déclic apprend\nà connaître tes mots." } else { "Aucun mot ne te fait\nhésiter pour le moment." }.into();
    };
    let mut c = h.word.chars();
    let word: String = c.next().into_iter().flat_map(char::to_uppercase).chain(c).collect();
    match h.at {
        Some(n) => format!("«\u{a0}{word}\u{a0}» te fait hésiter,\nsurtout après «\u{a0}{}\u{a0}».", h.word.chars().take(n).collect::<String>()),
        None if h.slower > 0 => format!("«\u{a0}{word}\u{a0}»\nte fait hésiter."),
        None => format!("«\u{a0}{word}\u{a0}» :\ntu le corriges souvent."),
    }
}

pub fn draw(p: &mut Pen, w: &Wordbook, hover: Option<Spot>, spots: &mut Vec<(D2D_RECT_F, Spot)>) -> Result<()> {
    p.text(&headline(w), 51.0, 62.0, 1100.0, 42.0, true, Left, INK)?;
    p.text("Plus lents que tes doigts ne l’expliquent", 51.0, 193.0, 700.0, 21.0, true, Left, INK)?;
    if w.hard.is_empty() {
        p.rule(51.0, 231.0, 700.0);
        p.text(&format!("Un mot apparaît ici quand tu l’as écrit au moins {MIN_A_DAY} fois dans une journée, dans une application mesurée avec le détail par touche, et que tu y hésites ou le corriges souvent. Compte quelques jours."), 51.0, 243.0, 660.0, 17.0, false, Left, SOFT)?;
    }
    for (i, h) in w.hard.iter().take(5).enumerate() {
        let y = 231.0 + i as f32 * 70.0;
        p.rule(51.0, y, 700.0);
        keys(p, h, 51.0, y + 16.0)?;
        let main = if h.slower > 0 { format!("{}\u{a0}% plus lent", h.slower) } else { "souvent corrigé".into() };
        let fixes = match h.missed { 0 => String::new(), n => format!(", corrigé {n} fois") };
        p.text(&main, 551.0, y + 12.0, 200.0, 17.0, true, Right, INK)?;
        p.text(&format!("{} fois{fixes}", h.seen), 531.0, y + 36.0, 220.0, 15.0, false, Right, SOFT)?;
    }
    if w.hard.iter().take(5).any(|h| h.at.is_some()) {
        p.text("La touche colorée : la lettre où tu bloques.", 51.0, 592.0, 700.0, 15.0, false, Left, SOFT)?;
    }
    p.text("Ce qu’ils ont en commun", 859.0, 193.0, 370.0, 21.0, true, Left, INK)?;
    if w.families.is_empty() {
        p.rule(859.0, 231.0, 370.0);
        p.text("Pas encore assez de mots pour le dire.", 859.0, 243.0, 370.0, 17.0, false, Left, SOFT)?;
    }
    for (i, (name, hard, all)) in w.families.iter().enumerate() {
        let y = 231.0 + i as f32 * 70.0;
        p.rule(859.0, y, 370.0);
        p.text(name, 859.0, y + 12.0, 370.0, 17.0, true, Left, INK)?;
        p.text(&format!("{hard} sur {all} te {}", if *hard == 1 { "ralentit" } else { "ralentissent" }), 859.0, y + 36.0, 370.0, 15.0, false, Left, SOFT)?;
    }
    p.rule(51.0, 660.0, 1178.0);
    let kept = match (&w.error, w.book.words.len()) {
        (Some(e), _) => e.clone(),
        (None, 0) => "Déclic ne garde encore aucun mot. Les mots hors de sa liste sont oubliés aussitôt.".into(),
        (None, n) => format!("Déclic garde des totaux sur {}, dans mots.txt. Les autres mots sont oubliés aussitôt.", count(n)),
    };
    p.text(&kept, 51.0, 678.0, 900.0, 15.0, false, Left, SOFT)?;
    erase(p, w, rect(1059.0, 672.0, 170.0, 30.0), hover, spots)
}

fn erase(p: &mut Pen, w: &Wordbook, r: D2D_RECT_F, hover: Option<Spot>, spots: &mut Vec<(D2D_RECT_F, Spot)>) -> Result<()> {
    let s = Spot::Act(Act::EraseWords);
    let any = !w.book.words.is_empty();
    p.button(if w.sure { "Oui, tout effacer" } else { "Effacer les mots" }, r, false, hover == Some(s), any)?;
    if any {
        spots.push((r, s));
    }
    Ok(())
}

/// Ce qui est gardé et ce qui ne l'est jamais, avant tout enregistrement.
pub fn draw_consent(p: &mut Pen, w: &Wordbook, hover: Option<Spot>, spots: &mut Vec<(D2D_RECT_F, Spot)>) -> Result<()> {
    p.text("Repérer tes mots difficiles ?", 51.0, 62.0, 1100.0, 42.0, true, Left, INK)?;
    p.text("Déclic remarque les mots où tu hésites pendant que tu écris, pas seulement en exercice.", 51.0, 124.0, 1100.0, 19.0, false, Left, SOFT)?;
    let columns = [
        (51.0, "Ce qui est gardé, sur ce PC", [
            ("Des mots courants d’une liste fixe", "1 600 mots comme « accueil » ou « développer ».".to_string()),
            ("À partir de 3 fois dans la journée", "Un mot tapé une ou deux fois dans la journée n’est jamais écrit.".into()),
            ("Des totaux", "Combien de fois, en combien de temps, où tu bloques, corrigé ou non.".into()),
        ]),
        (660.0, "Ce qui ne l’est jamais", [
            ("Tous les autres mots", "Noms, adresses, mots rares : oubliés aussitôt.".into()),
            ("Quand, où et dans quel ordre", "Ni date, ni application, ni phrase.".into()),
            ("Les sujets sensibles", "Santé, argent, religion, politique : hors de la liste.".into()),
        ]),
    ];
    for (x, title, rows) in &columns {
        p.text(title, *x, 193.0, 569.0, 21.0, true, Left, INK)?;
        for (i, (name, what)) in rows.iter().enumerate() {
            let y = 231.0 + i as f32 * 76.0;
            p.rule(*x, y, 569.0);
            p.text(name, *x, y + 14.0, 569.0, 17.0, true, Left, INK)?;
            p.text(what, *x, y + 40.0, 569.0, 15.0, false, Left, SOFT)?;
        }
    }
    p.rule(51.0, 480.0, 1178.0);
    p.text("Rien dans les champs de mot de passe, les navigateurs ni les terminaux. Tu peux arrêter et tout effacer quand tu veux.", 51.0, 496.0, 1178.0, 15.0, false, Left, SOFT)?;
    let mut x = 51.0;
    for (name, width, spot, main) in [("Oui, repérer", 240.0, Spot::Act(Act::AgreeWords), true), ("Non", 200.0, Spot::Go(Page::Settings), false)] {
        let r = rect(x, 548.0, width, 46.0);
        p.action(name, r, main, hover == Some(spot))?;
        spots.push((r, spot));
        x += width + 16.0;
    }
    // L'option est éteinte, mais des mots d'avant sont encore là.
    if !w.book.words.is_empty() {
        p.text(&format!("Déclic garde encore des totaux sur {}, d’avant l’arrêt.", count(w.book.words.len())), 51.0, 678.0, 900.0, 15.0, false, Left, SOFT)?;
        erase(p, w, rect(1059.0, 672.0, 170.0, 30.0), hover, spots)?;
    }
    if let Some(e) = &w.error {
        p.text(e, 51.0, 640.0, 1100.0, 15.0, false, Left, 0x9E3208)?;
    }
    Ok(())
}
