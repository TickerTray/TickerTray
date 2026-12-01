//! Settings: one JSON file in the app config folder, every field with a default (same pattern as the machine tracker).

use crate::series::Market;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Instrument {
    /// Stable key: the ISIN when known, else the provider symbol.
    pub id: String,
    pub isin: Option<String>,
    /// Short name for rows and chart bars.
    pub name: String,
    pub full: String,
    /// Yahoo symbol, for example "EUNL.DE".
    pub yahoo: String,
    /// Price currency (ISO code, for example "EUR", "USD"), read from the provider.
    #[serde(default)]
    pub currency: Option<String>,
    /// Exchange time zone and trading hours, read from the provider (missing for tickers saved before 0.2).
    #[serde(default)]
    pub market: Option<Market>,
}

impl Instrument {
    fn new(isin: &str, name: &str, full: &str, ticker: &str) -> Self {
        Instrument {
            id: isin.into(),
            isin: Some(isin.into()),
            name: name.into(),
            full: full.into(),
            yahoo: format!("{ticker}.DE"),
            currency: Some("EUR".into()),
            market: Some(Market::default()),
        }
    }
    pub fn ticker(&self) -> &str {
        self.yahoo.split('.').next().unwrap_or(&self.yahoo)
    }
    /// Trading hours of this ticker; Xetra until the provider has told the real ones.
    pub fn market(&self) -> Market {
        self.market.clone().unwrap_or_default()
    }
}

/// How many presets, from the top, make up a new user's list.
pub const DEFAULT_COUNT: usize = 6;

/// Popular listings for German investors; the first `DEFAULT_COUNT` are the default list (owner, 2026-11-29:
/// MSCI World, Emerging Markets, S&P 500, STOXX Europe 600, Gold, Bitcoin).
pub fn presets() -> Vec<Instrument> {
    vec![
        Instrument::new("IE00B4L5Y983", "MSCI World", "iShares Core MSCI World", "EUNL"),
        Instrument::new("IE00BKM4GZ66", "Emerging Markets", "iShares Core MSCI EM IMI", "IS3N"),
        Instrument::new("IE00B5BMR087", "S&P 500", "iShares Core S&P 500", "SXR8"),
        Instrument::new("DE0002635307", "STOXX Europe 600", "iShares STOXX Europe 600", "EXSA"),
        Instrument::new("DE000A0S9GB0", "Gold", "Xetra-Gold", "4GLD"),
        Instrument {
            id: "BTC-EUR".into(),
            isin: None,
            name: "Bitcoin".into(),
            full: "Bitcoin in EUR".into(),
            yahoo: "BTC-EUR".into(),
            currency: Some("EUR".into()),
            market: Some(Market::round_the_clock("UTC", true)),
        },
        Instrument::new("IE00BK5BQT80", "FTSE All-World", "Vanguard FTSE All-World Acc", "VWCE"),
        Instrument::new("IE00B53SZB19", "Nasdaq 100", "iShares Nasdaq 100", "SXRV"),
        Instrument::new("IE00BJ0KDQ92", "MSCI World 1C", "Xtrackers MSCI World 1C", "XDWD"),
        Instrument::new("IE00B6R52259", "MSCI ACWI", "iShares MSCI ACWI", "IUSQ"),
        Instrument::new("IE00B3RBWM25", "All-World Dist", "Vanguard FTSE All-World Dist", "VGWL"),
        Instrument::new("DE0005933931", "DAX", "iShares Core DAX", "EXS1"),
        Instrument::new("IE00BTJRMP35", "MSCI EM", "Xtrackers MSCI Emerging Markets", "XMME"),
        Instrument::new("IE00BF4RFH31", "World Small Cap", "iShares MSCI World Small Cap", "IUSN"),
    ]
}

/// The user's own prices for one ticker: notify when the close falls to `below` or rises to `above`. Either is optional.
#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct PriceLevels {
    pub below: Option<f64>,
    pub above: Option<f64>,
}

/// Reads the current object form and the single number that settings before the two-sided prices stored (a price
/// below which to notify).
impl<'de> Deserialize<'de> for PriceLevels {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Below(f64),
            Both {
                #[serde(default)]
                below: Option<f64>,
                #[serde(default)]
                above: Option<f64>,
            },
        }
        Ok(match Raw::deserialize(d)? {
            Raw::Below(v) => PriceLevels { below: Some(v), above: None },
            Raw::Both { below, above } => PriceLevels { below, above },
        })
    }
}

/// Which alert rules run. The automatic rules have no thresholds: they scale with each ticker's own volatility.
/// Fields of older versions (drawdown levels, drop sigma, RSI) are ignored when read.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Alarms {
    /// 10 / 20 / 30 % below the 52-week high (scaled for volatile tickers).
    pub down_from_high: bool,
    /// Back at the previous peak after a fall of at least 10 % (scaled).
    pub back_at_high: bool,
    /// A daily move beyond 3 standard deviations, either direction.
    pub unusual_day: bool,
    /// Optional: a 5-day or 21-day move beyond 3 standard deviations of moves of that length.
    pub big_move: bool,
    /// Optional: at the first close of a month, the close crossed its 10-month average since last month.
    pub trend_month: bool,
    /// Optional: the daily close crossed its 200-day average.
    pub avg200: bool,
    /// Optional: a note two days before the savings plan day while a ticker is down from or back at its high.
    pub savings_plan: bool,
    /// Day of the month the savings plan runs, 1 to 28.
    pub savings_day: u32,
    /// The user's own prices per instrument id.
    pub levels: HashMap<String, PriceLevels>,
}

impl Default for Alarms {
    fn default() -> Self {
        Alarms {
            down_from_high: true,
            back_at_high: true,
            unusual_day: true,
            big_move: false,
            trend_month: false,
            avg200: false,
            savings_plan: false,
            savings_day: 1,
            levels: HashMap::new(),
        }
    }
}

/// A ticker taken off the list: kept for Undo and "Recently removed", and its candles stay in the store for
/// `REMOVED_KEEP_DAYS` after `at`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Removed {
    pub inst: Instrument,
    /// Removal time, unix seconds.
    pub at: i64,
    /// Position in the list it had, so Undo puts it back there.
    pub pos: usize,
    /// Its own alert prices (a single number in older files: the lower price).
    pub level: Option<PriceLevels>,
}

/// Days a removed ticker stays in "Recently removed" and keeps its candles.
pub const REMOVED_KEEP_DAYS: i64 = 30;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Settings {
    pub instruments: Vec<Instrument>,
    /// Recently removed tickers, newest last, one entry per id.
    pub removed: Vec<Removed>,
    /// "auto", "1m", "5m", "15m" or "1h".
    pub refresh: String,
    /// The chart desk's candle size and range, and the widget's candle size: each window's own last choice, kept
    /// across restarts and never shared between the two. Only `set_view` changes them (a window's full save cannot).
    pub default_candle: String,
    pub desk_range: String,
    pub widget_candle: String,
    /// "candles", "line" or "area".
    pub chart_type: String,
    pub indicators: Vec<String>,
    pub alarms: Alarms,
    pub notify_desktop: bool,
    pub ntfy: bool,
    pub ntfy_url: String,
    /// "yahoo" or "twelvedata".
    pub provider: String,
    pub twelve_key: String,
    pub autostart: bool,
    pub widget_pinned: bool,
    pub widget_visible: bool,
    pub first_run: bool,
    /// "auto" (download in the background, install on restart or quit), "notify" or "off"; this machine only.
    pub updates: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            instruments: presets().into_iter().take(DEFAULT_COUNT).collect(),
            removed: Vec::new(),
            refresh: "auto".into(),
            default_candle: "1H".into(),
            desk_range: "1M".into(),
            widget_candle: "1H".into(),
            chart_type: "candles".into(),
            indicators: vec!["SMA 50".into(), "RSI".into(), "Volume".into()],
            alarms: Alarms::default(),
            notify_desktop: true,
            ntfy: false,
            ntfy_url: String::new(),
            provider: "yahoo".into(),
            twelve_key: String::new(),
            autostart: true,
            widget_pinned: false,
            widget_visible: true,
            first_run: true,
            updates: "auto".into(),
        }
    }
}

impl Settings {
    /// Take a ticker off the list and record it in `removed` with its position and price alert level.
    /// False when the id is not in the list.
    pub fn remove_ticker(&mut self, id: &str, at: i64) -> bool {
        let Some(pos) = self.instruments.iter().position(|i| i.id == id) else { return false };
        let inst = self.instruments.remove(pos);
        let level = self.alarms.levels.remove(id);
        self.removed.retain(|r| r.inst.id != id);
        self.removed.push(Removed { inst, at, pos, level });
        true
    }

    /// Put a removed ticker back at its old position (clamped to the list) with its price alert level.
    /// False when the id is not in `removed`.
    pub fn restore_ticker(&mut self, id: &str) -> bool {
        let Some(i) = self.removed.iter().position(|r| r.inst.id == id) else { return false };
        let r = self.removed.remove(i);
        if !self.instruments.iter().any(|x| x.id == id) {
            let pos = r.pos.min(self.instruments.len());
            self.instruments.insert(pos, r.inst);
        }
        if let Some(level) = r.level {
            self.alarms.levels.insert(id.to_string(), level);
        }
        true
    }

    /// The core owns the removal record, so a page's save never loses or rewrites it: a ticker the page dropped
    /// without `remove_ticker` is recorded as removed now, and an id that is back in the list leaves `removed`.
    pub fn keep_removed_from(&mut self, old: &Settings, at: i64) {
        let mut removed = old.removed.clone();
        for (pos, i) in old.instruments.iter().enumerate() {
            if !self.instruments.iter().any(|n| n.id == i.id) && !removed.iter().any(|r| r.inst.id == i.id) {
                let level = old.alarms.levels.get(&i.id).copied();
                self.alarms.levels.remove(&i.id);
                removed.push(Removed { inst: i.clone(), at, pos, level });
            }
        }
        removed.retain(|r| !self.instruments.iter().any(|i| i.id == r.inst.id));
        self.removed = removed;
    }

    /// Forget removals older than `REMOVED_KEEP_DAYS`; true when any was dropped.
    pub fn expire_removed(&mut self, now: i64) -> bool {
        let before = self.removed.len();
        self.removed.retain(|r| r.at > now - REMOVED_KEEP_DAYS * 86_400);
        self.removed.len() != before
    }
}

// ---------------------------------------------------------------- settings file for another machine or platform

/// Candle sizes and desk ranges the windows offer (ui/common.js CANDLES and RANGES).
pub const CANDLES: &[&str] = &["5m", "15m", "1H", "4H", "1D", "1W"];
pub const RANGES: &[&str] = &["1D", "1W", "1M", "3M", "1Y", "5Y"];

/// Marks a TickerTray settings file.
pub const FILE_FORMAT: &str = "tickertray-settings";
/// Version of the file layout; a newer file still loads every field this version knows.
pub const FILE_VERSION: u32 = 1;

/// What moves to another computer, phone or tablet: the tickers, the alerts with the user's own prices, the phone
/// link, the chart choices and the data source. What belongs to one machine stays out (start with the computer,
/// widget pinned or shown, first start, recently removed). The same file is read by every platform through this core;
/// a field missing in a file takes today's default, so older and newer files load.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Portable {
    pub format: String,
    pub version: u32,
    /// Unix seconds when the file was written.
    pub exported_at: i64,
    /// App version that wrote the file.
    pub app_version: String,
    pub instruments: Vec<Instrument>,
    pub alarms: Alarms,
    pub refresh: String,
    pub default_candle: String,
    pub desk_range: String,
    pub widget_candle: String,
    pub chart_type: String,
    pub indicators: Vec<String>,
    pub notify_desktop: bool,
    pub ntfy: bool,
    pub ntfy_url: String,
    pub provider: String,
    pub twelve_key: String,
}

impl Default for Portable {
    fn default() -> Self {
        Settings::default().to_portable(0, "")
    }
}

impl Settings {
    pub fn to_portable(&self, now: i64, app_version: &str) -> Portable {
        Portable {
            format: FILE_FORMAT.into(),
            version: FILE_VERSION,
            exported_at: now,
            app_version: app_version.into(),
            instruments: self.instruments.clone(),
            alarms: self.alarms.clone(),
            refresh: self.refresh.clone(),
            default_candle: self.default_candle.clone(),
            desk_range: self.desk_range.clone(),
            widget_candle: self.widget_candle.clone(),
            chart_type: self.chart_type.clone(),
            indicators: self.indicators.clone(),
            notify_desktop: self.notify_desktop,
            ntfy: self.ntfy,
            ntfy_url: self.ntfy_url.clone(),
            provider: self.provider.clone(),
            twelve_key: self.twelve_key.clone(),
        }
    }

    /// Take over a settings file: its fields replace these, the machine's own fields stay. Tickers that are not in
    /// the file go to "Recently removed" (with Undo), as if removed by hand.
    pub fn apply_portable(&mut self, p: Portable, now: i64) {
        let old = self.clone();
        self.instruments = p.instruments;
        self.alarms = p.alarms;
        self.refresh = p.refresh;
        self.default_candle = p.default_candle;
        self.desk_range = p.desk_range;
        self.widget_candle = p.widget_candle;
        self.chart_type = p.chart_type;
        self.indicators = p.indicators;
        self.notify_desktop = p.notify_desktop;
        self.ntfy = p.ntfy;
        self.ntfy_url = p.ntfy_url;
        self.provider = p.provider;
        self.twelve_key = p.twelve_key;
        self.keep_removed_from(&old, now);
    }
}

/// Read a settings file: a TickerTray settings file, or a plain settings.json copied from another machine. Tickers
/// without an id or symbol are dropped, a repeated id is kept once, and choices this version does not know fall back
/// to the defaults, so a damaged or hand-edited file never breaks the app.
pub fn parse_portable(text: &str) -> anyhow::Result<Portable> {
    let v: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| anyhow::anyhow!("not a settings file ({e})"))?;
    let mut p: Portable = match v.get("format").and_then(|f| f.as_str()) {
        Some(FILE_FORMAT) => serde_json::from_value(v)?,
        Some(other) => anyhow::bail!("not a TickerTray settings file (format \"{other}\")"),
        None if v.get("instruments").is_some() => serde_json::from_value::<Settings>(v)?.to_portable(0, ""),
        None => anyhow::bail!("not a TickerTray settings file"),
    };
    let mut seen = std::collections::HashSet::new();
    p.instruments.retain(|i| !i.id.trim().is_empty() && !i.yahoo.trim().is_empty() && seen.insert(i.id.clone()));
    let d = Settings::default();
    let pick = |v: &str, ok: &[&str], fallback: &str| if ok.contains(&v) { v.to_string() } else { fallback.to_string() };
    p.default_candle = pick(&p.default_candle, CANDLES, &d.default_candle);
    p.desk_range = pick(&p.desk_range, RANGES, &d.desk_range);
    p.widget_candle = pick(&p.widget_candle, CANDLES, &d.widget_candle);
    p.chart_type = pick(&p.chart_type, &["candles", "line", "area"], &d.chart_type);
    p.refresh = pick(&p.refresh, &["auto", "1m", "5m", "15m", "1h"], &d.refresh);
    p.provider = pick(&p.provider, &["yahoo", "twelvedata"], &d.provider);
    p.indicators.retain(|i| ["SMA 50", "SMA 200", "Bollinger", "RSI", "Volume"].contains(&i.as_str()));
    p.alarms.savings_day = p.alarms.savings_day.clamp(1, 28);
    p.alarms.levels.retain(|id, _| p.instruments.iter().any(|i| &i.id == id));
    Ok(p)
}

/// Copy of the current settings file next to it, named with the time to the second, before an import replaces it.
pub fn backup(config_dir: &Path, stamp: &str) -> anyhow::Result<Option<PathBuf>> {
    let src = path(config_dir);
    if !src.exists() {
        return Ok(None);
    }
    let dst = config_dir.join(format!("settings.json.{stamp}.bak"));
    std::fs::copy(&src, &dst)?;
    Ok(Some(dst))
}

pub fn path(config_dir: &Path) -> PathBuf {
    config_dir.join("settings.json")
}

pub fn load(config_dir: &Path) -> Settings {
    std::fs::read_to_string(path(config_dir)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

/// Atomic write: temporary file, then rename.
pub fn save(config_dir: &Path, s: &Settings) -> anyhow::Result<()> {
    std::fs::create_dir_all(config_dir)?;
    let tmp = config_dir.join("settings.json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(s)?)?;
    std::fs::rename(&tmp, path(config_dir))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(s: &Settings) -> Vec<&str> {
        s.instruments.iter().map(|i| i.id.as_str()).collect()
    }

    #[test]
    fn remove_and_restore_keep_position_and_level() {
        let mut s = Settings::default();
        let id = s.instruments[2].id.clone();
        let p = PriceLevels { below: Some(480.5), above: Some(600.0) };
        s.alarms.levels.insert(id.clone(), p);
        let before = ids(&s).iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert!(s.remove_ticker(&id, 1000));
        assert!(!ids(&s).contains(&id.as_str()));
        assert!(!s.alarms.levels.contains_key(&id));
        assert_eq!(s.removed.len(), 1);
        assert_eq!((s.removed[0].pos, s.removed[0].level), (2, Some(p)));
        assert!(s.restore_ticker(&id));
        assert_eq!(ids(&s), before.iter().map(String::as_str).collect::<Vec<_>>());
        assert_eq!(s.alarms.levels.get(&id), Some(&p));
        assert!(s.removed.is_empty());
        assert!(!s.restore_ticker(&id));
        assert!(!s.remove_ticker("nope", 0));
    }

    #[test]
    fn restore_clamps_position_and_removal_is_deduplicated() {
        let mut s = Settings::default();
        let last = s.instruments.last().unwrap().id.clone();
        s.remove_ticker(&last, 10);
        s.instruments.truncate(1);
        s.restore_ticker(&last);
        assert_eq!(ids(&s)[1], last);
        s.remove_ticker(&last, 20);
        s.instruments.push(s.removed[0].inst.clone());
        s.remove_ticker(&last, 30);
        assert_eq!(s.removed.len(), 1);
        assert_eq!(s.removed[0].at, 30);
    }

    #[test]
    fn page_saves_keep_the_removal_record() {
        let mut old = Settings::default();
        let gone = old.instruments[0].id.clone();
        let dropped = old.instruments[1].id.clone();
        old.remove_ticker(&gone, 100);
        // the page drops another ticker by saving the list and re-adds nothing
        let mut page = old.clone();
        page.removed.clear();
        page.instruments.retain(|i| i.id != dropped);
        page.keep_removed_from(&old, 200);
        assert_eq!(page.removed.iter().map(|r| r.inst.id.as_str()).collect::<Vec<_>>(), [gone.as_str(), dropped.as_str()]);
        // re-adding by save drops the id from removed
        let mut again = page.clone();
        again.instruments.push(page.removed[0].inst.clone());
        again.keep_removed_from(&page, 300);
        assert_eq!(again.removed.len(), 1);
        assert_eq!(again.removed[0].inst.id, dropped);
    }

    #[test]
    fn removals_expire_after_thirty_days() {
        let mut s = Settings::default();
        let (a, b) = (s.instruments[0].id.clone(), s.instruments[1].id.clone());
        let now = 100 * 86_400;
        s.remove_ticker(&a, now - 31 * 86_400);
        s.remove_ticker(&b, now - 29 * 86_400);
        assert!(s.expire_removed(now));
        assert_eq!(s.removed.len(), 1);
        assert_eq!(s.removed[0].inst.id, b);
        assert!(!s.expire_removed(now));
    }

    #[test]
    fn old_settings_files_load_without_removed() {
        let s: Settings = serde_json::from_str(r#"{"refresh":"5m"}"#).unwrap();
        assert!(s.removed.is_empty());
        assert_eq!(s.refresh, "5m");
        // a new user gets the three automatic rules, the optional ones stay off
        let a = &s.alarms;
        assert!(a.down_from_high && a.back_at_high && a.unusual_day);
        assert!(!a.big_move && !a.trend_month && !a.avg200 && !a.savings_plan);
    }

    #[test]
    fn a_settings_file_moves_everything_but_the_machine() {
        let mut a = Settings::default();
        a.instruments.truncate(3);
        a.alarms.avg200 = true;
        a.alarms.levels.insert(a.instruments[0].id.clone(), PriceLevels { below: Some(90.0), above: None });
        a.widget_candle = "15m".into();
        a.ntfy = true;
        a.ntfy_url = "ntfy.sh/tickertray_abc".into();
        a.autostart = false;
        let text = serde_json::to_string_pretty(&a.to_portable(1_000, "0.2.0")).unwrap();
        assert!(text.contains("\"format\": \"tickertray-settings\"") && !text.contains("autostart") && !text.contains("removed"));

        // another machine: its own list, autostart on, pinned widget
        let mut b = Settings::default();
        b.widget_pinned = true;
        let dropped = b.instruments[5].id.clone();
        b.apply_portable(parse_portable(&text).unwrap(), 2_000);
        assert_eq!(ids(&b), ids(&a));
        assert_eq!((b.widget_candle.as_str(), b.ntfy, b.ntfy_url.as_str()), ("15m", true, "ntfy.sh/tickertray_abc"));
        assert!(b.alarms.avg200);
        assert_eq!(b.alarms.levels, a.alarms.levels);
        // the machine's own fields stay, the tickers it lost can be undone
        assert!(b.autostart && b.widget_pinned);
        assert!(b.removed.iter().any(|r| r.inst.id == dropped && r.at == 2_000));
    }

    #[test]
    fn plain_settings_and_damaged_files() {
        // a settings.json copied from another machine loads as well
        let mut s = Settings::default();
        s.chart_type = "line".into();
        let p = parse_portable(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!((p.chart_type.as_str(), p.instruments.len()), ("line", DEFAULT_COUNT));
        // unknown choices fall back, broken tickers and repeats go, prices of missing tickers go
        let odd = r#"{"format": "tickertray-settings", "version": 7, "widget_candle": "2m", "chart_type": "pie", "desk_range": "2Y",
            "indicators": ["RSI", "MACD"], "alarms": {"savings_day": 40, "levels": {"GONE": 5, "A": {"above": 2}}},
            "instruments": [{"id": "A", "isin": null, "name": "a", "full": "a", "yahoo": "A.DE"},
                            {"id": "A", "isin": null, "name": "a2", "full": "a2", "yahoo": "A2.DE"},
                            {"id": "", "isin": null, "name": "x", "full": "x", "yahoo": "X"}],
            "future_field": true}"#;
        let p = parse_portable(odd).unwrap();
        assert_eq!(p.instruments.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["a"]);
        assert_eq!((p.widget_candle.as_str(), p.chart_type.as_str(), p.desk_range.as_str()), ("1H", "candles", "1M"));
        assert_eq!(p.indicators, ["RSI"]);
        assert_eq!(p.alarms.savings_day, 28);
        assert_eq!(p.alarms.levels.keys().collect::<Vec<_>>(), ["A"]);
        // fields a file leaves out take today's defaults
        let p = parse_portable(r#"{"format": "tickertray-settings", "version": 1, "instruments": []}"#).unwrap();
        assert!(p.instruments.is_empty() && p.notify_desktop && p.alarms.down_from_high);
        assert_eq!(p.refresh, "auto");
        // not a settings file
        assert!(parse_portable("hello").is_err());
        assert!(parse_portable(r#"{"format": "other"}"#).is_err());
        assert!(parse_portable(r#"{"a": 1}"#).is_err());
        // a byte order mark (Windows editors) is fine
        assert!(parse_portable("\u{feff}{\"instruments\": []}").is_ok());
    }

    #[test]
    fn old_alert_settings_migrate() {
        // settings.json as written before the two-sided prices: RSI, drop and drawdown fields, one price per ticker
        let old = r#"{
            "alarms": {"drawdown": false, "drawdown_levels": [10, 15, 20], "drop": true, "drop_sigma": 2.0,
                       "rsi": true, "rsi_level": 30.0, "sma200": true, "levels": {"IE00B4L5Y983": 95.5}},
            "removed": [{"inst": {"id": "BTC-EUR", "isin": null, "name": "Bitcoin", "full": "Bitcoin in EUR", "yahoo": "BTC-EUR"},
                         "at": 10, "pos": 5, "level": 40000.0}]
        }"#;
        let s: Settings = serde_json::from_str(old).unwrap();
        assert_eq!(s.alarms.levels["IE00B4L5Y983"], PriceLevels { below: Some(95.5), above: None });
        assert_eq!(s.removed[0].level, Some(PriceLevels { below: Some(40000.0), above: None }));
        // the old rule fields are dropped; the new rules take their defaults
        assert!(s.alarms.down_from_high && s.alarms.back_at_high && s.alarms.unusual_day && !s.alarms.avg200);
        // and the new form round-trips
        let again: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(again.alarms.levels, s.alarms.levels);
        let up: PriceLevels = serde_json::from_str(r#"{"above": 110}"#).unwrap();
        assert_eq!(up, PriceLevels { below: None, above: Some(110.0) });
    }
}
