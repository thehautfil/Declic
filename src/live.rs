//! Vitesse en direct, pour le widget. Aucun appel à Windows, et aucune touche : seulement des instants.
//!
//! Même formule que la vitesse « raw » de Monkeytype (frappes / 5 / minutes, chronomètre lancé
//! à la première touche). Sans texte à recopier ni fin de test, on la calcule sur une fenêtre glissante.

use crate::{capture::{Key, Kind}, stats::{MAX_GAP_MS, wpm}};
use std::collections::VecDeque;

/// Temps d'écriture pris en compte : assez pour un chiffre stable, assez peu pour qu'il réagisse.
const WINDOW_MS: u64 = 15_000;
/// Après une pause plus longue, on repart de zéro.
const RESTART_MS: u64 = 5_000;
/// En dessous, le chiffre s'affole.
const MIN_MS: u64 = 2_000;
const MIN_KEYS: u64 = 8;

#[derive(Default)]
pub struct Live {
    /// Temps d'écriture écoulé à chaque frappe, et si elle compte (tout sauf Retour arrière).
    strokes: VecDeque<(u64, bool)>,
    clock: u64,
    last: Option<u64>,
    broken: bool,
}

impl Live {
    pub fn clear(&mut self) {
        *self = Live::default();
    }

    /// Des touches ont été oubliées : le temps écoulé jusqu'à la suivante ne compte pas.
    pub fn break_chain(&mut self) {
        self.broken = true;
    }

    pub fn add(&mut self, batch: &[Key]) {
        for k in batch {
            let gap = self.last.map(|l| k.t.saturating_sub(l));
            if gap.is_none_or(|g| g > RESTART_MS) {
                self.clear();
            } else if let Some(g) = gap.filter(|g| *g <= MAX_GAP_MS && !self.broken) {
                self.clock += g;
            }
            self.broken = false;
            self.last = Some(k.t);
            self.strokes.push_back((self.clock, k.kind != Kind::Backspace));
            while self.strokes.front().is_some_and(|s| self.clock - s.0 > WINDOW_MS) {
                self.strokes.pop_front();
            }
        }
    }

    /// Mots par minute, dès qu'il y a de quoi les calculer.
    pub fn speed(&self) -> Option<u64> {
        let ms = self.clock - self.strokes.front()?.0;
        // La première frappe lance le chronomètre : seules les suivantes tombent dans la durée.
        let keys = self.strokes.iter().skip(1).filter(|s| s.1).count() as u64;
        (ms >= MIN_MS && keys >= MIN_KEYS).then(|| wpm(keys, ms))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `n` touches espacées de `every` ms.
    fn keys(start: u64, n: u64, every: u64, kind: Kind) -> Vec<Key> {
        (0..n).map(|i| Key { t: start + i * every, minute: 0, day: 1, vk: 65, kind, moved: false }).collect()
    }

    #[test]
    fn vitesse_reguliere() {
        let mut l = Live::default();
        assert_eq!(l.speed(), None);
        l.add(&keys(1000, 5, 200, Kind::Char));
        assert_eq!(l.speed(), None, "trop tôt");
        // Une touche toutes les 200 ms : 60 mots/min, quel que soit le découpage en lots.
        l.add(&keys(2000, 20, 200, Kind::Char));
        assert_eq!(l.speed(), Some(60));
        l.add(&keys(6000, 200, 200, Kind::Space));
        assert_eq!(l.speed(), Some(60));
        assert!(l.strokes.len() <= 77, "la mémoire reste bornée");
    }

    #[test]
    fn suit_un_changement_de_rythme() {
        let mut l = Live::default();
        l.add(&keys(0, 200, 200, Kind::Char));
        l.add(&keys(40_000, 170, 100, Kind::Char));
        assert_eq!(l.speed(), Some(120), "l'ancien rythme est sorti de la fenêtre");
    }

    #[test]
    fn pauses() {
        let mut l = Live::default();
        l.add(&keys(0, 21, 200, Kind::Char));
        // 3 s de réflexion : ni temps d'écriture, ni remise à zéro.
        l.add(&keys(7000, 21, 200, Kind::Char));
        assert_eq!(l.speed(), Some(62));
        // Au-delà de 5 s, on repart.
        l.add(&keys(20_000, 3, 200, Kind::Char));
        assert_eq!(l.speed(), None);
    }

    #[test]
    fn retour_arriere_prend_du_temps_sans_compter() {
        let mut l = Live::default();
        l.add(&keys(0, 21, 200, Kind::Char));
        l.add(&keys(4200, 20, 200, Kind::Backspace));
        assert_eq!(l.speed(), Some(30));
    }

    #[test]
    fn touches_oubliees_sans_duree() {
        let mut l = Live::default();
        l.add(&keys(0, 21, 200, Kind::Char));
        l.break_chain();
        l.add(&keys(5500, 21, 200, Kind::Char));
        assert_eq!(l.speed(), Some(62));
        l.clear();
        assert_eq!(l.speed(), None);
    }
}
