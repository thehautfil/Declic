//! Quand proposer de mesurer une nouvelle application, et ce qui a déjà été répondu.
//! Le clavier n'y est pas écouté : seul le temps passé devant l'application compte, et il reste en mémoire.

use crate::policy::{Approved, Denied, Mode, exe_name};
use std::{collections::{BTreeMap, BTreeSet, HashMap}, fs, io, path::Path};

/// Temps d'utilisation active dans la journée avant de poser la question.
pub const ASK_MS: u64 = 5 * 60_000;
/// Sans clavier ni souris depuis ce délai, l'application n'est plus comptée comme utilisée.
pub const IDLE_MS: u64 = 60_000;
/// Une question laissée sans réponse revient un autre jour, jusqu'à ce nombre de fois.
const MAX_ASKED: u32 = 3;

/// Une application que l'on peut proposer : ni refusée par les règles, ni un morceau de Windows, ni un installateur.
pub fn eligible(path: &str, verdict: Result<Mode, Denied>) -> bool {
    let lower = path.to_lowercase();
    let exe = exe_name(path);
    let system = lower.get(1..).is_some_and(|p| p.starts_with(":\\windows\\"));
    let installer = lower.contains("\\temp\\") || ["setup", "install", "unins", "update"].iter().any(|w| exe.contains(w));
    verdict == Err(Denied::NotApproved) && !system && !installer && !exe.ends_with("host.exe")
}

/// Réponses gardées dans `propositions.txt`, à part des autorisations.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Offers {
    /// Ne rien proposer.
    pub off: bool,
    pub refused: BTreeSet<String>,
    /// Questions déjà posées, sans réponse.
    asked: BTreeMap<String, u32>,
    /// Jour de la dernière question.
    last: Option<i64>,
}

impl Offers {
    pub fn parse(text: &str) -> Self {
        let mut o = Offers::default();
        for line in text.lines() {
            let line = line.trim_start_matches('\u{feff}').trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (name, value) = line.split_once('=').unwrap_or((line, ""));
            let (name, value) = (name.trim().to_lowercase(), value.trim().to_lowercase());
            match name.as_str() {
                "proposer" => o.off = value != "oui",
                "dernier jour" => o.last = value.parse().ok(),
                _ => match value.strip_prefix("sans réponse").and_then(|n| n.trim().parse().ok()) {
                    Some(n) => { o.asked.insert(name, n); }
                    // Une valeur mal écrite vaut un refus : on ne dérange pas.
                    None => { o.refused.insert(name); }
                },
            }
        }
        o
    }

    pub fn to_text(&self) -> String {
        let mut out = String::from(
            "# Applications que Déclic a proposées. Celles qui sont mesurées sont dans applications.txt.\n\
             # refusée = ne plus proposer\n",
        );
        out.push_str(&format!("proposer = {}\n", if self.off { "non" } else { "oui" }));
        if let Some(d) = self.last {
            out.push_str(&format!("dernier jour = {d}\n"));
        }
        self.refused.iter().for_each(|e| out.push_str(&format!("{e} = refusée\n")));
        self.asked.iter().for_each(|(e, n)| out.push_str(&format!("{e} = sans réponse {n}\n")));
        out
    }

    pub fn may_ask(&self, exe: &str, day: i64) -> bool {
        !self.off && self.last != Some(day) && !self.refused.contains(exe) && self.asked.get(exe).is_none_or(|n| *n < MAX_ASKED)
    }

    /// La question vient d'être posée ; une réponse l'efface.
    pub fn ask(&mut self, exe: &str, day: i64) {
        self.last = Some(day);
        *self.asked.entry(exe.into()).or_default() += 1;
    }

    pub fn refuse(&mut self, exe: &str) {
        self.asked.remove(exe);
        self.refused.insert(exe.into());
    }

    pub fn forget(&mut self, exe: &str) {
        self.asked.remove(exe);
        self.refused.remove(exe);
    }
}

/// Temps passé aujourd'hui devant chaque application non mesurée. Jamais écrit sur le disque.
#[derive(Default)]
pub struct Tally {
    day: i64,
    ms: HashMap<String, u64>,
}

impl Tally {
    pub fn add(&mut self, exe: &str, day: i64, ms: u64) -> u64 {
        if self.day != day {
            *self = Tally { day, ms: HashMap::new() };
        }
        let t = self.ms.entry(exe.into()).or_default();
        *t += ms;
        *t
    }
}

fn read(file: &Path) -> io::Result<String> {
    match fs::read_to_string(file) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        r => r,
    }
}

/// Autorisations et réponses. Un fichier illisible n'autorise rien et ne propose rien.
pub fn load(folder: &Path) -> (Approved, Offers) {
    let offers = read(&folder.join("propositions.txt")).map(|t| Offers::parse(&t));
    (
        Approved::parse(&read(&folder.join("applications.txt")).unwrap_or_default()),
        offers.unwrap_or(Offers { off: true, ..Default::default() }),
    )
}

/// Relit, modifie puis réécrit : l'écran et la mesure changent les mêmes fichiers.
/// Un fichier illisible n'est jamais écrasé.
pub fn edit(folder: &Path, change: impl FnOnce(&mut Approved, &mut Offers)) -> io::Result<()> {
    let (list, answers) = (folder.join("applications.txt"), folder.join("propositions.txt"));
    let old = (Approved::parse(&read(&list)?), Offers::parse(&read(&answers)?));
    let mut new = old.clone();
    change(&mut new.0, &mut new.1);
    let write = |file: &Path, text: String| {
        let draft = file.with_extension("tmp");
        fs::write(&draft, text)?;
        fs::rename(&draft, file)
    };
    if new.0 != old.0 {
        write(&list, new.0.to_text())?;
    }
    if new.1 != old.1 {
        write(&answers, new.1.to_text())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy::judge_window;

    fn offered(path: &str, title: &str, full: bool) -> bool {
        eligible(path, judge_window(Some(path), title, full, false, &Approved::parse("obsidian.exe = complet")))
    }

    #[test]
    fn propose_une_application_ordinaire() {
        assert!(offered(r"C:\Program Files\Microsoft Office\root\Office16\WINWORD.EXE", "Compte rendu", false));
        assert!(offered(r"C:\Program Files\WindowsApps\Notepad\Notepad.exe", "Notes", false));
    }

    #[test]
    fn ne_propose_ni_jeu_ni_secret_ni_windows() {
        for path in [
            r"D:\SteamLibrary\steamapps\common\Jeu\jeu.exe", r"C:\Apps\Bitwarden\Bitwarden.exe", r"C:\Apps\KeePassXC.exe",
            r"C:\Windows\explorer.exe", r"C:\Windows\System32\Taskmgr.exe", r"C:\Windows\SystemApps\X\SearchHost.exe",
            r"C:\Apps\Declic\declic.exe", r"C:\Apps\Obsidian.exe", r"C:\Users\a\Downloads\truc-setup.exe",
            r"C:\Users\a\AppData\Local\Temp\x\truc.exe", "",
        ] {
            assert!(!offered(path, "", false), "{path}");
        }
        assert!(!offered(r"C:\Apps\outil.exe", "Coffre Bitwarden", false));
        assert!(!offered(r"C:\Apps\outil.exe", "", true), "plein écran exclusif");
        assert!(!eligible(r"C:\Apps\outil.exe", Err(Denied::Paused)));
    }

    #[test]
    fn une_question_par_jour_et_trois_au_plus() {
        let mut o = Offers::default();
        assert!(o.may_ask("a.exe", 10));
        o.ask("a.exe", 10);
        assert!(!o.may_ask("a.exe", 10) && !o.may_ask("b.exe", 10));
        assert!(o.may_ask("a.exe", 11) && o.may_ask("b.exe", 11));
        o.ask("a.exe", 11);
        o.ask("a.exe", 12);
        assert!(!o.may_ask("a.exe", 13) && o.may_ask("b.exe", 13));
        o.refuse("b.exe");
        assert!(!o.may_ask("b.exe", 14));
        o.forget("b.exe");
        assert!(o.may_ask("b.exe", 14));
        o.off = true;
        assert!(!o.may_ask("b.exe", 14));
    }

    #[test]
    fn reponses_relues_a_l_identique() {
        let mut o = Offers { off: true, ..Default::default() };
        o.ask("a.exe", 20_800);
        o.refuse("b.exe");
        assert_eq!(Offers::parse(&o.to_text()), o);
        assert!(Offers::parse("c.exe = nimporte\nd.exe").refused.len() == 2);
        assert!(Offers::parse("proposer = peut-être").off);
        assert_eq!(Offers::parse(""), Offers::default());
    }

    #[test]
    fn une_reponse_n_autorise_jamais() {
        let mut o = Offers::default();
        o.refuse("b.exe");
        assert!(!o.to_text().contains("complet") && !o.to_text().contains("compteurs"));
    }

    #[test]
    fn le_temps_repart_chaque_jour() {
        let mut t = Tally::default();
        t.add("a.exe", 1, 200_000);
        assert_eq!(t.add("a.exe", 1, 100_000), ASK_MS);
        assert_eq!(t.add("b.exe", 1, 5), 5);
        assert_eq!(t.add("a.exe", 2, 7), 7);
    }

    #[test]
    fn modification_sans_rien_perdre() {
        let d = std::env::temp_dir().join(format!("declic-propose-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("applications.txt"), "a.exe = complet\n").unwrap();
        edit(&d, |a, o| {
            a.0.insert("b.exe".into(), Mode::Counts);
            o.refuse("c.exe");
        }).unwrap();
        let (a, o) = load(&d);
        assert_eq!((a.0.len(), o.refused.len()), (2, 1));
        // Illisible (pas de l'UTF-8) : ni écrasé, ni autorisé, ni proposé.
        fs::write(d.join("applications.txt"), [0xFF, 0xFE, 0x61, 0x00]).unwrap();
        fs::write(d.join("propositions.txt"), [0xFF, 0xFE]).unwrap();
        assert!(edit(&d, |a, _| a.0.clear()).is_err());
        assert_eq!(fs::read(d.join("applications.txt")).unwrap().len(), 4);
        let (a, o) = load(&d);
        assert!(a.0.is_empty() && o.off);
        fs::remove_dir_all(&d).unwrap();
    }
}
