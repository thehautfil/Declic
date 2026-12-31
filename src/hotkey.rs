//! Raccourci qui ouvre Déclic depuis n'importe quelle application. Éteint par défaut.
//! Windows surveille la combinaison lui-même et ne signale qu'elle : le clavier n'est pas écouté pour autant.

use std::path::Path;
use windows::Win32::{Foundation::HWND, UI::Input::KeyboardAndMouse::*};

const FILE: &str = "raccourci.txt";
const ID: i32 = 1;
/// Pas Ctrl + Alt, qui vaut AltGr : dans certaines dispositions, AltGr + D écrit un caractère.
/// Les essais ont leur propre combinaison, pour ne pas gêner le Déclic installé.
const KEYS: HOT_KEY_MODIFIERS = HOT_KEY_MODIFIERS(MOD_SHIFT.0 | MOD_NOREPEAT.0 | if crate::ESSAI { MOD_CONTROL.0 | MOD_ALT.0 } else { MOD_WIN.0 });
const LETTER: VIRTUAL_KEY = if crate::ESSAI { VK_F11 } else { VK_D };
/// Ce qui est montré dans l'écran.
pub const NAMES: [&str; 3] = ["Win", "Maj", "D"];

pub fn wanted(folder: &Path) -> bool {
    std::fs::read_to_string(folder.join(FILE)).is_ok_and(|t| t.trim() == "allumé")
}

/// Demande la combinaison à Windows, si l'option est allumée. Faux si elle est déjà prise.
pub fn restore(window: HWND, folder: &Path) -> bool {
    wanted(folder) && unsafe { RegisterHotKey(window, ID, KEYS, LETTER.0 as u32) }.is_ok()
}

/// Allume ou éteint ; renvoie si le raccourci marche maintenant.
pub fn toggle(window: HWND, folder: &Path, works: bool) -> Result<bool, String> {
    std::fs::write(folder.join(FILE), if works { "éteint\n" } else { "allumé\n" }).map_err(|e| e.to_string())?;
    if works {
        return Ok(unsafe { UnregisterHotKey(window, ID) }.is_err());
    }
    Ok(restore(window, folder))
}
