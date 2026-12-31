//! L'écran sans la souris : Tab d'un bouton à l'autre, une lettre par page, et la page qui les liste.
//!
//! Le bouton visé au clavier est celui « survolé » : chaque page sait déjà le montrer. Un contour s'ajoute.

use super::{Align::*, GROUND, INK, LEVELS, EDGE, Page, Pen, SOFT, Screen, Spot, rect, settings::{Act, Settings, switch}};
use declic::exercise::Drill;
use windows::{Win32::Graphics::Direct2D::{Common::*, *}, core::Result};

/// Exercices, dans l'ordre des chiffres.
pub const DRILLS: [Drill; 5] = [Drill::Words, Drill::Links, Drill::Quotes, Drill::Review, Drill::Own];

/// Les touches du clavier dessiné et les jours de la courbe forment un seul arrêt chacun : les flèches vont de l'un à l'autre.
fn group(s: &Spot) -> u8 {
    match s {
        Spot::Key(_) => 1,
        Spot::Point(_) => 2,
        _ => 0,
    }
}

fn header(r: &D2D_RECT_F) -> bool {
    r.top < 62.0
}

/// Arrêts de Tab : l'en-tête de gauche à droite, puis la page dans l'ordre où elle est dessinée.
fn stops(spots: &[(D2D_RECT_F, Spot)], current: Option<usize>) -> Vec<usize> {
    let mut order: Vec<usize> = (0..spots.len()).collect();
    order.sort_by(|a, b| {
        let place = |i: usize| if header(&spots[i].0) { spots[i].0.left } else { 10_000.0 + i as f32 };
        place(*a).total_cmp(&place(*b))
    });
    let mut seen = [false; 3];
    order.into_iter().filter_map(|i| {
        let g = group(&spots[i].1);
        if g == 0 {
            return Some(i);
        }
        if std::mem::replace(&mut seen[g as usize], true) {
            return None;
        }
        // Sur la courbe, le dernier jour d'abord.
        current.filter(|c| group(&spots[*c].1) == g).or_else(|| if g == 2 { spots.iter().rposition(|s| group(&s.1) == g) } else { Some(i) })
    }).collect()
}

/// Bouton visé après un nouveau dessin : le même, ou la flèche restée à la même place.
fn find(spots: &[(D2D_RECT_F, Spot)], spot: Option<Spot>, place: Option<D2D_RECT_F>) -> Option<usize> {
    let same = |s: &(D2D_RECT_F, Spot)| Some(s.1) == spot;
    let there = |s: &(D2D_RECT_F, Spot)| Some(s.0) == place;
    spots.iter().position(|s| same(s) && there(s)).or_else(|| spots.iter().position(same)).or_else(|| spots.iter().position(|s| there(s) && header(&s.0)))
}

impl Screen {
    fn focused(&self) -> Option<usize> {
        if self.keys { find(&self.spots, self.hover, self.place) } else { None }
    }

    fn focus(&mut self, i: Option<usize>) {
        self.hover = i.map(|i| self.spots[i].1);
        self.place = i.map(|i| self.spots[i].0);
    }

    /// Après un dessin : retrouve le bouton visé. Vrai s'il faut redessiner.
    pub fn refocus(&mut self) -> bool {
        if !self.keys {
            return false;
        }
        let was = self.hover;
        self.focus(self.focused());
        self.hover != was
    }

    /// Contour du bouton visé.
    pub fn ring(&self, t: &ID2D1HwndRenderTarget, brush: &ID2D1SolidColorBrush) {
        let Some(r) = self.focused().map(|i| self.spots[i].0) else { return };
        let r = D2D_RECT_F { left: r.left - 4.5, top: r.top - 4.5, right: r.right + 4.5, bottom: r.bottom + 6.5 };
        unsafe {
            for (width, c) in [(5.0, GROUND), (2.5, INK)] {
                brush.SetColor(&super::color(c));
                t.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: 11.0, radiusY: 11.0 }, brush, width, None);
            }
        }
    }

    pub fn tab(&mut self, back: bool) {
        let current = self.focused();
        let stops = stops(&self.spots, current);
        if stops.is_empty() {
            return;
        }
        let n = stops.len();
        let next = match current.and_then(|c| stops.iter().position(|s| *s == c)) {
            Some(i) => (i + if back { n - 1 } else { 1 }) % n,
            None => if back { n - 1 } else { 0 },
        };
        self.keys = true;
        self.focus(Some(stops[next]));
    }

    /// Flèches : dans un groupe, d'un élément à l'autre ; sinon, page précédente ou suivante.
    pub fn arrow(&mut self, x: i32, y: i32) {
        let group = self.focused().map(|i| (i, group(&self.spots[i].1))).filter(|g| g.1 != 0);
        let Some((i, g)) = group else {
            if let Some(page) = self.around[(x > 0) as usize].filter(|_| x != 0) {
                self.go(page);
            }
            return;
        };
        let mates: Vec<usize> = (0..self.spots.len()).filter(|k| self::group(&self.spots[*k].1) == g).collect();
        let at = mates.iter().position(|k| *k == i).unwrap_or(0);
        let next = if y == 0 {
            mates.get((at as i32 + x).max(0) as usize).copied()
        } else {
            // La touche la plus proche dans la rangée d'à côté.
            let middle = |k: usize| self.spots[k].0.left + self.spots[k].0.right;
            let down = |k: usize| (self.spots[k].0.top - self.spots[i].0.top) * y as f32;
            mates.into_iter().filter(|k| down(*k) > 1.0).min_by(|a, b| {
                let far = |k: usize| down(k) * 10.0 + (middle(k) - middle(i)).abs();
                far(*a).total_cmp(&far(*b))
            })
        };
        if next.is_some() {
            self.focus(next);
        }
    }

    /// Entrée ou Espace sur le bouton visé. Entrée seule fait ce que la page propose d'abord.
    fn press(&mut self, enter: bool) {
        if let Some(i) = self.focused() {
            let spot = self.spots[i].1;
            self.activate(spot);
            // Effacer se confirme : le second appui ne doit pas être le même geste.
            match spot {
                Spot::Act(Act::Erase) => (self.hover, self.place) = (Some(Spot::Act(Act::Keep)), None),
                Spot::Act(Act::EraseWords) => self.focus(None),
                _ => {}
            }
        } else if enter {
            match self.page {
                Page::Train => self.start(self.training.advice()),
                Page::Result => if let Some(d) = self.training.finished() { self.start(d) },
                // Rangée des boutons de l'accueil : le premier.
                Page::Welcome(_) => if let Some(s) = self.spots.iter().find(|s| s.0.top == 600.0).map(|s| s.1) { self.activate(s) },
                _ => {}
            }
        }
    }

    /// Lettre tapée hors exercice, et touche physique : les chiffres d'un clavier français demandent Maj.
    pub fn shortcut(&mut self, t: u64, c: char, vk: u8) {
        if self.training.calm.as_mut().is_some_and(|k| !k.wanted(t)) {
            return;
        }
        self.training.calm = None;
        let digit = match (c.to_digit(10), vk) {
            (Some(d), _) => d as usize,
            (_, 0x31..=0x39) => vk as usize - 0x30,
            _ => 0,
        };
        let page = match c.to_ascii_lowercase() {
            '\r' => return self.press(true),
            ' ' => return self.press(false),
            // L'accueil se suit pas à pas.
            _ if matches!(self.page, Page::Welcome(_)) => return,
            '?' if self.page == Page::Shortcuts => self.back,
            '?' => Page::Shortcuts,
            'a' => Page::Today,
            'h' => Page::History { year: false, end: None },
            's' => Page::Week(None),
            'e' => Page::Train,
            'm' if self.words.book.on => Page::Words,
            'r' => Page::Settings,
            _ if self.page == Page::Train && (1..=DRILLS.len()).contains(&digit) => {
                let drill = DRILLS[digit - 1];
                return self.activate(if drill == Drill::Own && !self.training.has_text() { Spot::PickText } else { Spot::Start(drill) });
            }
            _ => return,
        };
        self.go(page);
    }
}

/// Petite touche dessinée ; renvoie sa largeur.
pub fn cap(p: &mut Pen, s: &str, x: f32, y: f32) -> Result<f32> {
    let w = if s.chars().count() < 2 { 28.0 } else { 22.0 + s.chars().count() as f32 * 8.5 };
    let r = rect(x, y, w, 26.0);
    p.boxed(D2D_RECT_F { top: r.top + 3.0, bottom: r.bottom + 3.0, ..r }, 6.0, EDGE);
    p.boxed(r, 6.0, LEVELS[0].0);
    p.cap(s, r, 14.0, true, INK)?;
    Ok(w)
}

pub fn draw(p: &mut Pen, words: bool, s: &Settings, hover: Option<Spot>, spots: &mut Vec<(D2D_RECT_F, Spot)>) -> Result<()> {
    p.text("Tout Déclic au clavier.", 51.0, 62.0, 1100.0, 42.0, true, Left, INK)?;
    let mut pages = vec![(&["A"][..], "Aujourd’hui"), (&["H"], "Historique"), (&["S"], "Ta semaine"), (&["E"], "S’entraîner"), (&["R"], "Réglages")];
    if words {
        pages.insert(4, (&["M"], "Tes mots difficiles"));
    }
    for (x, y, title, rows) in [
        (51.0, 167.0, "Aller à une page", pages),
        (660.0, 167.0, "Partout", vec![
            (&["Tab"][..], "Bouton suivant, avec Maj pour le précédent"),
            (&["Entrée", "Espace"], "Activer le bouton entouré"),
            (&["‹", "›"], "Flèches : jour, semaine ou période d’à côté"),
            (&["Échap"], "Revenir en arrière, puis fermer"),
            (&["?"], "Afficher ou quitter cette page"),
        ]),
        (51.0, 507.0, "Dans « S’entraîner »", vec![
            (&["1", "2", "3", "4", "5"][..], "Lancer un exercice par son numéro"),
            (&["Entrée"], "Lancer l’exercice conseillé"),
        ]),
        (660.0, 507.0, "Pendant et après un exercice", vec![
            (&["Espace", "Entrée"][..], "Manche suivante"),
            (&["Échap"], "Arrêter l’exercice"),
            (&["Entrée"], "Une fois fini : recommencer"),
        ]),
    ] {
        p.text(title, x, y, 569.0, 21.0, true, Left, INK)?;
        for (i, (keys, what)) in rows.into_iter().enumerate() {
            let y = y + 41.0 + i as f32 * 46.0;
            p.rule(x, y, 569.0);
            let mut left = x;
            for k in keys {
                left += 6.0 + cap(p, k, left, y + 9.0)?;
            }
            p.text(what, x + 190.0, y + 12.0, 379.0, 17.0, false, Left, SOFT)?;
        }
    }
    let (y, works) = (692.0, s.running.map(|r| r.2));
    p.rule(51.0, y, 1178.0);
    let mut left = 51.0;
    for k in crate::hotkey::NAMES {
        left += 6.0 + cap(p, k, left, y + 14.0)?;
    }
    p.text("Ouvrir Déclic depuis n’importe quelle application", 241.0, y + 6.0, 900.0, 17.0, true, Left, INK)?;
    p.text(match works {
        None => "Déclic ne tourne pas en ce moment.",
        Some(false) if s.hotkey => "Impossible : un autre logiciel utilise déjà ces touches.",
        _ => "Même quand cette fenêtre est fermée. Déclic n’écoute pas le clavier pour autant.",
    }, 241.0, y + 28.0, 900.0, 15.0, false, Left, SOFT)?;
    let act = Spot::Act(Act::Hotkey);
    switch(p, 1183.0, y + 14.0, works == Some(true), works.is_some(), hover == Some(act));
    if works.is_some() {
        spots.push((rect(51.0, y + 3.0, 1178.0, 48.0), act));
    }
    p.text("Dans un exercice, les lettres servent seulement à taper.", 51.0, 753.0, 1100.0, 15.0, false, Left, SOFT)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordre_de_tab() {
        let at = |x: f32, y: f32, s: Spot| (rect(x, y, 10.0, 10.0), s);
        let go = |d| Spot::Go(Page::Day(d));
        // En-tête dessiné de droite à gauche, puis trois points de la courbe et un bouton.
        let v = vec![at(900.0, 34.0, go(1)), at(700.0, 34.0, go(2)), at(100.0, 200.0, Spot::Point(0)), at(200.0, 200.0, Spot::Point(1)), at(300.0, 200.0, Spot::Point(2)), at(51.0, 600.0, go(1))];
        assert_eq!(stops(&v, None), [1, 0, 4, 5]);
        assert_eq!(stops(&v, Some(3)), [1, 0, 3, 5], "la courbe garde sa place");
        // Deux boutons vers la même page : la place les distingue.
        assert_eq!((find(&v, Some(go(1)), Some(v[5].0)), find(&v, Some(go(1)), None)), (Some(5), Some(0)));
        // La flèche d'en-tête change de date sans bouger ; ailleurs, la place ne suffit pas.
        assert_eq!((find(&v, Some(go(9)), Some(v[1].0)), find(&v, Some(go(9)), Some(v[5].0))), (Some(1), None));
        assert_eq!(find(&v, None, None), None);
    }
}
