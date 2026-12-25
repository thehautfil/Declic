//! Journal sur disque, avec le SQLite fourni par Windows (`winsqlite3.dll`).
//! La base n'est ouverte que le temps d'une écriture ou d'une lecture.

use crate::{day::{Raw, Sum}, stats::Totals};
use std::{ffi::{CStr, CString, c_char, c_int, c_void}, path::Path, ptr, sync::OnceLock};
use windows::{Win32::System::LibraryLoader::*, core::{PCSTR, w}};

type Ptr = *mut c_void;

struct Api {
    open: unsafe extern "system" fn(*const c_char, *mut Ptr, c_int, *const c_char) -> c_int,
    close: unsafe extern "system" fn(Ptr) -> c_int,
    exec: unsafe extern "system" fn(Ptr, *const c_char, Ptr, Ptr, Ptr) -> c_int,
    prepare: unsafe extern "system" fn(Ptr, *const c_char, c_int, *mut Ptr, Ptr) -> c_int,
    bind_int: unsafe extern "system" fn(Ptr, c_int, i64) -> c_int,
    bind_text: unsafe extern "system" fn(Ptr, c_int, *const c_char, c_int, isize) -> c_int,
    step: unsafe extern "system" fn(Ptr) -> c_int,
    reset: unsafe extern "system" fn(Ptr) -> c_int,
    column_int: unsafe extern "system" fn(Ptr, c_int) -> i64,
    column_text: unsafe extern "system" fn(Ptr, c_int) -> *const c_char,
    finalize: unsafe extern "system" fn(Ptr) -> c_int,
    errmsg: unsafe extern "system" fn(Ptr) -> *const c_char,
    busy_timeout: unsafe extern "system" fn(Ptr, c_int) -> c_int,
}

const ROW: c_int = 100;
const DONE: c_int = 101;
const TRANSIENT: isize = -1;

fn api() -> Result<&'static Api, String> {
    static API: OnceLock<Result<Api, String>> = OnceLock::new();
    API.get_or_init(|| unsafe {
        let lib = LoadLibraryExW(w!("winsqlite3.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)
            .map_err(|e| e.to_string())?;
        macro_rules! f {
            ($name:literal) => {
                std::mem::transmute(
                    GetProcAddress(lib, PCSTR(concat!("sqlite3_", $name, "\0").as_ptr()))
                        .ok_or(concat!($name, " introuvable"))?,
                )
            };
        }
        #[allow(clippy::missing_transmute_annotations)]
        Ok(Api {
            open: f!("open_v2"), close: f!("close_v2"), exec: f!("exec"), prepare: f!("prepare_v2"),
            bind_int: f!("bind_int64"), bind_text: f!("bind_text"), step: f!("step"),
            reset: f!("reset"), column_int: f!("column_int64"), column_text: f!("column_text"), finalize: f!("finalize"),
            errmsg: f!("errmsg"), busy_timeout: f!("busy_timeout"),
        })
    }).as_ref().map_err(Clone::clone)
}

struct Db(Ptr, &'static Api);

impl Drop for Db {
    fn drop(&mut self) {
        unsafe { (self.1.close)(self.0) };
    }
}

struct Stmt<'a>(Ptr, &'a Db);

impl Drop for Stmt<'_> {
    fn drop(&mut self) {
        unsafe { (self.1.1.finalize)(self.0) };
    }
}

impl Db {
    fn open(path: &Path) -> Result<Db, String> {
        let api = api()?;
        let c = CString::new(path.to_str().ok_or("chemin illisible")?).map_err(|e| e.to_string())?;
        let mut h = ptr::null_mut();
        // 0x6 : lecture, écriture et création.
        let rc = unsafe { (api.open)(c.as_ptr(), &mut h, 0x6, ptr::null()) };
        let db = Db(h, api);
        if rc != 0 {
            return Err(db.error());
        }
        unsafe { (api.busy_timeout)(h, 1000) };
        db.exec(
            "CREATE TABLE IF NOT EXISTS minutes(
               minute INTEGER NOT NULL, app TEXT NOT NULL, keys INTEGER NOT NULL,
               words INTEGER NOT NULL, corrections INTEGER NOT NULL, active_ms INTEGER NOT NULL,
               PRIMARY KEY(minute, app)) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS key_stats(
               vk INTEGER PRIMARY KEY, count INTEGER NOT NULL, total_ms INTEGER NOT NULL,
               corrected INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS pair_stats(
               first INTEGER NOT NULL, second INTEGER NOT NULL, count INTEGER NOT NULL,
               total_ms INTEGER NOT NULL, PRIMARY KEY(first, second)) WITHOUT ROWID;
             PRAGMA user_version=1;",
        )?;
        Ok(db)
    }

    fn error(&self) -> String {
        if self.0.is_null() {
            return "base inaccessible".into();
        }
        unsafe { CStr::from_ptr((self.1.errmsg)(self.0)) }.to_string_lossy().into_owned()
    }

    fn exec(&self, sql: &str) -> Result<(), String> {
        let c = CString::new(sql).unwrap();
        let n = ptr::null_mut();
        match unsafe { (self.1.exec)(self.0, c.as_ptr(), n, n, n) } {
            0 => Ok(()),
            _ => Err(self.error()),
        }
    }

    fn prepare(&self, sql: &str) -> Result<Stmt<'_>, String> {
        let c = CString::new(sql).unwrap();
        let mut s = ptr::null_mut();
        match unsafe { (self.1.prepare)(self.0, c.as_ptr(), -1, &mut s, ptr::null_mut()) } {
            0 => Ok(Stmt(s, self)),
            _ => Err(self.error()),
        }
    }
}

struct Row<'a>(Ptr, &'a Api);

impl Row<'_> {
    fn int(&self, i: c_int) -> u64 {
        unsafe { (self.1.column_int)(self.0, i) }.max(0) as u64
    }

    fn text(&self, i: c_int) -> String {
        let p = unsafe { (self.1.column_text)(self.0, i) };
        if p.is_null() { String::new() } else { unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned() }
    }
}

impl Db {
    fn each(&self, sql: &str, args: &[i64], mut f: impl FnMut(&Row)) -> Result<(), String> {
        let s = self.prepare(sql)?;
        for (i, v) in args.iter().enumerate() {
            unsafe { (self.1.bind_int)(s.0, i as c_int + 1, *v) };
        }
        loop {
            match unsafe { (self.1.step)(s.0) } {
                ROW => f(&Row(s.0, self.1)),
                DONE => return Ok(()),
                _ => return Err(self.error()),
            }
        }
    }
}

impl Stmt<'_> {
    fn run(&self, text: Option<(c_int, &str)>, ints: &[(c_int, i64)]) -> Result<(), String> {
        let a = self.1.1;
        unsafe {
            (a.reset)(self.0);
            if let Some((i, t)) = text {
                (a.bind_text)(self.0, i, t.as_ptr().cast(), t.len() as c_int, TRANSIENT);
            }
            for &(i, v) in ints {
                (a.bind_int)(self.0, i, v);
            }
            match (a.step)(self.0) {
                DONE => Ok(()),
                _ => Err(self.1.error()),
            }
        }
    }
}

/// Ajoute les totaux au journal, en tout ou rien.
pub fn save(path: &Path, t: &Totals) -> Result<(), String> {
    let db = Db::open(path)?;
    db.exec("BEGIN IMMEDIATE")?;
    let result = write(&db, t).and_then(|_| db.exec("COMMIT"));
    if result.is_err() {
        let _ = db.exec("ROLLBACK");
    }
    result
}

fn write(db: &Db, t: &Totals) -> Result<(), String> {
    let s = db.prepare(
        "INSERT INTO minutes VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(minute, app) DO UPDATE SET
         keys=keys+excluded.keys, words=words+excluded.words,
         corrections=corrections+excluded.corrections, active_ms=active_ms+excluded.active_ms",
    )?;
    for ((minute, app), v) in &t.minutes {
        s.run(Some((2, app)), &[(1, *minute), (3, v.keys as i64), (4, v.words as i64),
            (5, v.corrections as i64), (6, v.active_ms as i64)])?;
    }
    let s = db.prepare(
        "INSERT INTO key_stats VALUES(?1,?2,?3,?4) ON CONFLICT(vk) DO UPDATE SET
         count=count+excluded.count, total_ms=total_ms+excluded.total_ms,
         corrected=corrected+excluded.corrected",
    )?;
    for (vk, v) in &t.keys {
        s.run(None, &[(1, *vk as i64), (2, v.count as i64), (3, v.total_ms as i64), (4, v.corrected as i64)])?;
    }
    let s = db.prepare(
        "INSERT INTO pair_stats VALUES(?1,?2,?3,?4) ON CONFLICT(first, second) DO UPDATE SET
         count=count+excluded.count, total_ms=total_ms+excluded.total_ms",
    )?;
    for ((a, b), v) in &t.pairs {
        s.run(None, &[(1, *a as i64), (2, *b as i64), (3, v.count as i64), (4, v.total_ms as i64)])?;
    }
    Ok(())
}

/// Touches, mots et temps d'écriture depuis la minute donnée.
pub fn since(path: &Path, minute: i64) -> Result<(u64, u64, u64), String> {
    if !path.exists() {
        return Ok((0, 0, 0));
    }
    let db = Db::open(path)?;
    let s = db.prepare("SELECT total(keys), total(words), total(active_ms) FROM minutes WHERE minute>=?1")?;
    unsafe {
        (db.1.bind_int)(s.0, 1, minute);
        if (db.1.step)(s.0) != ROW {
            return Err(db.error());
        }
        let c = |i| (db.1.column_int)(s.0, i) as u64;
        Ok((c(0), c(1), c(2)))
    }
}

/// Journée commençant à la minute `midnight`, comparée aux 14 jours précédents.
pub fn day(path: &Path, midnight: i64) -> Result<Raw, String> {
    let mut raw = Raw::default();
    if !path.exists() {
        return Ok(raw);
    }
    let db = Db::open(path)?;
    let sum = |r: &Row, i| Sum { keys: r.int(i), words: r.int(i + 1), ms: r.int(i + 2) };
    db.each(
        "SELECT (minute-?1)/60, sum(keys), sum(words), sum(active_ms) FROM minutes
         WHERE minute>=?1 AND minute<?1+1440 GROUP BY 1",
        &[midnight],
        |r| raw.hours[(r.int(0) as usize).min(23)] = sum(r, 1),
    )?;
    db.each(
        "SELECT app, sum(keys), sum(words), sum(active_ms) FROM minutes
         WHERE minute>=?1 AND minute<?1+1440 GROUP BY app ORDER BY 3 DESC, 2 DESC",
        &[midnight],
        |r| raw.apps.push((r.text(0), sum(r, 1))),
    )?;
    // Une journée de moins de trois minutes d'écriture ne compte pas dans l'habitude.
    db.each(
        "SELECT total(k), total(w), total(ms), count(*) FROM (
           SELECT sum(keys) k, sum(words) w, sum(active_ms) ms FROM minutes
           WHERE minute<?1 AND minute>=?1-14*1440 GROUP BY (?1-1-minute)/1440)
         WHERE ms>=180000",
        &[midnight],
        |r| {
            raw.before = sum(r, 0);
            raw.days_before = r.int(3);
        },
    )?;
    db.each("SELECT vk, count, total_ms, corrected FROM key_stats", &[], |r| {
        raw.keys.push((r.int(0) as u8, r.int(1), r.int(2), r.int(3)))
    })?;
    db.each("SELECT first, second, count, total_ms FROM pair_stats", &[], |r| {
        raw.pairs.push((r.int(0) as u8, r.int(1) as u8, r.int(2), r.int(3)))
    })?;
    Ok(raw)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stats::Volume;

    #[test]
    fn cumule_et_relit() {
        let path = std::env::temp_dir().join(format!("declic-é-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut t = Totals::default();
        let v = Volume { keys: 5, words: 1, corrections: 1, active_ms: 900 };
        t.minutes.insert((10, "l'app.exe".into()), v);
        t.minutes.insert((3, "vieux.exe".into()), v);
        assert_eq!(since(&path, 0), Ok((0, 0, 0)));
        save(&path, &t).unwrap();
        save(&path, &t).unwrap();
        assert_eq!(since(&path, 5), Ok((10, 2, 1800)));
        assert_eq!(since(&path, 0), Ok((20, 4, 3600)));
        std::fs::remove_file(&path).unwrap();
        assert!(save(Path::new("Z:\\absent\\x.db"), &t).is_err());
    }

    #[test]
    fn journee_par_heure_et_habitude() {
        let path = std::env::temp_dir().join(format!("declic-jour-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut t = Totals::default();
        let v = |keys, active_ms| Volume { keys, words: keys / 5, corrections: 0, active_ms };
        let midnight = 100_000;
        for (m, app, vol) in [
            (midnight, "a", v(50, 10_000)), (midnight + 59, "b", v(100, 10_000)),
            (midnight + 1439, "a", v(20, 10_000)), (midnight + 1440, "demain", v(999, 1)),
            (midnight - 1, "a", v(1000, 200_000)), (midnight - 1441, "a", v(500, 200_000)),
            (midnight - 3000, "a", v(7, 1000)), (midnight - 15 * 1440, "vieux", v(999, 999_999)),
        ] {
            t.minutes.insert((m, app.into()), vol);
        }
        save(&path, &t).unwrap();
        let r = day(&path, midnight).unwrap();
        assert_eq!((r.hours[0].keys, r.hours[23].keys, r.hours[1].keys), (150, 20, 0));
        assert_eq!(r.apps.iter().map(|a| (a.0.as_str(), a.1.keys)).collect::<Vec<_>>(), [("b", 100), ("a", 70)]);
        assert_eq!((r.before.keys, r.days_before), (1500, 2));
        std::fs::remove_file(&path).unwrap();
        assert_eq!(day(&path, 0).unwrap().days_before, 0);
    }
}
