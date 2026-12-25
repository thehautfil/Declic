//! Interroge Windows (UI Automation) sur le champ actif, dans un fil à part :
//! une application qui répond lentement ne bloque jamais la capture.

use std::{cell::RefCell, ptr, slice, sync::mpsc::Receiver};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        System::{Com::*, Ole::SafeArrayDestroy},
        UI::{Accessibility::*, WindowsAndMessaging::*},
    },
    core::{Interface, Result},
};
use declic::policy::{Field, Secrets, Verdict, title_is_secret};

pub struct Request {
    pub window: isize,
    pub generation: u64,
    pub asked: u64,
    /// Navigateur ou application construite sur un navigateur.
    pub web: bool,
}

pub struct Answer {
    pub generation: u64,
    pub asked: u64,
    pub verdict: Verdict,
    pub id: Vec<i32>,
}

/// Au-delà, l'arborescence est jugée trop profonde pour être vérifiée.
const MAX_ANCESTORS: usize = 96;

struct Probe {
    uia: IUIAutomation,
    cache: IUIAutomationCacheRequest,
    names: IUIAutomationCacheRequest,
    walker: IUIAutomationTreeWalker,
}

impl Probe {
    fn new() -> Result<Probe> {
        unsafe {
            let uia: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            if let Ok(u2) = uia.cast::<IUIAutomation2>() {
                u2.SetConnectionTimeout(500)?;
                u2.SetTransactionTimeout(500)?;
            }
            let cache = uia.CreateCacheRequest()?;
            for p in [UIA_IsPasswordPropertyId, UIA_NamePropertyId, UIA_AutomationIdPropertyId, UIA_ControlTypePropertyId, UIA_BoundingRectanglePropertyId] {
                cache.AddProperty(p)?;
            }
            let names = uia.CreateCacheRequest()?;
            names.AddProperty(UIA_NamePropertyId)?;
            names.AddProperty(UIA_ControlTypePropertyId)?;
            let walker = uia.ControlViewWalker()?;
            Ok(Probe { uia, cache, names, walker })
        }
    }

    fn read(&self, web: bool, known: &[i32]) -> Result<Field> {
        unsafe {
            let e = self.uia.GetFocusedElementBuildCache(&self.cache)?;
            let id = self.runtime_id(&e)?;
            let kind = e.CachedControlType()?;
            let text_field = kind == UIA_EditControlTypeId || kind == UIA_ComboBoxControlTypeId;
            // Hors du web, une zone de texte peut aussi se déclarer « document » ou « texte ».
            let readable = text_field
                || (!web && (kind == UIA_DocumentControlTypeId || kind == UIA_TextControlTypeId));
            #[cfg(feature = "essai")]
            eprint!("[type {}] ", kind.0);
            Ok(Field {
                password: Some(e.CachedIsPassword()?.as_bool()),
                name: e.CachedName()?.to_string(),
                automation_id: e.CachedAutomationId()?.to_string(),
                opaque: !readable,
                popup: kind == UIA_ListItemControlTypeId,
                place: e.CachedBoundingRectangle().map(|r| [r.left, r.top, r.right, r.bottom]).unwrap_or_default(),
                // Remonter la page coûte cher : une seule fois par champ.
                in_vault: web && text_field && id != known && self.in_vault(&e)?,
                id,
            })
        }
    }

    fn in_vault(&self, e: &IUIAutomationElement) -> Result<bool> {
        let mut e = e.clone();
        for _ in 0..MAX_ANCESTORS {
            // Une racine sans parent rend un pointeur nul, donc une « erreur » sans code.
            match unsafe { self.walker.GetParentElementBuildCache(&e, &self.names) } {
                Ok(parent) => e = parent,
                Err(err) if err.code().is_ok() => return Ok(false),
                Err(err) => return Err(err),
            }
            if title_is_secret(&unsafe { e.CachedName() }?.to_string()) {
                return Ok(true);
            }
            if unsafe { e.CachedControlType() }? == UIA_WindowControlTypeId {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn runtime_id(&self, e: &IUIAutomationElement) -> Result<Vec<i32>> {
        unsafe {
            let array = e.GetRuntimeId()?;
            let mut data = ptr::null_mut();
            let n = self.uia.IntSafeArrayToNativeArray(array, &mut data);
            let _ = SafeArrayDestroy(array);
            let n = n?;
            let v = if data.is_null() { vec![] } else { slice::from_raw_parts(data, n as usize).to_vec() };
            CoTaskMemFree(Some(data as *const _));
            Ok(v)
        }
    }
}

pub fn window_title(h: HWND) -> String {
    let mut b = [0u16; 512];
    let n = unsafe { GetWindowTextW(h, &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}

/// Boucle du fil de contrôle. Chaque réponse est postée à la fenêtre de l'application.
pub fn run(requests: Receiver<Request>, reply_to: isize, message: u32) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let probe: RefCell<Option<Probe>> = RefCell::new(None);
    let mut last_safe: Vec<i32> = vec![];
    let mut secrets = Secrets::default();
    while let Ok(r) = requests.recv() {
        let front = || unsafe { GetForegroundWindow() }.0 as isize == r.window;
        let window = HWND(r.window as *mut _);
        if probe.borrow().is_none() {
            *probe.borrow_mut() = Probe::new().ok();
        }
        let field = match (&*probe.borrow(), front() && !title_is_secret(&window_title(window))) {
            (Some(p), true) => p.read(r.web, &last_safe).unwrap_or_default(),
            _ => Field::default(),
        };
        let mut verdict = secrets.judge(r.window, r.asked, &field);
        if !front() {
            verdict = Verdict::Unsafe;
        }
        if verdict == Verdict::Safe {
            last_safe.clone_from(&field.id);
        }
        // Diagnostic de la version d'essai : jamais le contenu du champ.
        #[cfg(feature = "essai")]
        eprintln!("controle {verdict:?} mdp={:?} opaque={} coffre={} id={}", field.password, field.opaque, field.in_vault, field.id.len());
        let answer = Box::new(Answer { generation: r.generation, asked: r.asked, verdict, id: field.id });
        let p = Box::into_raw(answer);
        unsafe {
            if PostMessageW(HWND(reply_to as *mut _), message, WPARAM(0), LPARAM(p as isize)).is_err() {
                drop(Box::from_raw(p));
            }
        }
    }
}
