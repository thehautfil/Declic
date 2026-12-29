//! Le bilan de la semaine : une phrase et un seul conseil. Aucun appel à Windows ici.

use crate::{
    day::{Sum, key_name, long_date, number},
    exercise::{Drill, Goal, Spot},
    history::{MIN_COMPARE_MS, Point, Raw, Trend, sum, trends, weekday},
};

/// Lundi de la semaine montrée d'office : celle en cours, ou la précédente si elle commence à peine.
pub fn latest(today: i64) -> i64 {
    let monday = today - weekday(today);
    if monday == today { monday - 7 } else { monday }
}

pub fn monday(day: i64) -> i64 {
    day - weekday(day)
}

#[derive(Clone, Debug, Default)]
pub struct View {
    pub headline: String,
    pub sub: String,
    /// Du lundi au dimanche ; les jours à venir sont vides.
    pub days: Vec<Point>,
    /// (valeur, légende, comparaison).
    pub figures: Vec<(String, &'static str, String)>,
    pub better: Vec<Trend>,
    pub stuck: Vec<Trend>,
}

/// `raw` se termine au dernier jour de la semaine, ou aujourd'hui si elle est en cours.
pub fn view(raw: &Raw, monday: i64, today: i64) -> View {
    let end = (monday + 6).min(today);
    let at = |day: i64| usize::try_from(day - end + raw.days.len() as i64 - 1).ok().and_then(|i| raw.days.get(i)).copied().unwrap_or_default();
    let range = |from: i64, to: i64| sum(&(from..=to).map(at).collect::<Vec<_>>());
    let days: Vec<Point> = (monday..monday + 7).map(|d| Point { from: d, to: d, sum: if d <= end { at(d) } else { Sum::default() } }).collect();
    let now = range(monday, end);
    // Une semaine en cours se compare aux mêmes jours de la semaine d'avant.
    let before = range(monday - 7, end - 7);
    let running = monday + 6 >= today;
    let when = if running { "Cette semaine" } else if monday + 13 >= today { "La semaine dernière" } else { "Cette semaine-là" };
    let enough = now.ms >= MIN_COMPARE_MS && before.ms >= MIN_COMPARE_MS;
    let d = now.speed() as i64 - before.speed() as i64;
    let headline = if now.keys == 0 {
        if running { "Rien d’écrit cette semaine pour l’instant.".into() } else { format!("{when}, tu n’as rien écrit.") }
    } else if enough {
        match (d, running) {
            (2.., true) => format!("{when}, tu gagnes {d}\u{a0}mots/min."),
            (2.., false) => format!("{when}, tu as gagné {d}\u{a0}mots/min."),
            (..=-2, true) => format!("{when}, tu perds {}\u{a0}mots/min.", -d),
            (..=-2, false) => format!("{when}, tu as perdu {}\u{a0}mots/min.", -d),
            (_, true) => format!("{when}, ton rythme est stable."),
            (_, false) => format!("{when}, ton rythme est resté stable."),
        }
    } else if running {
        format!("{when}, tu tapes à {}\u{a0}mots/min.", now.speed())
    } else {
        format!("{when}, tu tapais à {}\u{a0}mots/min.", now.speed())
    };
    let written = days.iter().filter(|p| p.sum.keys > 0).count();
    let fast = days.iter().filter_map(|p| Some((p.speed()?, p.from))).max_by_key(|p| (p.0, -p.1));
    let mut sub = match written { 0 => String::new(), 1 => "Un jour d’écriture.".into(), n => format!("{n} jours d’écriture.") };
    if let (Some((speed, day)), true) = (fast, written > 1) {
        let name = long_date(day, day).split(' ').next().unwrap_or_default().to_lowercase();
        sub += &format!(" Le plus rapide : {name}, à {speed}\u{a0}mots/min.");
    }
    let mut figures = vec![];
    if now.keys > 0 {
        let than = if running && end < monday + 6 { "que la semaine d’avant, aux mêmes jours" } else { "que la semaine d’avant" };
        let compare = |a: u64, b: u64, unit: &str| {
            let s = |n: u64| if n > 1 && !unit.is_empty() && !unit.contains('/') { "s" } else { "" };
            let n = a.abs_diff(b);
            match (enough, a.cmp(&b)) {
                (false, _) => String::new(),
                (_, std::cmp::Ordering::Equal) => format!("Autant {than}."),
                (_, o) => format!("{}\u{a0}{unit}{} de {} {than}.", number(n), s(n), if o.is_gt() { "plus" } else { "moins" }),
            }
        };
        figures = vec![
            (number(now.speed()), "mots/min", compare(now.speed(), before.speed(), "mots/min")),
            (number(now.words), "mots écrits", compare(now.words, before.words, "mot")),
            (crate::day::duration(now.ms), "d’écriture", compare((now.ms + 30_000) / 60_000, (before.ms + 30_000) / 60_000, "minute")),
        ];
    }
    let (better, stuck, _) = trends(&raw.details);
    View { headline, sub, days, figures, better, stuck }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Do {
    Start(Drill),
    NextGoal,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Advice {
    pub title: String,
    pub why: String,
    pub act: Do,
}

/// Un seul conseil. L'objectif en cours passe avant tout : deux pistes à la fois se contrediraient.
pub fn advice(v: &View, goal: Option<(&Goal, bool, Option<u64>)>, known: bool, label: impl Fn(u8) -> String) -> Advice {
    let drill = |s: &Spot| if s.second == 0 { Drill::Words } else { Drill::Links };
    let of = |t: &Trend| Spot { first: t.first, second: t.second, space: false };
    let on = |s: &Spot| {
        let n = s.name(&label);
        if s.second == 0 { format!("sur {n}") } else { format!("l’enchaînement {n}") }
    };
    if let Some((g, reached, current)) = goal {
        if reached {
            return Advice { title: "Passe à l’objectif suivant.".into(), why: format!("Celui {} est atteint.", if g.spot.second == 0 { on(&g.spot) } else { format!("sur {}", on(&g.spot)) }), act: Do::NextGoal };
        }
        let why = match current {
            Some(ms) => format!("Tu en es à {ms}\u{a0}ms, l’objectif est à {}\u{a0}ms.", g.target),
            None => format!("Tu partais de {}\u{a0}ms, l’objectif est à {}\u{a0}ms.", g.start, g.target),
        };
        return Advice { title: format!("Continue {}.", on(&g.spot)), why, act: Do::Start(drill(&g.spot)) };
    }
    if let Some(t) = v.stuck.first() {
        let s = of(t);
        let title = if s.second == 0 { format!("Travaille {}.", s.name(&label)) } else { format!("Travaille {}.", on(&s)) };
        let why = match t.change() {
            c if c >= 5 => format!("{}\u{a0}ms de plus que les 4 semaines d’avant.", c),
            _ => format!("Toujours lent : {}\u{a0}ms en moyenne.", t.now),
        };
        return Advice { title, why, act: Do::Start(drill(&s)) };
    }
    if let Some(t) = v.better.first() {
        let name = if t.second == 0 { key_name(&label(t.first)) } else { on(&of(t)) };
        return Advice { title: "Garde ce rythme.".into(), why: format!("Ce qui progresse le plus : {name}, {}\u{a0}ms de moins.", -t.change()), act: Do::Start(Drill::Quotes) };
    }
    if known {
        Advice { title: "Garde le rythme.".into(), why: "Rien ne te freine nettement. Une citation suffit pour t’entretenir.".into(), act: Do::Start(Drill::Quotes) }
    } else {
        Advice { title: "Fais un bilan.".into(), why: "Trois fois une minute, pour trouver ce qui te freine.".into(), act: Do::Start(Drill::Review) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::{Detail, SPAN};

    const SUNDAY: i64 = 20_814; // 27 décembre 2026
    fn l(vk: u8) -> String {
        (vk as char).to_string()
    }
    fn raw(speed: impl Fn(i64) -> u64) -> Raw {
        let days = (0..SPAN).rev().map(|ago| match speed(ago) { 0 => Sum::default(), s => Sum { keys: s * 50, words: s * 10, ms: 600_000 } }).collect();
        Raw { days, first: Some(0), details: vec![] }
    }

    #[test]
    fn semaine_montree() {
        assert_eq!((latest(SUNDAY), latest(SUNDAY + 1), latest(SUNDAY + 2)), (SUNDAY - 6, SUNDAY - 6, SUNDAY + 1), "le lundi, la semaine finie");
    }

    #[test]
    fn phrases() {
        let v = view(&raw(|ago| if ago < 7 { 65 } else { 60 }), SUNDAY - 6, SUNDAY);
        assert_eq!(v.headline, "Cette semaine, tu gagnes 5\u{a0}mots/min.");
        assert_eq!(v.sub, "7 jours d’écriture. Le plus rapide : lundi, à 65\u{a0}mots/min.");
        assert_eq!(v.figures[0], ("65".into(), "mots/min", "5\u{a0}mots/min de plus que la semaine d’avant.".into()));
        assert_eq!(v.figures[1].2, "350\u{a0}mots de plus que la semaine d’avant.");
        assert_eq!(v.figures[2].2, "Autant que la semaine d’avant.");
        // Mercredi : comparée au même début de semaine, jours à venir vides.
        let v = view(&raw(|ago| if ago < 3 { 60 } else if ago < 6 { 0 } else { 60 }), SUNDAY - 6, SUNDAY - 4);
        assert_eq!((v.headline.as_str(), v.days.iter().filter(|p| p.sum.keys > 0).count()), ("Cette semaine, ton rythme est stable.", 3));
        assert!(v.figures[1].2.ends_with("aux mêmes jours."));
        // Lundi : la semaine finie. Plus loin : au passé.
        assert_eq!(view(&raw(|ago| if ago < 7 { 50 } else { 60 }), SUNDAY - 6, SUNDAY + 1).headline, "La semaine dernière, tu as perdu 10\u{a0}mots/min.");
        assert_eq!(view(&raw(|ago| if ago < 7 { 50 } else { 0 }), SUNDAY - 6, SUNDAY + 30).headline, "Cette semaine-là, tu tapais à 50\u{a0}mots/min.");
        let v = view(&raw(|_| 0), SUNDAY - 6, SUNDAY);
        assert!(v.headline.starts_with("Rien") && v.figures.is_empty() && v.sub.is_empty());
    }

    #[test]
    fn un_seul_conseil() {
        let mut r = raw(|_| 60);
        let d = |first: u8, recent: bool, mean: u64| Detail { first, second: 0, recent, count: 50, ms: 50 * mean };
        for (k, was, now) in [(b'A', 100, 100), (b'B', 100, 100), (b'W', 200, 240), (b'E', 130, 100)] {
            r.details.extend([d(k, false, was), d(k, true, now)]);
        }
        let v = view(&r, SUNDAY - 6, SUNDAY);
        let a = advice(&v, None, true, l);
        assert_eq!((a.title.as_str(), a.why.as_str(), a.act), ("Travaille le\u{a0}w.", "40\u{a0}ms de plus que les 4 semaines d’avant.", Do::Start(Drill::Words)));
        // L'objectif en cours passe avant.
        let g = Goal { id: 1, spot: Spot { first: b'O', second: b'U', space: false }, daily: true, start: 260, target: 230 };
        let a = advice(&v, Some((&g, false, Some(245))), true, l);
        assert_eq!((a.title.as_str(), a.act), ("Continue l’enchaînement o puis u.", Do::Start(Drill::Links)));
        assert_eq!(advice(&v, Some((&g, true, None)), true, l).act, Do::NextGoal);
        assert_eq!(advice(&View::default(), None, false, l).act, Do::Start(Drill::Review));
    }
}
