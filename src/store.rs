//! Journal sur disque, avec le SQLite fourni par Windows (`winsqlite3.dll`).
//! La base n'est ouverte que le temps d'une écriture ou d'une lecture.

use crate::{day::{Raw, Sum}, stats::Totals};
use std::{ffi::{CStr, CString, c_char, c_int, c_void}, path::{Path, PathBuf}, ptr, sync::OnceLock};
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

/// Format du journal. 2 : détail par touche et par enchaînement daté du jour.
const VERSION: i64 = 2;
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
        if db.version()? != VERSION || db.has_undated()? {
            db.upgrade(path)?;
        }
        Ok(db)
    }

    fn one(&self, sql: &str) -> Result<i64, String> {
        let mut n = 0;
        self.each(sql, &[], |r| n = r.int(0) as i64)?;
        Ok(n)
    }

    fn version(&self) -> Result<i64, String> {
        self.one("PRAGMA user_version")
    }

    /// Les premières versions cumulaient le détail par touche sans date. On regarde les tables
    /// plutôt que le numéro de version : un ancien Déclic relancé après coup le remet à 1.
    fn has_undated(&self) -> Result<bool, String> {
        Ok(self.one("SELECT count(*) FROM sqlite_master WHERE type='table' AND name IN ('key_stats', 'pair_stats')")? > 0)
    }

    /// Crée les tables, ou convertit un ancien journal après l'avoir copié. En tout ou rien.
    fn upgrade(&self, path: &Path) -> Result<(), String> {
        // Verrou d'écriture : l'écran et la mesure peuvent ouvrir le journal en même temps.
        self.exec("BEGIN IMMEDIATE")?;
        let mut copy = None;
        let result = self.convert(path, &mut copy).and_then(|_| self.exec("COMMIT"));
        if result.is_err() {
            let _ = self.exec("ROLLBACK");
            // L'original est intact : ne pas accumuler une copie par tentative.
            if let Some(c) = copy {
                let _ = std::fs::remove_file(c);
            }
        }
        result
    }

    fn convert(&self, path: &Path, copy: &mut Option<PathBuf>) -> Result<(), String> {
        if self.version()? > VERSION {
            return Err("journal créé par une version plus récente de Déclic".into());
        }
        let undated = self.has_undated()?;
        if undated {
            let to = (1..).map(|n| path.with_extension(if n == 1 { "ancien.db".into() } else { format!("ancien-{n}.db") }))
                .find(|p| !p.exists()).unwrap();
            // Rien n'a encore été écrit sous ce verrou : le fichier est complet.
            *copy = Some(to.clone());
            std::fs::copy(path, &to).map_err(|e| format!("sauvegarde impossible : {e}"))?;
        }
        self.exec(
            "CREATE TABLE IF NOT EXISTS minutes(
               minute INTEGER NOT NULL, app TEXT NOT NULL, keys INTEGER NOT NULL,
               words INTEGER NOT NULL, corrections INTEGER NOT NULL, active_ms INTEGER NOT NULL,
               PRIMARY KEY(minute, app)) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS key_days(
               day INTEGER NOT NULL, vk INTEGER NOT NULL, count INTEGER NOT NULL,
               total_ms INTEGER NOT NULL, corrected INTEGER NOT NULL,
               PRIMARY KEY(day, vk)) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS pair_days(
               day INTEGER NOT NULL, first INTEGER NOT NULL, second INTEGER NOT NULL,
               count INTEGER NOT NULL, total_ms INTEGER NOT NULL,
               PRIMARY KEY(day, first, second)) WITHOUT ROWID;",
        )?;
        if undated {
            // Jour 0 : date inconnue. `WHERE true` lève une ambiguïté de syntaxe de SQLite.
            self.exec(
                "CREATE TABLE IF NOT EXISTS key_stats(vk, count, total_ms, corrected);
                 CREATE TABLE IF NOT EXISTS pair_stats(first, second, count, total_ms);
                 INSERT INTO key_days SELECT 0, vk, count, total_ms, corrected FROM key_stats WHERE true
                   ON CONFLICT(day, vk) DO UPDATE SET count=count+excluded.count,
                   total_ms=total_ms+excluded.total_ms, corrected=corrected+excluded.corrected;
                 INSERT INTO pair_days SELECT 0, first, second, count, total_ms FROM pair_stats WHERE true
                   ON CONFLICT(day, first, second) DO UPDATE SET count=count+excluded.count,
                   total_ms=total_ms+excluded.total_ms;
                 DROP TABLE key_stats;
                 DROP TABLE pair_stats;",
            )?;
        }
        self.exec(&format!("PRAGMA user_version={VERSION}"))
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
        "INSERT INTO key_days VALUES(?1,?2,?3,?4,?5) ON CONFLICT(day, vk) DO UPDATE SET
         count=count+excluded.count, total_ms=total_ms+excluded.total_ms,
         corrected=corrected+excluded.corrected",
    )?;
    for ((day, vk), v) in &t.keys {
        s.run(None, &[(1, *day), (2, *vk as i64), (3, v.count as i64), (4, v.total_ms as i64), (5, v.corrected as i64)])?;
    }
    let s = db.prepare(
        "INSERT INTO pair_days VALUES(?1,?2,?3,?4,?5) ON CONFLICT(day, first, second) DO UPDATE SET
         count=count+excluded.count, total_ms=total_ms+excluded.total_ms",
    )?;
    for ((day, a, b), v) in &t.pairs {
        s.run(None, &[(1, *day), (2, *a as i64), (3, *b as i64), (4, v.count as i64), (5, v.total_ms as i64)])?;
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
    db.each("SELECT vk, sum(count), sum(total_ms), sum(corrected) FROM key_days GROUP BY vk", &[], |r| {
        raw.keys.push((r.int(0) as u8, r.int(1), r.int(2), r.int(3)))
    })?;
    db.each("SELECT first, second, sum(count), sum(total_ms) FROM pair_days GROUP BY first, second", &[], |r| {
        raw.pairs.push((r.int(0) as u8, r.int(1) as u8, r.int(2), r.int(3)))
    })?;
    Ok(raw)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stats::{Timing, Volume};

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

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("declic-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir(&d).unwrap();
        d
    }

    /// Ouvre sans créer ni convertir.
    fn raw_db(path: &Path) -> Db {
        let api = api().unwrap();
        let c = CString::new(path.to_str().unwrap()).unwrap();
        let mut h = ptr::null_mut();
        assert_eq!(unsafe { (api.open)(c.as_ptr(), &mut h, 0x6, ptr::null()) }, 0);
        Db(h, api)
    }

    const V1: &str = "CREATE TABLE IF NOT EXISTS minutes(minute INTEGER NOT NULL, app TEXT NOT NULL, keys INTEGER NOT NULL,
          words INTEGER NOT NULL, corrections INTEGER NOT NULL, active_ms INTEGER NOT NULL, PRIMARY KEY(minute, app)) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS key_stats(vk INTEGER PRIMARY KEY, count INTEGER NOT NULL, total_ms INTEGER NOT NULL, corrected INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS pair_stats(first INTEGER NOT NULL, second INTEGER NOT NULL, count INTEGER NOT NULL,
          total_ms INTEGER NOT NULL, PRIMARY KEY(first, second)) WITHOUT ROWID;
        PRAGMA user_version=1;
        INSERT INTO key_stats VALUES(65, 100, 13000, 4), (66, 30, 5000, 0);
        INSERT INTO pair_stats VALUES(65, 66, 12, 2400);";

    #[test]
    fn ancien_journal_converti_et_sauvegarde() {
        let d = folder("conversion");
        let (path, copy, copy2) = (d.join("journal.db"), d.join("journal.ancien.db"), d.join("journal.ancien-2.db"));
        let old = raw_db(&path);
        old.exec(V1).unwrap();
        old.exec("INSERT INTO minutes VALUES(10, 'a', 50, 9, 2, 8000)").unwrap();
        drop(old);

        let mut r = day(&path, 0).unwrap();
        r.keys.sort();
        assert_eq!(r.keys, [(65, 100, 13_000, 4), (66, 30, 5000, 0)]);
        assert_eq!((r.pairs, r.hours[0].keys), (vec![(65, 66, 12, 2400)], 50));
        // La copie s'ouvre et contient l'original.
        let b = raw_db(&copy);
        assert_eq!(b.one("SELECT sum(count) FROM key_stats").unwrap(), 130);
        assert_eq!((b.one("SELECT count FROM pair_stats").unwrap(), b.one("SELECT keys FROM minutes").unwrap()), (12, 50));
        drop(b);

        // Les nouvelles frappes s'ajoutent à leur jour, l'ancien cumul reste à part.
        let mut t = Totals::default();
        t.minutes.insert((11, "a".into()), Volume::default());
        t.keys.insert((20_812, 65), Timing { count: 10, total_ms: 1000, corrected: 1 });
        t.pairs.insert((20_812, 65, 66), Timing { count: 10, total_ms: 1500, corrected: 0 });
        save(&path, &t).unwrap();
        save(&path, &t).unwrap();
        let db = Db::open(&path).unwrap();
        assert_eq!(db.one("SELECT count FROM key_days WHERE day=0 AND vk=65").unwrap(), 100);
        assert_eq!(db.one("SELECT count FROM key_days WHERE day=20812 AND vk=65").unwrap(), 20);
        assert_eq!(db.one("SELECT total_ms FROM pair_days WHERE day=20812").unwrap(), 3000);
        assert!(!copy2.exists(), "convertit une seule fois");

        // Un ancien Déclic relancé par-dessus : rien n'est perdu ni compté deux fois.
        db.exec(V1).unwrap();
        drop(db);
        let r = day(&path, 0).unwrap();
        assert_eq!(r.keys.iter().find(|k| k.0 == 65), Some(&(65, 220, 28_000, 10)));
        assert!(copy2.exists(), "la première copie n'est pas écrasée");
        assert_eq!(raw_db(&copy).one("SELECT count(*) FROM sqlite_master WHERE name='key_days'").unwrap(), 0);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn conversion_impossible_sans_degat() {
        let d = folder("echec");
        let path = d.join("journal.db");
        let db = raw_db(&path);
        db.exec(V1).unwrap();
        // Une table du même nom mais d'une autre forme fait échouer la conversion.
        db.exec("CREATE TABLE key_days(x)").unwrap();
        assert!(day(&path, 0).is_err());
        assert_eq!(db.one("SELECT sum(count) FROM key_stats").unwrap(), 130);
        assert!(!d.join("journal.ancien.db").exists());
        // Journal d'une version future : on n'y touche pas.
        db.exec("PRAGMA user_version=99").unwrap();
        assert!(day(&path, 0).is_err_and(|e| e.contains("plus récente")));
        assert_eq!(db.version().unwrap(), 99);
        drop(db);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn conversion_par_deux_processus_a_la_fois() {
        let d = folder("deux");
        let path = d.join("journal.db");
        raw_db(&path).exec(V1).unwrap();
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| assert_eq!(day(&path, 0).unwrap().pairs, [(65, 66, 12, 2400)]));
            }
        });
        assert!(!d.join("journal.ancien-2.db").exists());
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// Année chargée inventée : `cargo test --release --lib un_an -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn un_an() {
        let d = folder("un-an");
        let path = d.join("journal.db");
        let mut t = Totals::default();
        for i in 0..365i64 {
            // 4 h d'écriture par jour dans 3 applications, 45 touches et 200 enchaînements fréquents.
            for m in 0..240 {
                let v = Volume { keys: 250, words: 45, corrections: 12, active_ms: 50_000 };
                t.minutes.insert(((20_000 + i) * 1440 + m * 2, ["obsidian.exe", "firefox.exe", "vscodium.exe"][m as usize / 20 % 3].into()), v);
            }
            for k in 0..45 {
                t.keys.insert((20_000 + i, 48 + k), Timing { count: 900, total_ms: 130_000, corrected: 30 });
            }
            for p in 0..200u8 {
                t.pairs.insert((20_000 + i, 48 + p % 45, 48 + p / 5), Timing { count: 90, total_ms: 14_000, corrected: 0 });
            }
        }
        save(&path, &t).unwrap();
        let time = std::time::Instant::now();
        for _ in 0..20 {
            assert_eq!(day(&path, 20_364 * 1440).unwrap().keys.len(), 45);
        }
        println!("un an : {:.1} Mo, lecture de l'écran {:.1} ms", std::fs::metadata(&path).unwrap().len() as f64 / 1e6, time.elapsed().as_secs_f64() * 50.0);
        let db = Db::open(&path).unwrap();
        for table in ["minutes", "key_days", "pair_days"] {
            println!("  {table} : {} lignes", db.one(&format!("SELECT count(*) FROM {table}")).unwrap());
        }
        drop(db);
        std::fs::remove_dir_all(&d).unwrap();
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
