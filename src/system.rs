//! Ce que Déclic demande à Windows pour ses réglages : démarrage, jeux connus, présence devant le PC.

use std::{ffi::c_void, path::{Path, PathBuf}};
use windows::{
    Win32::{
        Foundation::{ERROR_SUCCESS, HANDLE},
        System::{Com::CoTaskMemFree, Registry::*, SystemInformation::{GetSystemTimeAsFileTime, GetTickCount}},
        UI::{Input::KeyboardAndMouse::*, Shell::*},
    },
    core::{HSTRING, PCWSTR, PWSTR, w},
};

const LINK: PCWSTR = w!("Declic.lnk");
/// Là où le Gestionnaire des tâches note les programmes désactivés. Les essais ont leur propre clé.
const APPROVED: PCWSTR = if crate::ESSAI {
    w!("Software\\Declic-essai")
} else {
    w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\StartupFolder")
};

fn startup_folder(data: &Path) -> Option<PathBuf> {
    if crate::ESSAI {
        return Some(data.into());
    }
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Startup, KF_FLAG_DEFAULT, HANDLE::default()).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const c_void));
        s.map(PathBuf::from)
    }
}

/// Déclic se lance-t-il avec Windows ? `None` : pas installé, donc rien à régler.
pub fn startup(data: &Path) -> Option<bool> {
    if !startup_folder(data)?.join("Declic.lnk").exists() {
        return None;
    }
    let mut b = [0u8; 12];
    let mut n = b.len() as u32;
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, APPROVED, LINK, RRF_RT_REG_BINARY, None, Some(b.as_mut_ptr() as *mut c_void), Some(&mut n)) };
    Some(r != ERROR_SUCCESS || b[0] & 1 == 0)
}

/// Même interrupteur que dans le Gestionnaire des tâches : une mise à jour de Déclic ne le change pas.
pub fn set_startup(on: bool) -> Result<(), String> {
    let mut b = [0u8; 12];
    b[0] = if on { 2 } else { 3 };
    if !on {
        let t = unsafe { GetSystemTimeAsFileTime() };
        b[4..8].copy_from_slice(&t.dwLowDateTime.to_le_bytes());
        b[8..].copy_from_slice(&t.dwHighDateTime.to_le_bytes());
    }
    let r = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, APPROVED, LINK, REG_BINARY.0, Some(b.as_ptr() as *const c_void), b.len() as u32) };
    r.ok().map_err(|e| e.message())
}

/// Temps écoulé depuis la dernière action au clavier ou à la souris. L'heure seulement, jamais laquelle.
pub fn idle_ms() -> u64 {
    let mut i = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    if unsafe { GetLastInputInfo(&mut i) }.as_bool() { unsafe { GetTickCount() }.wrapping_sub(i.dwTime) as u64 } else { u64::MAX }
}

/// Faux pendant un plein écran, une présentation ou un jeu.
pub fn quiet_desktop() -> bool {
    unsafe { SHQueryUserNotificationState() }.is_ok_and(|s| s == QUNS_ACCEPTS_NOTIFICATIONS)
}

/// Windows tient sa propre liste des jeux, y compris ceux installés hors des dossiers habituels.
pub fn known_game(path: &str) -> bool {
    unsafe {
        let mut list = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, w!("System\\GameConfigStore\\Children"), 0, KEY_READ, &mut list) != ERROR_SUCCESS {
            return false;
        }
        let mut found = false;
        for i in 0.. {
            let mut name = [0u16; 256];
            let mut n = name.len() as u32;
            if found || RegEnumKeyExW(list, i, PWSTR(name.as_mut_ptr()), &mut n, None, PWSTR::null(), None, None) != ERROR_SUCCESS {
                break;
            }
            let mut value = [0u16; 1024];
            let mut size = size_of_val(&value) as u32;
            let key = HSTRING::from_wide(&name[..n as usize]).unwrap_or_default();
            if RegGetValueW(list, &key, w!("MatchedExeFullPath"), RRF_RT_REG_SZ, None, Some(value.as_mut_ptr() as *mut c_void), Some(&mut size)) == ERROR_SUCCESS {
                let game = String::from_utf16_lossy(&value[..(size as usize / 2).saturating_sub(1)]);
                found = game.to_lowercase() == path.to_lowercase();
            }
        }
        let _ = RegCloseKey(list);
        found
    }
}
