//! Buy-side alarm rules on daily bars, with hysteresis: a rule fires once and re-arms only after its condition cleared.
//! State and the log of the last 100 alarms live in `alarms.json` in the app data folder.

use crate::indicators::{rsi, sma, std_dev};
use crate::series::{berlin_date, Bar};
use crate::settings::{Alarms, Instrument};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct AlarmEvent {
    /// When it fired (UTC seconds).
    pub at: i64,
    /// Start of the daily bar that triggered it.
    pub bar_t: i64,
    pub id: String,
    pub name: String,
    pub rule: String,
    pub text: String,
    pub value: f64,
    #[serde(default)]
    pub read: bool,
}

#[derive(Serialize, Deserialize, Default, Debug)]
#[serde(default)]
pub struct AlarmState {
    /// false = fired and waiting to re-arm; a missing key is armed.
    pub armed: HashMap<String, bool>,
    pub log: Vec<AlarmEvent>,
}

impl AlarmState {
    pub fn path(data_dir: &Path) -> PathBuf {
        data_dir.join("alarms.json")
    }
    pub fn load(data_dir: &Path) -> AlarmState {
        std::fs::read_to_string(Self::path(data_dir)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }
    pub fn save(&self, data_dir: &Path) {
        let tmp = data_dir.join("alarms.json.tmp");
        if let Ok(s) = serde_json::to_string(self) {
            if std::fs::write(&tmp, s).is_ok() {
                let _ = std::fs::rename(&tmp, Self::path(data_dir));
            }
        }
    }
    fn is_armed(&self, k: &str) -> bool {
        *self.armed.get(k).unwrap_or(&true)
    }
    pub fn unread(&self) -> usize {
        self.log.iter().filter(|e| !e.read).count()
    }

    /// Evaluate all rules for one instrument; returns the alarms that fired now.
    pub fn evaluate(&mut self, inst: &Instrument, daily: &[Bar], cfg: &Alarms, now: i64) -> Vec<AlarmEvent> {
        let mut fired = Vec::new();
        let Some(last) = daily.last().copied() else { return fired };
        let closes: Vec<f64> = daily.iter().map(|b| b.c).collect();
        let n = closes.len();
        let id = inst.id.as_str();
        let day = berlin_date(last.t).to_string();
        let mut fire = |rule: &str, text: String, value: f64| {
            fired.push(AlarmEvent { at: now, bar_t: last.t, id: id.to_string(), name: inst.name.clone(), rule: rule.into(), text, value, read: false });
        };

        // Below 52-week high: only the deepest newly reached level notifies; shallower levels are marked as fired with it.
        if cfg.drawdown && n >= 20 {
            let hi = daily[n.saturating_sub(252)..].iter().map(|b| b.h).fold(f64::MIN, f64::max);
            let dd = (1.0 - last.c / hi) * 100.0;
            let mut levels = cfg.drawdown_levels.clone();
            levels.sort_by(|a, b| a.total_cmp(b));
            let mut deepest = None;
            for l in &levels {
                let k = format!("{id}|dd|{l}");
                if dd >= *l && self.is_armed(&k) {
                    self.armed.insert(k, false);
                    deepest = Some(*l);
                } else if dd < l / 2.0 {
                    self.armed.insert(k, true);
                }
            }
            if let Some(l) = deepest {
                fire("drawdown", format!("{} is {:.1} % below its 52-week high (level {l} %)", inst.name, dd), dd);
            }
        }

        // Unusual daily drop: today's return below -k standard deviations of the last 250 daily returns.
        if cfg.drop && n >= 60 {
            let rets: Vec<f64> = closes.windows(2).map(|w| w[1] / w[0] - 1.0).collect();
            let (hist, today) = rets.split_at(rets.len() - 1);
            let sd = std_dev(&hist[hist.len().saturating_sub(250)..]);
            let r = today[0];
            let k = format!("{id}|drop|{day}");
            if sd > 0.0 && r < -cfg.drop_sigma * sd && self.is_armed(&k) {
                self.armed.insert(k, false);
                fire("drop", format!("{} fell {:.1} % today ({:.1} standard deviations)", inst.name, r * 100.0, -r / sd), r * 100.0);
            }
        }

        // RSI(14) oversold; re-arms 5 points above the level.
        if cfg.rsi {
            if let Some(v) = rsi(&closes, 14).last().copied().flatten() {
                let k = format!("{id}|rsi");
                if v < cfg.rsi_level && self.is_armed(&k) {
                    self.armed.insert(k, false);
                    fire("rsi", format!("{} RSI {:.0}: oversold (below {:.0})", inst.name, v, cfg.rsi_level), v);
                } else if v > cfg.rsi_level + 5.0 {
                    self.armed.insert(k, true);
                }
            }
        }

        // Close crosses below SMA 200.
        if cfg.sma200 && n >= 202 {
            let s = sma(&closes, 200);
            if let (Some(a), Some(b)) = (s[n - 2], s[n - 1]) {
                let k = format!("{id}|sma200|{day}");
                if closes[n - 2] >= a && closes[n - 1] < b && self.is_armed(&k) {
                    self.armed.insert(k, false);
                    fire("sma200", format!("{} closed below its 200-day average", inst.name), last.c);
                }
            }
        }

        // Price level set by the user; re-arms 1 % above it.
        if let Some(level) = cfg.levels.get(id).copied() {
            let k = format!("{id}|level|{level}");
            if last.c <= level && self.is_armed(&k) {
                self.armed.insert(k, false);
                let cur = inst.currency.as_deref().unwrap_or("");
                fire("level", format!("{} at {:.2} {cur}, at or below your level {:.2} {cur}", inst.name, last.c, level).replace("  ", " ").replace(" ,", ","), last.c);
            } else if last.c > level * 1.01 {
                self.armed.insert(k, true);
            }
        }

        // keep the armed map small: forget day-bound keys older than this run's day
        self.armed.retain(|k, _| !(k.contains("|drop|") || k.contains("|sma200|")) || k.ends_with(&day));
        for e in &fired {
            self.log.push(e.clone());
        }
        let extra = self.log.len().saturating_sub(100);
        self.log.drain(..extra);
        fired
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::series::session_start;

    fn daily(closes: &[f64]) -> Vec<Bar> {
        let d0 = chrono::NaiveDate::from_ymd_opt(2026, 1, 5).unwrap();
        closes.iter().enumerate().map(|(i, &c)| Bar { t: session_start(d0) + i as i64 * 86_400, o: c, h: c, l: c, c, v: 1.0 }).collect()
    }

    #[test]
    fn drawdown_fires_once_then_rearms() {
        let inst = crate::settings::presets().remove(0);
        let cfg = Alarms { drop: false, rsi: false, ..Alarms::default() };
        let mut st = AlarmState::default();
        let mut c: Vec<f64> = vec![100.0; 30];
        c.push(84.0); // 16 % below the high: level 15 is the deepest reached
        let f = st.evaluate(&inst, &daily(&c), &cfg, 1);
        assert_eq!(f.len(), 1);
        assert!(f[0].text.contains("level 15"));
        assert!(st.evaluate(&inst, &daily(&c), &cfg, 2).is_empty(), "fires only once");
        c.push(97.0); // recovered: 3 % below, re-arms 10 and 15
        st.evaluate(&inst, &daily(&c), &cfg, 3);
        c.push(89.0); // 11 % below: level 10 fires again
        let f = st.evaluate(&inst, &daily(&c), &cfg, 4);
        assert_eq!(f.len(), 1);
        assert!(f[0].text.contains("level 10"));
    }

    #[test]
    fn price_level_alarm() {
        let inst = crate::settings::presets().remove(0);
        let mut cfg = Alarms { drawdown: false, drop: false, rsi: false, ..Alarms::default() };
        cfg.levels.insert(inst.id.clone(), 95.0);
        let mut st = AlarmState::default();
        assert!(st.evaluate(&inst, &daily(&[100.0, 99.0]), &cfg, 1).is_empty());
        assert_eq!(st.evaluate(&inst, &daily(&[100.0, 94.0]), &cfg, 2).len(), 1);
        assert!(st.evaluate(&inst, &daily(&[100.0, 93.0]), &cfg, 3).is_empty());
    }
}
