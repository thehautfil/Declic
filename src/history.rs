//! Ce que raconte l'historique : courbe de vitesse, touches qui progressent ou résistent.
//! Aucun appel à Windows ici, pour que tout soit testable.

use crate::day::{MIN_KEY_COUNT, SLOW_RATIO, Sum, key_name, level, short_date};

/// Jours lus d'un coup : 52 semaines entières, plus celle en cours.
pub const SPAN: i64 = 53 * 7;
/// Derniers jours, comparés à ceux qui les précèdent.
pub const RECENT: i64 = 7;
pub const BEFORE: i64 = 28;
pub const MONTH: i64 = 30;
pub const YEAR: i64 = 52 * 7;
/// En dessous, la vitesse d'un jour est trop fragile pour la courbe.
const MIN_POINT_MS: u64 = 60_000;
/// En dessous, une période ne se compare pas à une autre.
pub(crate) const MIN_COMPARE_MS: u64 = 3 * 60_000;
/// Un écart plus petit n'est que du hasard.
const MIN_CHANGE: f64 = 0.05;
const MIN_CHANGE_MS: i64 = 5;
const ROWS: usize = 4;

/// Totaux d'une touche (`second` vaut 0) ou d'un enchaînement, sur une des deux périodes comparées.
#[derive(Clone, Copy, Debug)]
pub struct Detail {
    pub first: u8,
    pub second: u8,
    pub recent: bool,
    pub count: u64,
    pub ms: u64,
}

#[derive(Clone, Debug, Default)]
pub struct Raw {
    /// Un total par jour ; le dernier est celui de la fin de période.
    pub days: Vec<Sum>,
    /// Premier jour du journal.
    pub first: Option<i64>,
    pub details: Vec<Detail>,
}

/// Un jour, ou une semaine sur la vue d'un an.
#[derive(Clone, Copy, Debug)]
pub struct Point {
    pub from: i64,
    pub to: i64,
    pub sum: Sum,
}

impl Point {
    pub fn speed(&self) -> Option<u64> {
        (self.sum.ms >= MIN_POINT_MS).then(|| self.sum.speed())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trend {
    pub first: u8,
    pub second: u8,
    pub before: u64,
    pub now: u64,
    /// Lenteur actuelle, de 0 à 4, comme sur le clavier.
    pub level: usize,
}

impl Trend {
    pub fn change(&self) -> i64 {
        self.now as i64 - self.before as i64
    }
}

#[derive(Clone, Debug, Default)]
pub struct View {
    pub headline: String,
    /// Phrase d'accompagnement des premiers jours.
    pub help: Option<String>,
    pub points: Vec<Point>,
    pub total: Sum,
    pub recent: Sum,
    pub better: Vec<Trend>,
    pub stuck: Vec<Trend>,
    /// Assez de détail pour comparer au moins une touche.
    pub compared: bool,
    pub start: i64,
}

/// Bornes et pas de l'axe des vitesses, pour 2 à 4 intervalles ronds.
pub fn axis(min: u64, max: u64) -> (u64, u64, u64) {
    for step in [5, 10, 20, 50, 100] {
        let lo = min / step * step;
        let hi = max.div_ceil(step).max(lo / step + 2) * step;
        if (hi - lo) / step <= 4 {
            return (lo, hi, step);
        }
    }
    (0, max.max(1), max.max(1))
}

pub(crate) fn sum<'a>(days: impl IntoIterator<Item = &'a Sum>) -> Sum {
    days.into_iter().fold(Sum::default(), |a, d| Sum { keys: a.keys + d.keys, words: a.words + d.words, ms: a.ms + d.ms })
}

/// Lundi = 0. Le 1er janvier 1970 était un jeudi.
pub(crate) fn weekday(day: i64) -> i64 {
    (day + 3).rem_euclid(7)
}

pub(crate) fn trends(details: &[Detail]) -> (Vec<Trend>, Vec<Trend>, bool) {
    let mean = |d: &Detail| d.ms as f64 / d.count as f64;
    let usable = || details.iter().filter(|d| d.count >= MIN_KEY_COUNT);
    // Une touche se compare aux touches, un enchaînement aux enchaînements.
    let median = |pair: bool| {
        let mut m: Vec<f64> = usable().filter(|d| d.recent && (d.second != 0) == pair).map(mean).collect();
        m.sort_by(f64::total_cmp);
        m.get(m.len() / 2).copied().unwrap_or(1.0).max(1.0)
    };
    let medians = [median(false), median(true)];
    let (mut better, mut stuck, mut compared) = (vec![], vec![], false);
    for d in usable().filter(|d| d.recent) {
        let Some(old) = usable().find(|o| !o.recent && (o.first, o.second) == (d.first, d.second)) else { continue };
        compared = true;
        let (was, now) = (mean(old), mean(d));
        let median = medians[(d.second != 0) as usize];
        let t = Trend { first: d.first, second: d.second, before: was.round() as u64, now: now.round() as u64, level: level(now, median) };
        let clear = (now - was).abs() / was.max(1.0) >= MIN_CHANGE && t.change().abs() >= MIN_CHANGE_MS;
        if clear && now < was {
            better.push(t);
        } else if clear || now >= median * SLOW_RATIO {
            stuck.push(t);
        }
    }
    better.sort_by_key(|t| (t.change(), t.first, t.second));
    stuck.sort_by_key(|t| (std::cmp::Reverse(t.now), t.first, t.second));
    better.truncate(ROWS);
    stuck.truncate(ROWS);
    (better, stuck, compared)
}

/// `end` : dernier jour montré. `raw.days` se termine ce jour-là.
pub fn view(raw: &Raw, year: bool, end: i64, today: i64, label: impl Fn(u8) -> String) -> View {
    let n = raw.days.len() as i64;
    let at = |day: i64| usize::try_from(day - (end - n + 1)).ok().and_then(|i| raw.days.get(i)).copied().unwrap_or_default();
    let range = |from: i64, to: i64| sum(&(from..=to).map(at).collect::<Vec<_>>());
    let points: Vec<Point> = if year {
        // Semaines du lundi au dimanche ; la dernière peut être en cours.
        let monday = end - weekday(end);
        (0..52).rev().map(|w| monday - w * 7).map(|m| Point { from: m, to: (m + 6).min(end), sum: range(m, m + 6) }).collect()
    } else {
        (end - MONTH + 1..=end).map(|d| Point { from: d, to: d, sum: at(d) }).collect()
    };
    let total = sum(points.iter().map(|p| &p.sum));
    let recent = range(end - RECENT + 1, end);
    let before = range(end - RECENT - BEFORE + 1, end - RECENT);
    let (better, stuck, compared) = trends(&raw.details);
    let now = end == today;
    let mut help = None;
    let headline = if raw.first.is_none() {
        help = Some("Écris dans une application autorisée : ta première journée apparaîtra ici.".into());
        "Ton historique commencera avec tes premiers mots.".into()
    } else if recent.ms >= MIN_COMPARE_MS && before.ms >= MIN_COMPARE_MS {
        let d = recent.speed() as i64 - before.speed() as i64;
        let start = match (d, now) {
            (2.., true) => format!("Tu gagnes {d}\u{a0}mots/min"),
            (2.., false) => format!("Tu gagnais {d}\u{a0}mots/min"),
            (..=-2, true) => format!("Tu perds {}\u{a0}mots/min", -d),
            (..=-2, false) => format!("Tu perdais {}\u{a0}mots/min", -d),
            (_, true) => "Ton rythme est stable".into(),
            (_, false) => "Ton rythme était stable".into(),
        };
        match better.iter().find(|t| t.second == 0) {
            Some(t) => {
                let link = if d <= -2 { "mais" } else { "et" };
                let verb = if now { "progresse" } else { "progressait" };
                format!("{start}, {link}\u{a0}{}\u{a0}{verb}\u{a0}le\u{a0}plus.", key_name(&label(t.first)))
            }
            None => format!("{start}."),
        }
    } else if now && raw.first.is_some_and(|f| f > end - RECENT - BEFORE) {
        let first = raw.first.unwrap_or(end);
        let written = (first..=end).filter(|d| at(*d).keys > 0).count();
        let days = if written > 1 { format!("{written} jours") } else { "Un jour".into() };
        help = Some(if first + RECENT > today {
            format!("{days} d’écriture pour l’instant. Les premières comparaisons arriveront vers le {}.", short_date(first + RECENT))
        } else {
            format!("{days} d’écriture pour l’instant. Encore un peu, et tes semaines pourront se comparer.")
        });
        "Ton historique commence.".into()
    } else if total.keys == 0 {
        "Rien d’écrit sur cette période.".into()
    } else if now {
        format!("Tu tapes à {}\u{a0}mots/min.", total.speed())
    } else {
        format!("Tu tapais à {}\u{a0}mots/min.", total.speed())
    };
    let start = points[0].from;
    View { headline, help, points, total, recent, better, stuck, compared, start }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TODAY: i64 = 20_812; // vendredi 25 décembre 2026

    fn l(vk: u8) -> String {
        (vk as char).to_string()
    }
    fn d(first: u8, second: u8, recent: bool, count: u64, mean: u64) -> Detail {
        Detail { first, second, recent, count, ms: count * mean }
    }
    /// Une journée de dix minutes à la vitesse donnée.
    fn at(speed: u64) -> Sum {
        Sum { keys: speed * 50, words: speed * 10, ms: 600_000 }
    }
    fn raw(speed: impl Fn(i64) -> u64) -> Raw {
        let days = (0..SPAN).rev().map(|ago| match speed(ago) { 0 => Sum::default(), s => at(s) }).collect();
        Raw { days, first: Some(TODAY - SPAN + 1), details: vec![] }
    }

    #[test]
    fn premiers_jours() {
        let v = view(&Raw::default(), false, TODAY, TODAY, l);
        assert!(v.headline.contains("commencera") && v.help.is_some() && v.points.len() == 30);
        let mut r = raw(|ago| if ago == 0 { 50 } else { 0 });
        r.first = Some(TODAY);
        let v = view(&r, false, TODAY, TODAY, l);
        assert_eq!(v.headline, "Ton historique commence.");
        assert_eq!(v.help.unwrap(), "Un jour d’écriture pour l’instant. Les premières comparaisons arriveront vers le 1er janvier.");
        assert_eq!(v.points.iter().filter_map(Point::speed).collect::<Vec<_>>(), [50]);
        // Dix jours plus tôt, mais rien depuis : aucune date promise.
        let mut r = raw(|ago| if ago == 0 || ago > 10 { 0 } else if ago == 10 { 50 } else { 0 });
        r.first = Some(TODAY - 10);
        assert!(view(&r, false, TODAY, TODAY, l).help.unwrap().contains("Encore un peu"));
    }

    #[test]
    fn progres_sur_sept_jours() {
        let mut r = raw(|ago| if ago < 7 { 58 } else { 54 });
        assert_eq!(view(&r, false, TODAY, TODAY, l).headline, "Tu gagnes 4\u{a0}mots/min.");
        r.details = vec![d(b'E', 0, true, 50, 150), d(b'E', 0, false, 50, 200)];
        let v = view(&r, false, TODAY, TODAY, l);
        assert_eq!(v.headline, "Tu gagnes 4\u{a0}mots/min, et\u{a0}le\u{a0}e\u{a0}progresse\u{a0}le\u{a0}plus.");
        assert!(view(&r, false, TODAY, TODAY + 40, l).headline.starts_with("Tu gagnais 4"));
        let r = raw(|ago| if ago < 7 { 50 } else { 54 });
        assert_eq!(view(&r, true, TODAY, TODAY, l).headline, "Tu perds 4\u{a0}mots/min.");
        assert_eq!(view(&raw(|_| 0), false, TODAY, TODAY, l).headline, "Rien d’écrit sur cette période.");
        assert_eq!(view(&raw(|ago| if ago > 20 { 40 } else { 0 }), false, TODAY, TODAY, l).headline, "Tu tapes à 40\u{a0}mots/min.");
    }

    #[test]
    fn semaines_du_lundi_au_dimanche() {
        let v = view(&raw(|ago| if ago == 5 { 90 } else { 40 }), true, TODAY, TODAY, l);
        assert_eq!(v.points.len(), 52);
        let last = v.points[51];
        assert_eq!((last.from, last.to), (TODAY - 4, TODAY), "semaine en cours, depuis lundi");
        assert_eq!(last.sum.ms, 5 * 600_000);
        // Dimanche dernier compte dans la semaine d'avant.
        assert_eq!((v.points[50].from, v.points[50].to, v.points[50].speed()), (TODAY - 11, TODAY - 5, Some(47)));
        assert!(v.points[0].from > TODAY - SPAN, "toutes les semaines sont lues en entier");
        assert_eq!(v.points[0].sum.ms, 7 * 600_000);
    }

    #[test]
    fn ce_qui_progresse_et_ce_qui_resiste() {
        let r = [
            d(b'A', 0, false, 50, 130), d(b'A', 0, true, 50, 130), // rapide et stable : rien à dire
            d(b'B', 0, false, 50, 132), d(b'B', 0, true, 50, 131),
            d(b'E', 0, false, 50, 236), d(b'E', 0, true, 50, 188), // progresse
            d(b'U', 0, false, 50, 288), d(b'U', 0, true, 50, 286), // lente et stable
            d(b'N', 0, false, 50, 120), d(b'N', 0, true, 50, 135), // rapide mais ralentit
            d(b'W', 0, false, 5, 300), d(b'W', 0, true, 50, 200),  // trop rare avant
            d(b'O', b'U', false, 40, 210), d(b'O', b'U', true, 40, 171),
        ];
        let (up, stuck, compared) = trends(&r);
        assert!(compared);
        assert_eq!(up.iter().map(|t| (t.first, t.second, t.change())).collect::<Vec<_>>(), [(b'E', 0, -48), (b'O', b'U', -39)]);
        assert_eq!(stuck.iter().map(|t| (t.first, t.change())).collect::<Vec<_>>(), [(b'U', -2), (b'N', 15)]);
        assert!(!trends(&r[10..11]).2);
    }

    #[test]
    fn axe_lisible() {
        assert_eq!(axis(48, 61), (45, 65, 5));
        assert_eq!(axis(50, 50), (50, 60, 5));
        assert_eq!(axis(12, 95), (0, 100, 50));
        assert_eq!(axis(30, 70), (30, 70, 10));
        assert_eq!(axis(0, 0), (0, 10, 5));
    }
}
