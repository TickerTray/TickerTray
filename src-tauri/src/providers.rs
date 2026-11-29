//! Price providers behind one trait. v1: Yahoo chart and search endpoints (no key), Twelve Data (free key) as fallback.
//! A new provider is one struct implementing `Provider`, added in `chain()`.

use crate::series::{Bar, Market, Res};
use crate::settings::Instrument;
use serde::Serialize;
use serde_json::Value;
use std::future::Future;
use std::pin::Pin;

pub type BoxFut<'a, T> = Pin<Box<dyn Future<Output = anyhow::Result<T>> + Send + 'a>>;

pub trait Provider: Send + Sync {
    fn name(&self) -> &'static str;
    /// Bars of `res` with start time in [from, to], sorted, times normalized to bar starts.
    fn candles<'a>(&'a self, http: &'a reqwest::Client, inst: &'a Instrument, res: Res, from: i64, to: i64) -> BoxFut<'a, Vec<Bar>>;
}

#[derive(Serialize, Clone, Debug)]
pub struct Hit {
    pub symbol: String,
    pub name: String,
    pub short: String,
    pub exchange: String,
    pub kind: String,
}

const UA: &str = "Mozilla/5.0 (compatible; TickerTray/0.1)";

pub fn client() -> reqwest::Client {
    reqwest::Client::builder().user_agent(UA).timeout(std::time::Duration::from_secs(20)).build().expect("http client")
}

fn num(v: &Value) -> Option<f64> {
    v.as_f64().filter(|x| x.is_finite())
}

/// Sort, normalize to bar starts and merge duplicates (Yahoo's live bar can carry the current time).
fn tidy(res: Res, m: &Market, mut bars: Vec<Bar>) -> Vec<Bar> {
    for b in &mut bars {
        b.t = res.normalize(b.t, m);
    }
    bars.sort_by_key(|b| b.t);
    let mut out: Vec<Bar> = Vec::with_capacity(bars.len());
    for b in bars {
        match out.last_mut() {
            Some(l) if l.t == b.t => {
                l.h = l.h.max(b.h);
                l.l = l.l.min(b.l);
                l.c = b.c;
                l.v += b.v;
            }
            _ => out.push(b),
        }
    }
    out
}

pub struct Yahoo;

impl Provider for Yahoo {
    fn name(&self) -> &'static str {
        "yahoo"
    }
    fn candles<'a>(&'a self, http: &'a reqwest::Client, inst: &'a Instrument, res: Res, from: i64, to: i64) -> BoxFut<'a, Vec<Bar>> {
        Box::pin(async move {
            let interval = match res {
                Res::M15 => "15m",
                Res::H1 => "60m",
                Res::D1 => "1d",
            };
            let url = format!(
                "https://query1.finance.yahoo.com/v8/finance/chart/{}?interval={interval}&period1={}&period2={}&includePrePost=false",
                inst.yahoo,
                from.max(0),
                to
            );
            let resp = http.get(&url).send().await?;
            let status = resp.status();
            let body: Value = resp.json().await?;
            if !status.is_success() {
                let msg = body["chart"]["error"]["description"].as_str().unwrap_or("").to_string();
                anyhow::bail!("yahoo {status}: {msg}");
            }
            let r = &body["chart"]["result"][0];
            let ts = r["timestamp"].as_array().cloned().unwrap_or_default();
            let q = &r["indicators"]["quote"][0];
            let col = |k: &str| q[k].as_array().cloned().unwrap_or_default();
            let (o, h, l, c, v) = (col("open"), col("high"), col("low"), col("close"), col("volume"));
            let mut bars = Vec::with_capacity(ts.len());
            for (i, t) in ts.iter().enumerate() {
                let (Some(t), Some(o), Some(h), Some(l), Some(c)) = (t.as_i64(), o.get(i).and_then(num), h.get(i).and_then(num), l.get(i).and_then(num), c.get(i).and_then(num)) else {
                    continue;
                };
                bars.push(Bar { t, o, h, l, c, v: v.get(i).and_then(num).unwrap_or(0.0) });
            }
            Ok(tidy(res, &inst.market(), bars))
        })
    }
}

/// Currency and trading hours of a symbol, from Yahoo's chart metadata (`currency`, `exchangeTimezoneName`,
/// `instrumentType`, and the regular sessions of the last five days in `tradingPeriods`). The longest of those
/// sessions counts, so a shortened day (the Friday after Thanksgiving closes at 13:00) never cuts the hours.
/// Sessions of 20 hours or more (forex, futures) count as round the clock on weekdays; crypto trades every day.
pub async fn market(http: &reqwest::Client, symbol: &str) -> anyhow::Result<(String, Market)> {
    let url = format!("https://query1.finance.yahoo.com/v8/finance/chart/{symbol}?interval=1h&range=5d");
    let resp = http.get(&url).send().await?;
    let status = resp.status();
    let body: Value = resp.json().await?;
    if !status.is_success() {
        anyhow::bail!("yahoo {status}: {}", body["chart"]["error"]["description"].as_str().unwrap_or(""));
    }
    let m = &body["chart"]["result"][0]["meta"];
    let currency = m["currency"].as_str().unwrap_or("").to_string();
    let tz = m["exchangeTimezoneName"].as_str().unwrap_or("UTC").to_string();
    let span = |r: &Value| (r["start"].as_i64().unwrap_or(0), r["end"].as_i64().unwrap_or(0), r["gmtoffset"].as_i64().unwrap_or(0));
    let longest = m["tradingPeriods"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|day| day.as_array().cloned().unwrap_or_default())
        .map(|r| span(&r))
        .max_by_key(|(s, e, _)| e - s);
    let (start, end, off) = longest.unwrap_or_else(|| span(&m["currentTradingPeriod"]["regular"]));
    let market = match m["instrumentType"].as_str() {
        Some("CRYPTOCURRENCY") => Market::round_the_clock(&tz, true),
        _ if end - start >= 20 * 3600 || end <= start => Market::round_the_clock(&tz, false),
        _ => {
            let minute = |t: i64| ((t + off).rem_euclid(86_400) / 60) as u16;
            Market { tz, open: minute(start), close: minute(end).max(minute(start) + 1), weekends: false }
        }
    };
    Ok((currency, market))
}

pub async fn search(http: &reqwest::Client, q: &str) -> anyhow::Result<Vec<Hit>> {
    let resp = http.get("https://query1.finance.yahoo.com/v1/finance/search").query(&[("q", q), ("quotesCount", "15"), ("newsCount", "0")]).send().await?;
    let body: Value = resp.json().await?;
    let mut hits: Vec<Hit> = body["quotes"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        // every kind of symbol Yahoo knows (stocks, ETFs, funds, indices, crypto, currencies, futures); news and
        // other non-quote entries carry no quoteType
        .filter(|x| x["quoteType"].as_str().is_some_and(|k| !k.is_empty()))
        .map(|x| Hit {
            symbol: x["symbol"].as_str().unwrap_or_default().to_string(),
            name: x["longname"].as_str().or(x["shortname"].as_str()).unwrap_or_default().to_string(),
            short: x["shortname"].as_str().unwrap_or_default().to_string(),
            exchange: x["exchDisp"].as_str().unwrap_or_default().to_string(),
            kind: x["quoteType"].as_str().unwrap_or_default().to_string(),
        })
        .filter(|h| !h.symbol.is_empty())
        .collect();
    // Xetra first, then the rest as Yahoo ranks them
    hits.sort_by_key(|h| !h.symbol.ends_with(".DE"));
    Ok(hits)
}

pub struct TwelveData {
    pub key: String,
}

impl Provider for TwelveData {
    fn name(&self) -> &'static str {
        "twelvedata"
    }
    fn candles<'a>(&'a self, http: &'a reqwest::Client, inst: &'a Instrument, res: Res, from: i64, to: i64) -> BoxFut<'a, Vec<Bar>> {
        Box::pin(async move {
            let interval = match res {
                Res::M15 => "15min",
                Res::H1 => "1h",
                Res::D1 => "1day",
            };
            let fmt = |t: i64| chrono::DateTime::from_timestamp(t.max(0), 0).map(|d| d.format("%Y-%m-%d %H:%M:%S").to_string()).unwrap_or_default();
            // Xetra listings need the exchange; other symbols (US stocks, crypto pairs) are looked up as they are
            let (symbol, exchange) = if inst.yahoo.ends_with(".DE") { (inst.ticker(), "XETR") } else { (inst.yahoo.as_str(), "") };
            let resp = http
                .get("https://api.twelvedata.com/time_series")
                .query(&[("symbol", symbol), ("exchange", exchange)][..if exchange.is_empty() { 1 } else { 2 }])
                .query(&[
                    ("interval", interval),
                    ("start_date", &fmt(from)),
                    ("end_date", &fmt(to)),
                    ("timezone", "UTC"),
                    ("order", "ASC"),
                    ("outputsize", "5000"),
                    ("apikey", &self.key),
                ])
                .send()
                .await?;
            let body: Value = resp.json().await?;
            if body["status"].as_str() == Some("error") {
                anyhow::bail!("twelvedata: {}", body["message"].as_str().unwrap_or("error"));
            }
            let parse = |s: &Value| s.as_str().and_then(|x| x.parse::<f64>().ok());
            let mut bars = Vec::new();
            for x in body["values"].as_array().cloned().unwrap_or_default() {
                let dt = x["datetime"].as_str().unwrap_or_default();
                let t = chrono::NaiveDateTime::parse_from_str(dt, "%Y-%m-%d %H:%M:%S")
                    .or_else(|_| chrono::NaiveDate::parse_from_str(dt, "%Y-%m-%d").map(|d| d.and_hms_opt(12, 0, 0).unwrap_or_default()))
                    .map(|d| d.and_utc().timestamp());
                let (Ok(t), Some(o), Some(h), Some(l), Some(c)) = (t, parse(&x["open"]), parse(&x["high"]), parse(&x["low"]), parse(&x["close"])) else {
                    continue;
                };
                bars.push(Bar { t, o, h, l, c, v: parse(&x["volume"]).unwrap_or(0.0) });
            }
            Ok(tidy(res, &inst.market(), bars))
        })
    }
}

/// Providers in the order they are tried.
pub fn chain(primary: &str, twelve_key: &str) -> Vec<Box<dyn Provider>> {
    let mut out: Vec<Box<dyn Provider>> = Vec::new();
    let twelve = (!twelve_key.trim().is_empty()).then(|| TwelveData { key: twelve_key.trim().to_string() });
    if primary == "twelvedata" {
        if let Some(t) = twelve {
            out.push(Box::new(t));
        }
        out.push(Box::new(Yahoo));
    } else {
        out.push(Box::new(Yahoo));
        if let Some(t) = twelve {
            out.push(Box::new(t));
        }
    }
    out
}
