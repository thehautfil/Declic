//! Décide où la frappe peut être mesurée. En cas de doute, la réponse est non.

use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Volumes, vitesse et statistiques par touche.
    Full,
    /// Volumes et vitesse seulement.
    Counts,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Denied {
    Paused,
    UnknownApp,
    Secrets,
    Game,
    SharedHost,
    /// L'écran de Déclic et ses exercices.
    Itself,
    NotApproved,
}

impl Denied {
    /// Ces refus ne peuvent pas être levés par l'utilisateur.
    pub fn is_permanent(self) -> bool {
        matches!(self, Denied::UnknownApp | Denied::Secrets | Denied::Game | Denied::SharedHost | Denied::Itself)
    }

    pub fn label(self) -> &'static str {
        match self {
            Denied::Paused => "en pause",
            Denied::UnknownApp => "application inconnue, ignorée",
            Denied::Secrets => "protégée, jamais mesurée",
            Denied::Game => "jeu, jamais mesuré",
            Denied::SharedHost => "non mesurable (application Windows partagée)",
            Denied::Itself => "Déclic, jamais mesuré",
            Denied::NotApproved => "non mesurée",
        }
    }
}

/// Gestionnaires de mots de passe et fenêtres d'authentification de Windows.
const SECRET_APPS: &[&str] = &[
    "bitwarden", "1password", "keepass", "lastpass", "dashlane", "enpass", "nordpass",
    "protonpass", "proton pass", "credentialuibroker", "consent.exe", "logonui",
    "authenticator",
];

const GAME_FOLDERS: &[&str] = &[
    "\\steamapps\\", "\\epic games\\", "\\riot games\\", "\\gog galaxy\\games\\", "\\gog games\\",
    "\\xboxgames\\", "\\ubisoft game launcher\\games\\", "\\ea games\\", "\\origin games\\",
    "\\rockstar games\\", "\\battle.net\\", "\\.minecraft\\", "\\roblox\\",
];

/// Un seul programme pour plusieurs applications : l'autoriser serait trop large.
const SHARED_HOSTS: &[&str] = &["applicationframehost.exe", "explorer.exe", "javaw.exe"];

const COUNTS_ONLY: &[&str] = &[
    "chrome.exe", "msedge.exe", "firefox.exe", "brave.exe", "opera.exe", "vivaldi.exe",
    "zen.exe", "librewolf.exe", "arc.exe", "chromium.exe",
    // Terminaux : Windows ne sait pas qu'on y tape un mot de passe (ssh, sudo...).
    "windowsterminal.exe", "openconsole.exe", "conhost.exe", "cmd.exe", "powershell.exe",
    "pwsh.exe", "alacritty.exe", "wezterm-gui.exe", "mintty.exe", "putty.exe",
];

const SECRET_FIELD_WORDS: &[&str] = &[
    "password", "passwd", "mot de passe", "mots de passe", "passphrase", "passcode",
    "phrase secrète", "phrase de passe", "code pin", "pin code", "otp", "one-time",
    "code de vérification", "verification code", "cvv", "cvc", "card number", "cardnumber",
    "numéro de carte", "clé secrète", "secret key", "api key",
];

pub fn exe_name(path: &str) -> String {
    path.rsplit(['\\', '/']).next().unwrap_or(path).to_lowercase()
}

pub fn title_is_secret(title: &str) -> bool {
    title.to_lowercase().contains("bitwarden")
}

/// Mode proposé quand l'utilisateur autorise une application.
pub fn default_mode(exe: &str) -> Mode {
    if forced_counts(exe) { Mode::Counts } else { Mode::Full }
}

/// Navigateurs et terminaux : jamais de détail par touche.
pub fn forced_counts(exe: &str) -> bool {
    COUNTS_ONLY.contains(&exe)
}

pub fn judge_window(
    path: Option<&str>,
    title: &str,
    exclusive_fullscreen: bool,
    paused: bool,
    approved: &Approved,
) -> Result<Mode, Denied> {
    let Some(path) = path.filter(|p| !p.is_empty()) else { return Err(Denied::UnknownApp) };
    let lower = path.to_lowercase();
    let exe = exe_name(path);
    if SECRET_APPS.iter().any(|s| exe.contains(s)) || title_is_secret(title) {
        return Err(Denied::Secrets);
    }
    if exclusive_fullscreen || GAME_FOLDERS.iter().any(|f| lower.contains(f)) {
        return Err(Denied::Game);
    }
    if SHARED_HOSTS.contains(&exe.as_str()) {
        return Err(Denied::SharedHost);
    }
    // Les exercices ont leurs propres tables : ils ne doivent jamais entrer dans la frappe normale.
    if exe == "declic.exe" {
        return Err(Denied::Itself);
    }
    if paused {
        return Err(Denied::Paused);
    }
    match approved.0.get(&exe) {
        None => Err(Denied::NotApproved),
        Some(_) if forced_counts(&exe) => Ok(Mode::Counts),
        Some(mode) => Ok(*mode),
    }
}

/// Ce que Windows dit du champ qui a le focus.
#[derive(Clone, Debug, Default)]
pub struct Field {
    pub id: Vec<i32>,
    /// `None` : Windows n'a pas répondu.
    pub password: Option<bool>,
    pub name: String,
    pub automation_id: String,
    /// On ne voit que la fenêtre, pas le champ réel : un mot de passe passerait inaperçu.
    pub opaque: bool,
    /// Position à l'écran : gauche, haut, droite, bas.
    pub place: [i32; 4],
    /// Le focus est sur une liste de suggestions ouverte pendant la frappe.
    pub popup: bool,
    /// Le champ est à l'intérieur d'une page ou extension Bitwarden.
    pub in_vault: bool,
}

pub fn field_is_safe(f: &Field) -> bool {
    if f.password != Some(false) || f.id.is_empty() || f.opaque || f.in_vault {
        return false;
    }
    let text = format!("{} {}", f.name, f.automation_id).to_lowercase();
    !SECRET_FIELD_WORDS.iter().any(|w| text.contains(w))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Safe,
    Unsafe,
    /// Suggestions ouvertes : attendre de revoir le champ avant de décider.
    Unsure,
}

/// Durée pendant laquelle un champ qui ressemble à un mot de passe récent reste refusé.
const LOOKALIKE_MS: u64 = 600_000;

/// Champs déjà vus en mot de passe. « Afficher le mot de passe » en fait un champ
/// ordinaire, parfois recréé avec une autre identité : on le reconnaît à son nom,
/// à son identifiant ou à sa place dans la même fenêtre.
#[derive(Default)]
pub struct Secrets(Vec<(isize, u64, Field)>);

impl Secrets {
    pub fn judge(&mut self, window: isize, now: u64, f: &Field) -> Verdict {
        if f.password == Some(true) {
            self.0.retain(|(_, _, s)| s.id != f.id);
            if self.0.len() == 128 {
                self.0.remove(0);
            }
            self.0.push((window, now, f.clone()));
            return Verdict::Unsafe;
        }
        if f.popup && f.password == Some(false) && !f.in_vault {
            return Verdict::Unsure;
        }
        if !field_is_safe(f) {
            return Verdict::Unsafe;
        }
        for (w, seen, s) in &mut self.0 {
            let alike = *w == window
                && now.saturating_sub(*seen) < LOOKALIKE_MS
                && ((!f.name.is_empty() && f.name == s.name)
                    || (!f.automation_id.is_empty() && f.automation_id == s.automation_id)
                    || (f.place != [0; 4] && f.place[..2] == s.place[..2]));
            if alike {
                *seen = now;
            }
            if alike || s.id == f.id {
                return Verdict::Unsafe;
            }
        }
        Verdict::Safe
    }
}

/// Applications autorisées, enregistrées dans un fichier texte lisible.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Approved(pub BTreeMap<String, Mode>);

impl Approved {
    pub fn parse(text: &str) -> Self {
        let mut map = BTreeMap::new();
        for line in text.lines() {
            let line = line.trim_start_matches('\u{feff}').trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (exe, mode) = line.split_once('=').unwrap_or((line, "compteurs"));
            // Une valeur mal écrite retombe sur le mode le plus prudent.
            let mode = if mode.trim().eq_ignore_ascii_case("complet") { Mode::Full } else { Mode::Counts };
            map.insert(exe.trim().to_lowercase(), mode);
        }
        Approved(map)
    }

    pub fn to_text(&self) -> String {
        let mut out = String::from(
            "# Applications où Déclic mesure la frappe. Toutes les autres sont ignorées.\n\
             # complet   = vitesse, volume et statistiques par touche\n\
             # compteurs = vitesse et volume seulement\n",
        );
        for (exe, mode) in &self.0 {
            let mode = if *mode == Mode::Full { "complet" } else { "compteurs" };
            out.push_str(&format!("{exe} = {mode}\n"));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok() -> Approved {
        Approved::parse("code.exe = complet\nfirefox.exe = complet\nbitwarden.exe = complet\njeu.exe=complet\nexplorer.exe=complet")
    }
    fn judge(path: &str, title: &str) -> Result<Mode, Denied> {
        judge_window(Some(path), title, false, false, &ok())
    }

    #[test]
    fn seules_les_applications_autorisees_passent() {
        assert_eq!(judge(r"C:\Apps\Code.exe", "main.rs"), Ok(Mode::Full));
        assert_eq!(judge(r"C:\Apps\NouveauJeu.exe", ""), Err(Denied::NotApproved));
        assert_eq!(judge_window(None, "", false, false, &ok()), Err(Denied::UnknownApp));
        assert_eq!(judge_window(Some(r"C:\Code.exe"), "", false, true, &ok()), Err(Denied::Paused));
    }

    #[test]
    fn declic_ne_se_mesure_pas_meme_autorise() {
        let a = Approved::parse("declic.exe = complet");
        assert_eq!(judge_window(Some("C:\\Programs\\Declic\\Declic.exe"), "Déclic", false, false, &a), Err(Denied::Itself));
    }

    #[test]
    fn bitwarden_reste_bloque_meme_autorise() {
        assert_eq!(judge(r"C:\X\Bitwarden.exe", ""), Err(Denied::Secrets));
        assert_eq!(judge(r"C:\X\firefox.exe", "Coffre | Bitwarden"), Err(Denied::Secrets));
        assert!(Denied::Secrets.is_permanent());
    }

    #[test]
    fn jeux_bloques_meme_autorises() {
        assert_eq!(judge(r"D:\SteamLibrary\steamapps\common\X\jeu.exe", ""), Err(Denied::Game));
        assert_eq!(judge_window(Some(r"C:\jeu.exe"), "", true, false, &ok()), Err(Denied::Game));
    }

    #[test]
    fn navigateurs_sans_detail_par_touche() {
        assert_eq!(judge(r"C:\X\firefox.exe", "Accueil"), Ok(Mode::Counts));
        assert_eq!(judge(r"C:\Windows\explorer.exe", ""), Err(Denied::SharedHost));
    }

    #[test]
    fn champs_sensibles_ou_douteux_refuses() {
        let sain = Field { id: vec![1], password: Some(false), name: "Message".into(), ..Default::default() };
        assert!(field_is_safe(&sain));
        for f in [
            Field { password: Some(true), ..sain.clone() },
            Field { password: None, ..sain.clone() },
            Field { id: vec![], ..sain.clone() },
            Field { opaque: true, ..sain.clone() },
            Field { in_vault: true, ..sain.clone() },
            Field { name: "Mot de passe maître".into(), ..sain.clone() },
            Field { automation_id: "login-Password".into(), ..sain.clone() },
        ] {
            assert!(!field_is_safe(&f), "{f:?}");
        }
    }

    #[test]
    fn mot_de_passe_affiche_reste_refuse() {
        let champ = |id, name: &str, place, password| Field {
            id: vec![id], name: name.into(), place, password: Some(password), ..Default::default()
        };
        let mut s = Secrets::default();
        assert_eq!(s.judge(1, 0, &champ(1, "Champ", [10, 10, 50, 20], true)), Verdict::Unsafe);
        assert_eq!(s.judge(1, 10, &champ(1, "x", [0; 4], false)), Verdict::Unsafe, "même identité");
        assert_eq!(s.judge(1, 10, &champ(2, "Champ", [10, 90, 50, 99], false)), Verdict::Unsafe, "même nom");
        assert_eq!(s.judge(1, 10, &champ(2, "", [10, 10, 60, 20], false)), Verdict::Unsafe, "même place");
        assert_eq!(s.judge(1, 10, &champ(3, "Message", [10, 90, 50, 99], false)), Verdict::Safe);
        assert_eq!(s.judge(2, 10, &champ(4, "Champ", [10, 10, 50, 20], false)), Verdict::Safe, "autre fenêtre");
        assert_eq!(s.judge(1, 10 + LOOKALIKE_MS, &champ(2, "Champ", [0; 4], false)), Verdict::Safe, "expiré");
        let liste = Field { popup: true, opaque: true, ..champ(5, "suggestion", [0; 4], false) };
        assert_eq!(s.judge(1, 20, &liste), Verdict::Unsure);
    }

    #[test]
    fn liste_relue_a_l_identique_et_prudente() {
        assert_eq!(Approved::parse(&ok().to_text()), ok());
        assert_eq!(Approved::parse("A.exe = compelt").0["a.exe"], Mode::Counts);
        assert!(Approved::parse("# rien\n\n").0.is_empty());
    }
}
