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

/// Année, mois et jour d'un numéro de jour.
pub fn civil(day: i64) -> (i64, i64, i64) {
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let e = z.rem_euclid(146_097);
    let y = (e - e / 1460 + e / 36_524 - e / 146_096) / 365;
    let d = e - (365 * y + y / 4 - y / 100);
    let m = (5 * d + 2) / 153;
    let month = if m < 10 { m + 3 } else { m - 9 };
    (y + era * 400 + (month <= 2) as i64, month, d - (153 * m + 2) / 5 + 1)
}

pub const MONTHS: [&str; 12] = ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"];

/// « 1er janvier »
pub fn short_date(day: i64) -> String {
    let (_, m, d) = civil(day);
    format!("{d}{} {}", if d == 1 { "er" } else { "" }, MONTHS[m as usize - 1])
}

/// « Vendredi 25 décembre », avec l'année si ce n'est pas celle d'aujourd'hui.
pub fn long_date(day: i64, today: i64) -> String {
    let names = ["Jeudi", "Vendredi", "Samedi", "Dimanche", "Lundi", "Mardi", "Mercredi"];
    let year = civil(day).0;
    let end = if year == civil(today).0 { String::new() } else { format!(" {year}") };
    format!("{} {}{end}", names[day.rem_euclid(7) as usize], short_date(day))
}

/// Une journée : les minutes du journal sont en temps universel, l'écran en heure locale.
#[derive(Clone, Copy, Debug)]
pub struct Range {
    pub day: i64,
    /// Minuit et minuit suivant. Un jour de changement d'heure dure 23 ou 25 h.
    pub start: i64,
    pub end: i64,
    /// Minute qui correspondrait à 0 h selon l'heure de midi : les heures affichées
    /// restent justes après un changement d'heure.
    pub clock: i64,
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
    /// Minute écrite la plus proche avant et après cette journée.
    pub earlier: Option<i64>,
    pub later: Option<i64>,
    /// (touche, frappes, durée totale, corrections) : depuis le début pour aujourd'hui,
    /// du jour seulement pour une journée passée.
    pub keys: Vec<(u8, u64, u64, u64)>,
    /// (première, seconde, frappes, durée totale), même période.
    pub pairs: Vec<(u8, u8, u64, u64)>,
    /// Du détail existe pour une autre disposition du clavier.
    pub elsewhere: bool,
}

/// En dessous, une moyenne par touche ne veut rien dire.
pub const MIN_KEY_COUNT: u64 = 20;
const MIN_DAYS: u64 = 3;
const MIN_TODAY_MS: u64 = 3 * 60_000;
pub const SLOW_RATIO: f64 = 1.4;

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
        "excel" => "Excel".into(),
        "powerpnt" => "PowerPoint".into(),
        "olk" | "outlook" => "Outlook".into(),
        "onenote" => "OneNote".into(),
        "ms-teams" | "teams" => "Teams".into(),
        "notepad" => "Bloc-notes".into(),
        "windowsterminal" => "Terminal".into(),
        "powershell" | "pwsh" => "PowerShell".into(),
        _ => {
            let mut c = base.chars();
            c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
        }
    }
}

/// Lenteur de 0 (rapide) à 4 (très lente), par rapport à la médiane.
pub fn level(ms: f64, median: f64) -> usize {
    [1.05, 1.2, SLOW_RATIO, 1.6].iter().filter(|r| ms / median >= **r).count()
}

/// « le é », « la touche « , » »
pub fn key_name(label: &str) -> String {
    if label.chars().all(char::is_alphabetic) { format!("le\u{a0}{}", label.to_lowercase()) } else { format!("la touche\u{a0}«\u{a0}{label}\u{a0}»") }
}

/// Moyennes par touche, comparées à la touche médiane de la même personne.
fn rate(raw: &Raw) -> (Vec<KeyView>, f64) {
    let mut means: Vec<f64> = raw.keys.iter().filter(|k| k.1 >= MIN_KEY_COUNT).map(|k| k.2 as f64 / k.1 as f64).collect();
    means.sort_by(f64::total_cmp);
    let median = means.get(means.len() / 2).copied().unwrap_or(1.0).max(1.0);
    let keys = raw.keys.iter().filter(|k| k.1 >= MIN_KEY_COUNT).map(|&(vk, count, total, corrected)| {
        let ms = total as f64 / count as f64;
        KeyView { vk, level: level(ms, median), ms: ms.round() as u64, count, corrected }
    }).collect();
    (keys, median)
}

pub fn view(raw: &Raw, any_app: bool, past: bool, label: impl Fn(u8) -> String) -> View {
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
        (0, _) if past => "Rien d’écrit ce jour-là.".into(),
        (0, _) if !any_app => "Choisis une première application à mesurer.".into(),
        (0, _) => "Rien d’écrit pour l’instant aujourd’hui.".into(),
        (_, Some(d)) if past && d >= 2 => "Tu as tapé plus vite que d’habitude".into(),
        (_, Some(d)) if past && d <= -2 => "Tu as tapé moins vite que d’habitude".into(),
        (_, Some(_)) if past => "Tu as tapé à ton rythme habituel".into(),
        (_, None) if past => format!("{} ce jour-là", words(total.words)),
        (_, Some(d)) if d >= 2 => "Tu tapes plus vite que d’habitude".into(),
        (_, Some(d)) if d <= -2 => "Tu tapes moins vite que d’habitude".into(),
        (_, Some(_)) => "Tu tapes à ton rythme habituel".into(),
        (_, None) => format!("Déjà {} aujourd’hui", words(total.words)),
    };
    let headline = match slowest {
        _ if total.keys == 0 => start,
        None => format!("{start}."),
        Some(k) => {
            let end = if past { "t’a\u{a0}freiné" } else { "te\u{a0}freine" };
            format!("{start}, et\u{a0}{}\u{a0}{end}.", key_name(&label(k.vk)))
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
        let v = view(&r, true, false, l);
        assert_eq!(v.headline, "Tu tapes plus vite que d’habitude, et\u{a0}le\u{a0}c\u{a0}te\u{a0}freine.");
        assert_eq!(v.delta, Some(6));
        r.keys = vec![(b'A', 100, 10_000, 0), (0xBC, 100, 30_000, 0), (b'B', 100, 10_000, 0)];
        r.before.ms = 5_400_000;
        assert_eq!(view(&r, true, false, l).headline, "Tu tapes à ton rythme habituel, et\u{a0}la touche\u{a0}«\u{a0},\u{a0}»\u{a0}te\u{a0}freine.");
        r.keys.clear();
        r.before.ms = 4_000_000;
        assert_eq!(view(&r, true, false, l).headline, "Tu tapes moins vite que d’habitude.");
    }

    #[test]
    fn sans_recul_pas_de_comparaison() {
        let mut r = raw();
        r.days_before = 2;
        r.keys.clear();
        let v = view(&r, true, false, l);
        assert_eq!((v.delta, v.headline.as_str()), (None, "Déjà 600\u{a0}mots aujourd’hui."));
        let vide = Raw::default();
        assert_eq!(view(&vide, true, false, l).headline, "Rien d’écrit pour l’instant aujourd’hui.");
        assert_eq!(view(&vide, false, false, l).headline, "Choisis une première application à mesurer.");
    }

    #[test]
    fn niveaux_et_touches_trop_rares() {
        let v = view(&raw(), true, false, l);
        assert_eq!(v.keys.iter().map(|k| k.level).collect::<Vec<_>>(), [0, 0, 3]);
        assert!(!v.keys.iter().any(|k| k.vk == b'D'), "5 frappes ne suffisent pas");
    }

    #[test]
    fn enchainements_du_plus_lent() {
        let mut r = raw();
        r.pairs = vec![(1, 2, 10, 1000), (3, 4, 10, 3000), (5, 6, 10, 2000), (7, 8, 10, 2500), (9, 9, 30, 4500)];
        let v = view(&r, true, false, l);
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
        for d in (-800..60_000).step_by(13) {
            let (y, m, j) = civil(d);
            assert_eq!(day_number(y, m, j), d);
        }
        assert_eq!((civil(20_812), civil(day_number(2028, 2, 29))), ((2026, 12, 25), (2028, 2, 29)));
        assert_eq!(long_date(20_812, 20_812), "Vendredi 25 décembre");
        assert_eq!(long_date(20_812, 20_819), "Vendredi 25 décembre 2026");
        assert_eq!(short_date(20_819), "1er janvier");
    }

    #[test]
    fn phrases_d_un_jour_passe() {
        let mut r = raw();
        assert_eq!(view(&r, true, true, l).headline, "Tu as tapé plus vite que d’habitude, et\u{a0}le\u{a0}c\u{a0}t’a\u{a0}freiné.");
        r.days_before = 0;
        r.keys.clear();
        assert_eq!(view(&r, true, true, l).headline, "600\u{a0}mots ce jour-là.");
        assert_eq!(view(&Raw::default(), false, true, l).headline, "Rien d’écrit ce jour-là.");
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
