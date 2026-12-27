//! Tes données en fichiers CSV, lisibles dans Excel ou LibreOffice. Les mêmes totaux que le journal, rien de plus.
//! Point-virgule et marque d'encodage : c'est ce qu'attend un Excel français.

use crate::{day::civil, exercise::accuracy, stats::wpm, store, words::Book};
use std::{fs, path::{Path, PathBuf}};

fn date(day: i64) -> String {
    // Le jour 0 réunit le détail des toutes premières versions, sans date.
    if day == 0 { return "sans date".into() }
    let (y, m, d) = civil(day);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Une cellule, protégée si elle contient un séparateur ou des guillemets.
fn cell(s: &str) -> String {
    if s.contains([';', '"', '\n', '\r']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.into() }
}

fn csv(header: &str, rows: impl IntoIterator<Item = Vec<String>>) -> String {
    let mut out = format!("\u{feff}{header}\r\n");
    for r in rows {
        out += &r.iter().map(|c| cell(c)).collect::<Vec<_>>().join(";");
        out += "\r\n";
    }
    out
}

fn drill(kind: i64) -> String {
    let name = match kind % 10 { 0 => "Bilan", 1 => "Mots difficiles", 2 => "Enchaînements", 3 => "Citations", 4 => "Ton texte", _ => "Autre" };
    if kind >= 10 { format!("{name} (anglais)") } else { name.into() }
}

/// Les fichiers : nom et contenu. `local` : minute du journal en heure locale ; `label` : nom d'une touche dans une disposition ; `name` : nom de la disposition.
pub fn files(journal: &Path, book: &Book, local: impl Fn(i64) -> i64, layout: i64, label: impl Fn(i64, u8) -> String, name: impl Fn(i64) -> String) -> Result<Vec<(&'static str, String)>, String> {
    let n = |s: &String| s.parse::<i64>().unwrap_or(0);
    let mean = |count: &String, ms: &String| (n(ms) / n(count).max(1)).to_string();
    let key = |layout: &String, s: &String| label(n(layout), n(s) as u8);
    let on = |s: &String| name(n(s));
    let speed = store::rows(journal, layout, "SELECT minute, app, keys, words, corrections, active_ms FROM minutes ORDER BY minute, app", 6)?;
    let keys = store::rows(journal, layout, "SELECT day, vk, count, total_ms, corrected, layout FROM layout_keys ORDER BY day, layout, vk", 6)?;
    let pairs = store::rows(journal, layout, "SELECT day, first, second, count, total_ms, layout FROM layout_pairs ORDER BY day, layout, first, second", 6)?;
    let drills = store::rows(journal, layout, "SELECT day, kind, active_ms, chars, typed, missed, layout FROM exercises ORDER BY id", 7)?;
    let mut out = vec![
        ("vitesse.csv", csv("jour;heure;application;touches;mots;corrections;temps en ms", speed.iter().map(|r| {
            let t = local(n(&r[0]));
            let of_day = t.rem_euclid(1440);
            let mut row = vec![date(t.div_euclid(1440)), format!("{:02}:{:02}", of_day / 60, of_day % 60)];
            row.extend(r[1..].iter().cloned());
            row
        }))),
        ("touches.csv", csv("jour;disposition;touche;frappes;temps moyen en ms;corrections", keys.iter()
            .map(|r| vec![date(n(&r[0])), on(&r[5]), key(&r[5], &r[1]), r[2].clone(), mean(&r[2], &r[3]), r[4].clone()]))),
        ("enchainements.csv", csv("jour;disposition;première touche;seconde touche;frappes;temps moyen en ms", pairs.iter()
            .map(|r| vec![date(n(&r[0])), on(&r[5]), key(&r[5], &r[1]), key(&r[5], &r[2]), r[3].clone(), mean(&r[3], &r[4])]))),
        ("exercices.csv", csv("jour;disposition;exercice;temps en ms;mots/min;% de touches justes", drills.iter().map(|r| {
            let (ms, chars, typed, missed) = (n(&r[2]) as u64, n(&r[3]) as u64, n(&r[4]) as u64, n(&r[5]) as u64);
            vec![date(n(&r[0])), on(&r[6]), drill(n(&r[1])), r[2].clone(), wpm(chars, ms).to_string(), accuracy(typed, missed).to_string()]
        }))),
    ];
    if !book.words.is_empty() {
        out.push(("mots.csv", csv("mot;vu;corrigé;mesuré;lent;temps en ms;temps attendu en ms", book.words.iter().map(|(w, t)| {
            vec![w.clone(), t.seen.to_string(), t.missed.to_string(), t.timed.to_string(), t.slow.to_string(), t.ms.to_string(), t.expected.to_string()]
        }))));
    }
    Ok(out)
}

/// Écrit les fichiers dans un nouveau dossier, sans jamais remplacer un export précédent.
pub fn write(parent: &Path, today: i64, files: &[(&str, String)]) -> Result<PathBuf, String> {
    let name = format!("Déclic {}", date(today));
    let to = (1..).map(|i| parent.join(if i == 1 { name.clone() } else { format!("{name} ({i})") })).find(|p| !p.exists()).unwrap();
    fs::create_dir(&to).map_err(|e| e.to_string())?;
    for (name, text) in files {
        fs::write(to.join(name), text).map_err(|e| e.to_string())?;
    }
    Ok(to)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stats::{Timing, Totals, Volume};

    #[test]
    fn fichiers_et_dossier() {
        let d = std::env::temp_dir().join(format!("declic-export-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir(&d).unwrap();
        let path = d.join("journal.db");
        let mut t = Totals::default();
        t.minutes.insert((20_814 * 1440 + 1439, "l;app \"x\".exe".into()), Volume { keys: 50, words: 9, corrections: 2, active_ms: 9000 });
        t.keys.insert((0, 7, 65), Timing { count: 2, total_ms: 300, corrected: 0 });
        t.keys.insert((20_814, 9, 66), Timing { count: 4, total_ms: 500, corrected: 1 });
        t.pairs.insert((20_814, 7, 65, 66), Timing { count: 2, total_ms: 301, corrected: 0 });
        store::save(&path, &t).unwrap();
        // Une heure d'avance : la dernière minute du 27 tombe le 28.
        let f = files(&path, &Book::default(), |m| m + 60, 7, |_, vk| (vk as char).to_string(), |l| format!("D{l}")).unwrap();
        assert_eq!(f.iter().map(|f| f.0).collect::<Vec<_>>(), ["vitesse.csv", "touches.csv", "enchainements.csv", "exercices.csv"]);
        let line = |i: usize, n: usize| f[i].1.lines().nth(n).unwrap().to_string();
        assert_eq!(line(0, 1), "2026-12-28;00:59;\"l;app \"\"x\"\".exe\";50;9;2;9000");
        assert_eq!((line(1, 1), line(1, 2)), ("sans date;D7;A;2;150;0".into(), "2026-12-27;D9;B;4;125;1".into()));
        assert_eq!(line(2, 1), "2026-12-27;D7;A;B;2;150");
        assert!(f.iter().all(|f| f.1.starts_with('\u{feff}')) && f[3].1.lines().count() == 1);
        let (a, b) = (write(&d, 20_814, &f).unwrap(), write(&d, 20_814, &f).unwrap());
        assert!(a.ends_with("Déclic 2026-12-27") && b.ends_with("Déclic 2026-12-27 (2)") && a.join("touches.csv").exists());
        // Sans journal : des fichiers vides, sans en créer un.
        let none = d.join("absent.db");
        assert!(files(&none, &Book::default(), |m| m, 7, |_, _| String::new(), |_| String::new()).unwrap()[0].1.lines().count() == 1 && !none.exists());
        assert_eq!((drill(4), drill(11)), ("Ton texte".into(), "Mots difficiles (anglais)".into()));
        fs::remove_dir_all(&d).unwrap();
    }
}
