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

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Alarms {
    pub drawdown: bool,
    pub drawdown_levels: Vec<f64>,
    pub drop: bool,
    pub drop_sigma: f64,
    pub rsi: bool,
    pub rsi_level: f64,
    pub sma200: bool,
    /// Price level per instrument id: alarm when the price falls to or below it.
    pub levels: HashMap<String, f64>,
}

impl Default for Alarms {
    fn default() -> Self {
        Alarms { drawdown: true, drawdown_levels: vec![10.0, 15.0, 20.0], drop: true, drop_sigma: 2.0, rsi: true, rsi_level: 30.0, sma200: false, levels: HashMap::new() }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Settings {
    pub instruments: Vec<Instrument>,
    /// "auto", "1m", "5m", "15m" or "1h".
    pub refresh: String,
    pub default_candle: String,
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
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            instruments: presets().into_iter().take(DEFAULT_COUNT).collect(),
            refresh: "auto".into(),
            default_candle: "1H".into(),
            widget_candle: "1H".into(),
            chart_type: "candles".into(),
            indicators: vec!["SMA 50".into(), "RSI".into(), "Volume".into()],
            alarms: Alarms::default(),
            notify_desktop: true,
            ntfy: false,
            ntfy_url: String::new(),
            provider: "yahoo".into(),
            twelve_key: String::new(),
            autostart: false,
            widget_pinned: false,
            widget_visible: true,
            first_run: true,
        }
    }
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
