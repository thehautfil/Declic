//! Transforme les touches confirmées en totaux. Aucune suite de touches n'est gardée.

use crate::{capture::{Key, Kind}, policy::Mode};
use std::collections::HashMap;

/// Une pause plus longue ne compte pas comme du temps d'écriture.
pub const MAX_GAP_MS: u64 = 2000;
/// Au-delà, c'est une hésitation, pas la vitesse du doigt : exclu du détail par touche.
pub const MAX_REACH_MS: u64 = 700;
/// Un enchaînement plus rare dans la journée n'est jamais écrit sur le disque :
/// il pourrait aider à reconstituer un texte tapé une seule fois.
pub const MIN_PAIR_COUNT: u32 = 10;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Volume {
    pub keys: u32,
    pub words: u32,
    pub corrections: u32,
    pub active_ms: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Timing {
    pub count: u32,
    pub total_ms: u64,
    pub corrected: u32,
}

#[derive(Default)]
pub struct Totals {
    pub minutes: HashMap<(i64, String), Volume>,
    /// Par (jour, disposition, touche).
    pub keys: HashMap<(i64, i64, u8), Timing>,
    /// Par (jour, disposition, première, seconde).
    pub pairs: HashMap<(i64, i64, u8, u8), Timing>,
    /// Disposition du clavier, voir `keymap`. En changer demande `break_chain`.
    pub layout: i64,
    /// Jour de la dernière touche.
    day: i64,
    last: Option<Key>,
    in_word: bool,
}

/// Vitesse en mots par minute, un mot valant cinq touches.
pub fn wpm(keys: u64, active_ms: u64) -> u64 {
    if active_ms < 1000 { 0 } else { (keys * 12_000 + active_ms / 2) / active_ms }
}

impl Totals {
    pub fn is_empty(&self) -> bool {
        self.minutes.is_empty()
    }

    /// Des touches ont été oubliées : ne pas relier ce qui précède à ce qui suit.
    pub fn break_chain(&mut self) {
        self.last = None;
        self.in_word = false;
    }

    pub fn add(&mut self, app: &str, mode: Mode, batch: &[Key]) {
        for &k in batch {
            self.day = k.day;
            let gap = self.last.map(|l| k.t.saturating_sub(l.t)).filter(|g| *g <= MAX_GAP_MS);
            let v = self.minutes.entry((k.minute, app.to_string())).or_default();
            v.active_ms += gap.unwrap_or(0);
            match k.kind {
                Kind::Backspace => v.corrections += 1,
                Kind::Char => {
                    v.keys += 1;
                    self.in_word = true;
                }
                Kind::Space | Kind::Enter => {
                    v.keys += 1;
                    v.words += self.in_word as u32;
                    self.in_word = false;
                }
            }
            if mode == Mode::Full {
                self.detail(k, gap);
            }
            self.last = Some(k);
        }
    }

    fn detail(&mut self, k: Key, gap: Option<u64>) {
        let (Some(last), Some(gap)) = (self.last, gap) else { return };
        match (last.kind, k.kind) {
            (Kind::Char, Kind::Backspace) => self.keys.entry((last.day, self.layout, last.vk)).or_default().corrected += 1,
            (Kind::Backspace, _) | (_, Kind::Backspace | Kind::Enter) => {}
            (from, Kind::Char) if gap <= MAX_REACH_MS => {
                let t = self.keys.entry((k.day, self.layout, k.vk)).or_default();
                t.count += 1;
                t.total_ms += gap;
                if from == Kind::Char {
                    let p = self.pairs.entry((k.day, self.layout, last.vk, k.vk)).or_default();
                    p.count += 1;
                    p.total_ms += gap;
                }
            }
            _ => {}
        }
    }

    /// Sort ce qui peut être écrit. Les enchaînements rares du jour restent en mémoire ;
    /// ceux d'un jour terminé sont oubliés, sans être reportés sur le lendemain.
    pub fn take(&mut self) -> Totals {
        let mut out = Totals {
            minutes: std::mem::take(&mut self.minutes),
            keys: std::mem::take(&mut self.keys),
            ..Default::default()
        };
        let today = self.day;
        self.pairs.retain(|pair, t| {
            let ready = t.count >= MIN_PAIR_COUNT;
            if ready {
                out.pairs.insert(*pair, *t);
            }
            !ready && pair.0 == today
        });
        out
    }

    /// Remet des totaux dont l'écriture a échoué.
    pub fn restore(&mut self, t: Totals) {
        for (k, v) in t.minutes {
            let e = self.minutes.entry(k).or_default();
            e.keys += v.keys;
            e.words += v.words;
            e.corrections += v.corrections;
            e.active_ms += v.active_ms;
        }
        let merge = |e: &mut Timing, v: Timing| {
            e.count += v.count;
            e.total_ms += v.total_ms;
            e.corrected += v.corrected;
        };
        for (k, v) in t.keys {
            merge(self.keys.entry(k).or_default(), v);
        }
        for (k, v) in t.pairs {
            merge(self.pairs.entry(k).or_default(), v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str, start: u64, step: u64) -> Vec<Key> {
        s.chars().enumerate().map(|(i, c)| Key {
            t: start + i as u64 * step,
            minute: 7,
            moved: false,
            day: 1,
            vk: match c { '<' => 8, c => c.to_ascii_uppercase() as u8 },
            kind: match c { ' ' => Kind::Space, '\n' => Kind::Enter, '<' => Kind::Backspace, _ => Kind::Char },
        }).collect()
    }
    fn vol(t: &Totals) -> Volume {
        t.minutes[&(7, "a".to_string())]
    }

    #[test]
    fn vitesse_et_mots() {
        let mut t = Totals::default();
        t.add("a", Mode::Counts, &text("bonjour  toi\n", 0, 200));
        assert_eq!(vol(&t), Volume { keys: 13, words: 2, corrections: 0, active_ms: 2400 });
        assert_eq!(wpm(500, 60_000), 100);
        assert_eq!(wpm(3, 0), 0);
        assert!(t.keys.is_empty() && t.pairs.is_empty(), "compteurs seulement");
    }

    #[test]
    fn longue_pause_exclue_et_lots_relies() {
        let mut t = Totals::default();
        t.add("a", Mode::Full, &text("ab", 0, 100));
        t.add("a", Mode::Full, &text("cd", 200, 100));
        t.add("a", Mode::Full, &text("e", 60_000, 0));
        assert_eq!(vol(&t).active_ms, 300);
        t.break_chain();
        t.add("a", Mode::Full, &text("f", 60_100, 0));
        assert_eq!(vol(&t).active_ms, 300);
    }

    #[test]
    fn correction_attribuee_a_la_touche() {
        let mut t = Totals::default();
        t.add("a", Mode::Full, &text("ax<b", 0, 100));
        assert_eq!(t.keys[&(1, 0, b'X')].corrected, 1);
        assert_eq!(vol(&t).corrections, 1);
        assert!(!t.pairs.contains_key(&(1, 0, b'X', b'B')) && !t.keys.contains_key(&(1, 0, b'B')));
    }

    #[test]
    fn hesitation_exclue_du_detail() {
        let mut t = Totals::default();
        t.add("a", Mode::Full, &text("ab", 0, 1500));
        assert_eq!(vol(&t).active_ms, 1500);
        assert!(t.keys.is_empty() && t.pairs.is_empty());
    }

    #[test]
    fn enchainement_rare_jamais_ecrit() {
        let mut t = Totals::default();
        t.add("a", Mode::Full, &text("secret", 0, 100));
        assert!(t.take().pairs.is_empty());
        for i in 0..9 {
            t.break_chain();
            t.add("a", Mode::Full, &text("se", 10_000 * (i + 1), 100));
        }
        let out = t.take();
        assert_eq!(out.pairs.len(), 1);
        assert_eq!(out.pairs[&(1, 0, b'S', b'E')].count, 10);
    }

    #[test]
    fn dispositions_separees() {
        let mut t = Totals::default();
        for layout in [5, 6] {
            t.layout = layout;
            for i in 0..12 {
                t.break_chain();
                t.add("a", Mode::Full, &text("se", 10_000 * i, 100 * layout as u64 - 400));
            }
        }
        let out = t.take();
        assert_eq!((out.keys[&(1, 5, b'E')].total_ms, out.keys[&(1, 6, b'E')].total_ms), (1200, 2400));
        assert_eq!((out.pairs[&(1, 5, b'S', b'E')].count, out.pairs[&(1, 6, b'S', b'E')].count), (12, 12));
        assert_eq!(vol(&out).keys, 48, "la vitesse, elle, reste commune");
    }

    #[test]
    fn enchainement_rare_juge_jour_par_jour() {
        let mut t = Totals::default();
        let type_se = |t: &mut Totals, day, times: u64| for i in 0..times {
            t.break_chain();
            let keys: Vec<_> = text("se", 10_000 * i, 100).into_iter().map(|k| Key { day, ..k }).collect();
            t.add("a", Mode::Full, &keys);
        };
        type_se(&mut t, 1, 9);
        assert!(t.take().pairs.is_empty());
        // 9 hier et 9 aujourd'hui : aucun des deux jours n'atteint 10.
        type_se(&mut t, 2, 9);
        let out = t.take();
        assert!(out.pairs.is_empty());
        assert_eq!(out.keys[&(2, 0, b'E')].count, 9);
        assert!(!t.pairs.contains_key(&(1, 0, b'S', b'E')), "la veille est oubliée");
        type_se(&mut t, 2, 1);
        assert_eq!(t.take().pairs[&(2, 0, b'S', b'E')].count, 10);
        // Même lot : un jour écrit, l'autre non.
        type_se(&mut t, 3, 10);
        type_se(&mut t, 4, 3);
        assert_eq!(t.take().pairs.into_keys().collect::<Vec<_>>(), [(3, 0, b'S', b'E')]);
    }

    #[test]
    fn mot_a_cheval_sur_minuit() {
        let mut t = Totals::default();
        let mut k = text("ab<", 0, 100);
        k[2].day = 2;
        t.add("a", Mode::Full, &k);
        assert_eq!((t.keys[&(1, 0, b'B')].count, t.keys[&(1, 0, b'B')].corrected), (1, 1));
    }

    #[test]
    fn echec_d_ecriture_sans_perte() {
        let mut t = Totals::default();
        t.add("a", Mode::Full, &text("abc", 0, 100));
        let out = t.take();
        assert!(t.is_empty());
        t.restore(out);
        assert_eq!(vol(&t).keys, 3);
        assert_eq!(t.keys[&(1, 0, b'B')].count, 1);
    }
}
