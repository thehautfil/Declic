//! Ce que raconte la journée : comparaisons, touches lentes et phrases de l'écran.
//! Aucun appel à Windows ici, pour que tout soit testable.

use crate::stats::wpm;

#[derive(Clone, Copy, Debug, Default)]
pub struct Sum {
    pub keys: u64,
    pub words: u64,
    pub ms: u64,
}

impl Sum {
    pub fn speed(&self) -> u64 {
        wpm(self.keys, self.ms)
    }
}

/// Numéro d'un jour du calendrier local, compté depuis le 1er janvier 1970.
/// Ne dépend ni du fuseau ni de l'heure d'été ; SQLite le relit avec `date(jour*86400, 'unixepoch')`.
pub fn day_number(year: i64, month: i64, day: i64) -> i64 {
    // Année commençant en mars : le 29 février tombe à la fin.
    let y = if month <= 2 { year - 1 } else { year };
    let m = (month + 9) % 12;
    y * 365 + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + (m * 153 + 2) / 5 + day - 1 - 719_468
}

/// Totaux lus dans le journal.
#[derive(Clone, Debug, Default)]
pub struct Raw {
    pub hours: [Sum; 24],
    /// Du plus écrit au moins écrit.
    pub apps: Vec<(String, Sum)>,
    /// Les 14 jours précédents, et le nombre de jours où tu as vraiment écrit.
    pub before: Sum,
    pub days_before: u64,
    /// (touche, frappes, durée totale, corrections), depuis le début.
    pub keys: Vec<(u8, u64, u64, u64)>,
    /// (première, seconde, frappes, durée totale), depuis le début.
    pub pairs: Vec<(u8, u8, u64, u64)>,
}

/// En dessous, une moyenne par touche ne veut rien dire.
pub const MIN_KEY_COUNT: u64 = 20;
const MIN_DAYS: u64 = 3;
const MIN_TODAY_MS: u64 = 3 * 60_000;
const SLOW_RATIO: f64 = 1.4;

#[derive(Clone, Debug, PartialEq)]
pub struct KeyView {
    pub vk: u8,
    /// De 0 (rapide) à 4 (très lente).
    pub level: usize,
    pub ms: u64,
    pub count: u64,
    pub corrected: u64,
}

#[derive(Clone, Debug, Default)]
pub struct View {
    pub headline: String,
    pub total: Sum,
    /// Écart avec le rythme habituel, si l'on a assez de recul.
    pub delta: Option<i64>,
    pub keys: Vec<KeyView>,
    pub pairs: Vec<(u8, u8, u64)>,
    pub other_pairs: Option<u64>,
}

pub fn number(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push('\u{a0}');
        }
        out.push(c);
    }
    out
}

pub fn duration(ms: u64) -> String {
    match (ms + 30_000) / 60_000 {
        0 => "moins d’une minute".into(),
        m if m < 60 => format!("{m}\u{a0}min"),
        m => format!("{}\u{a0}h\u{a0}{:02}", m / 60, m % 60),
    }
}

pub fn words(n: u64) -> String {
    format!("{}\u{a0}mot{}", number(n), if n > 1 { "s" } else { "" })
}

/// Nom lisible d'une application à partir de son exécutable.
pub fn app_name(exe: &str) -> String {
    let base = exe.strip_suffix(".exe").unwrap_or(exe);
    match base {
        "code" => "VS Code".into(),
        "vscodium" => "VSCodium".into(),
        "msedge" => "Edge".into(),
        "winword" => "Word".into(),
        "windowsterminal" => "Terminal".into(),
        "powershell" | "pwsh" => "PowerShell".into(),
        _ => {
            let mut c = base.chars();
            c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
        }
    }
}

/// Moyennes par touche, comparées à la touche médiane de la même personne.
fn rate(raw: &Raw) -> (Vec<KeyView>, f64) {
    let mut means: Vec<f64> = raw.keys.iter().filter(|k| k.1 >= MIN_KEY_COUNT).map(|k| k.2 as f64 / k.1 as f64).collect();
    means.sort_by(f64::total_cmp);
    let median = means.get(means.len() / 2).copied().unwrap_or(1.0).max(1.0);
    let keys = raw.keys.iter().filter(|k| k.1 >= MIN_KEY_COUNT).map(|&(vk, count, total, corrected)| {
        let ms = total as f64 / count as f64;
        let level = [1.05, 1.2, SLOW_RATIO, 1.6].iter().filter(|r| ms / median >= **r).count();
        KeyView { vk, level, ms: ms.round() as u64, count, corrected }
    }).collect();
    (keys, median)
}

pub fn view(raw: &Raw, any_app: bool, label: impl Fn(u8) -> String) -> View {
    let mut total = Sum::default();
    for h in &raw.hours {
        total.keys += h.keys;
        total.words += h.words;
        total.ms += h.ms;
    }
    let delta = (raw.days_before >= MIN_DAYS && total.ms >= MIN_TODAY_MS)
        .then(|| total.speed() as i64 - raw.before.speed() as i64);
    let (keys, median) = rate(raw);
    let slowest = keys.iter().filter(|k| k.ms as f64 >= median * SLOW_RATIO).max_by_key(|k| k.ms);

    let start = match (total.keys, delta) {
        (0, _) if !any_app => "Choisis une première application à mesurer.".into(),
        (0, _) => "Rien d’écrit pour l’instant aujourd’hui.".into(),
        (_, Some(d)) if d >= 2 => "Tu tapes plus vite que d’habitude".into(),
        (_, Some(d)) if d <= -2 => "Tu tapes moins vite que d’habitude".into(),
        (_, Some(_)) => "Tu tapes à ton rythme habituel".into(),
        (_, None) => format!("Déjà {} aujourd’hui", words(total.words)),
    };
    let headline = match slowest {
        _ if total.keys == 0 => start,
        None => format!("{start}."),
        Some(k) => {
            let l = label(k.vk);
            let name = if l.chars().all(char::is_alphabetic) { format!("le\u{a0}{}", l.to_lowercase()) } else { format!("la touche\u{a0}«\u{a0}{l}\u{a0}»") };
            format!("{start}, et\u{a0}{name}\u{a0}te\u{a0}freine.")
        }
    };

    let mut pairs: Vec<_> = raw.pairs.iter().filter(|p| p.2 > 0).collect();
    pairs.sort_by_key(|p| std::cmp::Reverse(p.3 / p.2));
    let (slow, rest) = pairs.split_at(pairs.len().min(3));
    let (n, ms) = rest.iter().fold((0, 0), |a, p| (a.0 + p.2, a.1 + p.3));
    View {
        headline,
        total,
        delta,
        keys,
        pairs: slow.iter().map(|p| (p.0, p.1, p.3 / p.2)).collect(),
        other_pairs: (n > 0).then(|| ms / n.max(1)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l(vk: u8) -> String {
        if vk == 0xBC { ",".into() } else { (vk as char).to_string() }
    }
    fn raw() -> Raw {
        let mut r = Raw::default();
        r.hours[9] = Sum { keys: 3000, words: 600, ms: 600_000 }; // 60 mots/min
        r.before = Sum { keys: 27_000, words: 5000, ms: 6_000_000 }; // 54
        r.days_before = 5;
        r.keys = vec![(b'A', 100, 10_000, 1), (b'B', 100, 11_000, 0), (b'C', 100, 17_000, 3), (b'D', 5, 9_000, 0)];
        r
    }

    #[test]
    fn phrase_selon_le_rythme_et_la_touche_lente() {
        let mut r = raw();
        let v = view(&r, true, l);
        assert_eq!(v.headline, "Tu tapes plus vite que d’habitude, et\u{a0}le\u{a0}c\u{a0}te\u{a0}freine.");
        assert_eq!(v.delta, Some(6));
        r.keys = vec![(b'A', 100, 10_000, 0), (0xBC, 100, 30_000, 0), (b'B', 100, 10_000, 0)];
        r.before.ms = 5_400_000;
        assert_eq!(view(&r, true, l).headline, "Tu tapes à ton rythme habituel, et\u{a0}la touche\u{a0}«\u{a0},\u{a0}»\u{a0}te\u{a0}freine.");
        r.keys.clear();
        r.before.ms = 4_000_000;
        assert_eq!(view(&r, true, l).headline, "Tu tapes moins vite que d’habitude.");
    }

    #[test]
    fn sans_recul_pas_de_comparaison() {
        let mut r = raw();
        r.days_before = 2;
        r.keys.clear();
        let v = view(&r, true, l);
        assert_eq!((v.delta, v.headline.as_str()), (None, "Déjà 600\u{a0}mots aujourd’hui."));
        let vide = Raw::default();
        assert_eq!(view(&vide, true, l).headline, "Rien d’écrit pour l’instant aujourd’hui.");
        assert_eq!(view(&vide, false, l).headline, "Choisis une première application à mesurer.");
    }

    #[test]
    fn niveaux_et_touches_trop_rares() {
        let v = view(&raw(), true, l);
        assert_eq!(v.keys.iter().map(|k| k.level).collect::<Vec<_>>(), [0, 0, 3]);
        assert!(!v.keys.iter().any(|k| k.vk == b'D'), "5 frappes ne suffisent pas");
    }

    #[test]
    fn enchainements_du_plus_lent() {
        let mut r = raw();
        r.pairs = vec![(1, 2, 10, 1000), (3, 4, 10, 3000), (5, 6, 10, 2000), (7, 8, 10, 2500), (9, 9, 30, 4500)];
        let v = view(&r, true, l);
        assert_eq!(v.pairs, [(3, 4, 300), (7, 8, 250), (5, 6, 200)]);
        assert_eq!(v.other_pairs, Some(137));
    }

    #[test]
    fn numero_du_jour() {
        assert_eq!(day_number(1970, 1, 1), 0);
        assert_eq!(day_number(2000, 3, 1) - day_number(2000, 2, 28), 2);
        assert_eq!(day_number(2100, 3, 1) - day_number(2100, 2, 28), 1);
        assert_eq!(day_number(2027, 1, 1) - day_number(2026, 12, 31), 1);
        assert_eq!(day_number(2026, 12, 25), 20_812);
    }

    #[test]
    fn textes() {
        assert_eq!(number(1_234_567), "1\u{a0}234\u{a0}567");
        assert_eq!((duration(20_000).as_str(), duration(48 * 60_000).as_str()), ("moins d’une minute", "48\u{a0}min"));
        assert_eq!(duration(72 * 60_000), "1\u{a0}h\u{a0}12");
        assert_eq!((app_name("obsidian.exe").as_str(), app_name("code.exe").as_str()), ("Obsidian", "VS Code"));
        assert_eq!(words(1), "1\u{a0}mot");
    }
}
