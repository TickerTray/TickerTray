//! Local candle store: SQLite with the bars and the time spans already fetched (coverage).
//! A read answers from here at once; a fill downloads only the spans that coverage lacks.

use crate::series::{Bar, Res};
use rusqlite::{params, Connection};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Mutex;

pub struct Store {
    conn: Mutex<Connection>,
    path: PathBuf,
}

impl Store {
    pub fn open(path: PathBuf) -> anyhow::Result<Store> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let conn = Connection::open(&path)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             CREATE TABLE IF NOT EXISTS bars(inst TEXT NOT NULL, res TEXT NOT NULL, t INTEGER NOT NULL,
               o REAL NOT NULL, h REAL NOT NULL, l REAL NOT NULL, c REAL NOT NULL, v REAL NOT NULL,
               PRIMARY KEY(inst, res, t)) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS coverage(inst TEXT NOT NULL, res TEXT NOT NULL, a INTEGER NOT NULL, b INTEGER NOT NULL,
               PRIMARY KEY(inst, res, a)) WITHOUT ROWID;",
        )?;
        // version 2: stores from 0.1.0 and earlier hold refreshes that began mid-bar (a truncated bar replaced the full
        // one), Yahoo placeholders and spans marked stored before the late bars arrived. Intraday bars are deleted (the
        // provider serves all of them again) and the coverage is forgotten, so every chart downloads its span again;
        // daily bars stay until `replace` swaps them, so the alerts keep their history.
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version < 2 {
            conn.execute_batch("DELETE FROM bars WHERE res<>'1d'; DELETE FROM coverage; PRAGMA user_version=2;")?;
        }
        Ok(Store { conn: Mutex::new(conn), path })
    }

    fn db(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn bars(&self, inst: &str, res: Res, from: i64, to: i64) -> Vec<Bar> {
        let db = self.db();
        let mut q = match db.prepare_cached("SELECT t,o,h,l,c,v FROM bars WHERE inst=?1 AND res=?2 AND t>=?3 AND t<=?4 ORDER BY t") {
            Ok(q) => q,
            Err(_) => return Vec::new(),
        };
        q.query_map(params![inst, res.key(), from, to], |r| Ok(Bar { t: r.get(0)?, o: r.get(1)?, h: r.get(2)?, l: r.get(3)?, c: r.get(4)?, v: r.get(5)? }))
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    /// Insert or replace bars; downloads go through `replace`.
    #[cfg(test)]
    pub fn put(&self, inst: &str, res: Res, bars: &[Bar]) -> anyhow::Result<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        {
            let mut q = tx.prepare_cached("INSERT OR REPLACE INTO bars(inst,res,t,o,h,l,c,v) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)")?;
            for b in bars {
                q.execute(params![inst, res.key(), b.t, b.o, b.h, b.l, b.c, b.v])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Store a download that started at `from`: it is the provider's current answer for its span, so stored bars from
    /// `from` to its last bar that it no longer has (a placeholder, a bar the provider revised away) are deleted first.
    /// An empty answer changes nothing.
    pub fn replace(&self, inst: &str, res: Res, from: i64, bars: &[Bar]) -> anyhow::Result<()> {
        let Some(last) = bars.last() else { return Ok(()) };
        let mut db = self.db();
        let tx = db.transaction()?;
        tx.execute("DELETE FROM bars WHERE inst=?1 AND res=?2 AND t>=?3 AND t<=?4", params![inst, res.key(), from, last.t])?;
        {
            let mut q = tx.prepare_cached("INSERT OR REPLACE INTO bars(inst,res,t,o,h,l,c,v) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)")?;
            for b in bars {
                q.execute(params![inst, res.key(), b.t, b.o, b.h, b.l, b.c, b.v])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn coverage(&self, inst: &str, res: Res) -> Vec<(i64, i64)> {
        let db = self.db();
        let mut q = match db.prepare_cached("SELECT a,b FROM coverage WHERE inst=?1 AND res=?2 ORDER BY a") {
            Ok(q) => q,
            Err(_) => return Vec::new(),
        };
        q.query_map(params![inst, res.key()], |r| Ok((r.get(0)?, r.get(1)?))).map(|rows| rows.filter_map(Result::ok).collect()).unwrap_or_default()
    }

    /// Record a fetched span and merge it with touching spans.
    pub fn add_coverage(&self, inst: &str, res: Res, a: i64, b: i64) -> anyhow::Result<()> {
        let mut spans = self.coverage(inst, res);
        spans.push((a, b));
        let merged = merge(spans);
        let mut db = self.db();
        let tx = db.transaction()?;
        tx.execute("DELETE FROM coverage WHERE inst=?1 AND res=?2", params![inst, res.key()])?;
        for (a, b) in merged {
            tx.execute("INSERT INTO coverage(inst,res,a,b) VALUES(?1,?2,?3,?4)", params![inst, res.key(), a, b])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Parts of [a, b] not yet fetched.
    pub fn missing(&self, inst: &str, res: Res, a: i64, b: i64) -> Vec<(i64, i64)> {
        subtract(a, b, &self.coverage(inst, res))
    }

    pub fn info(&self) -> (u64, i64) {
        let size = |p: &PathBuf| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
        let mut wal = self.path.clone().into_os_string();
        wal.push("-wal");
        let bytes = size(&self.path) + size(&PathBuf::from(wal));
        let count = self.db().query_row("SELECT COUNT(*) FROM bars", [], |r| r.get(0)).unwrap_or(0);
        (bytes, count)
    }

    pub fn clear(&self) -> anyhow::Result<()> {
        let db = self.db();
        db.execute_batch("DELETE FROM bars; DELETE FROM coverage; VACUUM;")?;
        Ok(())
    }

    /// Bars per stored id (all resolutions) with the first and last daily bar time (0 without daily bars).
    pub fn per_inst(&self) -> Vec<IdStats> {
        let db = self.db();
        let mut q = match db.prepare(
            "SELECT inst, COUNT(*), COALESCE(MIN(CASE WHEN res='1d' THEN t END), 0), COALESCE(MAX(CASE WHEN res='1d' THEN t END), 0)
             FROM bars GROUP BY inst ORDER BY inst",
        ) {
            Ok(q) => q,
            Err(_) => return Vec::new(),
        };
        q.query_map([], |r| Ok(IdStats { id: r.get(0)?, bars: r.get(1)?, first: r.get(2)?, last: r.get(3)? }))
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    /// Every id with bars or coverage in the store.
    pub fn ids(&self) -> Vec<String> {
        let db = self.db();
        let mut q = match db.prepare("SELECT inst FROM bars UNION SELECT inst FROM coverage") {
            Ok(q) => q,
            Err(_) => return Vec::new(),
        };
        q.query_map([], |r| r.get(0)).map(|rows| rows.filter_map(Result::ok).collect()).unwrap_or_default()
    }

    /// Delete one id's bars and coverage, so its next fill downloads everything again.
    pub fn delete_inst(&self, id: &str) -> anyhow::Result<()> {
        let mut db = self.db();
        let tx = db.transaction()?;
        tx.execute("DELETE FROM bars WHERE inst=?1", params![id])?;
        tx.execute("DELETE FROM coverage WHERE inst=?1", params![id])?;
        tx.commit()?;
        Ok(())
    }

    /// Delete bars of `res` that start before `before` and trim the coverage spans to match, so a later fill does not
    /// believe the deleted span is still stored. Returns the number of deleted bars.
    pub fn prune(&self, res: Res, before: i64) -> anyhow::Result<usize> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let n = tx.execute("DELETE FROM bars WHERE res=?1 AND t<?2", params![res.key(), before])?;
        tx.execute("DELETE FROM coverage WHERE res=?1 AND b<=?2", params![res.key(), before])?;
        // spans are merged, so at most one span per id still reaches back past `before`
        tx.execute("UPDATE coverage SET a=?2 WHERE res=?1 AND a<?2", params![res.key(), before])?;
        tx.commit()?;
        Ok(n)
    }

    /// Fold the write-ahead log into the main file and truncate it, so the size on disk matches the data.
    pub fn checkpoint(&self) -> anyhow::Result<()> {
        self.db().query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        Ok(())
    }

    /// Automatic housekeeping: delete every id not in `keep` (tickers removed more than 30 days ago, whose removal
    /// record has expired), 15m bars older than `KEEP_15M_DAYS` and 1h bars older than `KEEP_1H_DAYS` (older ones are
    /// never drawn), then checkpoint the WAL. Daily bars are kept in full.
    pub fn housekeep(&self, keep: &HashSet<String>, now: i64) -> anyhow::Result<Housekept> {
        let mut out = Housekept::default();
        for id in self.ids() {
            if !keep.contains(&id) {
                self.delete_inst(&id)?;
                out.deleted_ids.push(id);
            }
        }
        out.pruned_bars += self.prune(Res::M5, now - KEEP_15M_DAYS * DAY)?;
        out.pruned_bars += self.prune(Res::M15, now - KEEP_15M_DAYS * DAY)?;
        out.pruned_bars += self.prune(Res::H1, now - KEEP_1H_DAYS * DAY)?;
        self.checkpoint()?;
        Ok(out)
    }
}

const DAY: i64 = 86_400;
/// The 15m chart shows at most 31 days plus about 2 days of indicator warm-up.
pub const KEEP_15M_DAYS: i64 = 40;
/// 1H and 4H charts show at most 365 days plus about 35 days of 4H warm-up.
pub const KEEP_1H_DAYS: i64 = 400;

pub struct IdStats {
    pub id: String,
    pub bars: i64,
    pub first: i64,
    pub last: i64,
}

#[derive(Default, Debug)]
pub struct Housekept {
    pub deleted_ids: Vec<String>,
    pub pruned_bars: usize,
}

fn merge(mut spans: Vec<(i64, i64)>) -> Vec<(i64, i64)> {
    spans.sort();
    let mut out: Vec<(i64, i64)> = Vec::new();
    for (a, b) in spans {
        match out.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

fn subtract(a: i64, b: i64, covered: &[(i64, i64)]) -> Vec<(i64, i64)> {
    let mut out = Vec::new();
    let mut cur = a;
    for &(ca, cb) in covered {
        if cb <= cur {
            continue;
        }
        if ca >= b {
            break;
        }
        if ca > cur {
            out.push((cur, ca.min(b)));
        }
        cur = cur.max(cb);
        if cur >= b {
            break;
        }
    }
    if cur < b {
        out.push((cur, b));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_merge_and_subtract() {
        assert_eq!(merge(vec![(5, 10), (0, 5), (20, 30), (25, 40)]), vec![(0, 10), (20, 40)]);
        assert_eq!(subtract(0, 50, &[(0, 10), (20, 40)]), vec![(10, 20), (40, 50)]);
        assert_eq!(subtract(12, 18, &[(0, 10), (20, 40)]), vec![(12, 18)]);
        assert_eq!(subtract(22, 30, &[(0, 10), (20, 40)]), vec![]);
    }

    #[test]
    fn store_round_trip_without_duplicates() {
        let dir = std::env::temp_dir().join(format!("etf-store-test-{}", std::process::id()));
        let s = Store::open(dir.join("c.sqlite")).unwrap();
        let b = |t, c| Bar { t, o: c, h: c, l: c, c, v: 1.0 };
        s.put("X", Res::M15, &[b(900, 1.0), b(1800, 2.0)]).unwrap();
        s.put("X", Res::M15, &[b(1800, 3.0), b(2700, 4.0)]).unwrap();
        let got = s.bars("X", Res::M15, 0, 10_000);
        assert_eq!(got.len(), 3);
        assert_eq!(got[1].c, 3.0);
        s.add_coverage("X", Res::M15, 0, 2000).unwrap();
        s.add_coverage("X", Res::M15, 2000, 3000).unwrap();
        assert_eq!(s.coverage("X", Res::M15), vec![(0, 3000)]);
        assert_eq!(s.missing("X", Res::M15, 0, 5000), vec![(3000, 5000)]);
        drop(s);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_download_replaces_its_span() {
        let (s, dir) = temp_store("replace");
        let b = |t, c| Bar { t, o: c, h: c, l: c, c, v: 1.0 };
        s.put("X", Res::M15, &[b(900, 1.0), b(1800, 1.0), b(2700, 1.0), b(3600, 1.0), b(4500, 1.0)]).unwrap();
        // the provider now has 1800 revised and no bar at 2700; 900 (before the span) and 4500 (after its last bar) stay
        s.replace("X", Res::M15, 1800, &[b(1800, 2.0), b(3600, 1.0)]).unwrap();
        let got: Vec<(i64, f64)> = s.bars("X", Res::M15, 0, 10_000).iter().map(|x| (x.t, x.c)).collect();
        assert_eq!(got, [(900, 1.0), (1800, 2.0), (3600, 1.0), (4500, 1.0)]);
        // an empty answer deletes nothing
        s.replace("X", Res::M15, 0, &[]).unwrap();
        assert_eq!(s.bars("X", Res::M15, 0, 10_000).len(), 4);
        drop(s);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn opening_an_old_store_forgets_its_coverage_once() {
        let (s, dir) = temp_store("migrate");
        s.add_coverage("X", Res::M15, 0, 900).unwrap();
        s.put("X", Res::M15, &[bar(900)]).unwrap();
        s.put("X", Res::D1, &[bar(86_400)]).unwrap();
        s.db().execute_batch("PRAGMA user_version=1;").unwrap();
        drop(s);
        let s = Store::open(dir.join("c.sqlite")).unwrap();
        assert!(s.coverage("X", Res::M15).is_empty());
        assert!(s.bars("X", Res::M15, 0, i64::MAX).is_empty());
        assert_eq!(s.bars("X", Res::D1, 0, i64::MAX).len(), 1);
        s.add_coverage("X", Res::M15, 0, 900).unwrap();
        drop(s);
        let s = Store::open(dir.join("c.sqlite")).unwrap();
        assert_eq!(s.coverage("X", Res::M15), vec![(0, 900)]);
        drop(s);
        let _ = std::fs::remove_dir_all(dir);
    }

    fn temp_store(tag: &str) -> (Store, PathBuf) {
        let dir = std::env::temp_dir().join(format!("tickertray_store_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        (Store::open(dir.join("c.sqlite")).unwrap(), dir)
    }

    fn bar(t: i64) -> Bar {
        Bar { t, o: 1.0, h: 1.0, l: 1.0, c: 1.0, v: 1.0 }
    }

    #[test]
    fn prune_deletes_old_bars_and_trims_coverage() {
        let (s, dir) = temp_store("prune");
        s.put("X", Res::M15, &[bar(100), bar(200), bar(300), bar(400)]).unwrap();
        s.put("X", Res::D1, &[bar(100)]).unwrap();
        s.add_coverage("X", Res::M15, 0, 150).unwrap();
        s.add_coverage("X", Res::M15, 180, 500).unwrap();
        assert_eq!(s.prune(Res::M15, 250).unwrap(), 2);
        assert_eq!(s.bars("X", Res::M15, 0, 1000).iter().map(|b| b.t).collect::<Vec<_>>(), [300, 400]);
        // the span wholly before the cut is gone, the one across it starts at the cut
        assert_eq!(s.coverage("X", Res::M15), vec![(250, 500)]);
        assert_eq!(s.missing("X", Res::M15, 0, 500), vec![(0, 250)]);
        // other resolutions are untouched
        assert_eq!(s.bars("X", Res::D1, 0, 1000).len(), 1);
        drop(s);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn per_inst_stats_and_delete() {
        let (s, dir) = temp_store("stats");
        s.put("A", Res::D1, &[bar(86_400), bar(2 * 86_400), bar(3 * 86_400)]).unwrap();
        s.put("A", Res::H1, &[bar(3600)]).unwrap();
        s.put("B", Res::M15, &[bar(900)]).unwrap();
        s.add_coverage("C", Res::D1, 0, 10).unwrap();
        let stats = s.per_inst();
        let a = stats.iter().find(|x| x.id == "A").unwrap();
        assert_eq!((a.bars, a.first, a.last), (4, 86_400, 3 * 86_400));
        let b = stats.iter().find(|x| x.id == "B").unwrap();
        assert_eq!((b.bars, b.first, b.last), (1, 0, 0));
        let mut ids = s.ids();
        ids.sort();
        assert_eq!(ids, ["A", "B", "C"]);
        s.delete_inst("A").unwrap();
        assert!(s.bars("A", Res::D1, 0, i64::MAX).is_empty());
        assert!(s.coverage("A", Res::D1).is_empty());
        assert_eq!(s.per_inst().len(), 1);
        drop(s);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn housekeeping_applies_every_rule() {
        let (s, dir) = temp_store("housekeep");
        let now = 1000 * DAY;
        let old15 = now - (KEEP_15M_DAYS + 1) * DAY;
        let new15 = now - (KEEP_15M_DAYS - 1) * DAY;
        let old1h = now - (KEEP_1H_DAYS + 1) * DAY;
        let new1h = now - (KEEP_1H_DAYS - 1) * DAY;
        for id in ["KEEP", "GONE"] {
            s.put(id, Res::M15, &[bar(old15), bar(new15)]).unwrap();
            s.put(id, Res::H1, &[bar(old1h), bar(new1h)]).unwrap();
            s.put(id, Res::D1, &[bar(1), bar(now - DAY)]).unwrap();
            s.add_coverage(id, Res::M15, old15 - 900, now).unwrap();
        }
        let keep: HashSet<String> = HashSet::from(["KEEP".to_string()]);
        let done = s.housekeep(&keep, now).unwrap();
        assert_eq!(done.deleted_ids, ["GONE"]);
        assert_eq!(done.pruned_bars, 2);
        assert!(s.bars("GONE", Res::D1, 0, i64::MAX).is_empty());
        assert_eq!(s.bars("KEEP", Res::M15, 0, i64::MAX).iter().map(|b| b.t).collect::<Vec<_>>(), [new15]);
        assert_eq!(s.bars("KEEP", Res::H1, 0, i64::MAX).iter().map(|b| b.t).collect::<Vec<_>>(), [new1h]);
        // daily bars are kept in full
        assert_eq!(s.bars("KEEP", Res::D1, 0, i64::MAX).len(), 2);
        assert_eq!(s.coverage("KEEP", Res::M15), vec![(now - KEEP_15M_DAYS * DAY, now)]);
        // the WAL was folded into the main file
        let wal = dir.join("c.sqlite-wal");
        assert_eq!(std::fs::metadata(&wal).map(|m| m.len()).unwrap_or(0), 0);
        drop(s);
        let _ = std::fs::remove_dir_all(dir);
    }
}
