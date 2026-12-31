//! Donne son icône au programme : menu Démarrer, barre des tâches, Explorateur.
//! Écrit le fichier objet lui-même : aucun outil de ressources n'est fourni avec Rust.

use std::{env, fs, path::Path};

const ICON: u32 = 3;
const GROUP: u32 = 14;

fn main() {
    println!("cargo:rerun-if-changed=assets/declic.ico");
    println!("cargo:rerun-if-changed=build.rs");
    // L'éditeur de liens de Microsoft attend un autre format : le programme y marche, sans icône.
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("gnu") {
        return;
    }
    let out = Path::new(&env::var("OUT_DIR").unwrap()).join("icone.o");
    fs::write(&out, object(&fs::read("assets/declic.ico").unwrap())).unwrap();
    println!("cargo:rustc-link-arg-bins={}", out.display());
}

/// Un dossier de ressources : `(numéro, position)`, bit de poids fort pour un sous-dossier.
fn folder(b: &mut Vec<u8>, entries: &[(u32, u32)]) {
    b.extend([0; 12]);
    b.extend(0u16.to_le_bytes());
    b.extend((entries.len() as u16).to_le_bytes());
    for (id, at) in entries {
        b.extend(id.to_le_bytes());
        b.extend(at.to_le_bytes());
    }
}

fn object(ico: &[u8]) -> Vec<u8> {
    let u16_at = |i: usize| u16::from_le_bytes(ico[i..i + 2].try_into().unwrap());
    let u32_at = |i: usize| u32::from_le_bytes(ico[i..i + 4].try_into().unwrap());
    let count = u16_at(4) as usize;

    // Le groupe reprend la liste du fichier .ico, avec un numéro à la place de chaque position.
    let mut group = ico[..6].to_vec();
    let mut files = vec![];
    for i in 0..count {
        let e = 6 + i * 16;
        group.extend(&ico[e..e + 12]);
        group.extend((i as u16 + 1).to_le_bytes());
        let (size, at) = (u32_at(e + 8) as usize, u32_at(e + 12) as usize);
        files.push(ico[at..at + size].to_vec());
    }
    files.push(group);

    // Trois étages : type, numéro, langue ; puis la description de chaque contenu, puis les contenus.
    const SUB: u32 = 1 << 31;
    let n = files.len() as u32;
    let size = |entries: u32| 16 + 8 * entries;
    let icons = size(2);
    let groups = icons + size(count as u32);
    let langs = groups + size(1);
    let infos = langs + n * size(1);
    let mut b = vec![];
    folder(&mut b, &[(ICON, SUB | icons), (GROUP, SUB | groups)]);
    folder(&mut b, &(0..count as u32).map(|i| (i + 1, SUB | (langs + i * size(1)))).collect::<Vec<_>>());
    folder(&mut b, &[(1, SUB | (langs + (n - 1) * size(1)))]);
    for i in 0..n {
        folder(&mut b, &[(0, infos + i * 16)]);
    }
    let mut at = infos + n * 16;
    for f in &files {
        for v in [at, f.len() as u32, 0, 0] {
            b.extend(v.to_le_bytes());
        }
        at += (f.len() as u32).next_multiple_of(8);
    }
    for f in &files {
        b.extend(f);
        b.resize(b.len().next_multiple_of(8), 0);
    }

    // En-tête, une section, une correction d'adresse par contenu, un symbole.
    let relocations = 60 + b.len() as u32;
    let mut o = vec![];
    o.extend(0x8664u16.to_le_bytes());
    o.extend(1u16.to_le_bytes());
    for v in [0, relocations + n * 10, 1] {
        o.extend(v.to_le_bytes());
    }
    o.extend([0; 4]);
    o.extend(b".rsrc\0\0\0");
    for v in [0, 0, b.len() as u32, 60, relocations, 0] {
        o.extend(v.to_le_bytes());
    }
    o.extend((n as u16).to_le_bytes());
    o.extend(0u16.to_le_bytes());
    // Données initialisées, lisibles, alignées sur 8 octets.
    o.extend(0x4040_0040u32.to_le_bytes());
    o.extend(b);
    for i in 0..n {
        o.extend((infos + i * 16).to_le_bytes());
        o.extend(0u32.to_le_bytes());
        // Adresse relative au début du programme.
        o.extend(3u16.to_le_bytes());
    }
    o.extend(b".rsrc\0\0\0");
    o.extend(0u32.to_le_bytes());
    o.extend(1u16.to_le_bytes());
    o.extend(0u16.to_le_bytes());
    o.extend([3, 0]);
    o.extend(4u32.to_le_bytes());
    o
}
