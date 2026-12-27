//! File d'attente en mémoire : une touche n'est comptée qu'une fois le champ
//! contrôlé avant ET après la frappe. Sinon elle est oubliée.

use crate::policy::Verdict;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Char,
    Space,
    Enter,
    Backspace,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    /// Horloge monotone, en millisecondes.
    pub t: u64,
    /// Minute UTC depuis 1970.
    pub minute: i64,
    /// Jour local de la frappe (voir `day::day_number`).
    pub day: i64,
    pub vk: u8,
    pub kind: Kind,
    /// Le curseur a pu bouger juste avant : flèche, raccourci ou clic.
    pub moved: bool,
}

/// Au-delà de cette pause, le champ est recontrôlé dès la première touche.
const RECHECK_AFTER_MS: u64 = 400;

/// Attente maximale pendant qu'une liste de suggestions est ouverte.
const MAX_WAIT_MS: u64 = 10_000;

#[derive(Default)]
pub struct Gate {
    generation: u64,
    pending: Vec<Key>,
    /// Champ contrôlé sain avant les touches en attente.
    baseline: Option<Vec<i32>>,
    last_key: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Réponse périmée ou premier contrôle : rien à compter.
    Nothing,
    Commit(Vec<Key>),
    Dropped,
}

impl Gate {
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Ajoute une touche ; renvoie vrai s'il faut contrôler le champ tout de suite.
    pub fn key(&mut self, k: Key) -> bool {
        if self.pending.is_empty() && k.t.saturating_sub(self.last_key) > RECHECK_AFTER_MS {
            self.baseline = None;
        }
        self.last_key = k.t;
        let first = self.pending.is_empty() && self.baseline.is_none();
        self.pending.push(k);
        first
    }

    /// Le focus a bougé. Renvoie vrai si des touches en attente exigent un contrôle.
    pub fn focus_moved(&mut self) -> bool {
        if self.pending.is_empty() {
            self.baseline = None;
        }
        !self.pending.is_empty()
    }

    /// Changement de fenêtre, Tab, pause : on oublie tout ce qui n'est pas confirmé.
    pub fn reset(&mut self) {
        self.generation += 1;
        self.wipe();
        self.baseline = None;
    }

    /// Réponse d'un contrôle demandé à l'instant `asked`.
    pub fn checked(&mut self, generation: u64, asked: u64, verdict: Verdict, id: Vec<i32>) -> Outcome {
        if generation != self.generation {
            return Outcome::Nothing;
        }
        let waited = self.pending.first().map_or(0, |k| asked.saturating_sub(k.t));
        match verdict {
            Verdict::Safe => {}
            // Le champ était sain juste avant : on patiente sans rien compter.
            Verdict::Unsure if self.baseline.is_some() && waited < MAX_WAIT_MS => return Outcome::Nothing,
            _ => {
                self.reset();
                return Outcome::Dropped;
            }
        }
        match &self.baseline {
            None => {
                self.baseline = Some(id);
                Outcome::Nothing
            }
            Some(b) if *b == id => {
                let n = self.pending.iter().take_while(|k| k.t <= asked).count();
                if n == 0 {
                    return Outcome::Nothing;
                }
                let rest = self.pending.split_off(n);
                let done = std::mem::replace(&mut self.pending, rest);
                Outcome::Commit(done)
            }
            Some(_) => {
                self.reset();
                self.baseline = Some(id);
                Outcome::Dropped
            }
        }
    }

    fn wipe(&mut self) {
        for k in &mut self.pending {
            k.vk = 0;
        }
        std::hint::black_box(&self.pending);
        self.pending.clear();
    }
}

/// Classe une touche physique ; `None` si ce n'est pas de l'écriture.
pub fn classify(vk: u16) -> Option<Kind> {
    match vk {
        0x20 => Some(Kind::Space),
        0x0D => Some(Kind::Enter),
        0x08 => Some(Kind::Backspace),
        0x30..=0x39 | 0x41..=0x5A | 0x60..=0x6B | 0x6D..=0x6F => Some(Kind::Char),
        0xBA..=0xC0 | 0xDB..=0xDF | 0xE2 => Some(Kind::Char),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Verdict::*;

    fn k(t: u64) -> Key {
        Key { t, minute: 0, day: 1, vk: 65, kind: Kind::Char, moved: false }
    }

    #[test]
    fn compte_apres_deux_controles_identiques() {
        let mut g = Gate::default();
        assert!(g.key(k(1000)));
        assert!(!g.key(k(1100)));
        assert_eq!(g.checked(0, 1000, Safe, vec![1]), Outcome::Nothing);
        g.key(k(1600));
        // La touche arrivée après la demande attend le contrôle suivant.
        assert_eq!(g.checked(0, 1500, Safe, vec![1]), Outcome::Commit(vec![k(1000), k(1100)]));
        assert!(g.has_pending());
    }

    #[test]
    fn mot_de_passe_puis_entree_rapide_est_oublie() {
        let mut g = Gate::default();
        g.key(k(1000));
        g.key(k(1050));
        assert_eq!(g.checked(0, 1000, Unsafe, vec![9]), Outcome::Dropped);
        assert!(!g.has_pending());
        // Une réponse tardive de l'ancien contexte ne valide rien.
        g.key(k(1200));
        assert_eq!(g.checked(0, 1300, Safe, vec![1]), Outcome::Nothing);
        assert!(g.has_pending());
    }

    #[test]
    fn champ_different_entre_les_deux_controles() {
        let mut g = Gate::default();
        g.key(k(1000));
        g.checked(0, 1000, Safe, vec![1]);
        assert_eq!(g.checked(0, 1500, Safe, vec![2]), Outcome::Dropped);
        assert!(!g.has_pending());
    }

    #[test]
    fn pause_ou_focus_impose_un_nouveau_controle() {
        let mut g = Gate::default();
        g.key(k(1000));
        g.checked(0, 1000, Safe, vec![1]);
        g.checked(0, 1500, Safe, vec![1]);
        assert!(g.key(k(3000)), "après une pause");
        g.checked(0, 3000, Safe, vec![1]);
        g.checked(0, 3100, Safe, vec![1]);
        assert!(!g.focus_moved());
        assert!(g.key(k(3200)), "après un changement de focus");
        assert!(g.focus_moved());
    }

    #[test]
    fn suggestions_ouvertes_mettent_en_attente() {
        let mut g = Gate::default();
        g.key(k(1000));
        assert_eq!(g.checked(0, 1000, Unsure, vec![5]), Outcome::Dropped, "champ jamais contrôlé");
        g.key(k(2000));
        g.checked(1, 2000, Safe, vec![1]);
        assert_eq!(g.checked(1, 2500, Unsure, vec![5]), Outcome::Nothing);
        assert_eq!(g.checked(1, 3000, Safe, vec![1]), Outcome::Commit(vec![k(2000)]));
        g.key(k(2300)); // moins de 400 ms après la précédente
        assert_eq!(g.checked(1, 3500, Unsure, vec![5]), Outcome::Nothing);
        assert_eq!(g.checked(1, 13_200, Unsure, vec![5]), Outcome::Dropped, "attente trop longue");
    }

    #[test]
    fn touches_non_ecrites_ignorees() {
        for vk in [0x09, 0x10, 0x11, 0x1B, 0x25, 0x70, 0x5B, 0xFF] {
            assert_eq!(classify(vk), None);
        }
        assert_eq!(classify(0x41), Some(Kind::Char));
    }
}
