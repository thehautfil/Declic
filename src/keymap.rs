//! Reconnaît une disposition de clavier à la place réelle de ses touches, pour ne pas mélanger des mesures
//! faites avec des doigts différents. Deux claviers qui placent tout au même endroit comptent pour un seul.

use std::collections::HashMap;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

/// Positions comparées : les quatre rangées de lettres et de chiffres.
/// Ne jamais changer cette liste ni le calcul : le résultat est écrit dans le journal.
const PLACES: [u32; 48] = [
    0x29, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x0D,
    0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1A, 0x1B,
    0x1E, 0x1F, 0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x2B,
    0x56, 0x2C, 0x2D, 0x2E, 0x2F, 0x30, 0x31, 0x32, 0x33, 0x34, 0x35,
];

fn vk(place: u32, keyboard: HKL) -> u8 {
    unsafe { MapVirtualKeyExW(place, MAPVK_VSC_TO_VK, keyboard) as u8 }
}

/// Nombre stable entre 1 et `i64::MAX` : 0 veut dire « avant la séparation » dans le journal.
fn mark(keys: impl IntoIterator<Item = u8>) -> i64 {
    let hash = keys.into_iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3));
    ((hash >> 1) as i64).max(1)
}

pub fn id(keyboard: HKL) -> i64 {
    mark(PLACES.map(|p| vk(p, keyboard)))
}

/// Disposition d'une autre fenêtre, ou la nôtre si Windows ne la donne pas.
pub fn of_thread(thread: u32) -> HKL {
    unsafe {
        let k = GetKeyboardLayout(thread);
        if k.0.is_null() { GetKeyboardLayout(0) } else { k }
    }
}

/// Ce qu'on lit sur les touches, par code de touche.
pub fn labels(keyboard: HKL) -> HashMap<u8, String> {
    PLACES.iter().map(|&p| (vk(p, keyboard), label(vk(p, keyboard) as u32, p, keyboard))).collect()
}

fn label(vk: u32, scan: u32, keyboard: HKL) -> String {
    let mut b = [0u16; 4];
    // 4 : ne modifie pas l'état du clavier (touches mortes).
    let n = unsafe { ToUnicodeEx(vk, scan, &[0; 256], &mut b, 4, keyboard) };
    let s = String::from_utf16_lossy(&b[..n.unsigned_abs().min(1) as usize]);
    if s.is_ascii() { s.to_uppercase() } else { s }
}

/// Dispositions installées dans Windows.
pub fn installed() -> Vec<HKL> {
    let mut list = [HKL::default(); 64];
    let n = unsafe { GetKeyboardLayoutList(Some(&mut list)) }.max(0) as usize;
    list[..n].to_vec()
}

/// Nom d'usage : les six premières lettres du clavier, comme AZERTY ou QWERTY.
pub fn name(keyboard: HKL) -> String {
    let l = labels(keyboard);
    PLACES[13..19].iter().filter_map(|&p| l.get(&vk(p, keyboard))).map(|s| s.to_uppercase()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::{PCWSTR, w};

    /// Lit une vraie disposition de Windows, puis la retire si elle n'était pas déjà là.
    fn read<T>(name: PCWSTR, f: impl Fn(HKL) -> T) -> T {
        let before = installed();
        unsafe {
            let k = LoadKeyboardLayoutW(name, KLF_NOTELLSHELL).unwrap();
            let out = f(k);
            if !before.contains(&k) {
                let _ = UnloadKeyboardLayout(k);
            }
            out
        }
    }

    #[test]
    fn dispositions_reconnues() {
        let both = |k| (id(k), super::name(k));
        let (french, us, german) = (read(w!("0000040c"), both), read(w!("00000409"), both), read(w!("00000407"), both));
        assert_eq!([&french.1, &us.1, &german.1], ["AZERTY", "QWERTY", "QWERTZ"]);
        assert!(french.0 != us.0 && us.0 != german.0 && french.0 != german.0);
        assert_eq!(read(w!("00020409"), id), us.0, "américain international : les mêmes touches aux mêmes places");
        // Écrits dans les journaux : ces nombres ne doivent jamais changer.
        assert_eq!((french.0, us.0), (8_537_183_729_807_646_003, 5_596_957_286_913_002_516));
        assert_eq!(read(w!("0000040c"), |k| labels(k)[&0x32].clone()), "é");
    }
}
