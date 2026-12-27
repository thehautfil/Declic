//! Un texte de la personne, préparé pour un exercice. Tout reste en mémoire :
//! rien d'ici ne va dans le journal. Aucun appel à Windows, pour que tout soit testable.

/// Au-delà, ce n'est sans doute pas un texte à recopier.
pub const MAX_BYTES: u64 = 2_000_000;
/// En dessous, il n'y a pas de quoi s'exercer.
const MIN_TEXT: usize = 100;
/// Longueur d'un passage : cinq lignes à l'écran.
const LONG: usize = 200;
const SHORT: usize = 12;
/// Un « mot » plus long est une adresse ou un code.
const LONG_WORD: usize = 30;

/// Lit les encodages courants sous Windows. `None` : ce n'est pas du texte.
pub fn decode(bytes: &[u8]) -> Option<String> {
    let wide = |b: &[u8], little: bool| {
        let units: Vec<u16> = b.chunks_exact(2).map(|c| if little { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) }).collect();
        String::from_utf16(&units).ok()
    };
    match bytes {
        [0xFF, 0xFE, rest @ ..] => return wide(rest, true),
        [0xFE, 0xFF, rest @ ..] => return wide(rest, false),
        _ if bytes.contains(&0) => return None,
        _ => {}
    }
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    Some(match std::str::from_utf8(bytes) {
        Ok(s) => s.into(),
        // Anciens fichiers du Bloc-notes : Windows-1252.
        Err(_) => bytes.iter().map(|b| match b {
            0x80 => '€', 0x85 => '…', 0x8C => 'Œ', 0x91 | 0x92 => '’', 0x93 => '“', 0x94 => '”', 0x96 => '–', 0x97 => '—', 0x9C => 'œ',
            0x80..=0x9F => ' ',
            b => *b as char,
        }).collect(),
    })
}

/// Lettre sans son accent, pour un clavier qui ne l'a pas.
fn base(c: char) -> Option<char> {
    Some(match c {
        'à' | 'â' | 'ä' | 'á' | 'ã' | 'å' => 'a', 'ç' => 'c', 'é' | 'è' | 'ê' | 'ë' => 'e', 'î' | 'ï' | 'í' | 'ì' => 'i', 'ñ' => 'n',
        'ô' | 'ö' | 'ó' | 'ò' | 'õ' => 'o', 'ù' | 'û' | 'ü' | 'ú' => 'u', 'ÿ' => 'y',
        'À' | 'Â' | 'Ä' | 'Á' | 'Ã' | 'Å' => 'A', 'Ç' => 'C', 'É' | 'È' | 'Ê' | 'Ë' => 'E', 'Î' | 'Ï' | 'Í' | 'Ì' => 'I', 'Ñ' => 'N',
        'Ô' | 'Ö' | 'Ó' | 'Ò' | 'Õ' => 'O', 'Ù' | 'Û' | 'Ü' | 'Ú' => 'U',
        _ => return None,
    })
}

/// Remplace ce que le clavier ne fait pas ; un mot qui garde une lettre impossible est retiré.
fn clean(line: &str, can: &impl Fn(char) -> bool) -> Vec<String> {
    // L'espace à l'intérieur des guillemets français disparaît avec eux.
    let mut line = line.replace(['\u{a0}', '\u{202f}', '\u{2009}', '\t'], " ");
    if !can('«') {
        line = line.replace("« ", "\"").replace(" »", "\"").replace(['«', '»'], "\"");
    }
    line.split_whitespace().filter_map(|word| {
        let mut out = String::new();
        for c in word.chars() {
            match c {
                c if can(c) => out.push(c),
                '’' | '‘' | 'ʼ' => out.push('\''),
                '“' | '”' | '„' => out.push('"'),
                '–' | '—' | '‑' | '−' => out.push('-'),
                '…' => out.push_str("..."),
                'œ' => out.push_str("oe"),
                'Œ' => out.push_str("Oe"),
                'æ' => out.push_str("ae"),
                'Æ' => out.push_str("Ae"),
                c if c.is_alphabetic() => out.push(base(c).filter(|b| can(*b))?),
                _ => {}
            }
        }
        let out: String = out.chars().filter(|c| can(*c)).collect();
        (!out.is_empty() && out.chars().count() <= LONG_WORD).then_some(out)
    }).collect()
}

/// Enlève les marques de Markdown d'une ligne. Le booléen : elle commence un nouveau bloc.
fn plain(line: &str) -> (String, bool) {
    let mut s = line.trim();
    let mut block = false;
    while let Some(rest) = ["> ", "- [ ] ", "- [x] ", "- ", "* ", "+ "].iter().find_map(|m| s.strip_prefix(m)) {
        (s, block) = (rest.trim_start(), true);
    }
    if s.starts_with('#') && s.trim_start_matches('#').starts_with(' ') {
        (s, block) = (s.trim_start_matches('#').trim(), true);
    }
    let digits = s.chars().take_while(char::is_ascii_digit).count();
    if digits > 0 && s[digits..].starts_with(". ") {
        (s, block) = (&s[digits + 2..], true);
    }
    // Liens et images : seul le texte visible reste.
    let (mut out, mut rest) = (String::new(), s);
    while let Some(i) = rest.find('[') {
        let image = rest[..i].ends_with('!');
        out.push_str(&rest[..i - image as usize]);
        let inside = &rest[i + 1..];
        let wiki = inside.strip_prefix('[').and_then(|r| r.split_once("]]"));
        let link = inside.split_once("](").and_then(|(name, r)| Some((name, r.split_once(')')?.1)));
        let (name, after) = match (wiki, link) {
            (Some((name, after)), _) => (name.rsplit('|').next().unwrap_or(name), after),
            (None, Some(l)) if !l.0.contains(']') => l,
            _ => ("[", inside),
        };
        if !image {
            out.push_str(name);
        }
        rest = after;
    }
    out.push_str(rest);
    (out.replace(['*', '`'], "").replace("__", "").replace("~~", "").replace("==", ""), block)
}

/// Paragraphes, sans les lignes coupées par l'éditeur.
fn paragraphs(text: &str, markdown: bool) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let (mut code, mut open) = (false, false);
    let mut lines = text.lines().peekable();
    // En-tête de propriétés, comme dans Obsidian.
    if markdown && lines.peek().is_some_and(|l| l.trim_end() == "---") && text.lines().skip(1).any(|l| l.trim_end() == "---") {
        lines.next();
        lines.by_ref().find(|l| l.trim_end() == "---");
    }
    for line in lines {
        if markdown && line.trim_start().starts_with("```") {
            (code, open) = (!code, false);
            continue;
        }
        if code || line.trim().is_empty() || (markdown && line.trim_start().starts_with('|')) {
            open = false;
            continue;
        }
        let (line, block) = if markdown { plain(line) } else { (line.trim().into(), false) };
        match out.last_mut() {
            Some(last) if open && !block && line.starts_with(char::is_lowercase) && !last.ends_with(['.', '!', '?', ':']) => {
                last.push(' ');
                last.push_str(&line);
            }
            _ => out.push(line),
        }
        open = true;
    }
    out
}

/// Passages à recopier, dans l'ordre du texte. Vide s'il n'y a pas assez à écrire.
pub fn passages(text: &str, markdown: bool, can: impl Fn(char) -> bool) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for p in paragraphs(text, markdown) {
        let mut words = clean(&p, &can);
        while !words.is_empty() {
            let (mut len, mut fits, mut sentence) = (0, 0, 0);
            for w in &words {
                len += w.chars().count() + (fits > 0) as usize;
                if len > LONG {
                    break;
                }
                fits += 1;
                if len >= LONG / 3 && w.trim_end_matches(['"', ')']).ends_with(['.', '!', '?']) {
                    sentence = fits;
                }
            }
            // Couper à la fin d'une phrase, sinon entre deux mots.
            let cut = if fits == words.len() || sentence == 0 { fits } else { sentence };
            let passage = words.drain(..cut).collect::<Vec<_>>().join(" ");
            if passage.chars().count() >= SHORT && passage.chars().any(char::is_alphabetic) {
                out.push(passage);
            }
        }
    }
    if out.iter().map(|p| p.chars().count()).sum::<usize>() < MIN_TEXT { vec![] } else { out }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un clavier français : ni « É », ni « œ », ni guillemets français.
    fn azerty(c: char) -> bool {
        c.is_ascii_graphic() || "éèàùçâêîôûëïÔ€".contains(c)
    }

    #[test]
    fn encodages() {
        assert_eq!(decode("\u{feff}été".as_bytes()).unwrap(), "été");
        assert_eq!(decode(&[0xE9, b't', 0xE9, 0x92]).unwrap(), "été’", "ancien Bloc-notes");
        assert_eq!(decode(&[0xFF, 0xFE, 0xE9, 0, b't', 0]).unwrap(), "ét");
        assert_eq!(decode(&[0xFE, 0xFF, 0, 0xE9]).unwrap(), "é");
        assert_eq!(decode(b"PK\x03\x04\0\0"), None, "un fichier Word n'est pas du texte");
    }

    #[test]
    fn caracteres_du_clavier() {
        let c = |s: &str| clean(s, &azerty).join(" ");
        assert_eq!(c("L’œuvre —\u{a0}« École »\u{a0}: 12 €…"), "L'oeuvre - \"Ecole\" : 12 €...");
        assert_eq!(c("Bravo 🎉 !"), "Bravo !");
        assert_eq!(c("Le mot Привет part, naïve reste"), "Le mot part, naïve reste");
        assert_eq!(c("voir https://exemple.fr/une/adresse/tres/longue ici"), "voir ici");
        assert_eq!(clean("été", &|c| c.is_ascii()).join(" "), "ete", "clavier sans accents");
    }

    #[test]
    fn markdown_enleve() {
        let t = "---\ntags: secret\n---\n# Un titre assez long\nUne ligne coupée par\nl’éditeur, avec **du gras** et [un lien](http://x.fr) ou [[note|son nom]].\n\n```\nlet code = 1;\n```\n| a | b |\n- [ ] une tâche à faire demain\n1. premier point de la liste\n![image](a.png)";
        let p = passages(t, true, azerty);
        assert_eq!(p, ["Un titre assez long", "Une ligne coupée par l'éditeur, avec du gras et un lien ou son nom.", "une tâche à faire demain", "premier point de la liste"]);
        assert_eq!(plain("un [crochet seul").0, "un [crochet seul");
        assert_eq!(plain("deux [a] et [b](c)").0, "deux [a] et b");
        // Dans un .txt, rien n'est enlevé.
        assert!(passages(&"# Un dièse reste un dièse.\n".repeat(5), false, azerty)[0].starts_with('#'));
    }

    #[test]
    fn longs_paragraphes() {
        let t = "Une phrase de longueur moyenne, écrite pour cet essai. ".repeat(12);
        let p = passages(&t, false, azerty);
        assert!(p.len() > 2 && p.iter().all(|p| p.chars().count() <= LONG && p.ends_with('.')), "{p:?}");
        assert_eq!(p.join(" "), t.trim(), "rien de perdu, dans l'ordre");
        let p = passages(&"mot ".repeat(200), false, azerty);
        assert!(p.iter().all(|p| p.chars().count() <= LONG));
        assert!(passages("Trop court.", false, azerty).is_empty() && passages("", true, azerty).is_empty());
    }
}
