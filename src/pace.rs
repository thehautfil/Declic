//! Les mots difficiles : ceux qui prennent plus de temps que leurs enchaînements ne l'expliquent.
//!
//! Des doigts lents sur « c puis u » ralentissent tous les mots en « cu ». Si « accueil » est encore
//! plus lent que cela, l'hésitation vient du mot. La pause avant le mot n'est jamais comptée :
//! elle peut venir de tout autre chose.

use crate::exercise::{Spot, Tallies, Tally};
use std::collections::HashMap;

/// Deux frappes qui se suivent dans un même mot du texte.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Step {
    /// Place du caractère dans le texte.
    pub at: usize,
    pub from: u8,
    pub vk: u8,
    pub ms: u64,
}

/// Un passage sur un mot.
pub struct Pass<'a> {
    pub word: String,
    /// Place de la première lettre dans le texte.
    pub start: usize,
    pub steps: &'a [Step],
    pub missed: bool,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Hard {
    pub word: String,
    pub seen: u64,
    pub missed: u64,
    /// Temps en plus de celui attendu, en %. 0 : pas de lenteur nette.
    pub slower: u64,
    /// Nombre de lettres écrites avant l'hésitation, si elle a une place nette.
    pub after: Option<usize>,
}

/// Mots plus courts : trop peu de frappes pour en juger.
const MIN_LETTERS: usize = 4;
/// Il faut avoir vu la personne écrire un peu.
const MIN_STEPS: usize = 80;
/// Un passage nettement lent.
const SLOW_PASS: f64 = 1.2;
/// Un mot qui doit revenir, pour savoir si la lenteur se répète.
const SLOW_ONCE: f64 = 1.35;
/// Une lettre qui bloque, même si le reste du mot va bien : à revoir, puis confirmée à la même place.
const STUCK_ONCE: f64 = 2.5;
const STUCK: f64 = 2.0;
/// Poids de l'estimation plus générale face aux mesures d'un enchaînement.
const PRIOR: f64 = 4.0;
/// Poids maximal des exercices passés.
const PAST: f64 = 10.0;

#[derive(Default, Clone, Copy)]
struct Sum(f64, f64);

impl Sum {
    fn add(&mut self, ms: f64) {
        self.0 += 1.0;
        self.1 += ms;
    }
    fn without(self, o: Option<&Sum>) -> Sum {
        o.map_or(self, |o| Sum(self.0 - o.0, self.1 - o.1))
    }
    fn mean_or(self, prior: f64) -> f64 {
        (self.1 + PRIOR * prior) / (self.0 + PRIOR)
    }
}

#[derive(Default)]
struct Sums {
    all: Sum,
    spots: HashMap<Spot, Sum>,
}

impl Sums {
    fn add(&mut self, s: &Step) {
        let ms = s.ms as f64;
        self.all.add(ms);
        self.spots.entry(Spot::key(s.vk)).or_default().add(ms);
        self.spots.entry(pair(s)).or_default().add(ms);
    }
}

fn pair(s: &Step) -> Spot {
    Spot { first: s.from, second: s.vk, space: false }
}

/// Temps habituels de la personne, dans cet exercice et les précédents.
struct Habit<'a> {
    total: Sums,
    words: HashMap<&'a str, Sums>,
    past: &'a Tallies,
    /// Rythme d'aujourd'hui, comparé aux exercices passés.
    level: f64,
}

impl<'a> Habit<'a> {
    fn new(passes: &'a [Pass], past: &'a Tallies) -> Habit<'a> {
        let (mut total, mut words) = (Sums::default(), HashMap::<&str, Sums>::new());
        let (mut now, mut before) = (0.0, 0.0);
        for p in passes {
            let own = words.entry(&p.word).or_default();
            for s in p.steps {
                total.add(s);
                own.add(s);
                if let Some(t) = past.get(&pair(s)).filter(|t| t.count > 0) {
                    now += s.ms as f64;
                    before += t.ms as f64 / t.count as f64;
                }
            }
        }
        Habit { total, words, past, level: if before > 0.0 { now / before } else { 1.0 } }
    }

    /// Temps attendu, sans compter le mot lui-même : il ne doit pas se servir d'excuse.
    fn expected(&self, word: &str, s: &Step) -> f64 {
        let own = self.words.get(word);
        let all = self.total.all.without(own.map(|o| &o.all));
        let of = |spot: Spot, prior: f64| {
            let mut sum = self.total.spots.get(&spot).copied().unwrap_or_default().without(own.and_then(|o| o.spots.get(&spot)));
            if let Some(Tally { count, ms, .. }) = self.past.get(&spot).filter(|t| t.count > 0) {
                let n = (*count as f64).min(PAST);
                sum = Sum(sum.0 + n, sum.1 + n * *ms as f64 / *count as f64 * self.level);
            }
            sum.mean_or(prior)
        };
        of(pair(s), of(Spot::key(s.vk), all.1 / all.0.max(1.0)))
    }

    /// Temps mis et temps attendu d'un passage.
    fn pass(&self, p: &Pass) -> Option<(f64, f64)> {
        (p.word.chars().count() >= MIN_LETTERS && p.steps.len() >= 2)
            .then(|| p.steps.iter().fold((0.0, 0.0), |a, s| (a.0 + s.ms as f64, a.1 + self.expected(&p.word, s))))
    }
}

fn enough(passes: &[Pass], past: &Tallies) -> bool {
    let before = past.iter().filter(|(s, _)| s.second != 0 && !s.space).map(|(_, t)| t.count as usize).sum::<usize>();
    passes.iter().map(|p| p.steps.len()).sum::<usize>() + before.min(MIN_STEPS / 2) >= MIN_STEPS
}

/// Le dernier passage est-il assez lent pour que le mot revienne ? Une seule fois par mot.
pub fn doubtful(passes: &[Pass], past: &Tallies) -> bool {
    let Some(last) = passes.last() else { return false };
    if !enough(passes, past) || passes.iter().filter(|p| p.word == last.word).count() > 1 {
        return false;
    }
    let habit = Habit::new(passes, past);
    habit.pass(last).is_some_and(|(ms, expected)| ms >= SLOW_ONCE * expected
        || last.steps.iter().any(|s| s.ms as f64 >= STUCK_ONCE * habit.expected(&last.word, s)))
}

/// Les mots difficiles, du pire au moins pire : lents ou ratés, et plus d'une fois.
pub fn hard(passes: &[Pass], past: &Tallies) -> Vec<Hard> {
    let habit = Habit::new(passes, past);
    let judged = enough(passes, past);
    let mut words: HashMap<&str, Vec<&Pass>> = HashMap::new();
    for p in passes.iter().filter(|p| p.word.chars().count() >= MIN_LETTERS) {
        words.entry(&p.word).or_default().push(p);
    }
    let mut out: Vec<(f64, Hard)> = words.into_iter().filter_map(|(word, all)| {
        let missed = all.iter().filter(|p| p.missed).count();
        let times: Vec<_> = all.iter().filter_map(|p| habit.pass(p)).collect();
        let slow = times.iter().filter(|(ms, e)| *ms >= SLOW_PASS * e).count();
        let (ms, expected) = times.iter().fold((0.0, 0.0), |a, t| (a.0 + t.0, a.1 + t.1));
        // Lent à chaque fois, ou presque : un passage lent parmi d'autres ne dit rien.
        let slow = slow >= 2 && slow * 3 >= times.len() * 2 && ms >= SLOW_PASS * expected;
        // Ou bloqué à la même lettre, presque à chaque fois.
        let mut stuck: HashMap<usize, usize> = HashMap::new();
        for p in &all {
            for s in p.steps.iter().filter(|s| s.ms as f64 >= STUCK * habit.expected(word, s)) {
                *stuck.entry(s.at - p.start).or_default() += 1;
            }
        }
        let slow = judged && (slow || ms > expected && stuck.values().any(|n| *n >= 2 && n * 3 >= times.len() * 2));
        let faulty = missed >= 2 && missed * 2 >= all.len();
        if !slow && !faulty {
            return None;
        }
        let excess = if slow { ms / expected - 1.0 } else { 0.0 };
        let after = if slow {
            let mut lost: HashMap<usize, f64> = HashMap::new();
            for p in &all {
                p.steps.iter().for_each(|s| *lost.entry(s.at - p.start).or_default() += s.ms as f64 - habit.expected(word, s));
            }
            let sum: f64 = lost.values().filter(|v| **v > 0.0).sum();
            lost.into_iter().max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0))).filter(|(i, v)| *i > 0 && *v >= sum / 2.0).map(|l| l.0)
        } else {
            None
        };
        let hard = Hard { word: word.into(), seen: all.len() as u64, missed: missed as u64, slower: (excess * 100.0).round() as u64, after };
        Some((excess + missed as f64 / all.len() as f64, hard))
    }).collect();
    out.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.word.cmp(&b.1.word)));
    out.into_iter().map(|o| o.1).collect()
}
