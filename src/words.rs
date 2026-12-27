//! Les mots difficiles dans la frappe de tous les jours : une option, éteinte par défaut.
//!
//! Le mot en cours est comparé, par ses touches, à une liste fixe de mots courants et neutres.
//! S'il n'y est pas, il est effacé aussitôt : ni écrit, ni compté. S'il y est, seuls des totaux
//! en restent, sans date, sans application et sans ordre.

use crate::{capture::{Key, Kind}, exercise::Layout, stats::{MAX_GAP_MS, MAX_REACH_MS}};
use std::{collections::{BTreeMap, HashMap, HashSet}, fs, io, path::Path};

const LIST: &str = include_str!("../assets/mots-neutres.txt");
/// Un mot tapé moins souvent dans la journée n'est jamais écrit sur le disque.
pub const MIN_A_DAY: u32 = 3;
/// Une frappe qui bloque : tant de fois le temps attendu.
const STUCK: f64 = 2.0;
const SLOW: f64 = 1.2;
const FILE: &str = "mots.txt";

#[derive(Clone, Default, PartialEq, Debug)]
pub struct Tally {
    pub seen: u32,
    pub missed: u32,
    /// Passages dont assez d'enchaînements ont un temps habituel connu.
    pub timed: u32,
    pub slow: u32,
    pub ms: u64,
    pub expected: u64,
    /// Lettres où ça bloque, par leur rang dans le mot, et combien de fois.
    pub stuck: BTreeMap<u8, u32>,
}

impl Tally {
    fn merge(&mut self, o: &Tally) {
        self.seen += o.seen;
        self.missed += o.missed;
        self.timed += o.timed;
        self.slow += o.slow;
        self.ms += o.ms;
        self.expected += o.expected;
        o.stuck.iter().for_each(|(k, n)| *self.stuck.entry(*k).or_default() += n);
    }
}

/// Temps habituel de chaque enchaînement, en millisecondes.
pub type Habit = HashMap<(u8, u8), f64>;

struct Shape {
    word: &'static str,
    /// Rang de la lettre que chaque touche écrit : une touche morte en partage une avec la suivante.
    letters: Vec<u8>,
}

/// Suit le mot en cours, en mémoire seulement.
pub struct Watch {
    shapes: HashMap<Vec<u8>, Shape>,
    /// Touches qui écrivent une lettre, et touches mortes.
    letters: [bool; 256],
    dead: [bool; 256],
    longest: usize,
    /// Touches du mot en cours, et temps de chacune s'il compte.
    typed: Vec<(u8, Option<u64>)>,
    /// On ne sait plus où est le curseur : attendre le mot suivant.
    lost: bool,
    missed: bool,
    last: Option<u64>,
    day: i64,
    today: HashMap<&'static str, Tally>,
    /// Mots déjà vus assez souvent aujourd'hui.
    common: HashSet<&'static str>,
    habit: Habit,
    /// Rythme du moment comparé à l'habitude.
    level: f64,
}

impl Watch {
    pub fn new(layout: &Layout) -> Watch {
        let mut w = Watch {
            shapes: HashMap::new(), letters: [false; 256], dead: [false; 256], longest: 0, typed: vec![], lost: true, missed: false,
            last: None, day: 0, today: HashMap::new(), common: HashSet::new(), habit: Habit::new(), level: 1.0,
        };
        w.set_layout(layout);
        w
    }

    pub fn set_layout(&mut self, layout: &Layout) {
        self.lose();
        (self.letters, self.dead) = ([false; 256], [false; 256]);
        for (_, (dead, vk)) in layout.iter().filter(|(c, _)| c.is_alphabetic()) {
            self.letters[*vk as usize] = true;
            if let Some(d) = dead {
                self.letters[*d as usize] = true;
                self.dead[*d as usize] = true;
            }
        }
        self.shapes = LIST.split_whitespace().filter_map(|word| {
            let (mut keys, mut letters) = (vec![], vec![]);
            for (i, c) in word.chars().enumerate() {
                let (dead, vk) = layout.get(&c)?;
                for k in dead.iter().chain([vk]) {
                    keys.push(*k);
                    letters.push(i as u8);
                }
            }
            Some((keys, Shape { word, letters }))
        }).collect();
        self.longest = self.shapes.keys().map(Vec::len).max().unwrap_or(0);
        // Sans autre allocation, l'ancien contenu ne traîne pas ailleurs en mémoire.
        self.typed = Vec::with_capacity(self.longest + 1);
    }

    pub fn set_habit(&mut self, habit: Habit) {
        self.habit = habit;
    }

    fn wipe(&mut self) {
        self.typed.iter_mut().for_each(|t| *t = (0, None));
        std::hint::black_box(&self.typed);
        self.typed.clear();
        self.missed = false;
    }

    /// Le curseur a pu bouger, ou des touches manquent : oublier le mot en cours.
    pub fn lose(&mut self) {
        self.wipe();
        self.lost = true;
        self.last = None;
    }

    pub fn add(&mut self, batch: &[Key]) {
        for k in batch {
            if k.day != self.day {
                // Un mot rare d'hier ne se cumule pas avec celui d'aujourd'hui.
                self.today.clear();
                self.common.clear();
                self.day = k.day;
            }
            if k.moved {
                self.lose();
            }
            let gap = self.last.map(|l| k.t.saturating_sub(l));
            self.last = Some(k.t);
            match k.kind {
                Kind::Backspace => {
                    let Some(gone) = self.typed.pop() else {
                        // On efface dans le mot d'avant.
                        self.lose();
                        continue;
                    };
                    if !self.dead[gone.0 as usize] && self.typed.last().is_some_and(|t| self.dead[t.0 as usize]) {
                        self.typed.pop();
                    }
                    self.missed = true;
                    self.last = None;
                }
                Kind::Char if self.letters[k.vk as usize] => {
                    if self.lost {
                        continue;
                    }
                    let first = self.typed.is_empty();
                    if (!first && gap.is_some_and(|g| g > MAX_GAP_MS)) || self.typed.len() == self.longest {
                        self.lose();
                        continue;
                    }
                    // La pause avant le mot ne compte pas.
                    self.typed.push((k.vk, gap.filter(|_| !first).map(|g| g.min(MAX_REACH_MS))));
                }
                _ => {
                    self.finish();
                    self.lost = false;
                }
            }
        }
    }

    fn finish(&mut self) {
        let steps: Vec<(usize, u64, f64)> = self.typed.windows(2).enumerate()
            .filter_map(|(i, w)| Some((i + 1, w[1].1?, *self.habit.get(&(w[0].0, w[1].0))?))).collect();
        let keys: Vec<u8> = self.typed.iter().map(|t| t.0).collect();
        if let Some(shape) = self.shapes.get(&keys) {
            let t = self.today.entry(shape.word).or_default();
            t.seen += 1;
            t.missed += self.missed as u32;
            // Trop d'enchaînements sans temps habituel : on ne juge pas la vitesse.
            if steps.len() >= 2 && steps.len() * 2 >= keys.len() - 1 {
                let (ms, expected) = steps.iter().fold((0, 0.0), |a, s| (a.0 + s.1, a.1 + s.2 * self.level));
                t.timed += 1;
                t.slow += (ms as f64 >= SLOW * expected) as u32;
                t.ms += ms;
                t.expected += expected.round() as u64;
                for (i, ms, usual) in &steps {
                    if *ms as f64 >= STUCK * usual * self.level {
                        *t.stuck.entry(shape.letters[*i]).or_default() += 1;
                    }
                }
            }
        }
        for (_, ms, usual) in &steps {
            self.level = (self.level + ((*ms as f64 / usual).min(3.0) - self.level) / 150.0).clamp(0.6, 1.8);
        }
        let mut keys = keys;
        keys.iter_mut().for_each(|k| *k = 0);
        std::hint::black_box(&keys);
        self.wipe();
    }

    /// Sort les mots vus assez souvent aujourd'hui. Les autres restent en mémoire.
    pub fn take(&mut self) -> Vec<(&'static str, Tally)> {
        let ready: Vec<_> = self.today.iter().filter(|(w, t)| t.seen >= MIN_A_DAY || self.common.contains(*w)).map(|(w, _)| *w).collect();
        ready.into_iter().map(|w| {
            self.common.insert(w);
            (w, self.today.remove(w).unwrap())
        }).collect()
    }

    /// Remet des totaux dont l'écriture a échoué.
    pub fn restore(&mut self, words: Vec<(&'static str, Tally)>) {
        words.iter().for_each(|(w, t)| self.today.entry(w).or_default().merge(t));
    }
}

// ---- Ce qui est gardé

/// Le contenu de `mots.txt`. Sans fichier, ou illisible : éteint.
#[derive(Default, Clone, PartialEq, Debug)]
pub struct Book {
    pub on: bool,
    pub words: BTreeMap<String, Tally>,
}

const HEADER: &str = "\
# Déclic : les mots courants où tu hésites. Aucun autre mot n'est gardé.
# Tu peux effacer ce fichier : l'option s'éteint et tout est oublié.
# mot | vu | corrigé | mesuré | lent | temps en ms | temps attendu | lettres où ça bloque
";

impl Book {
    pub fn load(folder: &Path) -> Book {
        fs::read_to_string(folder.join(FILE)).map(|s| Book::parse(&s)).unwrap_or_default()
    }

    pub fn parse(s: &str) -> Book {
        let known: HashSet<&str> = LIST.split_whitespace().collect();
        let mut b = Book::default();
        for l in s.lines().filter(|l| !l.starts_with('#')) {
            if let Some(v) = l.strip_prefix("option = ") {
                b.on = v.trim() == "allumée";
                continue;
            }
            let f: Vec<&str> = l.split('|').map(str::trim).collect();
            let n = |i: usize| f.get(i).and_then(|v| v.parse::<u32>().ok());
            if let (true, Some(seen), Some(missed), Some(timed), Some(slow), Some(ms), Some(expected)) = (known.contains(f[0]), n(1), n(2), n(3), n(4), n(5), n(6)) {
                let stuck = f.get(7).map_or(BTreeMap::new(), |v| v.split_whitespace().filter_map(|p| p.split_once(':')).filter_map(|(k, n)| Some((k.parse().ok()?, n.parse().ok()?))).collect());
                b.words.insert(f[0].into(), Tally { seen, missed, timed, slow, ms: ms as u64, expected: expected as u64, stuck });
            }
        }
        b
    }

    fn text(&self) -> String {
        let mut s = format!("{HEADER}option = {}\n", if self.on { "allumée" } else { "éteinte" });
        for (w, t) in &self.words {
            let stuck: Vec<String> = t.stuck.iter().map(|(k, n)| format!("{k}:{n}")).collect();
            s += &format!("{w} | {} | {} | {} | {} | {} | {} | {}\n", t.seen, t.missed, t.timed, t.slow, t.ms, t.expected, stuck.join(" "));
        }
        s
    }

    pub fn save(&self, folder: &Path) -> io::Result<()> {
        // En deux temps : une coupure ne laisse jamais un fichier à moitié écrit.
        let new = folder.join("mots.nouveau.txt");
        fs::write(&new, self.text())?;
        fs::rename(&new, folder.join(FILE))
    }

    pub fn merge(&mut self, words: &[(&'static str, Tally)]) {
        words.iter().for_each(|(w, t)| self.words.entry(w.to_string()).or_default().merge(t));
    }
}

// ---- Ce qui est montré

#[derive(Clone, PartialEq, Debug)]
pub struct Hard {
    pub word: String,
    pub seen: u32,
    pub missed: u32,
    /// Temps en plus de celui attendu, en %. 0 : seulement corrigé souvent.
    pub slower: u32,
    /// Rang de la lettre où ça bloque.
    pub at: Option<usize>,
}

fn judge(word: &str, t: &Tally) -> Option<(f64, Hard)> {
    let excess = if t.expected > 0 { t.ms as f64 / t.expected as f64 - 1.0 } else { 0.0 };
    let place = t.stuck.iter().max_by_key(|(k, n)| (**n, std::cmp::Reverse(**k))).filter(|(_, n)| **n >= 3 && **n * 2 >= t.timed);
    let slow = t.timed >= 3 && (t.slow * 2 >= t.timed && excess >= SLOW - 1.0 || place.is_some() && excess > 0.0);
    let faulty = t.missed >= 3 && t.missed * 3 >= t.seen;
    (slow || faulty).then(|| {
        let slower = if slow { ((excess * 100.0).round() as u32).max(1) } else { 0 };
        let score = if slow { excess } else { 0.0 } + t.missed as f64 / t.seen as f64;
        (score, Hard { word: word.into(), seen: t.seen, missed: t.missed, slower, at: place.filter(|_| slow).map(|p| *p.0 as usize) })
    })
}

/// Du plus difficile au moins difficile.
pub fn hard(b: &Book) -> Vec<Hard> {
    let mut v: Vec<_> = b.words.iter().filter_map(|(w, t)| judge(w, t)).collect();
    v.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.word.cmp(&b.1.word)));
    v.into_iter().map(|h| h.1).collect()
}

fn double(w: &str) -> bool {
    let c: Vec<char> = w.chars().collect();
    c.windows(2).any(|p| p[0] == p[1] && !"aeiouy".contains(p[0]))
}

/// Ce que les mots difficiles ont en commun : (famille, difficiles, vus assez souvent).
pub fn families(b: &Book) -> Vec<(&'static str, usize, usize)> {
    let of: [(&str, fn(&str) -> bool); 4] = [
        ("Doubles consonnes", double),
        ("Accents", |w| !w.is_ascii()),
        ("Fins en « -tion »", |w| w.ends_with("tion") || w.ends_with("sion")),
        ("Mots longs", |w| w.chars().count() >= 9),
    ];
    let known: Vec<_> = b.words.iter().filter(|(_, t)| t.seen >= 3).collect();
    let mut out: Vec<_> = of.into_iter().map(|(name, is)| {
        let of: Vec<_> = known.iter().filter(|(w, _)| is(w)).collect();
        (name, of.iter().filter(|(w, t)| judge(w, t).is_some()).count(), of.len())
    }).filter(|(_, hard, all)| *hard > 0 && *all >= 3).collect();
    out.sort_by(|a, b| (b.1 * a.2).cmp(&(a.1 * b.2)));
    out.truncate(3);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout() -> Layout {
        let mut l: Layout = ('a'..='z').map(|c| (c, (None, c.to_ascii_uppercase() as u8))).collect();
        l.insert('é', (None, b'2'));
        l.insert('è', (None, b'7'));
        l.insert('ê', (Some(0xDD), b'E'));
        l
    }
    /// `<` corrige, `|` déplace le curseur, `.` ponctue ; `…` ajoute une hésitation.
    fn keys(s: &str, day: i64) -> Vec<Key> {
        let (l, mut t, mut moved, mut out) = (layout(), 0, false, vec![]);
        for c in s.chars() {
            t += 100;
            match c {
                '|' => { moved = true; continue }
                '…' => { t += 400; continue }
                _ => {}
            }
            let mut push = |vk: u8, kind: Kind| out.push(Key { t, minute: 0, day, vk, kind, moved: std::mem::take(&mut moved) });
            match c {
                ' ' => push(0x20, Kind::Space),
                '<' => push(8, Kind::Backspace),
                '.' => push(0xBE, Kind::Char),
                c => {
                    let (dead, vk) = l[&c];
                    if let Some(d) = dead { push(d, Kind::Char); }
                    push(vk, Kind::Char);
                }
            }
        }
        out
    }
    fn watch() -> Watch {
        let mut w = Watch::new(&layout());
        w.set_habit((0..=255u8).flat_map(|a| (0..=255u8).map(move |b| ((a, b), 100.0))).collect());
        w
    }
    fn seen(s: &str) -> Vec<(&'static str, u32)> {
        let mut w = watch();
        w.add(&keys(s, 1));
        let mut v: Vec<_> = w.today.iter().map(|(w, t)| (*w, t.seen)).collect();
        v.sort();
        v
    }

    #[test]
    fn seuls_les_mots_de_la_liste() {
        assert_eq!(seen(" accueil dupont motdepasse accueil. problème"), [("accueil", 2)], "le dernier mot n'est pas fini");
        // Un mot collé à autre chose n'est pas ce mot.
        assert_eq!(seen(" xaccueil accueilx accueilé "), []);
        // Le tout premier mot : on ne sait pas s'il est entier.
        assert_eq!(seen("accueil problème "), [("problème", 1)]);
        assert_eq!(seen(" fenêtre "), [("fenêtre", 1)]);
    }

    #[test]
    fn jamais_deux_bouts_colles() {
        assert_eq!(seen(" acc|ueil accueil "), [("accueil", 1)]);
        let mut w = watch();
        w.add(&keys(" acc", 1));
        w.lose();
        w.add(&keys("ueil ", 1));
        assert!(w.today.is_empty() && w.typed.is_empty());
        // Une pause de plus de deux secondes : le curseur a pu bouger.
        assert_eq!(seen(" acc……………ueil "), []);
        // Effacer jusque dans le mot d'avant.
        assert_eq!(seen(" accueil x<<ueil "), [("accueil", 1)]);
    }

    #[test]
    fn moins_de_trois_fois_par_jour_jamais_sorti() {
        let mut w = watch();
        w.add(&keys(" accueil accueil ", 1));
        assert!(w.take().is_empty());
        w.add(&keys("accueil problème problème ", 2));
        assert!(w.take().is_empty(), "les jours ne se cumulent pas");
        w.add(&keys("accueil accueil ", 2));
        let out = w.take();
        assert_eq!((out.len(), out[0].0, out[0].1.seen), (1, "accueil", 3));
        // Une fois courant, il se cumule jusqu'au soir ; une écriture ratée ne perd rien.
        w.restore(out);
        w.add(&keys("accueil ", 2));
        assert_eq!(w.take()[0].1.seen, 4);
        w.add(&keys(" accueil ", 3));
        assert!(w.take().is_empty());
    }

    #[test]
    fn correction_blocage_et_rythme() {
        let mut w = watch();
        w.add(&keys(" accx<ueil acc…ueil acc…ueil acc…ueil toujours toujours toujours fenx<être ", 1));
        assert_eq!(w.today["fenêtre"].missed, 1);
        let mut b = Book { on: true, ..Default::default() };
        b.merge(&w.take());
        let h = hard(&b);
        assert_eq!((h.len(), h[0].word.as_str(), h[0].seen, h[0].missed, h[0].at), (1, "accueil", 4, 1, Some(3)));
        assert!(h[0].slower > 30, "{h:?}");
        // Un jour lent partout ne rend pas les mots difficiles.
        let mut w = watch();
        let slow: Vec<Key> = keys(&" toujours fenêtre problème".repeat(40), 1).into_iter().map(|k| Key { t: k.t * 3 / 2, ..k }).collect();
        w.add(&slow);
        w.take();
        w.add(&slow);
        let mut b = Book::default();
        b.merge(&w.take());
        assert_eq!(hard(&b), []);
        // Sans temps habituel : compté, pas jugé.
        let mut w = Watch::new(&layout());
        w.add(&keys(" accueil ", 1));
        assert_eq!((w.today["accueil"].seen, w.today["accueil"].timed), (1, 0));
    }

    #[test]
    fn fichier_relu_a_l_identique() {
        assert!(!Book::parse("").on && !Book::parse("option = n'importe quoi").on, "éteint dans le doute");
        let t = Tally { seen: 9, missed: 4, timed: 8, slow: 6, ms: 9000, expected: 6000, stuck: [(3, 5), (6, 1)].into() };
        let b = Book { on: true, words: [("accueil".to_string(), t.clone()), ("bientôt".to_string(), Tally::default())].into() };
        assert_eq!(Book::parse(&b.text()), b);
        // Un mot ajouté à la main hors de la liste n'est pas repris.
        assert!(Book::parse("option = allumée\ndupont | 1 | 0 | 0 | 0 | 0 | 0 |\n").words.is_empty());
        let same = |w: &str| (w.to_string(), t.clone());
        let b = Book { on: true, words: [same("accueil"), same("apporter"), same("problème"), ("personne".to_string(), Tally { seen: 5, ..Default::default() })].into() };
        assert_eq!(families(&b), [("Doubles consonnes", 2, 3)]);
    }

    #[test]
    fn liste_propre() {
        let all: Vec<&str> = LIST.split_whitespace().collect();
        assert_eq!(all.iter().collect::<HashSet<_>>().len(), all.len());
        assert!(all.iter().all(|w| w.chars().count() >= 4 && w.chars().all(|c| c.is_lowercase())));
        for w in ["santé", "maladie", "banque", "église", "avocat", "politique", "guerre", "mort", "salaire", "secret", "amour", "boire", "origine", "orientation", "relation", "opération", "traitement", "tentative", "opinion", "genre", "employé", "compte", "noël", "sobre"] {
            assert!(!all.contains(&w), "{w}");
        }
    }
}
