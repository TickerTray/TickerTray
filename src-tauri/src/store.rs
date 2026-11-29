//! Local candle store: SQLite with the bars and the time spans already fetched (coverage).
//! A read answers from here at once; a fill downloads only the spans that coverage lacks.

use crate::series::{Bar, Res};
use rusqlite::{params, Connection};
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

    /// Insert or replace bars (the open tail bar is replaced until its period closes).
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
}
