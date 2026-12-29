//! Les exercices : choix du texte, suivi de la frappe, et l'objectif tiré des mesures.
//! Aucun appel à Windows ici, pour que tout soit testable.
//!
//! Le texte est connu d'avance : seuls des totaux par touche et par enchaînement en sortent.

use crate::{day::{MIN_KEY_COUNT, key_name}, pace::{self, Hard, Pass, Step}, stats::{MAX_GAP_MS, MAX_REACH_MS, wpm}};
use std::collections::{HashMap, HashSet};

/// Langue des textes à taper. Le reste de l'écran est toujours en français.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Lang {
    #[default]
    French = 0,
    English = 1,
}

impl Lang {
    pub fn words(self) -> &'static str {
        match self {
            Lang::French => include_str!("../assets/mots.txt"),
            Lang::English => include_str!("../assets/mots-en.txt"),
        }
    }

    /// Une citation par ligne : « Auteur, Œuvre|texte ».
    pub fn quotes(self) -> &'static str {
        match self {
            Lang::French => include_str!("../assets/citations.txt"),
            Lang::English => include_str!("../assets/citations-en.txt"),
        }
    }

    /// Touches et enchaînements que les mots de cette langue font travailler.
    pub fn reach(self, layout: &Layout) -> HashSet<Spot> {
        let mut out = HashSet::new();
        let (mut starts, mut ends) = (HashSet::new(), HashSet::new());
        for w in self.words().split_whitespace().filter(|w| typable(w, layout)) {
            let s = spots(w, layout);
            let keys: Vec<u8> = s.iter().filter(|s| s.second == 0).map(|s| s.first).collect();
            starts.insert(keys[0]);
            ends.insert(keys[keys.len() - 1]);
            out.extend(s);
        }
        out.extend(ends.iter().flat_map(|a| starts.iter().map(|b| Spot { first: *a, second: *b, space: true })));
        out
    }
}

/// Durée d'un exercice : des manches de quelques minutes, avec une pause entre elles.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Plan {
    pub rounds: u64,
    pub minutes: u64,
}

/// Durées proposées dans les réglages.
pub const PLANS: [Plan; 4] = [Plan { rounds: 1, minutes: 1 }, Plan { rounds: 3, minutes: 1 }, Plan { rounds: 5, minutes: 1 }, Plan { rounds: 1, minutes: 3 }];

impl Default for Plan {
    fn default() -> Plan {
        PLANS[1]
    }
}

impl Plan {
    /// « 3 × 1 »
    pub fn short(self) -> String {
        format!("{} × {}", self.rounds, self.minutes)
    }

    /// Sur un bouton : « 3 × 1 min », « 3 min ».
    pub fn label(self) -> String {
        if self.rounds == 1 { format!("{} min", self.minutes) } else { format!("{} min", self.short()) }
    }

    /// Dans une phrase : « Trois fois une minute ».
    pub fn words(self) -> &'static str {
        match (self.rounds, self.minutes) {
            (1, 1) => "Une minute",
            (5, _) => "Cinq fois une minute",
            (1, _) => "Trois minutes",
            _ => "Trois fois une minute",
        }
    }

    /// Relit « 3 × 1 » ; toute autre valeur donne la durée habituelle.
    pub fn read(s: &str) -> Plan {
        PLANS.into_iter().find(|p| p.short() == s.trim()).unwrap_or_default()
    }
}

/// Fin d'une manche en pleine frappe : les doigts continuent un instant. Ces touches-là sont ignorées.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Calm {
    since: u64,
    last: u64,
}

/// Une touche après ce silence est voulue.
const CALM_MS: u64 = 700;
/// Passé ce délai, l'écran a été vu : toute touche est voulue.
const CALM_MAX_MS: u64 = 3000;

impl Calm {
    pub fn new(t: u64) -> Calm {
        Calm { since: t, last: t }
    }

    /// Cette touche est-elle voulue ?
    pub fn wanted(&mut self, t: u64) -> bool {
        let gap = t.saturating_sub(std::mem::replace(&mut self.last, t));
        gap >= CALM_MS || t.saturating_sub(self.since) >= CALM_MAX_MS
    }
}
/// Un exercice arrêté plus tôt n'est pas gardé.
pub const MIN_KEPT_MS: u64 = 30_000;
/// Le texte est imposé et chaque erreur est vue : moins de frappes suffisent que dans la frappe normale.
pub const MIN_DRILL_COUNT: u64 = 8;
/// Pour déclarer un objectif atteint, à l'exercice.
const MIN_PROOF: u64 = 15;
/// Il faut ce nombre de touches mesurées pour que la médiane ait un sens.
const MIN_KEYS: usize = 8;
/// Assez de texte pour cinq minutes à 200 mots/min.
const TEXT_LEN: usize = 5000;
/// Un mot ne revient pas avant tant d'autres.
const SPACING: usize = 12;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Drill {
    /// Toutes les lettres, pour repérer les difficultés.
    Review = 0,
    Words = 1,
    Links = 2,
    Quotes = 3,
    /// Un texte de la personne, lu dans son fichier.
    Own = 4,
}

impl Drill {
    pub fn name(self) -> &'static str {
        match self {
            Drill::Review => "Bilan de départ",
            Drill::Words => "Mots difficiles",
            Drill::Links => "Enchaînements",
            Drill::Quotes => "Citations",
            Drill::Own => "Ton texte",
        }
    }

    /// Numéro dans le journal. Chaque langue a les siens : leurs vitesses ne se comparent pas.
    pub fn kind(self, lang: Lang) -> u8 {
        self as u8 + 10 * lang as u8
    }
}

/// Touche (`second` vaut 0) ou enchaînement ; `space` : en passant d'un mot au suivant.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct Spot {
    pub first: u8,
    pub second: u8,
    pub space: bool,
}

impl Spot {
    pub fn key(vk: u8) -> Spot {
        Spot { first: vk, second: 0, space: false }
    }

    pub fn name(&self, label: impl Fn(u8) -> String) -> String {
        match (self.second, self.space) {
            (0, _) => key_name(&label(self.first)),
            (b, false) => format!("{} puis {}", label(self.first).to_lowercase(), label(b).to_lowercase()),
            (b, true) => format!("{}, espace, {}", label(self.first).to_lowercase(), label(b).to_lowercase()),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Tally {
    pub count: u64,
    pub ms: u64,
    pub errors: u64,
}

impl Tally {
    pub fn mean(&self) -> u64 {
        (self.ms + self.count / 2).checked_div(self.count).unwrap_or(0)
    }
}

pub type Tallies = HashMap<Spot, Tally>;

/// Touches qui produisent un caractère : une éventuelle touche morte (`^`, `¨`), puis la touche.
pub type Layout = HashMap<char, (Option<u8>, u8)>;

/// Ce qu'un exercice laisse dans le journal.
#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub drill: Drill,
    pub lang: Lang,
    pub ms: u64,
    /// Caractères justes à la fin : ils font la vitesse.
    pub chars: u64,
    /// Tous les caractères passés, justes ou non.
    pub typed: u64,
    pub missed: u64,
    pub spots: Tallies,
}

impl Record {
    pub fn speed(&self) -> u64 {
        wpm(self.chars, self.ms)
    }

    /// Part des caractères justes du premier coup.
    pub fn accuracy(&self) -> u64 {
        accuracy(self.typed, self.missed)
    }
}

pub fn accuracy(typed: u64, missed: u64) -> u64 {
    (typed.saturating_sub(missed) * 100).checked_div(typed).unwrap_or(100)
}

// ---- Difficultés et objectif

fn median(t: &Tallies, min: u64, pair: bool) -> Option<f64> {
    let mut m: Vec<f64> = t.iter().filter(|(s, v)| v.count >= min && (s.second != 0) == pair && !s.space).map(|(_, v)| v.ms as f64 / v.count as f64).collect();
    m.sort_by(f64::total_cmp);
    (m.len() >= if pair { 3 } else { MIN_KEYS }).then(|| m[m.len() / 2].max(1.0))
}

/// Lenteur de chaque touche et enchaînement mesuré, comparée aux siens.
fn ratios(t: &Tallies, min: u64) -> Vec<(Spot, Tally, f64, f64)> {
    let mut out = vec![];
    for (pair, space) in [(false, false), (true, false), (true, true)] {
        // Traverser l'espace prend deux touches : ces passages se comparent entre eux.
        let of = |s: &Spot| (s.second != 0) == pair && s.space == space;
        let m = if space {
            median(&t.iter().filter(|(s, _)| s.space).map(|(s, v)| (Spot { space: false, ..*s }, *v)).collect(), min, true)
        } else {
            median(t, min, pair)
        };
        let Some(m) = m else { continue };
        out.extend(t.iter().filter(|(s, v)| of(s) && v.count >= min).map(|(s, v)| (*s, *v, v.ms as f64 / v.count as f64 / m, m)));
    }
    out.sort_by_key(|r| r.0);
    out
}

/// Assez de touches mesurées pour choisir un exercice ou un objectif.
pub fn known(t: &Tallies, daily: bool) -> bool {
    median(t, if daily { MIN_KEY_COUNT } else { MIN_DRILL_COUNT }, false).is_some()
}

/// Poids de chaque difficulté. Les deux sources ne se mélangent jamais : chacune a sa médiane.
pub fn needs(daily: &Tallies, drills: &Tallies) -> HashMap<Spot, f64> {
    let mut out: HashMap<Spot, f64> = HashMap::new();
    for (t, min) in [(daily, MIN_KEY_COUNT), (drills, MIN_DRILL_COUNT)] {
        for (s, v, ratio, _) in ratios(t, min) {
            let w = (ratio - 1.0).max(0.0) + 2.0 * v.errors as f64 / (v.count + v.errors) as f64;
            let e = out.entry(s).or_default();
            *e = e.max(w);
        }
    }
    out.retain(|_, w| *w > 0.05);
    out
}

/// Les plus gros soucis, pour les nommer à l'écran.
pub fn worst(needs: &HashMap<Spot, f64>, pair: bool, n: usize) -> Vec<Spot> {
    let mut v: Vec<_> = needs.iter().filter(|(s, _)| (s.second != 0) == pair).collect();
    v.sort_by(|a, b| b.1.total_cmp(a.1).then(a.0.cmp(b.0)));
    v.into_iter().take(n).map(|(s, _)| *s).collect()
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Goal {
    pub id: i64,
    pub spot: Spot,
    /// Mesuré dans la frappe de tous les jours, sinon à l'exercice.
    pub daily: bool,
    pub start: u64,
    pub target: u64,
}

/// Choisit l'objectif suivant : la touche ou l'enchaînement le plus lent, sauf ceux de `skip`.
/// La frappe de tous les jours passe avant l'exercice.
pub fn choose(daily: &Tallies, drills: &Tallies, skip: &[Spot]) -> Option<Goal> {
    [(daily, MIN_KEY_COUNT, true), (drills, MIN_DRILL_COUNT, false)].into_iter().find_map(|(t, min, is_daily)| {
        median(t, min, false)?;
        let (spot, v, _, median) = ratios(t, min).into_iter()
            .filter(|r| r.2 >= 1.1 && !skip.contains(&r.0))
            .max_by(|a, b| a.2.total_cmp(&b.2))?;
        // Un pas à la portée d'une semaine : 12 % de moins, arrondi, sans viser mieux que la médiane.
        let mean = v.ms as f64 / v.count as f64;
        let target = ((mean * 0.88).max(median) / 5.0).round() as u64 * 5;
        Some(Goal { id: 0, spot, daily: is_daily, start: v.mean(), target: target.min(v.mean().saturating_sub(5)) })
    })
}

/// Atteint quand assez de frappes faites depuis l'objectif passent sous la cible.
pub fn reached(goal: &Goal, since: &Tally) -> bool {
    since.count >= if goal.daily { MIN_KEY_COUNT } else { MIN_PROOF } && since.ms <= goal.target * since.count
}

// ---- Texte

/// Hasard simple : inutile d'ajouter une bibliothèque pour mélanger des mots.
struct Dice(u64);

impl Dice {
    fn roll(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn typable(s: &str, layout: &Layout) -> bool {
    s.chars().all(|c| c == ' ' || layout.contains_key(&c))
}

/// Touches et enchaînements d'un mot.
fn spots(word: &str, layout: &Layout) -> Vec<Spot> {
    let vks: Vec<u8> = word.chars().filter_map(|c| layout.get(&c)).flat_map(|(dead, vk)| dead.iter().copied().chain([*vk])).collect();
    let pairs = vks.windows(2).map(|w| Spot { first: w[0], second: w[1], space: false });
    vks.iter().map(|vk| Spot::key(*vk)).chain(pairs).collect()
}

/// Un mot, ses touches, et son intérêt pour l'exercice.
struct Word {
    text: &'static str,
    keys: Vec<u8>,
    worth: f64,
}

/// Suite de mots choisie selon les difficultés.
fn compose(drill: Drill, lang: Lang, needs: &HashMap<Spot, f64>, layout: &Layout, dice: &mut Dice) -> Vec<&'static str> {
    // Dans les enchaînements, la touche seule compte moins ; dans les mots, l'inverse.
    let (key, pair) = if drill == Drill::Links { (0.3, 1.0) } else { (1.0, 0.5) };
    let words: Vec<Word> = lang.words().split_whitespace().filter(|w| typable(w, layout)).map(|text| {
        let spots = spots(text, layout);
        let keys: Vec<u8> = spots.iter().filter(|s| s.second == 0).map(|s| s.first).collect();
        let need: f64 = spots.iter().map(|s| needs.get(s).copied().unwrap_or(0.0) * if s.second == 0 { key } else { pair }).sum();
        let long = if drill == Drill::Words && keys.len() >= 7 { 0.05 } else { 0.0 };
        Word { text, worth: need / (keys.len() as f64).sqrt() + long, keys }
    }).collect();
    let across: Vec<_> = needs.iter().filter(|(s, _)| s.space && drill == Drill::Links).collect();
    let mut seen = [0.0f64; 256];
    let mut used = vec![0.0f64; words.len()];
    let mut recent: Vec<usize> = vec![];
    let mut len = 0;
    while len < TEXT_LEN && words.len() > SPACING {
        let end = recent.last().and_then(|i| words[*i].keys.last());
        // Passages d'un mot à l'autre qui partent de la dernière lettre.
        let next: Vec<_> = across.iter().filter(|(s, _)| Some(&s.first) == end).map(|(s, w)| (s.second, **w)).collect();
        let last = &recent[recent.len().saturating_sub(SPACING)..];
        let mut best = (0, -1.0);
        for (i, w) in words.iter().enumerate().filter(|(i, _)| !last.contains(i)) {
            let score = if drill == Drill::Review {
                // Les touches les moins vues d'abord, pour toutes les mesurer.
                w.keys.iter().map(|k| 1.0 / (1.0 + seen[*k as usize]).powi(2)).sum::<f64>() / w.keys.len() as f64 * (0.8 + 0.2 * dice.roll())
            } else {
                let jump: f64 = next.iter().filter(|n| n.0 == w.keys[0]).map(|n| n.1 * 1.5).sum();
                // Un mot déjà vu cède sa place à d'autres qui travaillent la même chose.
                (w.worth + jump + 0.02) * (0.35 + dice.roll()) / (1.0 + used[i])
            };
            if score > best.1 {
                best = (i, score);
            }
        }
        let w = &words[best.0];
        w.keys.iter().for_each(|k| seen[*k as usize] += 1.0);
        used[best.0] += 1.0;
        recent.push(best.0);
        len += w.text.chars().count() + 1;
    }
    recent.into_iter().map(|i| words[i].text).collect()
}

/// Citation affichée : auteur et place dans le texte.
#[derive(Clone, Debug)]
pub struct Quote {
    pub author: String,
    pub from: usize,
    pub to: usize,
}

impl Quote {
    fn push(quotes: &mut Vec<Quote>, text: &mut Vec<char>, author: &str, quote: &str) {
        if !text.is_empty() {
            text.push(' ');
        }
        let from = text.len();
        text.extend(quote.chars());
        quotes.push(Quote { author: author.into(), from, to: text.len() });
    }
}

// ---- Déroulé

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mark {
    Right,
    Wrong,
}

pub struct Session {
    pub drill: Drill,
    lang: Lang,
    pub text: Vec<char>,
    /// Un repère par caractère déjà tapé.
    pub marks: Vec<Mark>,
    /// Caractères ratés au moins une fois, même corrigés.
    pub missed: Vec<bool>,
    pub quotes: Vec<Quote>,
    layout: Layout,
    spots: Tallies,
    /// Frappes à l'intérieur des mots, dans l'ordre du texte.
    steps: Vec<Step>,
    /// Exercices passés, pour connaître les temps habituels.
    pub past: Tallies,
    /// Dernière touche : heure, et code si elle était juste. `None` après une erreur ou une correction.
    last: Option<(u64, Option<u8>)>,
    /// Dernière lettre avant l'espace, et heure : pour le passage d'un mot à l'autre.
    before_space: Option<(u64, u8)>,
    active: u64,
    /// Temps décompté dans la manche : s'arrête deux secondes après la dernière touche.
    spent: u64,
    done: bool,
    rounds: u64,
    round_ms: u64,
    /// Manches finies : ce que l'exercice comptait à la fin de chacune.
    ends: Vec<Round>,
    /// Pause entre deux manches.
    rest: Option<Calm>,
    /// Début de la manche : la correction ne remonte pas plus haut.
    floor: usize,
    /// Espaces passés pour l'élève, entre deux manches : ils ne comptent pas.
    skipped: u64,
}

/// Une manche.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Round {
    pub ms: u64,
    chars: u64,
    typed: u64,
    missed: u64,
}

impl Round {
    pub fn speed(&self) -> u64 {
        wpm(self.chars, self.ms)
    }

    pub fn accuracy(&self) -> u64 {
        accuracy(self.typed, self.missed)
    }
}

impl Session {
    /// Exercice sur les passages d'un fichier : dans l'ordre, à partir d'un endroit au hasard
    /// si le texte est long. Un texte court recommence, pour tenir jusqu'au bout.
    pub fn own(name: &str, passages: &[String], layout: Layout, seed: u64) -> Session {
        let long = passages.iter().map(|p| p.chars().count()).sum::<usize>() > TEXT_LEN;
        let start = if long { seed as usize % passages.len() } else { 0 };
        let (mut text, mut quotes) = (vec![], vec![]);
        for p in passages.iter().cycle().skip(start) {
            if text.len() >= TEXT_LEN {
                break;
            }
            Quote::push(&mut quotes, &mut text, name, p);
        }
        // La langue du fichier n'est pas connue : une seule sorte, quel que soit le choix des autres textes.
        Session::with(Drill::Own, Lang::French, text, quotes, layout)
    }

    pub fn new(drill: Drill, lang: Lang, needs: &HashMap<Spot, f64>, layout: Layout, seed: u64) -> Session {
        let mut dice = Dice(seed | 1);
        (0..8).for_each(|_| { dice.roll(); });
        let mut quotes = vec![];
        let text: Vec<char> = if drill == Drill::Quotes {
            let mut all: Vec<_> = lang.quotes().lines().filter_map(|l| l.split_once('|')).filter(|q| typable(q.1, &layout)).map(|q| (dice.roll(), q)).collect();
            all.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut text = vec![];
            // Toutes les citations, puis les mêmes s'il en faut encore.
            for (i, (_, (author, quote))) in all.iter().cycle().enumerate() {
                if i >= all.len() && text.len() >= TEXT_LEN {
                    break;
                }
                Quote::push(&mut quotes, &mut text, author, quote);
            }
            text
        } else {
            compose(drill, lang, needs, &layout, &mut dice).join(" ").chars().collect()
        };
        Session::with(drill, lang, text, quotes, layout)
    }

    fn with(drill: Drill, lang: Lang, text: Vec<char>, quotes: Vec<Quote>, layout: Layout) -> Session {
        Session {
            drill, lang, missed: vec![false; text.len()], text, marks: vec![], quotes, layout, spots: Tallies::new(), steps: vec![], past: Tallies::new(),
            last: None, before_space: None, active: 0, spent: 0, done: false,
            rounds: 1, round_ms: 0, ends: vec![], rest: None, floor: 0, skipped: 0,
        }.lasting(Plan::default())
    }

    pub fn lasting(mut self, plan: Plan) -> Session {
        (self.rounds, self.round_ms) = (plan.rounds, plan.minutes * 60_000);
        self
    }

    /// Manches plus courtes, pour les essais.
    pub fn set_round_ms(&mut self, ms: u64) {
        self.round_ms = ms;
    }

    /// Manche en cours, à partir de 1, et nombre de manches.
    pub fn round(&self) -> (u64, u64) {
        ((self.ends.len() as u64 + 1).min(self.rounds), self.rounds)
    }

    pub fn round_ms(&self) -> u64 {
        self.round_ms
    }

    pub fn resting(&self) -> bool {
        self.rest.is_some() && !self.done()
    }

    /// Tout ce qui est compté jusqu'ici.
    fn so_far(&self) -> Round {
        let missed = self.missed[..(self.at() + 1).min(self.missed.len())].iter().filter(|m| **m).count() as u64;
        Round { ms: self.active, chars: self.marks.iter().filter(|m| **m == Mark::Right).count() as u64 - self.skipped, typed: self.at() as u64 - self.skipped, missed }
    }

    /// Chaque manche, celle en cours comprise dès qu'elle est commencée.
    pub fn rounds(&self) -> Vec<Round> {
        let now = self.so_far();
        let mut from = Round::default();
        let more = (self.rest.is_none() && self.ends.last() != Some(&now)).then_some(&now);
        self.ends.iter().chain(more).map(|r| {
            let f = std::mem::replace(&mut from, *r);
            Round { ms: r.ms - f.ms, chars: r.chars.saturating_sub(f.chars), typed: r.typed.saturating_sub(f.typed), missed: r.missed.saturating_sub(f.missed) }
        }).collect()
    }

    /// Fin d'une manche : la pause, ou la fin de l'exercice.
    fn end_round(&mut self, t: u64) {
        let sum = self.so_far();
        self.ends.push(sum);
        if self.ends.len() as u64 >= self.rounds || self.at() >= self.text.len() {
            self.done = true;
            return;
        }
        self.rest = Some(Calm::new(t));
        (self.last, self.before_space, self.spent) = (None, None, 0);
        // La manche suivante commence par un mot, pas par un espace.
        if self.text[self.at()] == ' ' {
            self.marks.push(Mark::Right);
            self.skipped += 1;
        }
        self.floor = self.at();
    }

    /// Pendant la pause, une touche voulue lance la manche suivante. Vrai si la pause est finie.
    pub fn resume(&mut self, t: u64) -> bool {
        if self.rest.as_mut().is_some_and(|r| r.wanted(t)) {
            self.rest = None;
        }
        self.rest.is_none()
    }

    pub fn at(&self) -> usize {
        self.marks.len()
    }

    pub fn done(&self) -> bool {
        self.done || self.at() >= self.text.len()
    }

    pub fn started(&self) -> bool {
        self.last.is_some()
    }

    /// Touches attendues maintenant : une touche morte d'abord, s'il en faut une.
    /// `None` pour un caractère qui se tape mais ne se mesure pas, comme un chiffre.
    pub fn expected(&self) -> Option<(Option<u8>, u8)> {
        let c = self.text.get(self.at())?;
        if *c == ' ' { Some((None, 0x20)) } else { self.layout.get(c).copied() }
    }

    fn clock(&mut self, t: u64) -> Option<u64> {
        let gap = self.last.map(|l| t.saturating_sub(l.0));
        self.spent += gap.unwrap_or(0).min(MAX_GAP_MS);
        self.active += gap.filter(|g| *g <= MAX_GAP_MS).unwrap_or(0);
        gap
    }

    /// Compte une touche juste, selon les mêmes règles que la frappe normale.
    fn count(&mut self, vk: u8, gap: Option<u64>) {
        let (Some(gap), Some((_, Some(from)))) = (gap.filter(|g| *g <= MAX_REACH_MS), self.last) else { return };
        let mut add = |s: Spot, ms: u64| {
            let e = self.spots.entry(s).or_default();
            e.count += 1;
            e.ms += ms;
        };
        add(Spot::key(vk), gap);
        if from != 0x20 {
            add(Spot { first: from, second: vk, space: false }, gap);
        } else if let Some((space_ms, first)) = self.before_space {
            add(Spot { first, second: vk, space: true }, space_ms + gap);
        }
    }

    /// Garde le temps d'une frappe à l'intérieur d'un mot. Une hésitation compte, plafonnée ; une pause, non.
    fn step(&mut self, vk: u8, gap: Option<u64>) {
        let at = self.at();
        let inside = self.text[at].is_alphabetic() && at > 0 && self.text[at - 1].is_alphabetic();
        if let (true, Some(gap), Some((_, Some(from)))) = (inside, gap.filter(|g| *g <= MAX_GAP_MS), self.last) {
            self.steps.push(Step { at, from, vk, ms: gap.min(MAX_REACH_MS) });
        }
    }

    /// Passages sur les mots déjà finis.
    fn passes(&self) -> Vec<Pass<'_>> {
        let (mut out, mut from, end) = (vec![], 0, self.at());
        while from < end {
            let to = self.text[from..].iter().position(|c| !c.is_alphabetic()).map_or(self.text.len(), |n| from + n);
            if to > from && to <= end {
                let place = |i: usize| self.steps.partition_point(|s| s.at < i);
                out.push(Pass {
                    word: self.text[from..to].iter().collect::<String>().to_lowercase(), start: from,
                    steps: &self.steps[place(from)..place(to)], missed: self.missed[from..to].contains(&true),
                });
            }
            from = to + 1;
        }
        out
    }

    /// Les mots qui ont résisté pendant cet exercice.
    pub fn hard(&self) -> Vec<Hard> {
        pace::hard(&self.passes(), &self.past)
    }

    /// Touche morte (`^`, `¨`) : elle ne produit rien, mais son temps compte si elle était attendue.
    pub fn dead(&mut self, t: u64, vk: u8) {
        if self.done() || !self.resume(t) {
            return;
        }
        let gap = self.clock(t);
        let right = self.expected().is_some_and(|e| e.0 == Some(vk));
        if right {
            self.step(vk, gap);
            self.count(vk, gap);
        }
        self.last = Some((t, right.then_some(vk)));
    }

    /// Caractère tapé.
    pub fn char(&mut self, t: u64, c: char) {
        if self.done() {
            return;
        }
        if self.rest.is_some() {
            // La bonne lettre compte déjà ; une autre touche, comme l'espace, ouvre seulement la manche.
            if !self.resume(t) || self.text[self.at()] != c {
                return;
            }
        }
        let gap = self.clock(t);
        let at = self.at();
        let wanted = self.text[at];
        let vk = self.expected().map(|e| e.1);
        if c == wanted {
            if c == ' ' {
                // L'espace n'entre pas dans le détail par touche, comme dans la frappe normale.
                self.before_space = match (self.last, gap) {
                    (Some((_, Some(from))), Some(g)) if g <= MAX_REACH_MS => Some((g, from)),
                    _ => None,
                };
            } else if let Some(vk) = vk {
                self.step(vk, gap);
                self.count(vk, gap);
            }
            self.marks.push(Mark::Right);
            self.last = Some((t, vk));
            // Un mot hésitant revient une fois : une seule lenteur peut être un hasard.
            if c == ' ' && self.drill == Drill::Words {
                let (from, to) = self.word(at - 1);
                if !self.missed[from..to].contains(&true) && pace::doubtful(&self.passes(), &self.past) {
                    self.insert_later(from, to);
                }
            }
        } else {
            self.miss(at, vk);
            self.last = Some((t, None));
            // Mots difficiles : on reste sur la lettre jusqu'à la bonne touche.
            if self.drill != Drill::Words {
                self.marks.push(Mark::Wrong);
            }
        }
        if self.spent >= self.round_ms && (self.at() >= self.text.len() || self.text[self.at()] == ' ') {
            self.end_round(t);
        }
    }

    fn miss(&mut self, at: usize, vk: Option<u8>) {
        if std::mem::replace(&mut self.missed[at], true) {
            return;
        }
        if let Some(vk) = vk.filter(|v| *v != 0x20) {
            self.spots.entry(Spot::key(vk)).or_default().errors += 1;
            let before = |i: usize| at.checked_sub(i).and_then(|i| self.text.get(i));
            let spot = match (before(1), before(2)) {
                (Some(' '), Some(c)) => self.layout.get(c).map(|f| Spot { first: f.1, second: vk, space: true }),
                (Some(c), _) => self.layout.get(c).map(|f| Spot { first: f.1, second: vk, space: false }),
                _ => None,
            };
            // Avec une touche morte, la lettre d'avant n'enchaîne pas sur celle-ci.
            if let (Some(s), Some((None, _))) = (spot, self.layout.get(&self.text[at])) {
                self.spots.entry(s).or_default().errors += 1;
            }
        }
        if self.drill == Drill::Words {
            self.bring_back(at);
        }
    }

    /// Le mot raté revient quelques mots plus loin.
    fn bring_back(&mut self, at: usize) {
        let (from, to) = self.word(at);
        // Une seule fois par passage du mot.
        if self.text[at] == ' ' || self.missed[from..to].iter().filter(|m| **m).count() > 1 {
            return;
        }
        self.insert_later(from, to);
    }

    fn insert_later(&mut self, from: usize, to: usize) {
        let word: Vec<char> = self.text[from..to].to_vec();
        let mut i = to;
        for _ in 0..3 {
            match self.text[(i + 1).min(self.text.len())..].iter().position(|c| *c == ' ') {
                Some(n) => i += n + 1,
                None => return,
            }
        }
        self.missed.splice(i..i, vec![false; word.len() + 1]);
        self.text.splice(i..i, [' '].into_iter().chain(word));
    }

    pub fn backspace(&mut self, t: u64) {
        if self.done() || self.rest.is_some() || self.at() <= self.floor {
            return;
        }
        self.clock(t);
        // Sans effet sur ce qui est juste dans les mots difficiles : il n'y a rien à y corriger.
        if self.drill != Drill::Words {
            self.marks.pop();
            let at = self.at();
            self.steps.truncate(self.steps.partition_point(|s| s.at < at));
        }
        self.last = Some((t, None));
    }

    /// Appelé régulièrement : termine si le temps est écoulé et que la frappe s'est arrêtée.
    pub fn tick(&mut self, now: u64) {
        if self.left(now) == 0 && self.last.is_some_and(|l| now.saturating_sub(l.0) >= MAX_GAP_MS) {
            self.end_round(now);
        }
    }

    /// Temps restant dans la manche.
    pub fn left(&self, now: u64) -> u64 {
        let idle = self.last.map_or(0, |l| now.saturating_sub(l.0)).min(MAX_GAP_MS);
        self.round_ms.saturating_sub(self.spent + idle)
    }

    /// Le mot autour d'une position : début et fin.
    pub fn word(&self, at: usize) -> (usize, usize) {
        let at = at.min(self.text.len());
        let from = self.text[..at].iter().rposition(|c| *c == ' ').map_or(0, |i| i + 1);
        let to = self.text[at..].iter().position(|c| *c == ' ').map_or(self.text.len(), |i| at + i);
        (from, to)
    }

    pub fn quote(&self) -> Option<&Quote> {
        self.quotes.iter().find(|q| self.at() <= q.to)
    }

    /// Coupe un passage en lignes de `max` caractères, espace final compris.
    pub fn lines(&self, from: usize, to: usize, max: usize) -> Vec<(usize, usize)> {
        let mut out = vec![];
        let (mut start, mut at) = (from, from);
        while at < to {
            let end = self.text[at..to].iter().position(|c| *c == ' ').map_or(to, |i| at + i + 1);
            if end - start > max + 1 && at > start {
                out.push((start, at));
                start = at;
            }
            at = end;
        }
        if start < to {
            out.push((start, to));
        }
        out
    }

    /// Bilan de ce qui est tapé jusqu'ici.
    pub fn record(&self) -> Record {
        let Round { ms, chars, typed, missed } = self.so_far();
        Record {
            drill: self.drill,
            lang: self.lang,
            ms, chars, typed, missed,
            spots: self.spots.clone(),
        }
    }

    pub fn worth_keeping(&self) -> bool {
        self.active >= MIN_KEPT_MS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn son_propre_texte() {
        let mut s = Session::own("notes.txt", &["ab 12 ab".into(), "ba".into()], layout(), 7);
        assert_eq!((s.text[..23].iter().collect::<String>().as_str(), s.text.len() >= TEXT_LEN), ("ab 12 ab ba ab 12 ab ba", true));
        let end = write(&mut s, "ab 12 ab b", 0, 100);
        let r = s.record();
        let n = |c: char| r.spots.get(&Spot::key(layout()[&c].1)).copied().unwrap_or_default().count;
        // Les chiffres se tapent et comptent dans la vitesse, sans entrer dans le détail ni l'enchaîner.
        assert_eq!((r.chars, r.missed, n('a'), n('b')), (10, 0, 1, 3));
        assert!(r.spots.keys().all(|s| s.first.is_ascii_alphabetic()));
        assert_eq!(r.drill.kind(r.lang), 4);
        s.char(end, 'x');
        assert_eq!(s.at(), 11, "une faute avance, comme dans les citations");
        let mut s = Session::own("n", &["12".into()], layout(), 0);
        s.char(0, 'x');
        assert!(s.missed[0] && s.record().spots.is_empty());
        // Long : départ au hasard, puis dans l'ordre, sans dépasser l'utile.
        let long: Vec<String> = (0..100).map(|i| format!("{i} {}", "a".repeat(97))).collect();
        let s = Session::own("n", &long, layout(), 98);
        assert_eq!(s.text[..2].iter().collect::<String>(), "98");
        assert!(s.quotes.len() < 55 && s.text[s.quotes[2].from] == '0', "reprend au début");
    }

    /// Disposition inventée : un code par lettre, `^` et `¨` en touches mortes.
    pub fn layout() -> Layout {
        let mut l: Layout = ('a'..='z').chain('A'..='Z').map(|c| (c, (None, c.to_ascii_uppercase() as u8))).collect();
        for (i, c) in "éèàùç'-,;:!?.".chars().enumerate() {
            l.insert(c, (None, 180 + i as u8));
        }
        for (dead, pairs) in [(200, "âaêeîiôoûuÔO"), (201, "ëeïi")] {
            let c: Vec<char> = pairs.chars().collect();
            c.chunks(2).for_each(|p| { l.insert(p[0], (Some(dead), p[1].to_ascii_uppercase() as u8)); });
        }
        l
    }
    fn none() -> HashMap<Spot, f64> {
        HashMap::new()
    }
    fn pair(a: char, b: char, space: bool) -> Spot {
        Spot { first: a as u8, second: b as u8, space }
    }
    fn session(drill: Drill, text: &str) -> Session {
        let mut s = Session::new(drill, Lang::French, &none(), layout(), 1);
        s.text = text.chars().collect();
        s.missed = vec![false; s.text.len()];
        s.quotes.clear();
        s.lasting(PLANS[3])
    }
    const LENGTH_MS: u64 = 180_000;
    /// `<` corrige ; une touche morte précède les accents circonflexes.
    fn write(s: &mut Session, text: &str, mut t: u64, step: u64) -> u64 {
        for c in text.chars() {
            if c == '<' { s.backspace(t) } else {
                if let Some((Some(d), _)) = layout().get(&c) { s.dead(t, *d); t += step; }
                s.char(t, c);
            }
            t += step;
        }
        t
    }
    fn tally(v: &[(Spot, u64, u64, u64)]) -> Tallies {
        v.iter().map(|&(s, count, mean, errors)| (s, Tally { count, ms: count * mean, errors })).collect()
    }
    fn keys(slow: char, ms: u64, count: u64) -> Tallies {
        ('A'..='L').map(|c| (Spot::key(c as u8), Tally { count, ms: count * if c == slow { ms } else { 100 }, errors: 0 })).collect()
    }

    #[test]
    fn textes_tapables() {
        let l = layout();
        for lang in [Lang::French, Lang::English] {
            let words: Vec<_> = lang.words().split_whitespace().collect();
            assert!(words.len() > 1000);
            for w in &words {
                assert!(typable(w, &l) && (lang == Lang::French || w.is_ascii()), "{w}");
            }
            assert_eq!(words.iter().collect::<HashSet<_>>().len(), words.len(), "aucun doublon");
            assert!(lang.quotes().lines().count() >= 25);
            for q in lang.quotes().lines() {
                let (who, text) = q.split_once('|').expect(q);
                assert!(!who.is_empty() && typable(text, &l) && !text.contains("  ") && text.trim() == text, "{q}");
                assert!((40..=230).contains(&text.chars().count()), "{q}");
                assert!(lang == Lang::French || text.is_ascii(), "{q}");
            }
        }
    }

    #[test]
    fn anglais() {
        let l = layout();
        let s = Session::new(Drill::Review, Lang::English, &none(), l.clone(), 42);
        let start: String = s.text[..600].iter().collect();
        for c in 'a'..='z' {
            assert!(start.matches(c).count() >= MIN_DRILL_COUNT as usize, "{c} : {}", start.matches(c).count());
        }
        // Un clavier sans accents tape tout.
        let mut plain = l.clone();
        plain.retain(|c, _| c.is_ascii());
        assert!(Session::new(Drill::Quotes, Lang::English, &none(), plain, 3).quotes.len() >= Lang::English.quotes().lines().count());
        // Le « é » ne se travaille qu'en français, le « th » surtout en anglais.
        let (fr, en) = (Lang::French.reach(&l), Lang::English.reach(&l));
        let e = Spot::key(l[&'é'].1);
        assert!(fr.contains(&e) && !en.contains(&e) && en.contains(&pair('T', 'H', false)) && en.contains(&pair('E', 'P', true)));
        assert!(Drill::Words.kind(Lang::French) == 1 && Drill::Words.kind(Lang::English) == 11);
    }

    #[test]
    fn mesure_comme_la_frappe_normale() {
        let mut s = session(Drill::Links, "ab ca");
        write(&mut s, "ab ca", 0, 100);
        let r = s.record();
        assert!(s.done());
        assert_eq!((r.ms, r.chars, r.missed, r.accuracy()), (400, 5, 0, 100));
        // La première lettre n'a pas de temps ; celle d'après l'espace en a un, comme dans `stats`.
        assert_eq!(r.spots, tally(&[(Spot::key(b'B'), 1, 100, 0), (Spot::key(b'C'), 1, 100, 0), (Spot::key(b'A'), 1, 100, 0),
            (pair('A', 'B', false), 1, 100, 0), (pair('B', 'C', true), 1, 200, 0), (pair('C', 'A', false), 1, 100, 0)]));
    }

    #[test]
    fn meme_mesure_que_le_journal() {
        // La même frappe sans faute, vue par la mesure normale et par l'exercice.
        use crate::{capture::{Key, Kind}, policy::Mode, stats::Totals};
        let text = "les mots de la phrase";
        let mut s = session(Drill::Links, text);
        let mut t = Totals::default();
        let mut now = 0;
        for (i, c) in text.chars().enumerate() {
            now += [120, 90, 800, 2500, 150][i % 5];
            s.char(now, c);
            let kind = if c == ' ' { Kind::Space } else { Kind::Char };
            t.add("a", Mode::Full, &[Key { t: now, minute: 0, day: 1, vk: if c == ' ' { 32 } else { c.to_ascii_uppercase() as u8 }, kind, moved: false }]);
        }
        let r = s.record();
        assert_eq!(r.ms, t.minutes.values().next().unwrap().active_ms);
        for ((_, _, vk), v) in &t.keys {
            assert_eq!((r.spots[&Spot::key(*vk)].count, r.spots[&Spot::key(*vk)].ms), (v.count as u64, v.total_ms));
        }
        for ((_, _, a, b), v) in &t.pairs {
            assert_eq!(r.spots[&Spot { first: *a, second: *b, space: false }].ms, v.total_ms);
        }
        assert_eq!(r.spots.keys().filter(|s| !s.space).count(), t.keys.len() + t.pairs.len());
    }

    #[test]
    fn erreur_corrigee_ou_non() {
        let mut s = session(Drill::Quotes, "abcd");
        write(&mut s, "ax<bcd", 0, 100);
        let r = s.record();
        assert_eq!((r.chars, r.missed, r.accuracy()), (4, 1, 75));
        assert_eq!(r.spots[&Spot::key(b'B')], Tally { count: 0, ms: 0, errors: 1 });
        assert_eq!(r.spots[&pair('A', 'B', false)].errors, 1);
        assert_eq!(r.spots[&Spot::key(b'C')].count, 1, "la chaîne reprend après la bonne touche");
        let mut s = session(Drill::Quotes, "abcd");
        write(&mut s, "axcd", 0, 100);
        assert_eq!((s.record().chars, s.record().accuracy(), s.done()), (3, 75, true));
    }

    #[test]
    fn mot_rate_revient() {
        let mut s = session(Drill::Words, "ab cd ef gh ij");
        write(&mut s, "xx", 0, 100);
        assert_eq!((s.at(), s.record().missed), (0, 1), "on reste sur la lettre");
        assert_eq!(s.text.iter().collect::<String>(), "ab cd ef gh ab ij");
        s.backspace(300);
        write(&mut s, "ay", 400, 100);
        assert_eq!(s.text.iter().collect::<String>(), "ab cd ef gh ab ij", "une seule fois par passage");
        assert_eq!(s.missed.len(), s.text.len());
        write(&mut s, "b cd ef gh ab ij", 600, 100);
        assert!(s.done());
        // Trop près de la fin pour revenir : rien ne casse.
        let mut s = session(Drill::Words, "ab cd");
        write(&mut s, "xab cd", 0, 100);
        assert!(s.done());
    }

    #[test]
    fn touche_morte() {
        let mut s = session(Drill::Links, "fête");
        assert_eq!(s.expected(), Some((None, b'F')));
        write(&mut s, "fête", 0, 100);
        let r = s.record();
        assert_eq!((r.chars, r.ms, r.missed), (4, 400, 0));
        assert_eq!((r.spots[&Spot::key(200)].count, r.spots[&pair('F', 200 as char, false)].count), (1, 1));
        let mut s = session(Drill::Links, "fa");
        s.char(0, 'f');
        s.dead(100, 200);
        s.char(200, 'â');
        assert_eq!(s.record().missed, 1);
        assert!(!s.record().spots.contains_key(&Spot::key(200)), "touche morte non attendue");
    }

    #[test]
    fn le_temps_s_arrete_sans_frappe() {
        let mut s = session(Drill::Links, &"ab ".repeat(2000));
        assert_eq!((s.left(99_999), s.started()), (LENGTH_MS, false));
        s.char(1000, 'a');
        assert_eq!((s.left(1500), s.left(60_000)), (LENGTH_MS - 500, LENGTH_MS - 2000));
        s.char(61_000, 'b');
        assert_eq!((s.record().ms, s.left(61_000)), (0, LENGTH_MS - 2000));
        assert!(!s.worth_keeping());
        // Va au bout du mot en cours.
        let mut t = 61_000;
        while !s.done() {
            t += 1000;
            let c = s.text[s.at()];
            s.char(t, c);
        }
        assert_eq!(s.text[s.at()], ' ');
        assert!(s.spent >= LENGTH_MS && s.worth_keeping());
        let mut s = session(Drill::Links, "abcdef");
        s.char(0, 'a');
        s.spent = LENGTH_MS;
        s.tick(1000);
        assert!(!s.done());
        s.tick(2000);
        assert!(s.done());
    }

    #[test]
    fn trois_manches() {
        // Une lettre toutes les secondes ; chaque manche va au bout de son mot.
        let mut s = session(Drill::Links, &"ab ".repeat(2000)).lasting(PLANS[1]);
        let mut t = 0;
        let play = |s: &mut Session, t: &mut u64| while !s.resting() && !s.done() {
            *t += 1000;
            s.char(*t, s.text[s.at()]);
        };
        assert_eq!(s.round(), (1, 3));
        play(&mut s, &mut t);
        let (r, rounds) = (s.record(), s.rounds());
        assert_eq!((rounds.len(), rounds[0].ms, r.typed, s.round(), s.left(t)), (1, r.ms, 62, (2, 3), 60_000));
        assert_eq!((s.at(), s.text[s.at()], s.started()), (63, 'a', false), "l'espace est passé, sans être compté");
        // Les doigts continuent : rien ne compte, rien ne démarre.
        for k in 1..=5 {
            s.char(t + k * 150, ' ');
        }
        s.dead(t + 900, 200);
        s.backspace(t + 950);
        assert!(s.resting() && s.record() == r);
        // Une touche voulue, longtemps après : la pause ne coûte rien, et une touche au hasard n'est pas une faute.
        t += 600_000;
        s.char(t, 'z');
        assert!(!s.resting() && s.record() == r && s.at() == 63);
        s.backspace(t + 10);
        assert_eq!(s.at(), 63, "la correction ne remonte pas dans la manche d'avant");
        play(&mut s, &mut t);
        // La bonne lettre lance la manche et compte.
        t += 5000;
        let at = s.at();
        s.char(t, 'a');
        assert!(!s.resting() && s.at() == at + 1);
        play(&mut s, &mut t);
        let (r, rounds) = (s.record(), s.rounds());
        assert!(s.done() && rounds.len() == 3 && !s.resting());
        assert_eq!((rounds.iter().map(|r| r.ms).sum::<u64>(), rounds.iter().map(|r| r.typed).sum::<u64>()), (r.ms, r.typed));
        assert_eq!((r.missed, r.accuracy()), (0, 100));
        // Jamais arrêté de taper : au bout de trois secondes, la touche passe quand même.
        let mut c = Calm::new(0);
        assert!((1..30).all(|k| !c.wanted(k * 100)) && c.wanted(3000));
        // Sur deux secondes sans frappe, la manche s'arrête aussi au milieu d'un mot.
        let mut s = session(Drill::Words, "abcdef abc").lasting(PLANS[1]);
        s.char(0, 'a');
        s.spent = 60_000;
        s.tick(2000);
        assert!(s.resting() && s.at() == 1);
        s.tick(90_000);
        assert!(s.resting(), "la pause dure autant qu'on veut");
        s.char(90_000, 'b');
        assert_eq!((s.at(), s.record().ms), (2, 0));
        // Une seule manche : pas de pause.
        let mut s = session(Drill::Links, &"ab ".repeat(100)).lasting(PLANS[0]);
        play(&mut s, &mut t);
        assert!(s.done() && s.rounds().len() == 1);
    }

    #[test]
    fn durees() {
        for p in PLANS {
            assert_eq!(Plan::read(&p.short()), p);
        }
        assert_eq!((Plan::read("9 × 9"), Plan::read("")), (Plan::default(), PLANS[1]));
        assert_eq!((PLANS[1].label().as_str(), PLANS[3].label().as_str()), ("3 × 1 min", "3 min"));
        for (drill, lang) in [(Drill::Quotes, Lang::French), (Drill::Quotes, Lang::English), (Drill::Words, Lang::English)] {
            assert!(Session::new(drill, lang, &none(), layout(), 3).text.len() >= TEXT_LEN - 1);
        }
    }

    #[test]
    fn bilan_couvre_les_lettres() {
        let s = Session::new(Drill::Review, Lang::French, &none(), layout(), 42);
        assert!(s.text.len() >= TEXT_LEN - 1);
        // À 40 mots/min, trois minutes font 600 caractères.
        let start: String = s.text[..600].iter().collect();
        for c in "abcdefghijlmnopqrstuvxyzéèçkw".chars() {
            assert!(start.matches(c).count() >= MIN_DRILL_COUNT as usize, "{c} : {}", start.matches(c).count());
        }
    }

    #[test]
    fn le_texte_vise_les_difficultes() {
        let share = |drill, needs: &HashMap<Spot, f64>, what: &dyn Fn(&str) -> usize| {
            let s = Session::new(drill, Lang::French, needs, layout(), 7);
            what(&s.text.iter().collect::<String>()) as f64 / s.text.len() as f64
        };
        let x = |t: &str| t.matches('x').count();
        assert!(share(Drill::Words, &HashMap::from([(Spot::key(b'X'), 0.8)]), &x) > 5.0 * share(Drill::Words, &none(), &x));
        let ou = |t: &str| t.matches("ou").count();
        assert!(share(Drill::Links, &HashMap::from([(pair('O', 'U', false), 0.8)]), &ou) > 2.0 * share(Drill::Links, &none(), &ou));
        // Passage d'un mot fini par « e » à un mot commencé par « p ».
        let ep = |t: &str| t.matches("e p").count();
        assert!(share(Drill::Links, &HashMap::from([(pair('E', 'P', true), 0.8)]), &ep) > 3.0 * share(Drill::Links, &none(), &ep));
        // Des mots variés, même pour une seule difficulté.
        let s = Session::new(Drill::Words, Lang::French, &HashMap::from([(Spot::key(b'P'), 0.8), (Spot::key(180), 1.2)]), layout(), 7);
        let start: String = s.text[..600].iter().collect();
        let words: Vec<_> = start.split(' ').collect();
        assert!(words.iter().collect::<std::collections::HashSet<_>>().len() * 10 >= words.len() * 8, "{start}");
        // Jamais le même mot trop près.
        let s = Session::new(Drill::Words, Lang::French, &HashMap::from([(Spot::key(183), 3.0)]), layout(), 9);
        let text: String = s.text.iter().collect();
        let words: Vec<_> = text.split(' ').collect();
        assert!(words.windows(SPACING + 1).all(|w| !w[1..].contains(&w[0])));
        // Clavier sans accents : les mots impossibles sont écartés.
        let mut plain = layout();
        plain.retain(|c, _| c.is_ascii());
        assert!(Session::new(Drill::Quotes, Lang::French, &none(), plain.clone(), 3).text.iter().all(char::is_ascii));
        assert!(!Session::new(Drill::Words, Lang::French, &none(), plain, 3).text.is_empty());
    }

    #[test]
    fn citations_et_lignes() {
        let s = Session::new(Drill::Quotes, Lang::French, &none(), layout(), 5);
        assert!(s.quotes.len() >= Lang::French.quotes().lines().count());
        let q = s.quote().unwrap();
        assert_eq!(q.from, 0);
        for q in &s.quotes {
            let l = s.lines(q.from, q.to, 44);
            assert!(l.len() <= 6 && l[0].0 == q.from && l.last().unwrap().1 == q.to && l.windows(2).all(|w| w[0].1 == w[1].0));
            assert!(l.iter().all(|(a, b)| b - a <= 45));
        }
    }

    #[test]
    fn objectif_selon_la_source() {
        let few = keys('F', 300, 3);
        assert_eq!(choose(&few, &few, &[]), None, "pas assez de frappes");
        assert!(!known(&few, false) && known(&keys('F', 300, 8), false) && !known(&keys('F', 300, 8), true));
        // Seul l'exercice a assez de détail, le cas courant au début.
        let g = choose(&few, &keys('F', 290, 10), &[]).unwrap();
        assert_eq!((g.spot, g.daily, g.start, g.target), (Spot::key(b'F'), false, 290, 255));
        // Dès que la frappe normale suffit, elle passe devant.
        let g = choose(&keys('C', 160, 30), &keys('F', 290, 10), &[]).unwrap();
        assert_eq!((g.spot, g.daily, g.target), (Spot::key(b'C'), true, 140));
        assert_eq!(choose(&keys('C', 105, 30), &few, &[]), None, "rien de lent");
        assert_eq!(choose(&keys('C', 160, 30), &few, &[Spot::key(b'C')]), None, "déjà travaillée");
        // Sans viser mieux que la médiane.
        assert_eq!(choose(&keys('C', 112, 30), &few, &[]).unwrap().target, 100);
        // Atteint seulement avec assez de frappes.
        let t = |count, mean| Tally { count, ms: count * mean, errors: 0 };
        assert!(!reached(&g, &t(19, 100)) && reached(&g, &t(20, 140)) && !reached(&g, &t(50, 141)));
        assert!(!reached(&g, &Tally::default()));
    }

    #[test]
    fn difficultes_sans_melange() {
        let mut d = keys('F', 200, 10);
        d.get_mut(&Spot::key(b'A')).unwrap().errors = 5;
        let n = needs(&Tallies::new(), &d);
        assert_eq!(worst(&n, false, 5), [Spot::key(b'F'), Spot::key(b'A')]);
        // Les passages d'un mot à l'autre ont leur propre médiane.
        d.extend(tally(&[(pair('A', 'B', false), 9, 100, 0), (pair('B', 'C', false), 9, 100, 0), (pair('C', 'D', false), 9, 100, 0),
            (pair('A', 'B', true), 9, 210, 0), (pair('B', 'C', true), 9, 200, 0), (pair('C', 'D', true), 9, 400, 0)]));
        assert_eq!(worst(&needs(&Tallies::new(), &d), true, 5), [pair('C', 'D', true)]);
    }

    /// Personne simulée : temps propres à chaque enchaînement, hasard à chaque frappe, et quelques mots durs.
    fn simulate(seed: u64, hesitant: &[&str]) -> Session {
        let l = layout();
        let mut s = Session::new(Drill::Words, Lang::French, &none(), l.clone(), seed);
        let mut dice = Dice(seed * 7919 + 1);
        for _ in 0..8 { dice.roll(); }
        let mut t = 1000;
        while !s.done() {
            let at = s.at();
            let c = s.text[at];
            let (from, to) = s.word(at);
            let word: String = s.text[from..to].iter().collect();
            let mut wait = |a: u32, b: u32| {
                // Somme de douze tirages : à peu près une courbe en cloche, 30 % d'écart.
                let bell = (0..12).map(|_| dice.roll()).sum::<f64>() - 6.0;
                let own = 0.7 + ((a * 31 + b * 17) % 13) as f64 / 13.0 * 0.8;
                (170.0 * own * (0.3 * bell).exp()) as u64
            };
            let before = if at > 0 { s.text[at - 1] as u32 } else { 32 };
            if let Some((Some(d), _)) = l.get(&c) { t += wait(before, 9); s.dead(t, *d); }
            t += wait(before, c as u32);
            // Un blocage au milieu du mot, sans rapport avec les doigts.
            if at == from + 3 && hesitant.contains(&word.as_str()) { t += 450; }
            s.char(t, c);
        }
        s
    }

    #[test]
    fn mots_difficiles_sans_fausse_alerte() {
        let (mut false_alarms, mut found, mut planted) = (0, 0, 0);
        for seed in 1..=10 {
            false_alarms += simulate(seed, &[]).hard().len();
            // Trois mots que cet exercice contient, assez tard pour connaître le rythme.
            let plain = simulate(seed, &[]);
            let words: Vec<String> = plain.passes().iter().skip(40).filter(|p| p.word.chars().count() >= 6).take(3).map(|p| p.word.clone()).collect();
            let hard = simulate(seed, &words.iter().map(String::as_str).collect::<Vec<_>>()).hard();
            planted += words.len();
            found += hard.iter().filter(|h| words.contains(&h.word) && h.slower > 0 && h.after == Some(3)).count();
        }
        println!("fausses alertes par exercice {:.2}, trouvés {found} sur {planted}", false_alarms as f64 / 10.0);
        assert!(false_alarms <= 5, "{false_alarms}");
        assert!(found * 10 >= planted * 9, "{found} sur {planted}");
    }

    #[test]
    fn doigts_lents_ou_mot_difficile() {
        // « c puis u » lent partout : aucun mot n'est en cause.
        let text = "ecume recule secure ecume recule secure valise tomate valise tomate melon panier melon panier ecume recule secure ";
        let run = |slow: fn(&str, &str) -> bool| {
            let mut s = session(Drill::Quotes, text);
            let mut t = 0;
            for i in 0..s.text.len() {
                let (from, to) = s.word(i);
                let (word, done): (String, String) = (s.text[from..to].iter().collect(), s.text[from..=i].iter().collect());
                t += if slow(&word, &done) { 400 } else { 120 };
                s.char(t, s.text[i]);
            }
            s.hard()
        };
        assert_eq!(run(|_, done| done.ends_with("cu")), vec![]);
        let h = run(|w, done| w == "recule" && done == "recu");
        assert_eq!((h.len(), h[0].word.as_str(), h[0].seen, h[0].missed, h[0].after), (1, "recule", 3, 0, Some(3)));
        assert!(h[0].slower > 30, "{h:?}");
    }

    #[test]
    fn mot_rate_deux_fois_et_corrections() {
        let mut s = session(Drill::Quotes, "l'accueil, un accueil. ");
        write(&mut s, "l'acx<cueil, un acx<cueil. ", 0, 100);
        let h = s.hard();
        assert_eq!((h.len(), h[0].word.as_str(), h[0].seen, h[0].missed, h[0].slower, h[0].after), (1, "accueil", 2, 2, 0, None));
        // Une correction retire les temps des lettres effacées : pas de doublon.
        let mut s = session(Drill::Quotes, "melon ");
        write(&mut s, "mel<<elon ", 0, 100);
        assert!(s.steps.windows(2).all(|w| w[0].at < w[1].at), "{:?}", s.steps);
    }
}
