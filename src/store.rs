//! Journal sur disque, avec le SQLite fourni par Windows (`winsqlite3.dll`).
//! La base n'est ouverte que le temps d'une écriture ou d'une lecture.

use crate::{day::{Range, Raw, Sum}, exercise::{self, Goal, Record, Spot, Tallies, Tally}, history::{self, Detail}, stats::Totals, words::Habit};
use std::{collections::HashMap, ffi::{CStr, CString, c_char, c_int, c_void}, path::{Path, PathBuf}, ptr, sync::OnceLock};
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

/// Format du journal. 2 : détail par touche et par enchaînement daté du jour. 3 : exercices et objectifs.
/// 4 : détail, exercices et objectifs séparés par disposition du clavier.
const VERSION: i64 = 4;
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
        if db.version()? != VERSION || db.has_old()? {
            db.upgrade(path)?;
        }
        Ok(db)
    }

    /// Ouvre pour cette disposition. Le détail d'avant la séparation va à la première qui se présente :
    /// presque toujours la seule.
    fn open_for(path: &Path, layout: i64) -> Result<Db, String> {
        let db = Db::open(path)?;
        let waiting = "SELECT EXISTS(SELECT 1 FROM layout_keys WHERE layout=0) + EXISTS(SELECT 1 FROM layout_pairs WHERE layout=0)
                       + EXISTS(SELECT 1 FROM exercises WHERE layout=0) + EXISTS(SELECT 1 FROM goals WHERE layout=0)";
        if layout != 0 && db.one(waiting)? > 0 {
            // En tout ou rien ; si l'autre processus vient de le faire, il ne reste rien à déplacer.
            transaction(&db, || db.exec(&format!(
                "INSERT OR REPLACE INTO layout_keys SELECT {layout}, day, vk, sum(count), sum(total_ms), sum(corrected)
                   FROM layout_keys WHERE layout IN (0, {layout}) GROUP BY day, vk;
                 DELETE FROM layout_keys WHERE layout=0;
                 INSERT OR REPLACE INTO layout_pairs SELECT {layout}, day, first, second, sum(count), sum(total_ms)
                   FROM layout_pairs WHERE layout IN (0, {layout}) GROUP BY day, first, second;
                 DELETE FROM layout_pairs WHERE layout=0;
                 UPDATE exercises SET layout={layout} WHERE layout=0;
                 UPDATE goals SET layout={layout} WHERE layout=0;"
            )))?;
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

    /// Le détail par touche a d'abord été cumulé sans date (`_stats`), puis par jour (`_days`), sans disposition.
    /// On regarde les tables plutôt que le numéro de version : un ancien Déclic relancé après coup le remet à 1.
    fn has_old(&self) -> Result<bool, String> {
        Ok(self.one("SELECT count(*) FROM sqlite_master WHERE type='table' AND name IN ('key_stats', 'pair_stats', 'key_days', 'pair_days')")? > 0)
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
        let old = self.has_old()?;
        // Un autre processus a pu convertir pendant l'attente du verrou.
        if self.version()? == VERSION && !old {
            return Ok(());
        }
        // Une base toute neuve n'a rien à sauvegarder.
        if old || self.version()? > 0 {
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
             CREATE TABLE IF NOT EXISTS layout_keys(
               layout INTEGER NOT NULL, day INTEGER NOT NULL, vk INTEGER NOT NULL, count INTEGER NOT NULL,
               total_ms INTEGER NOT NULL, corrected INTEGER NOT NULL,
               PRIMARY KEY(layout, day, vk)) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS layout_pairs(
               layout INTEGER NOT NULL, day INTEGER NOT NULL, first INTEGER NOT NULL, second INTEGER NOT NULL,
               count INTEGER NOT NULL, total_ms INTEGER NOT NULL,
               PRIMARY KEY(layout, day, first, second)) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS exercises(
               id INTEGER PRIMARY KEY, day INTEGER NOT NULL, kind INTEGER NOT NULL,
               active_ms INTEGER NOT NULL, chars INTEGER NOT NULL, typed INTEGER NOT NULL, missed INTEGER NOT NULL);
             CREATE TABLE IF NOT EXISTS exercise_spots(
               exercise INTEGER NOT NULL, first INTEGER NOT NULL, second INTEGER NOT NULL, space INTEGER NOT NULL,
               count INTEGER NOT NULL, total_ms INTEGER NOT NULL, errors INTEGER NOT NULL,
               PRIMARY KEY(exercise, first, second, space)) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS goals(
               id INTEGER PRIMARY KEY, day INTEGER NOT NULL, exercise INTEGER NOT NULL, first INTEGER NOT NULL,
               second INTEGER NOT NULL, space INTEGER NOT NULL, daily INTEGER NOT NULL, start_ms INTEGER NOT NULL,
               target_ms INTEGER NOT NULL, state INTEGER NOT NULL);",
        )?;
        for table in ["exercises", "goals"] {
            if self.one(&format!("SELECT count(*) FROM sqlite_master WHERE name='{table}' AND sql LIKE '%layout%'"))? == 0 {
                self.exec(&format!("ALTER TABLE {table} ADD COLUMN layout INTEGER NOT NULL DEFAULT 0"))?;
            }
        }
        if old {
            // Disposition 0 : pas encore connue. Jour 0 : date inconnue.
            self.exec(
                "CREATE TABLE IF NOT EXISTS key_stats(vk, count, total_ms, corrected);
                 CREATE TABLE IF NOT EXISTS pair_stats(first, second, count, total_ms);
                 CREATE TABLE IF NOT EXISTS key_days(day, vk, count, total_ms, corrected);
                 CREATE TABLE IF NOT EXISTS pair_days(day, first, second, count, total_ms);
                 INSERT OR REPLACE INTO layout_keys SELECT 0, day, vk, sum(count), sum(total_ms), sum(corrected) FROM
                   (SELECT 0 AS day, vk, count, total_ms, corrected FROM key_stats
                    UNION ALL SELECT day, vk, count, total_ms, corrected FROM key_days
                    UNION ALL SELECT day, vk, count, total_ms, corrected FROM layout_keys WHERE layout=0) GROUP BY day, vk;
                 INSERT OR REPLACE INTO layout_pairs SELECT 0, day, first, second, sum(count), sum(total_ms) FROM
                   (SELECT 0 AS day, first, second, count, total_ms FROM pair_stats
                    UNION ALL SELECT day, first, second, count, total_ms FROM pair_days
                    UNION ALL SELECT day, first, second, count, total_ms FROM layout_pairs WHERE layout=0) GROUP BY day, first, second;
                 DROP TABLE key_stats;
                 DROP TABLE pair_stats;
                 DROP TABLE key_days;
                 DROP TABLE pair_days;",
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

/// `INSERT OR REPLACE` plutôt que `ON CONFLICT DO UPDATE` : ce dernier demande SQLite 3.24,
/// plus récent que celui de certains Windows 10.
fn write(db: &Db, t: &Totals) -> Result<(), String> {
    let s = db.prepare(
        "INSERT OR REPLACE INTO minutes SELECT ?1, ?2, ?3+coalesce(sum(keys),0), ?4+coalesce(sum(words),0),
         ?5+coalesce(sum(corrections),0), ?6+coalesce(sum(active_ms),0) FROM minutes WHERE minute=?1 AND app=?2",
    )?;
    for ((minute, app), v) in &t.minutes {
        s.run(Some((2, app)), &[(1, *minute), (3, v.keys as i64), (4, v.words as i64),
            (5, v.corrections as i64), (6, v.active_ms as i64)])?;
    }
    let s = db.prepare(
        "INSERT OR REPLACE INTO layout_keys SELECT ?6, ?1, ?2, ?3+coalesce(sum(count),0), ?4+coalesce(sum(total_ms),0),
         ?5+coalesce(sum(corrected),0) FROM layout_keys WHERE layout=?6 AND day=?1 AND vk=?2",
    )?;
    for ((day, layout, vk), v) in &t.keys {
        s.run(None, &[(1, *day), (2, *vk as i64), (3, v.count as i64), (4, v.total_ms as i64), (5, v.corrected as i64), (6, *layout)])?;
    }
    let s = db.prepare(
        "INSERT OR REPLACE INTO layout_pairs SELECT ?6, ?1, ?2, ?3, ?4+coalesce(sum(count),0), ?5+coalesce(sum(total_ms),0)
         FROM layout_pairs WHERE layout=?6 AND day=?1 AND first=?2 AND second=?3",
    )?;
    for ((day, layout, a, b), v) in &t.pairs {
        s.run(None, &[(1, *day), (2, *a as i64), (3, *b as i64), (4, v.count as i64), (5, v.total_ms as i64), (6, *layout)])?;
    }
    Ok(())
}

/// Temps moyen de chaque enchaînement depuis le jour donné, dans la frappe de tous les jours.
pub fn habit(path: &Path, layout: i64, day: i64) -> Result<Habit, String> {
    let mut out = Habit::new();
    if path.exists() {
        Db::open_for(path, layout)?.each("SELECT first, second, sum(count), sum(total_ms) FROM layout_pairs WHERE layout=?1 AND (day>=?2 OR day=0) GROUP BY 1, 2", &[layout, day], |r| {
            out.insert((r.int(0) as u8, r.int(1) as u8), r.int(3) as f64 / r.int(2).max(1) as f64);
        })?;
    }
    Ok(out)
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

/// Détail par touche et par enchaînement des jours terminés, gardé par l'écran :
/// en direct, seuls les deux derniers jours sont relus.
#[derive(Default)]
pub struct Past(Option<((i64, i64), Counts)>);

/// Par (touche, 0) ou (première, seconde) : frappes, durée totale, corrections.
type Counts = HashMap<(u8, u8), [u64; 3]>;

fn counts(db: &Db, layout: i64, from: i64, to: i64, into: &mut Counts) -> Result<(), String> {
    for sql in [
        "SELECT vk, 0, sum(count), sum(total_ms), sum(corrected) FROM layout_keys WHERE layout=?1 AND day>=?2 AND day<=?3 GROUP BY 1",
        "SELECT first, second, sum(count), sum(total_ms), 0 FROM layout_pairs WHERE layout=?1 AND day>=?2 AND day<=?3 GROUP BY 1, 2",
    ] {
        db.each(sql, &[layout, from, to], |r| {
            let e = into.entry((r.int(0) as u8, r.int(1) as u8)).or_default();
            (0..3).for_each(|i| e[i] += r.int(i as c_int + 2));
        })?;
    }
    Ok(())
}

/// Une journée, comparée aux 14 jours précédents. `past` : journée revue après coup,
/// avec son seul détail ; sinon le détail cumule tout le journal.
pub fn day(path: &Path, layout: i64, range: &Range, past: bool, cache: &mut Past) -> Result<Raw, String> {
    let midnight = range.start;
    let mut raw = Raw::default();
    if !path.exists() {
        return Ok(raw);
    }
    let db = Db::open_for(path, layout)?;
    let sum = |r: &Row, i| Sum { keys: r.int(i), words: r.int(i + 1), ms: r.int(i + 2) };
    db.each(
        "SELECT min(max((minute-?3)/60, 0), 23), sum(keys), sum(words), sum(active_ms) FROM minutes
         WHERE minute>=?1 AND minute<?2 GROUP BY 1",
        &[midnight, range.end, range.clock],
        |r| raw.hours[r.int(0) as usize] = sum(r, 1),
    )?;
    db.each(
        "SELECT app, sum(keys), sum(words), sum(active_ms) FROM minutes
         WHERE minute>=?1 AND minute<?2 GROUP BY app ORDER BY 3 DESC, 2 DESC",
        &[midnight, range.end],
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
    db.each("SELECT minute FROM minutes WHERE minute<?1 ORDER BY minute DESC LIMIT 1", &[midnight], |r| raw.earlier = Some(r.int(0) as i64))?;
    db.each("SELECT minute FROM minutes WHERE minute>=?1 ORDER BY minute LIMIT 1", &[range.end], |r| raw.later = Some(r.int(0) as i64))?;
    raw.elsewhere = db.one(&format!("SELECT EXISTS(SELECT 1 FROM layout_keys WHERE layout<{layout}) + EXISTS(SELECT 1 FROM layout_keys WHERE layout>{layout})"))? > 0;
    let mut all = Counts::new();
    if past {
        counts(&db, layout, range.day, range.day, &mut all)?;
    } else {
        // La veille reste relue : ses derniers totaux peuvent être écrits après minuit.
        let done = range.day - 2;
        if cache.0.as_ref().is_none_or(|c| c.0 != (layout, done)) {
            let mut old = Counts::new();
            counts(&db, layout, 0, done, &mut old)?;
            cache.0 = Some(((layout, done), old));
        }
        all = cache.0.as_ref().map(|c| c.1.clone()).unwrap_or_default();
        counts(&db, layout, done + 1, i64::MAX, &mut all)?;
    }
    let mut all: Vec<_> = all.into_iter().collect();
    all.sort_unstable();
    for ((a, b), [count, ms, corrected]) in all {
        if b == 0 { raw.keys.push((a, count, ms, corrected)) } else { raw.pairs.push((a, b, count, ms)) }
    }
    Ok(raw)
}

/// Historique jusqu'au jour `end`. `midnights` : minute de début de chaque jour, et de la fin du dernier.
/// Renvoie aussi la première minute du journal. Le détail sans date (jour 0) n'est jamais lu.
pub fn history(path: &Path, layout: i64, midnights: &[i64], end: i64) -> Result<(history::Raw, Option<i64>), String> {
    let mut raw = history::Raw { days: vec![Sum::default(); midnights.len().saturating_sub(1)], ..Default::default() };
    let mut first = None;
    let (Some(from), Some(to), true) = (midnights.first(), midnights.last(), path.exists()) else { return Ok((raw, first)) };
    let db = Db::open_for(path, layout)?;
    db.each("SELECT minute FROM minutes ORDER BY minute LIMIT 1", &[], |r| first = Some(r.int(0) as i64))?;
    // Par quart d'heure : tous les fuseaux du monde commencent leurs jours sur l'un d'eux.
    db.each(
        "SELECT minute/15*15, sum(keys), sum(words), sum(active_ms) FROM minutes WHERE minute>=?1 AND minute<?2 GROUP BY 1",
        &[*from, *to],
        |r| {
            let i = midnights.partition_point(|m| *m <= r.int(0) as i64).saturating_sub(1);
            if let Some(d) = raw.days.get_mut(i) {
                d.keys += r.int(1);
                d.words += r.int(2);
                d.ms += r.int(3);
            }
        },
    )?;
    let recent = end - history::RECENT + 1;
    for (recent, from, to) in [(true, recent, end), (false, recent - history::BEFORE, recent - 1)] {
        let mut c = Counts::new();
        counts(&db, layout, from.max(1), to, &mut c)?;
        raw.details.extend(c.into_iter().map(|((first, second), [count, ms, _])| Detail { first, second, recent, count, ms }));
    }
    Ok((raw, first))
}

/// Lignes d'une requête, en texte, pour l'export.
pub fn rows(path: &Path, layout: i64, sql: &str, columns: c_int) -> Result<Vec<Vec<String>>, String> {
    let mut out = vec![];
    if path.exists() {
        Db::open_for(path, layout)?.each(sql, &[], |r| out.push((0..columns).map(|i| r.text(i)).collect()))?;
    }
    Ok(out)
}

/// Efface tout le journal, et les copies laissées par les changements de format.
/// Le contenu est écrasé dans le fichier, pas seulement marqué comme libre.
pub fn erase(path: &Path) -> Result<(), String> {
    if path.exists() {
        let db = Db::open(path)?;
        db.exec("PRAGMA secure_delete=ON")?;
        transaction(&db, || db.exec("DELETE FROM minutes; DELETE FROM layout_keys; DELETE FROM layout_pairs; DELETE FROM exercises; DELETE FROM exercise_spots; DELETE FROM goals;"))?;
        db.exec("VACUUM")?;
    }
    for f in path.parent().and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten() {
        let name = f.file_name().to_string_lossy().into_owned();
        if name.starts_with("journal.ancien") && name.ends_with(".db") {
            std::fs::remove_file(f.path()).map_err(|e| format!("{name} : {e}"))?;
        }
    }
    Ok(())
}

// ---- Exercices et objectifs : tables à part, jamais lues par la journée ni par l'historique.

/// Jours de frappe normale et d'exercices pris en compte.
const DAILY_DAYS: i64 = 14;
const DRILL_DAYS: i64 = 30;
/// État d'un objectif : en cours, atteint, ou changé.
const ACTIVE: i64 = 0;
const REACHED: i64 = 1;
const DROPPED: i64 = 2;

#[derive(Clone, Debug, Default)]
pub struct Training {
    pub daily: Tallies,
    pub drills: Tallies,
    pub goal: Option<Goal>,
    pub reached: bool,
    /// Mesures de l'objectif depuis qu'il existe : à l'exercice, et dans la frappe de tous les jours.
    pub at_drill: Tally,
    pub everyday: Tally,
    /// Frappe de tous les jours avant l'objectif, pour voir si le progrès s'y transmet.
    pub everyday_before: Tally,
    /// Dernier exercice de chaque sorte, dans chaque langue : (sorte, vitesse, justesse).
    pub last: Vec<(u8, u64, u64)>,
}

fn transaction(db: &Db, f: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    db.exec("BEGIN IMMEDIATE")?;
    let result = f().and_then(|_| db.exec("COMMIT"));
    if result.is_err() {
        let _ = db.exec("ROLLBACK");
    }
    result
}

/// Garde un exercice, en tout ou rien.
pub fn save_exercise(path: &Path, layout: i64, day: i64, r: &Record) -> Result<(), String> {
    let db = Db::open_for(path, layout)?;
    transaction(&db, || {
        db.prepare("INSERT INTO exercises(day, kind, active_ms, chars, missed, typed, layout) VALUES(?1,?2,?3,?4,?5,?6,?7)")?
            .run(None, &[(1, day), (2, r.drill.kind(r.lang) as i64), (3, r.ms as i64), (4, r.chars as i64), (5, r.missed as i64), (6, r.typed as i64), (7, layout)])?;
        let id = db.one("SELECT max(id) FROM exercises")?;
        let s = db.prepare("INSERT INTO exercise_spots VALUES(?1,?2,?3,?4,?5,?6,?7)")?;
        for (k, v) in &r.spots {
            s.run(None, &[(1, id), (2, k.first as i64), (3, k.second as i64), (4, k.space as i64),
                (5, v.count as i64), (6, v.ms as i64), (7, v.errors as i64)])?;
        }
        Ok(())
    })
}

fn tallies(db: &Db, sql: &str, args: &[i64]) -> Result<Tallies, String> {
    let mut out = Tallies::new();
    db.each(sql, args, |r| {
        let spot = Spot { first: r.int(0) as u8, second: r.int(1) as u8, space: r.int(2) != 0 };
        out.insert(spot, Tally { count: r.int(3), ms: r.int(4), errors: r.int(5) });
    })?;
    Ok(out)
}

/// Frappe normale entre deux jours compris. Le détail sans date (jour 0) n'est jamais lu.
fn everyday(db: &Db, layout: i64, from: i64, to: i64) -> Result<Tallies, String> {
    let mut c = Counts::new();
    counts(db, layout, from.max(1), to, &mut c)?;
    Ok(c.into_iter().map(|((first, second), [count, ms, _])| (Spot { first, second, space: false }, Tally { count, ms, errors: 0 })).collect())
}

/// Difficultés, objectif en cours et progrès. Crée le premier objectif dès que les mesures suffisent.
pub fn training(path: &Path, layout: i64, today: i64) -> Result<Training, String> {
    let mut t = Training::default();
    if !path.exists() {
        return Ok(t);
    }
    let db = Db::open_for(path, layout)?;
    t.daily = everyday(&db, layout, today - DAILY_DAYS + 1, today)?;
    t.drills = tallies(&db,
        "SELECT first, second, space, sum(count), sum(total_ms), sum(errors) FROM exercise_spots
         WHERE exercise IN (SELECT id FROM exercises WHERE layout=?1 AND day>?2) GROUP BY 1, 2, 3", &[layout, today - DRILL_DAYS])?;
    db.each("SELECT kind, chars, active_ms, missed, typed FROM exercises WHERE id IN (SELECT max(id) FROM exercises WHERE layout=?1 GROUP BY kind)", &[layout],
        |r| t.last.push((r.int(0) as u8, crate::stats::wpm(r.int(1), r.int(2)), exercise::accuracy(r.int(4), r.int(3)))))?;
    let mut current = goal(&db, layout)?;
    if current.is_none() {
        if let Some(g) = exercise::choose(&t.daily, &t.drills, &recent_goals(&db, layout)?) {
            transaction(&db, || add_goal(&db, layout, today, &g))?;
            current = goal(&db, layout)?;
        }
    }
    let Some((g, day, after, state)) = current else { return Ok(t) };
    let spot = |t: Tallies| t.get(&g.spot).copied().unwrap_or_default();
    // Le jour même mêle l'avant et l'après : le progrès de tous les jours se lit à partir du lendemain.
    t.everyday = spot(everyday(&db, layout, (day + 1).max(today - history::RECENT + 1), today)?);
    t.everyday_before = spot(everyday(&db, layout, day - DAILY_DAYS + 1, day)?);
    // Les derniers exercices seulement, pour voir où tu en es et non une moyenne depuis le départ.
    t.at_drill = spot(tallies(&db,
        "SELECT first, second, space, sum(count), sum(total_ms), sum(errors) FROM exercise_spots WHERE exercise>?1 AND exercise IN
         (SELECT exercise FROM exercise_spots WHERE first=?2 AND second=?3 AND space=?4
          AND exercise IN (SELECT id FROM exercises WHERE layout=?5) ORDER BY exercise DESC LIMIT 3) GROUP BY 1, 2, 3",
        &[after, g.spot.first as i64, g.spot.second as i64, g.spot.space as i64, layout])?);
    t.goal = Some(g);
    t.reached = state == REACHED;
    if !t.reached && exercise::reached(&g, if g.daily { &t.everyday } else { &t.at_drill }) {
        db.exec(&format!("UPDATE goals SET state={REACHED} WHERE id={} AND state={ACTIVE}", g.id))?;
        t.reached = true;
    }
    Ok(t)
}

/// Objectif affiché : le dernier, sauf s'il a été changé. Avec son jour, le dernier exercice d'alors et son état.
fn goal(db: &Db, layout: i64) -> Result<Option<(Goal, i64, i64, i64)>, String> {
    let mut out = None;
    db.each("SELECT id, first, second, space, daily, start_ms, target_ms, day, exercise, state FROM goals WHERE layout=?1 ORDER BY id DESC LIMIT 1", &[layout], |r| {
        let spot = Spot { first: r.int(1) as u8, second: r.int(2) as u8, space: r.int(3) != 0 };
        let g = Goal { id: r.int(0) as i64, spot, daily: r.int(4) != 0, start: r.int(5), target: r.int(6) };
        out = (r.int(9) as i64 != DROPPED).then_some((g, r.int(7) as i64, r.int(8) as i64, r.int(9) as i64));
    })?;
    Ok(out)
}

/// Les trois derniers objectifs, à ne pas reproposer tout de suite.
fn recent_goals(db: &Db, layout: i64) -> Result<Vec<Spot>, String> {
    let mut out = vec![];
    db.each("SELECT first, second, space FROM goals WHERE layout=?1 ORDER BY id DESC LIMIT 3", &[layout],
        |r| out.push(Spot { first: r.int(0) as u8, second: r.int(1) as u8, space: r.int(2) != 0 }))?;
    Ok(out)
}

fn add_goal(db: &Db, layout: i64, day: i64, g: &Goal) -> Result<(), String> {
    db.prepare("INSERT INTO goals(day, exercise, first, second, space, daily, start_ms, target_ms, state, layout)
                SELECT ?1, (SELECT coalesce(max(id), 0) FROM exercises), ?2, ?3, ?4, ?5, ?6, ?7, 0, ?8
                WHERE NOT EXISTS (SELECT 1 FROM goals WHERE state=0 AND layout=?8)")?
        .run(None, &[(1, day), (2, g.spot.first as i64), (3, g.spot.second as i64), (4, g.spot.space as i64),
            (5, g.daily as i64), (6, g.start as i64), (7, g.target as i64), (8, layout)])
}

/// Passe à un autre objectif. Sans autre difficulté nette, l'actuel reste : renvoie alors `false`.
pub fn next_goal(path: &Path, layout: i64, today: i64) -> Result<bool, String> {
    let t = training(path, layout, today)?;
    let db = Db::open(path)?;
    let Some(g) = exercise::choose(&t.daily, &t.drills, &recent_goals(&db, layout)?) else { return Ok(false) };
    transaction(&db, || {
        db.exec(&format!("UPDATE goals SET state={DROPPED} WHERE state={ACTIVE} AND layout={layout}"))?;
        add_goal(&db, layout, today, &g)
    })?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stats::{Timing, Volume};

    /// Une disposition quelconque.
    const L: i64 = 7;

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

    /// Journée de 24 h commençant à cette minute, lue comme « aujourd'hui ».
    fn day(path: &Path, midnight: i64) -> Result<Raw, String> {
        let range = Range { day: 20_812, start: midnight, end: midnight + 1440, clock: midnight };
        super::day(path, L, &range, false, &mut Past::default())
    }

    #[test]
    fn tout_effacer() {
        let d = folder("effacer");
        let path = d.join("journal.db");
        erase(&path).unwrap();
        assert!(!path.exists(), "rien à effacer, rien de créé");
        raw_db(&path).exec(V1).unwrap();
        let mut t = Totals::default();
        t.minutes.insert((10, "application-secrete.exe".into()), Volume { keys: 5, words: 1, corrections: 0, active_ms: 900 });
        save(&path, &t).unwrap();
        save_exercise(&path, L, 1000, &record(300, 10)).unwrap();
        std::fs::write(d.join("journal.ancien-2.db"), "x").unwrap();
        std::fs::write(d.join("applications.txt"), "x").unwrap();
        erase(&path).unwrap();
        let left: Vec<_> = std::fs::read_dir(&d).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
        assert_eq!(left, ["applications.txt", "journal.db"], "les copies partent, les réglages restent");
        assert_eq!(since(&path, 0), Ok((0, 0, 0)));
        for table in ["layout_keys", "layout_pairs", "exercises", "exercise_spots", "goals"] {
            assert_eq!(raw_db(&path).one(&format!("SELECT count(*) FROM {table}")).unwrap(), 0, "{table}");
        }
        let bytes = std::fs::read(&path).unwrap();
        assert!(!bytes.windows(19).any(|w| w == b"application-secrete"), "illisible aussi dans le fichier");
        save(&path, &t).unwrap();
        assert_eq!(since(&path, 0), Ok((5, 1, 900)), "la mesure peut reprendre");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn journee_passee_et_cache() {
        let d = folder("passee");
        let path = d.join("journal.db");
        let mut t = Totals::default();
        let v = Volume { keys: 10, words: 2, corrections: 0, active_ms: 2000 };
        for m in [500, 1440, 2000, 2875, 9000] {
            t.minutes.insert((m, "a".into()), v);
        }
        for (day, count) in [(0, 1), (100, 2), (101, 4), (102, 8)] {
            t.keys.insert((day, L, 65), Timing { count, total_ms: count as u64 * 100, corrected: 0 });
            t.pairs.insert((day, L, 65, 66), Timing { count, total_ms: count as u64 * 100, corrected: 0 });
        }
        save(&path, &t).unwrap();
        // Jour de 25 h : l'heure en trop appartient bien à ce jour, et 0 h la recueille.
        let range = Range { day: 101, start: 1440, end: 2940, clock: 1500 };
        let mut past = Past::default();
        let r = super::day(&path, L, &range, true, &mut past).unwrap();
        assert_eq!((r.hours[0].keys, r.hours[8].keys, r.hours[22].keys), (10, 10, 10));
        assert_eq!((r.earlier, r.later), (Some(500), Some(9000)));
        assert_eq!((r.keys, r.pairs), (vec![(65, 4, 400, 0)], vec![(65, 66, 4, 400)]));
        // Aujourd'hui = 102 : tout le journal, et les nouveautés du jour et de la veille malgré le cache.
        let today = Range { day: 102, ..range };
        assert_eq!(super::day(&path, L, &today, false, &mut past).unwrap().keys[0].1, 15);
        t.keys.remove(&(0, L, 65));
        t.keys.remove(&(100, L, 65));
        save(&path, &t).unwrap();
        assert_eq!(super::day(&path, L, &today, false, &mut past).unwrap().keys[0].1, 27);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn historique_par_jour_local() {
        let d = folder("historique");
        let path = d.join("journal.db");
        let mut t = Totals::default();
        let v = |keys| Volume { keys, words: 1, corrections: 0, active_ms: 1000 };
        // Trois jours commençant à 60, 1500 et 3000 : celui du milieu dure 25 h.
        for (m, keys) in [(10, 1), (60, 2), (1499, 4), (1500, 8), (2999, 16), (3000, 32), (4439, 64), (4440, 128)] {
            t.minutes.insert((m, "a".into()), v(keys));
        }
        for day in [0, 965, 966, 993, 994, 1000, 1001] {
            t.keys.insert((day, L, 65), Timing { count: 1, total_ms: day as u64, corrected: 0 });
        }
        save(&path, &t).unwrap();
        let (r, first) = history(&path, L, &[60, 1500, 3000, 4440], 1000).unwrap();
        assert_eq!(r.days.iter().map(|d| d.keys).collect::<Vec<_>>(), [6, 24, 96]);
        assert_eq!(first, Some(10));
        let mut k: Vec<_> = r.details.iter().map(|d| (d.recent, d.count, d.ms)).collect();
        k.sort();
        assert_eq!(k, [(false, 2, 966 + 993), (true, 2, 994 + 1000)], "ni jour 0, ni hors période");
        // Tout début de calendrier : le jour 0 reste exclu.
        assert!(history(&path, L, &[0, 1440], 3).unwrap().0.details.is_empty());
        assert_eq!(history(&d.join("absent.db"), L, &[0, 1], 5).unwrap().0.days.len(), 1);
        std::fs::remove_dir_all(&d).unwrap();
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
        t.keys.insert((20_812, L, 65), Timing { count: 10, total_ms: 1000, corrected: 1 });
        t.pairs.insert((20_812, L, 65, 66), Timing { count: 10, total_ms: 1500, corrected: 0 });
        save(&path, &t).unwrap();
        save(&path, &t).unwrap();
        let db = Db::open(&path).unwrap();
        assert_eq!(db.one("SELECT count FROM layout_keys WHERE day=0 AND vk=65").unwrap(), 100);
        assert_eq!(db.one("SELECT count FROM layout_keys WHERE day=20812 AND vk=65").unwrap(), 20);
        assert_eq!(db.one("SELECT total_ms FROM layout_pairs WHERE day=20812").unwrap(), 3000);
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

    fn record(slow: u64, count: u64) -> Record {
        let spots = (b'A'..=b'L').map(|vk| (Spot::key(vk), Tally { count, ms: count * if vk == b'F' { slow } else { 100 }, errors: 1 })).collect();
        Record { drill: exercise::Drill::Words, lang: Default::default(), ms: 60_000, chars: 300, typed: 300, missed: 12, spots }
    }

    /// Le journal tel que l'écrivait la version 3, avec un objectif en cours.
    const V3: &str = "CREATE TABLE minutes(minute INTEGER NOT NULL, app TEXT NOT NULL, keys INTEGER NOT NULL,
          words INTEGER NOT NULL, corrections INTEGER NOT NULL, active_ms INTEGER NOT NULL, PRIMARY KEY(minute, app)) WITHOUT ROWID;
        CREATE TABLE key_days(day INTEGER NOT NULL, vk INTEGER NOT NULL, count INTEGER NOT NULL,
          total_ms INTEGER NOT NULL, corrected INTEGER NOT NULL, PRIMARY KEY(day, vk)) WITHOUT ROWID;
        CREATE TABLE pair_days(day INTEGER NOT NULL, first INTEGER NOT NULL, second INTEGER NOT NULL,
          count INTEGER NOT NULL, total_ms INTEGER NOT NULL, PRIMARY KEY(day, first, second)) WITHOUT ROWID;
        CREATE TABLE exercises(id INTEGER PRIMARY KEY, day INTEGER NOT NULL, kind INTEGER NOT NULL,
          active_ms INTEGER NOT NULL, chars INTEGER NOT NULL, typed INTEGER NOT NULL, missed INTEGER NOT NULL);
        CREATE TABLE exercise_spots(exercise INTEGER NOT NULL, first INTEGER NOT NULL, second INTEGER NOT NULL, space INTEGER NOT NULL,
          count INTEGER NOT NULL, total_ms INTEGER NOT NULL, errors INTEGER NOT NULL, PRIMARY KEY(exercise, first, second, space)) WITHOUT ROWID;
        CREATE TABLE goals(id INTEGER PRIMARY KEY, day INTEGER NOT NULL, exercise INTEGER NOT NULL, first INTEGER NOT NULL,
          second INTEGER NOT NULL, space INTEGER NOT NULL, daily INTEGER NOT NULL, start_ms INTEGER NOT NULL,
          target_ms INTEGER NOT NULL, state INTEGER NOT NULL);
        INSERT INTO minutes VALUES(10, 'a', 5, 1, 0, 900);
        INSERT INTO key_days VALUES(0, 65, 8, 800, 0), (20812, 65, 30, 3000, 2);
        INSERT INTO pair_days VALUES(20812, 65, 66, 12, 2400);
        INSERT INTO exercises VALUES(1, 20812, 1, 60000, 300, 300, 12);
        INSERT INTO exercise_spots VALUES(1, 70, 0, 0, 20, 6000, 1);
        INSERT INTO goals VALUES(1, 20812, 1, 70, 0, 0, 0, 300, 265, 0);
        PRAGMA user_version=3;";

    /// Rien ne se perd, une seule copie, et l'ancien détail va à la première disposition vue.
    #[test]
    fn version_3_vers_4() {
        let d = folder("v4");
        let path = d.join("journal.db");
        raw_db(&path).exec(V3).unwrap();
        // Ouvert d'abord sans disposition connue : le détail attend.
        assert_eq!(since(&path, 0), Ok((5, 1, 900)));
        assert_eq!(raw_db(&path).one("SELECT sum(count) FROM layout_keys WHERE layout=0").unwrap(), 38);
        std::thread::scope(|s| (0..4).for_each(|_| { s.spawn(|| {
            let r = day(&path, 0).unwrap();
            assert_eq!((r.keys, r.pairs, r.elsewhere), (vec![(65, 38, 3800, 2)], vec![(65, 66, 12, 2400)], false));
        }); }));
        let t = training(&path, L, 20_812).unwrap();
        assert_eq!((t.goal.unwrap().spot, t.last, t.drills[&Spot::key(70)].count), (Spot::key(70), vec![(1, 60, 96)], 20));
        let copy = raw_db(&d.join("journal.ancien.db"));
        assert_eq!((copy.version().unwrap(), copy.one("SELECT sum(count) FROM key_days").unwrap()), (3, 38));
        assert!(!d.join("journal.ancien-2.db").exists(), "une seule copie");
        assert_eq!(Db::open(&path).unwrap().version().unwrap(), VERSION);
        drop(copy);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn dispositions_jamais_melangees() {
        let d = folder("dispositions");
        let path = d.join("journal.db");
        let other = 9;
        raw_db(&path).exec(V3).unwrap();
        assert_eq!(day(&path, 0).unwrap().keys[0].1, 38);
        let mut t = Totals::default();
        t.minutes.insert((11, "a".into()), Volume { keys: 40, words: 8, corrections: 0, active_ms: 900 });
        t.keys.insert((20_812, other, 65), Timing { count: 40, total_ms: 20_000, corrected: 0 });
        t.pairs.insert((20_812, other, 65, 66), Timing { count: 40, total_ms: 20_000, corrected: 0 });
        save(&path, &t).unwrap();
        let range = Range { day: 20_812, start: 0, end: 1440, clock: 0 };
        let mut cache = Past::default();
        // Un seul cache pour les deux, comme dans l'écran.
        for (layout, count, ms) in [(L, 38, 3800), (other, 40, 20_000), (L, 38, 3800)] {
            let r = super::day(&path, layout, &range, false, &mut cache).unwrap();
            assert_eq!((r.keys[0].1, r.keys[0].2, r.elsewhere, r.hours[0].keys), (count, ms, true, 45));
        }
        assert!(super::day(&path, 1234, &range, false, &mut cache).unwrap().elsewhere, "rien ici, mais ailleurs oui");
        assert_eq!((habit(&path, L, 1).unwrap()[&(65, 66)], habit(&path, other, 1).unwrap()[&(65, 66)]), (200.0, 500.0));
        assert_eq!(history(&path, other, &[0, 1440], 20_812).unwrap().0.details.iter().map(|d| d.ms).sum::<u64>(), 40_000);
        // Chaque disposition a ses exercices et son objectif ; en changer n'abandonne pas l'autre.
        assert!(training(&path, other, 20_812).unwrap().last.is_empty());
        save_exercise(&path, other, 20_812, &record(400, 20)).unwrap();
        let g = training(&path, other, 20_812).unwrap();
        assert_eq!((g.goal.unwrap().start, g.last.len()), (400, 1));
        let mut hard = record(100, 90);
        hard.spots.get_mut(&Spot::key(b'B')).unwrap().ms = 90 * 500;
        save_exercise(&path, other, 20_812, &hard).unwrap();
        assert_eq!(next_goal(&path, other, 20_812), Ok(true));
        assert_eq!(training(&path, other, 20_812).unwrap().goal.unwrap().spot, Spot::key(b'B'));
        let mine = training(&path, L, 20_812).unwrap();
        assert_eq!((mine.goal.unwrap().start, mine.reached, mine.at_drill.count, mine.drills.len()), (300, false, 0, 1));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn exercices_a_part_de_la_frappe_normale() {
        let d = folder("exercices");
        let path = d.join("journal.db");
        assert!(training(&path, L, 1000).unwrap().goal.is_none() && !path.exists());
        let mut t = Totals::default();
        t.minutes.insert((100, "a".into()), Volume { keys: 50, words: 9, corrections: 1, active_ms: 9000 });
        t.keys.insert((1000, L, 70), Timing { count: 30, total_ms: 9000, corrected: 0 });
        t.pairs.insert((1000, L, 70, 71), Timing { count: 30, total_ms: 9000, corrected: 0 });
        save(&path, &t).unwrap();
        let look = || {
            let (mut h, first) = history(&path, L, &[0, 1440], 1000).unwrap();
            h.details.sort_by_key(|d| (d.first, d.second));
            (format!("{:?}", day(&path, 0).unwrap()), format!("{h:?} {first:?}"), since(&path, 0).unwrap())
        };
        let before = look();
        save_exercise(&path, L, 1000, &record(300, 10)).unwrap();
        assert_eq!(training(&path, L, 1000).unwrap().last, [(1, 60, 96)]);
        assert_eq!(look(), before);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn objectif_du_choix_a_la_reussite() {
        let d = folder("objectif");
        let path = d.join("journal.db");
        save_exercise(&path, L, 1000, &record(300, 10)).unwrap();
        let t = training(&path, L, 1000).unwrap();
        let g = t.goal.unwrap();
        assert_eq!((g.spot, g.daily, g.start, g.target), (Spot::key(b'F'), false, 300, 265));
        assert_eq!((t.at_drill.count, t.reached), (0, false), "l'exercice de départ ne prouve rien");
        assert_eq!(training(&path, L, 1001).unwrap().goal, Some(g), "un seul objectif à la fois");
        save_exercise(&path, L, 1001, &record(280, 20)).unwrap();
        let t = training(&path, L, 1001).unwrap();
        assert_eq!((t.at_drill.mean(), t.reached), (280, false));
        for _ in 0..3 {
            save_exercise(&path, L, 1002, &record(200, 20)).unwrap();
        }
        // Une fois atteint, il le reste, et la frappe normale est suivie à part.
        let mut n = Totals::default();
        n.keys.insert((1000, L, b'F'), Timing { count: 40, total_ms: 12_000, corrected: 0 });
        n.keys.insert((1002, L, b'F'), Timing { count: 25, total_ms: 6000, corrected: 0 });
        n.minutes.insert((1, "a".into()), Volume::default());
        save(&path, &n).unwrap();
        let t = training(&path, L, 1002).unwrap();
        assert_eq!((t.at_drill.mean(), t.reached, t.everyday.mean(), t.everyday_before.mean()), (200, true, 240, 300));
        save_exercise(&path, L, 1003, &record(400, 90)).unwrap();
        assert!(training(&path, L, 1003).unwrap().reached);
        // Aucune autre difficulté : l'objectif ne disparaît pas.
        assert_eq!(next_goal(&path, L, 1003), Ok(false));
        let mut other = record(100, 90);
        other.spots.get_mut(&Spot::key(b'B')).unwrap().ms = 90 * 500;
        save_exercise(&path, L, 1003, &other).unwrap();
        assert_eq!(next_goal(&path, L, 1003), Ok(true));
        let t = training(&path, L, 1003).unwrap();
        assert_eq!((t.goal.unwrap().spot, t.reached), (Spot::key(b'B'), false));
        assert_eq!(raw_db(&path).one("SELECT count(*) FROM goals WHERE state=0").unwrap(), 1);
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
                t.keys.insert((20_000 + i, L, 48 + k), Timing { count: 900, total_ms: 130_000, corrected: 30 });
            }
            for p in 0..200u8 {
                t.pairs.insert((20_000 + i, L, 48 + p % 45, 48 + p / 5), Timing { count: 90, total_ms: 14_000, corrected: 0 });
            }
        }
        save(&path, &t).unwrap();
        let last = 20_364;
        let range = Range { day: last, start: last * 1440, end: (last + 1) * 1440, clock: last * 1440 };
        let ms = |f: &mut dyn FnMut()| {
            let time = std::time::Instant::now();
            (0..20).for_each(|_| f());
            time.elapsed().as_secs_f64() * 50.0
        };
        let first = ms(&mut || assert_eq!(super::day(&path, L, &range, false, &mut Past::default()).unwrap().keys.len(), 45));
        let mut past = Past::default();
        super::day(&path, L, &range, false, &mut past).unwrap();
        let live = ms(&mut || assert_eq!(super::day(&path, L, &range, false, &mut past).unwrap().keys.len(), 45));
        let days: Vec<_> = (last - history::SPAN + 1..=last + 1).map(|d| d * 1440).collect();
        let hist = ms(&mut || assert_eq!(history(&path, L, &days, last).unwrap().0.days[370].words, 240 * 45));
        println!("un an : {:.1} Mo, ouverture {first:.1} ms, en direct {live:.1} ms, historique {hist:.1} ms", std::fs::metadata(&path).unwrap().len() as f64 / 1e6);
        let db = Db::open(&path).unwrap();
        for table in ["minutes", "layout_keys", "layout_pairs"] {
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
