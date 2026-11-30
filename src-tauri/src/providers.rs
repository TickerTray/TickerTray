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

/// One search result row. Field names are the UI contract (no camelCase renaming).
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Hit {
    /// Yahoo symbol to store, for example "EUNL.DE", "AAPL", "BTC-EUR".
    pub symbol: String,
    pub name: String,
    /// Cleaned display name, for example "MSCI World".
    pub short: String,
    /// Venue for display, for example "Xetra", "NASDAQ".
    pub exchange: String,
    /// "ETF", "EQUITY", "INDEX", "CRYPTOCURRENCY", "CURRENCY", "FUTURE", "MUTUALFUND", ...
    pub kind: String,
    /// ISO code when known, else empty.
    pub currency: String,
    pub isin: Option<String>,
    /// "alias", "yahoo" or "openfigi".
    pub source: String,
}

const UA: &str = "Mozilla/5.0 (compatible; TickerTray/0.1)";

pub fn client() -> reqwest::Client {
    reqwest::Client::builder().user_agent(UA).timeout(std::time::Duration::from_secs(20)).build().expect("http client")
}

fn num(v: &Value) -> Option<f64> {
    v.as_f64().filter(|x| x.is_finite())
}

/// Sort, normalize to bar starts and merge duplicates (Yahoo's live bar can carry the current time). Yahoo's price-only
/// placeholder after the close (Xetra's 17:30 auction: one price, no volume) is dropped: no real bar ever replaces it.
fn tidy(res: Res, m: &Market, mut bars: Vec<Bar>) -> Vec<Bar> {
    if res != Res::D1 {
        bars.retain(|b| m.open_at(b.t) || !(b.v == 0.0 && b.o == b.h && b.h == b.l && b.l == b.c));
    }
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
                Res::M5 => "5m",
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

// ---------------------------------------------------------------- search: input classification

/// What the user typed or pasted into the add field.
#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    Empty,
    /// 12 characters with a valid check digit.
    Isin(String),
    /// German securities number: 6 letters or digits, at least one digit, no I or O.
    Wkn(String),
    /// An exact Yahoo symbol read from a link.
    Symbol(String),
    /// A link with nothing readable in it.
    BadLink,
    /// Names, words or a ticker.
    Text(String),
    /// Several lines or comma separated values, each classified on its own.
    List(Vec<Input>),
}

/// ISIN check digit: letters become numbers (A = 10 ... Z = 35), then the Luhn sum over all digits.
pub fn isin_valid(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 12 || !b[..2].iter().all(u8::is_ascii_uppercase) || !b[2..11].iter().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) || !b[11].is_ascii_digit() {
        return false;
    }
    let mut digits = Vec::with_capacity(22);
    for &c in &b[..11] {
        if c.is_ascii_digit() {
            digits.push(c - b'0');
        } else {
            let v = c - b'A' + 10;
            digits.extend([v / 10, v % 10]);
        }
    }
    // the check digit sits to the right, so the rightmost payload digit is doubled
    let sum: u32 = digits
        .iter()
        .rev()
        .enumerate()
        .map(|(i, &d)| {
            let d = d as u32;
            if i % 2 == 0 {
                let x = d * 2;
                x / 10 + x % 10
            } else {
                d
            }
        })
        .sum();
    (10 - sum % 10) % 10 == (b[11] - b'0') as u32
}

pub fn is_wkn(s: &str) -> bool {
    s.len() == 6 && s.bytes().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) && s.bytes().any(|c| c.is_ascii_digit()) && !s.contains(['I', 'O'])
}

const LINK_HOSTS: &[&str] = &[
    "justetf.", "finance.yahoo.", "tradingview.", "onvista.", "finanzen.net", "finanzen.ch", "boerse-frankfurt.", "boerse.de", "ariva.", "comdirect.",
    "consorsbank.", "traderepublic.", "extraetf.", "morningstar.", "ishares.com", "xtrackers.", "vanguard", "scalable.capital", "boerse-stuttgart.",
    "marketscreener.", "investing.com",
];

fn is_link(s: &str) -> bool {
    let l = s.to_lowercase();
    l.contains("://") || l.starts_with("www.") || LINK_HOSTS.iter().any(|h| l.contains(h))
}

/// Minimal percent decoding for symbols in links ("%5EGDAXI", "XETR%3AEUNL").
fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Some(v) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The path segment after `marker`, up to the next '/', '?', '#' or '&'.
fn segment_after<'a>(s: &'a str, marker: &str) -> Option<&'a str> {
    let i = s.to_lowercase().find(marker)? + marker.len();
    let rest = &s[i..];
    let end = rest.find(['/', '?', '#', '&']).unwrap_or(rest.len());
    Some(&rest[..end]).filter(|x| !x.is_empty())
}

/// Yahoo suffix of a TradingView exchange prefix; None for exchanges without a clear Yahoo venue.
fn tradingview_suffix(exch: &str) -> Option<&'static str> {
    Some(match exch {
        "XETR" => ".DE",
        "FWB" => ".F",
        "LSE" | "LSIN" => ".L",
        "SIX" => ".SW",
        "MIL" => ".MI",
        "BME" => ".MC",
        "TSX" => ".TO",
        "ASX" => ".AX",
        "TSE" => ".T",
        "HKEX" => ".HK",
        "NASDAQ" | "NYSE" | "AMEX" | "NYSEARCA" | "ARCA" | "BATS" | "CBOE" | "OTC" => "",
        _ => return None,
    })
}

fn classify_link(url: &str) -> Input {
    let up = url.to_uppercase();
    // any valid ISIN in the link (justETF ?isin=, onvista and finanzen.net paths, most broker pages)
    if let Some(isin) = up.split(|c: char| !c.is_ascii_alphanumeric()).find(|t| isin_valid(t)) {
        return Input::Isin(isin.to_string());
    }
    if let Some(sym) = segment_after(url, "/quote/") {
        return Input::Symbol(pct_decode(sym).to_uppercase());
    }
    let tv = segment_after(url, "/symbols/").map(|s| pct_decode(s).replacen('-', ":", 1)).or_else(|| segment_after(url, "symbol=").map(pct_decode));
    if let Some(tv) = tv {
        let tv = tv.to_uppercase();
        return match tv.split_once(':') {
            Some((exch, sym)) => match tradingview_suffix(exch) {
                Some(suffix) => Input::Symbol(format!("{sym}{suffix}")),
                None => Input::Text(sym.to_string()),
            },
            None => Input::Text(tv),
        };
    }
    Input::BadLink
}

fn classify_one(t: &str) -> Input {
    let t = t.trim();
    if t.is_empty() {
        return Input::Empty;
    }
    if is_link(t) {
        return classify_link(t);
    }
    let compact: String = t.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_uppercase();
    if isin_valid(&compact) {
        return Input::Isin(compact);
    }
    if is_wkn(&compact) && !t.contains(char::is_whitespace) {
        return Input::Wkn(compact);
    }
    Input::Text(t.to_string())
}

/// Classify the add field's text. Lines, commas, semicolons and tabs separate a pasted list.
/// Every valid ISIN in a text (check digit verified), each once, in the order they appear. An ISIN is a run of exactly
/// 12 letters and digits between other characters, so "ISIN: IE00B4L5Y983;" and "(IE00B4L5Y983)" count.
pub fn find_isins(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for run in text.split(|c: char| !c.is_ascii_alphanumeric()) {
        if run.len() != 12 {
            continue;
        }
        let up = run.to_ascii_uppercase();
        if isin_valid(&up) && !out.contains(&up) {
            out.push(up);
        }
    }
    out
}

/// The ISINs of a pasted document (a broker export, a copied depot page or statement), or nothing for a short list the
/// user typed. A paste counts as a document when an ISIN sits inside a longer piece ("iShares Core MSCI World
/// IE00B4L5Y983 12 Stk") or when most pieces are something else (dates, amounts, names in a CSV). Then only the ISINs
/// are kept: they identify every holding exactly, and the rest would become searches for dates and amounts.
pub fn isins_in_document(text: &str) -> Vec<String> {
    let isins = find_isins(text);
    if isins.is_empty() {
        return isins;
    }
    let pieces: Vec<&str> = text.split(['\n', '\r', ',', ';', '\t']).map(str::trim).filter(|t| !t.is_empty()).collect();
    let embedded = pieces.iter().any(|p| {
        let compact: String = p.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_uppercase();
        !isin_valid(&compact) && !find_isins(p).is_empty()
    });
    if embedded || pieces.len() > 2 * isins.len() + 2 { isins } else { Vec::new() }
}

pub fn classify(raw: &str) -> Input {
    let tokens: Vec<&str> = raw.split(['\n', '\r', ',', ';', '\t']).map(str::trim).filter(|t| !t.is_empty()).collect();
    match tokens.len() {
        0 => Input::Empty,
        1 => classify_one(tokens[0]),
        _ => Input::List(tokens.into_iter().map(classify_one).collect()),
    }
}

// ---------------------------------------------------------------- search: names, venues, currencies

/// Short display name from a provider's long name: fund house prefixes and boilerplate ("UCITS ETF", "USD (Acc)"),
/// company suffixes ("Inc.", "AG") and a crypto pair's quote currency dropped, then cut at 22 characters at a word end.
pub fn short_name(long: &str, kind: &str) -> String {
    let mut s = long.trim().to_string();
    let starts = |s: &str, p: &str| s.len() >= p.len() && s.is_char_boundary(p.len()) && s[..p.len()].eq_ignore_ascii_case(p);
    let cut_at = |s: &mut String, marker: &str| {
        if let Some(i) = s.to_lowercase().find(&marker.to_lowercase()) {
            if s.is_char_boundary(i) {
                s.truncate(i);
            }
        }
    };
    match kind {
        "ETF" | "MUTUALFUND" => {
            if let Some((_, after)) = s.split_once(" - ") {
                s = after.to_string();
            }
            for marker in [" UCITS", " ETF", " Index Fund", " Fund"] {
                cut_at(&mut s, marker);
            }
            for p in ["iShares Core ", "iShares ", "Xtrackers ", "Vanguard ", "Amundi ", "Lyxor ", "SPDR ", "Invesco ", "WisdomTree ", "VanEck ", "UBS ", "HSBC ", "Franklin "] {
                if starts(&s, p) && s.len() > p.len() {
                    s = s[p.len()..].to_string();
                    break;
                }
            }
        }
        "CRYPTOCURRENCY" => {
            if let Some((name, quote)) = s.rsplit_once(' ') {
                if quote.len() == 3 && quote.bytes().all(|c| c.is_ascii_uppercase()) {
                    s = name.to_string();
                }
            }
        }
        "EQUITY" => {
            cut_at(&mut s, " Aktiengesellschaft");
            loop {
                let t = s.trim_end_matches([' ', ',']);
                let next = ["Inc.", "Inc", "Corporation", "Corp.", "Corp", "AG", "SE", "plc", "PLC", "N.V.", "NV", "S.A.", "SA", "Ltd.", "Ltd", "Limited", "Group"]
                    .iter()
                    .find_map(|x| t.strip_suffix(x).filter(|r| r.ends_with([' ', ','])));
                match next {
                    Some(r) => s = r.to_string(),
                    None => {
                        s = t.to_string();
                        break;
                    }
                }
            }
        }
        _ => {}
    }
    let s = s.trim().trim_end_matches([' ', ',', '-']).to_string();
    let s = if s.is_empty() { long.trim().to_string() } else { s };
    cut_words(&s, 22)
}

fn cut_words(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out = String::new();
    for w in s.split_whitespace() {
        let len = out.chars().count() + usize::from(!out.is_empty()) + w.chars().count();
        if len > max {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(w);
    }
    if out.is_empty() {
        s.chars().take(max).collect()
    } else {
        out
    }
}

/// Venue order for one fund's listings: Xetra, other German venues, other EUR venues, Swiss, London, US, the rest.
fn venue_rank(symbol: &str) -> u8 {
    match symbol.rsplit_once('.').map(|(_, s)| s) {
        Some("DE") => 0,
        Some("F" | "MU" | "SG" | "HM" | "DU" | "BE" | "HA") => 1,
        Some("AS" | "PA" | "MI" | "MC" | "BR" | "VI" | "LS" | "HE" | "IR") => 2,
        Some("SW") => 3,
        Some("L") => 4,
        None => 5,
        Some(_) => 6,
    }
}

fn kind_rank(kind: &str) -> u8 {
    match kind {
        "ETF" => 0,
        "EQUITY" => 1,
        "MUTUALFUND" => 2,
        "INDEX" => 3,
        "CRYPTOCURRENCY" => 4,
        "CURRENCY" => 5,
        "FUTURE" => 6,
        _ => 7,
    }
}

/// Exchange codes of US venues in Yahoo search results; they quote in USD.
const US_EXCHANGES: &[&str] = &["NMS", "NGM", "NCM", "NYQ", "NYS", "ASE", "PCX", "BTS", "PNK", "OQB", "OQX", "OBB"];

/// Currency of a Yahoo search hit where the venue settles it (Yahoo search itself returns none): every venue with a
/// EUR suffix, the US venues, a few single-currency venues, and the quote currency of crypto and forex pairs.
/// London and Swiss listings trade in several currencies, so they stay empty until chart metadata tells.
fn infer_currency(symbol: &str, exch: &str, kind: &str) -> String {
    let c = match kind {
        "CRYPTOCURRENCY" => symbol.rsplit_once('-').map(|(_, q)| q).filter(|q| q.len() == 3).unwrap_or(""),
        "CURRENCY" => symbol.strip_suffix("=X").filter(|p| p.len() == 6).map(|p| &p[3..]).unwrap_or(""),
        "INDEX" | "FUTURE" => "",
        _ => match symbol.rsplit_once('.').map(|(_, s)| s) {
            Some("DE" | "F" | "MU" | "SG" | "HM" | "DU" | "BE" | "HA" | "AS" | "PA" | "MI" | "MC" | "BR" | "VI" | "LS" | "HE" | "IR") => "EUR",
            Some("TO" | "V") => "CAD",
            Some("T") => "JPY",
            Some("HK") => "HKD",
            Some("AX") => "AUD",
            None if US_EXCHANGES.contains(&exch) => "USD",
            _ => "",
        },
    };
    c.to_string()
}

/// "XETRA" reads as "Xetra"; other venue names stay as the provider writes them.
fn venue_name(s: &str) -> String {
    if s.eq_ignore_ascii_case("xetra") {
        "Xetra".into()
    } else {
        s.to_string()
    }
}

// ---------------------------------------------------------------- search: sources

/// Yahoo symbol search. Every kind of symbol Yahoo knows (stocks, ETFs, funds, indices, crypto, currencies, futures).
pub async fn yahoo_search(http: &reqwest::Client, q: &str) -> anyhow::Result<Vec<Hit>> {
    let resp = http.get("https://query1.finance.yahoo.com/v1/finance/search").query(&[("q", q), ("quotesCount", "15"), ("newsCount", "0")]).send().await?;
    let status = resp.status();
    if !status.is_success() {
        anyhow::bail!("yahoo search {status}");
    }
    let body: Value = resp.json().await?;
    let hits = body["quotes"]
        .as_array()
        .into_iter()
        .flatten()
        // news and other non-quote entries carry no quoteType
        .filter(|x| x["quoteType"].as_str().is_some_and(|k| !k.is_empty()))
        .filter_map(|x| {
            let symbol = x["symbol"].as_str().filter(|s| !s.is_empty())?.to_string();
            let kind = x["quoteType"].as_str().unwrap_or_default().to_string();
            let name = x["longname"].as_str().or(x["shortname"].as_str()).unwrap_or(&symbol).trim().to_string();
            Some(Hit {
                short: short_name(&name, &kind),
                currency: infer_currency(&symbol, x["exchange"].as_str().unwrap_or(""), &kind),
                exchange: venue_name(x["exchDisp"].as_str().unwrap_or_default()),
                symbol,
                name,
                kind,
                isin: None,
                source: "yahoo".into(),
            })
        })
        .collect();
    Ok(hits)
}

/// Name, kind, venue and currency of one symbol from Yahoo's chart metadata; fails for a symbol without price data.
pub async fn quote_meta(http: &reqwest::Client, symbol: &str) -> anyhow::Result<Hit> {
    let url = format!("https://query1.finance.yahoo.com/v8/finance/chart/{symbol}?interval=1d&range=1d");
    let resp = http.get(&url).send().await?;
    let status = resp.status();
    let body: Value = resp.json().await?;
    if !status.is_success() {
        anyhow::bail!("yahoo {status}: {}", body["chart"]["error"]["description"].as_str().unwrap_or(""));
    }
    let m = &body["chart"]["result"][0]["meta"];
    let symbol = m["symbol"].as_str().unwrap_or(symbol).to_string();
    let kind = m["instrumentType"].as_str().unwrap_or("").to_string();
    let name = m["longName"].as_str().or(m["shortName"].as_str()).unwrap_or(&symbol).trim().to_string();
    Ok(Hit {
        short: short_name(&name, &kind),
        exchange: venue_name(m["fullExchangeName"].as_str().unwrap_or("")),
        currency: m["currency"].as_str().unwrap_or("").to_string(),
        symbol,
        name,
        kind,
        isin: None,
        source: "yahoo".into(),
    })
}

/// One listing from OpenFIGI's mapping answer.
#[derive(Debug, Clone, PartialEq)]
pub struct Figi {
    pub ticker: String,
    pub exch: String,
    pub security_type: String,
    pub name: String,
}

/// OpenFIGI mapping (no key: 25 requests per minute, 10 jobs per request). `jobs` are (idType, idValue) pairs such as
/// ("ID_ISIN", "IE00B4L5Y983") or ("ID_WERTPAPIER", "A0RPWH"). Returns the listings per job, in job order; a job
/// OpenFIGI does not know gives an empty list.
pub async fn openfigi(http: &reqwest::Client, jobs: &[(&str, &str)]) -> anyhow::Result<Vec<Vec<Figi>>> {
    let mut out = Vec::with_capacity(jobs.len());
    for chunk in jobs.chunks(10) {
        let body: Vec<Value> = chunk.iter().map(|(t, v)| serde_json::json!({ "idType": t, "idValue": v })).collect();
        let resp = http.post("https://api.openfigi.com/v3/mapping").json(&body).send().await?;
        let status = resp.status();
        if !status.is_success() {
            anyhow::bail!("openfigi {status}");
        }
        let answer: Vec<Value> = resp.json().await?;
        for i in 0..chunk.len() {
            let rows = answer.get(i).and_then(|a| a["data"].as_array()).into_iter().flatten();
            out.push(
                rows.map(|r| Figi {
                    ticker: r["ticker"].as_str().unwrap_or("").to_string(),
                    exch: r["exchCode"].as_str().unwrap_or("").to_string(),
                    security_type: r["securityType"].as_str().unwrap_or("").to_string(),
                    name: r["name"].as_str().unwrap_or("").to_string(),
                })
                .filter(|f| !f.ticker.is_empty())
                .collect(),
            );
        }
    }
    Ok(out)
}

/// The best listing as a Yahoo symbol: the German composite (GR) as Xetra `.DE` first, then other venues Yahoo
/// knows by suffix, US last.
fn figi_pick(rows: &[Figi]) -> Option<Hit> {
    const VENUES: &[(&str, &str, &str)] = &[
        ("GR", ".DE", "Xetra"),
        ("GY", ".DE", "Xetra"),
        ("GF", ".F", "Frankfurt"),
        ("NA", ".AS", "Amsterdam"),
        ("FP", ".PA", "Paris"),
        ("IM", ".MI", "Milan"),
        ("SW", ".SW", "Swiss"),
        ("LN", ".L", "London"),
        ("US", "", "US"),
    ];
    VENUES.iter().find_map(|&(code, suffix, venue)| {
        let f = rows.iter().find(|f| f.exch == code && !f.ticker.contains(' '))?;
        let kind = match f.security_type.as_str() {
            "ETP" => "ETF",
            "Open-End Fund" | "Mutual Fund" => "MUTUALFUND",
            "Index" => "INDEX",
            _ => "EQUITY",
        };
        Some(Hit {
            symbol: format!("{}{suffix}", f.ticker.replace('/', "-")),
            short: short_name(&f.name, kind),
            name: f.name.clone(),
            exchange: venue.into(),
            kind: kind.into(),
            currency: if suffix == ".DE" { "EUR".into() } else { String::new() },
            isin: None,
            source: "openfigi".into(),
        })
    })
}

// ---------------------------------------------------------------- search: ranking

/// Most rows a search returns.
pub const MAX_HITS: usize = 8;

struct Cand {
    hit: Hit,
    order: usize,
    /// Long names of every source that reported this symbol, so an alias joins Yahoo's other listings of its fund.
    names: Vec<String>,
}

fn group_keys(c: &Cand) -> Vec<String> {
    let mut keys = Vec::new();
    if let Some(i) = &c.hit.isin {
        keys.push(format!("i:{i}"));
    }
    // same base symbol on several suffixed venues (EUNL.DE, EUNL.F); bare US symbols are not grouped by base
    // because "AIR" (AAR Corp) and "AIR.DE" (Airbus) are different companies
    if let Some((base, _)) = c.hit.symbol.split_once('.') {
        keys.push(format!("b:{base}|{}", c.hit.kind));
    }
    for n in &c.names {
        let n: String = n.to_lowercase().chars().filter(char::is_ascii_alphanumeric).collect();
        if n.len() >= 4 {
            keys.push(format!("n:{n}|{}", c.hit.kind));
        }
    }
    keys
}

fn is_upper_only(s: &str) -> bool {
    s.chars().any(|c| c.is_alphabetic()) && !s.chars().any(char::is_lowercase)
}

/// Merge the sources' hits into ranked rows: one row per instrument (listings of the same fund or company collapse
/// to the best venue; a curated alias entry keeps its own venue), exact matches of the typed ticker, ISIN or symbol
/// first, then alias hits, then ETFs before stocks before indices, then the sources' own order. At most `MAX_HITS`.
pub fn rank(query: &str, hits: Vec<Hit>) -> Vec<Hit> {
    let raw = query.trim();
    let q = raw.to_uppercase();
    let ticker_like = raw.contains('.') || raw.chars().any(|c| c.is_ascii_digit()) || (raw.len() >= 2 && raw.chars().all(|c| !c.is_lowercase()));
    // one candidate per symbol; a later source fills what an earlier one lacked
    let mut cands: Vec<Cand> = Vec::new();
    for (order, h) in hits.into_iter().enumerate() {
        match cands.iter_mut().find(|c| c.hit.symbol.eq_ignore_ascii_case(&h.symbol)) {
            Some(c) => {
                if c.hit.currency.is_empty() {
                    c.hit.currency = h.currency.clone();
                }
                if c.hit.isin.is_none() {
                    c.hit.isin = h.isin.clone();
                }
                if c.hit.kind.is_empty() {
                    c.hit.kind = h.kind.clone();
                }
                if is_upper_only(&c.hit.name) && !is_upper_only(&h.name) && !h.name.is_empty() {
                    c.hit.short = h.short.clone();
                    c.hit.name = h.name.clone();
                }
                c.names.push(h.name);
            }
            None => cands.push(Cand { names: vec![h.name.clone()], hit: h, order }),
        }
    }
    // group candidates that share an ISIN, a suffixed base symbol or a long name (union by repeated merging)
    let keys: Vec<Vec<String>> = cands.iter().map(group_keys).collect();
    let mut group: Vec<usize> = (0..cands.len()).collect();
    loop {
        let mut changed = false;
        for a in 0..cands.len() {
            for b in a + 1..cands.len() {
                if group[a] != group[b] && keys[a].iter().any(|k| keys[b].contains(k)) {
                    let (from, to) = (group[a].max(group[b]), group[a].min(group[b]));
                    group.iter_mut().filter(|g| **g == from).for_each(|g| *g = to);
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    let exact = |h: &Hit| {
        h.symbol.eq_ignore_ascii_case(&q) || h.isin.as_deref().is_some_and(|i| i.eq_ignore_ascii_case(&q)) || h.symbol.split('.').next().is_some_and(|b| b.eq_ignore_ascii_case(&q))
    };
    let full_symbol = |h: &Hit| h.symbol.eq_ignore_ascii_case(&q);
    // rows: sort key (0 typed full symbol, 1 other exact match, 2 the rest; then alias first, kind, source order)
    let mut rows: Vec<((u8, bool, u8, usize), Hit)> = Vec::new();
    let mut seen: Vec<usize> = Vec::new();
    for &g in &group {
        if seen.contains(&g) {
            continue;
        }
        seen.push(g);
        let members: Vec<&Cand> = cands.iter().zip(&group).filter(|(_, &x)| x == g).map(|(c, _)| c).collect();
        let rep = members
            .iter()
            .filter(|c| c.hit.source == "alias")
            .min_by_key(|c| c.order)
            .or_else(|| members.iter().min_by_key(|c| (venue_rank(&c.hit.symbol), c.order)))
            .copied();
        let Some(rep) = rep else { continue };
        let first = members.iter().map(|c| c.order).min().unwrap_or(rep.order);
        let mut hit = rep.hit.clone();
        if hit.isin.is_none() {
            hit.isin = members.iter().find_map(|c| c.hit.isin.clone());
        }
        if is_upper_only(&hit.name) {
            if let Some(better) = members.iter().find(|c| !is_upper_only(&c.hit.name) && !c.hit.name.is_empty()) {
                hit.name = better.hit.name.clone();
                hit.short = better.hit.short.clone();
            }
        }
        // the full symbol the user typed (VWCE.MI, SAP) is its own first row even when another venue represents the fund
        if let Some(typed) = members.iter().find(|c| full_symbol(&c.hit) && c.hit.symbol != hit.symbol) {
            rows.push(((0, typed.hit.source != "alias", kind_rank(&typed.hit.kind), typed.order), typed.hit.clone()));
        }
        let class = if full_symbol(&hit) {
            0
        } else if members.iter().any(|c| exact(&c.hit) && !full_symbol(&c.hit)) {
            1
        } else {
            2
        };
        // plain words ("w", "gold", "apple") mean the everyday name: alias hits lead even over a stock whose ticker
        // happens to be that word (W is Wayfair, GOLD is Gold.com). A ticker-like input (capitals, a dot or a digit:
        // "GOLD", "VWCE.MI", "A0RPWH") keeps the exact match first.
        let class = if ticker_like || hit.source != "alias" { class } else { 0 };
        rows.push(((class, hit.source != "alias", kind_rank(&hit.kind), first), hit));
    }
    rows.sort_by_key(|(k, _)| *k);
    rows.into_iter().map(|(_, h)| h).take(MAX_HITS).collect()
}

// ---------------------------------------------------------------- search: entry point

/// Collects hits and remembers whether any network source answered, so a search fails only when every source failed.
#[derive(Default)]
struct Found {
    hits: Vec<Hit>,
    tried: usize,
    failed: Vec<String>,
}

impl Found {
    fn take(&mut self, what: &str, r: anyhow::Result<Vec<Hit>>) {
        self.tried += 1;
        match r {
            Ok(h) => self.hits.extend(h),
            Err(e) => {
                eprintln!("search {what}: {e}");
                self.failed.push(e.to_string());
            }
        }
    }
    fn finish(self, query: &str) -> anyhow::Result<Vec<Hit>> {
        if self.hits.is_empty() && self.tried > 0 && self.failed.len() == self.tried {
            anyhow::bail!("search unavailable: {}", self.failed.join("; "));
        }
        Ok(rank(query, self.hits))
    }
}

/// Resolve one classified input. `figi` carries OpenFIGI's listings when the caller already asked (pasted lists ask
/// for all identifiers in one request); None asks here.
async fn resolve(http: &reqwest::Client, input: &Input, figi: Option<anyhow::Result<Vec<Figi>>>) -> anyhow::Result<Vec<Hit>> {
    let mut f = Found::default();
    match input {
        Input::Empty | Input::BadLink | Input::List(_) => return Ok(Vec::new()),
        Input::Text(t) => {
            f.hits.extend(crate::aliases::lookup(t));
            f.take("yahoo", yahoo_search(http, t).await);
            Ok(f.finish(t)?)
        }
        Input::Symbol(s) => {
            f.hits.extend(crate::aliases::by_symbol(s));
            f.take("yahoo", yahoo_search(http, s).await);
            // a symbol from a link counts even when Yahoo's search does not list it, as long as it has prices
            if !f.hits.iter().any(|h| h.symbol.eq_ignore_ascii_case(s)) {
                f.take("yahoo meta", quote_meta(http, s).await.map(|h| vec![h]));
            }
            Ok(f.finish(s)?)
        }
        Input::Isin(id) | Input::Wkn(id) => {
            let isin = matches!(input, Input::Isin(_)).then(|| id.clone());
            if let Some(i) = &isin {
                f.hits.extend(crate::aliases::by_isin(i));
            }
            let id_type = if isin.is_some() { "ID_ISIN" } else { "ID_WERTPAPIER" };
            let (rows, yahoo) = match figi {
                Some(rows) => (rows, yahoo_search(http, id).await),
                None => {
                    let jobs = [(id_type, id.as_str())];
                    let (rows, yahoo) = tokio::join!(openfigi(http, &jobs), yahoo_search(http, id));
                    (rows.map(|mut r| r.pop().unwrap_or_default()), yahoo)
                }
            };
            // OpenFIGI first; its pick is checked against Yahoo's chart data for a readable name and the currency
            let picked = match rows {
                Ok(rows) => Ok(figi_pick(&rows)),
                Err(e) => Err(e),
            };
            f.tried += 1;
            match picked {
                Ok(Some(mut hit)) => {
                    if let Ok(meta) = quote_meta(http, &hit.symbol).await {
                        hit = Hit { source: "openfigi".into(), ..meta };
                    }
                    hit.isin = isin.clone();
                    // a WKN gives no ISIN; the alias entry of the same listing supplies it, so ids match the presets
                    let alias = crate::aliases::by_symbol(&hit.symbol);
                    f.hits.push(hit);
                    f.hits.extend(alias);
                }
                Ok(None) => {}
                Err(e) => {
                    eprintln!("search openfigi: {e}");
                    f.failed.push(e.to_string());
                }
            }
            // Yahoo's search by ISIN returns listings of that ISIN only
            f.take("yahoo", yahoo.map(|hs| hs.into_iter().map(|h| Hit { isin: isin.clone(), ..h }).collect()));
            Ok(f.finish(id)?)
        }
    }
}

/// The add field's search: names, tickers, ISIN, WKN, links and pasted lists (section 3.1 of the tickers PRD).
/// A list returns the best hit of every token that resolves, in the pasted order, without the row limit.
/// The best hit for each item of a list, in order: Some(hit), None when nothing was found, or the error. Every ISIN
/// and WKN of the list goes to OpenFIGI in batches of 10 (its limit without a key is about 25 requests a minute, so
/// one request per ISIN would stall a portfolio); names and tickers go to the normal search one after another.
pub async fn resolve_list(http: &reqwest::Client, items: &[Input]) -> Vec<anyhow::Result<Option<Hit>>> {
    let ids: Vec<(&str, &str)> = items
        .iter()
        .filter_map(|i| match i {
            Input::Isin(v) => Some(("ID_ISIN", v.as_str())),
            Input::Wkn(v) => Some(("ID_WERTPAPIER", v.as_str())),
            _ => None,
        })
        .collect();
    let mut figi = if ids.is_empty() { Ok(Vec::new()) } else { openfigi(http, &ids).await };
    let mut out = Vec::with_capacity(items.len());
    let mut next_id = 0;
    for item in items {
        let rows = match item {
            Input::Isin(_) | Input::Wkn(_) => {
                let r = match &mut figi {
                    Ok(all) => Ok(all.get_mut(next_id).map(std::mem::take).unwrap_or_default()),
                    Err(e) => Err(anyhow::anyhow!("{e}")),
                };
                next_id += 1;
                Some(r)
            }
            _ => None,
        };
        out.push(resolve(http, item, rows).await.map(|hits| hits.into_iter().next()));
    }
    out
}

/// One result per piece of a pasted list (see `resolve_list`), for the add field's list preview.
pub async fn search_list(http: &reqwest::Client, pieces: &[String]) -> Vec<anyhow::Result<Option<Hit>>> {
    let items: Vec<Input> = pieces.iter().map(|p| classify_one(p)).collect();
    resolve_list(http, &items).await
}

pub async fn search(http: &reqwest::Client, q: &str) -> anyhow::Result<Vec<Hit>> {
    match classify(q) {
        Input::List(items) => {
            let results = resolve_list(http, &items).await;
            let mut out: Vec<Hit> = Vec::new();
            let (tried, mut failed, mut last_err) = (results.len(), 0, String::new());
            for r in results {
                match r {
                    Ok(Some(h)) if !out.iter().any(|o| o.symbol == h.symbol) => out.push(h),
                    Ok(_) => {}
                    Err(e) => {
                        failed += 1;
                        last_err = e.to_string();
                    }
                }
            }
            if out.is_empty() && tried > 0 && failed == tried {
                anyhow::bail!("{last_err}");
            }
            Ok(out)
        }
        input => resolve(http, &input, None).await,
    }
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
                Res::M5 => "5min",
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isins_are_found_in_any_text() {
        // a transaction export (semicolons, German decimals, one ISIN several times)
        let csv = "Datum;Typ;ISIN;Name;Stück;Betrag\n2026-01-02;Kauf;IE00B4L5Y983;iShares Core MSCI World;10;1.234,50\n\
                   2026-01-03;Kauf;IE00BKM4GZ66;iShares Core MSCI EM IMI;5;180,20\n2026-02-01;Sparplan;IE00B4L5Y983;iShares Core MSCI World;1;123,00";
        assert_eq!(isins_in_document(csv), ["IE00B4L5Y983", "IE00BKM4GZ66"]);
        // a copied depot page: the ISIN inside a line of words and numbers
        let page = "iShares Core MSCI World UCITS ETF\nISIN IE00B4L5Y983 · 12 Stk · 1.512,40 €\nApple Inc. (US0378331005) 3 Stk";
        assert_eq!(isins_in_document(page), ["IE00B4L5Y983", "US0378331005"]);
        // a short list typed by hand stays a list: names and tickers next to an ISIN are searched as before
        assert!(isins_in_document("IE00B4L5Y983, Apple").is_empty());
        assert!(isins_in_document("IE00B4L5Y983\nIE00BKM4GZ66").is_empty());
        assert!(isins_in_document("Apple, Microsoft").is_empty());
        // only real ISINs: a wrong check digit, a longer run and a 12-character word do not count; case does not matter
        assert!(find_isins("IE00B4L5Y984 XIE00B4L5Y983 ABCDEFGHIJKL").is_empty());
        assert_eq!(find_isins("isin: ie00b4l5y983"), ["IE00B4L5Y983"]);
    }

    #[test]
    fn placeholder_after_the_close_is_dropped() {
        let m = Market::default();
        let fri = crate::series::session_start(chrono::NaiveDate::from_ymd_opt(2026, 11, 27).unwrap());
        let real = |t| Bar { t, o: 1.0, h: 2.0, l: 0.5, c: 1.5, v: 10.0 };
        let flat = |t| Bar { t, o: 3.0, h: 3.0, l: 3.0, c: 3.0, v: 0.0 };
        // 17:15 real, 17:30 auction placeholder: dropped; a flat bar inside the session (the live price) stays
        let out = tidy(Res::M15, &m, vec![real(fri + 8 * 3600 + 900), flat(fri + 8 * 3600 + 1800), flat(fri + 3600)]);
        assert_eq!(out.iter().map(|b| b.t).collect::<Vec<_>>(), [fri + 3600, fri + 8 * 3600 + 900]);
        // daily bars are never dropped (an index or a quiet day can be flat)
        assert_eq!(tidy(Res::D1, &m, vec![flat(fri)]).len(), 1);
    }

    fn h(symbol: &str, name: &str, kind: &str, source: &str) -> Hit {
        Hit {
            symbol: symbol.into(),
            name: name.into(),
            short: short_name(name, kind),
            exchange: String::new(),
            kind: kind.into(),
            currency: String::new(),
            isin: None,
            source: source.into(),
        }
    }

    fn symbols(hits: &[Hit]) -> Vec<&str> {
        hits.iter().map(|h| h.symbol.as_str()).collect()
    }

    #[test]
    fn isin_check_digit() {
        for ok in ["IE00B4L5Y983", "US0378331005", "DE000A0S9GB0", "IE00BK5BQT80", "DE0007164600", "NL0000235190", "IE00B0M63730"] {
            assert!(isin_valid(ok), "{ok}");
        }
        for bad in ["IE00B4L5Y984", "US0378331006", "IE00B4L5Y98", "ie00b4l5y983", "1E00B4L5Y983", "IE00B4L5Y98X"] {
            assert!(!isin_valid(bad), "{bad}");
        }
    }

    #[test]
    fn classifies_identifiers() {
        assert_eq!(classify("IE00B4L5Y983"), Input::Isin("IE00B4L5Y983".into()));
        assert_eq!(classify(" ie00b4l5y983 "), Input::Isin("IE00B4L5Y983".into()));
        assert_eq!(classify("IE00 B4L5 Y983"), Input::Isin("IE00B4L5Y983".into()));
        // a wrong check digit is not an ISIN; it is searched as text
        assert_eq!(classify("IE00B4L5Y984"), Input::Text("IE00B4L5Y984".into()));
        assert_eq!(classify("A0RPWH"), Input::Wkn("A0RPWH".into()));
        assert_eq!(classify("a0rpwh"), Input::Wkn("A0RPWH".into()));
        assert_eq!(classify("716460"), Input::Wkn("716460".into()));
        // no digit, or an I or O: a ticker or a word, not a WKN
        assert_eq!(classify("NVIDIA"), Input::Text("NVIDIA".into()));
        assert_eq!(classify("A0RPWO"), Input::Text("A0RPWO".into()));
        assert_eq!(classify("AAPL"), Input::Text("AAPL".into()));
        assert_eq!(classify("msci world"), Input::Text("msci world".into()));
        assert_eq!(classify("   "), Input::Empty);
    }

    #[test]
    fn classifies_links() {
        assert_eq!(classify("https://www.justetf.com/de/etf-profile.html?isin=IE00B4L5Y983"), Input::Isin("IE00B4L5Y983".into()));
        assert_eq!(classify("justetf.com/en/stock-profiles/US0378331005"), Input::Isin("US0378331005".into()));
        assert_eq!(classify("https://www.finanzen.net/etf/ishares-core-msci-world-etf-ie00b4l5y983"), Input::Isin("IE00B4L5Y983".into()));
        assert_eq!(classify("https://finance.yahoo.com/quote/EUNL.DE/"), Input::Symbol("EUNL.DE".into()));
        assert_eq!(classify("https://de.finance.yahoo.com/quote/%5EGDAXI?p=%5EGDAXI"), Input::Symbol("^GDAXI".into()));
        assert_eq!(classify("https://www.tradingview.com/symbols/XETR-EUNL/"), Input::Symbol("EUNL.DE".into()));
        assert_eq!(classify("https://www.tradingview.com/symbols/LSE-IWDA/"), Input::Symbol("IWDA.L".into()));
        assert_eq!(classify("https://www.tradingview.com/symbols/NASDAQ-AAPL/"), Input::Symbol("AAPL".into()));
        assert_eq!(classify("https://www.tradingview.com/chart/?symbol=XETR%3AVWCE"), Input::Symbol("VWCE.DE".into()));
        assert_eq!(classify("https://www.tradingview.com/symbols/BITSTAMP-BTCUSD/"), Input::Text("BTCUSD".into()));
        assert_eq!(classify("https://example.com/some/page"), Input::BadLink);
    }

    #[test]
    fn classifies_pasted_lists() {
        assert_eq!(
            classify("IE00B4L5Y983\nA0RPWH, msci world;\n\nhttps://finance.yahoo.com/quote/AAPL"),
            Input::List(vec![Input::Isin("IE00B4L5Y983".into()), Input::Wkn("A0RPWH".into()), Input::Text("msci world".into()), Input::Symbol("AAPL".into())])
        );
    }

    #[test]
    fn short_names() {
        assert_eq!(short_name("iShares Core MSCI World UCITS ETF USD (Acc)", "ETF"), "MSCI World");
        assert_eq!(short_name("Vanguard FTSE All-World UCITS ETF USD Accumulation", "ETF"), "FTSE All-World");
        assert_eq!(short_name("Amundi Index Solutions - Amundi MSCI Em Asia UCITS ETF-C EUR", "ETF"), "MSCI Em Asia");
        assert_eq!(short_name("Apple Inc.", "EQUITY"), "Apple");
        assert_eq!(short_name("Amazon.com, Inc.", "EQUITY"), "Amazon.com");
        assert_eq!(short_name("Mercedes-Benz Group AG", "EQUITY"), "Mercedes-Benz");
        assert_eq!(short_name("Siemens Aktiengesellschaft", "EQUITY"), "Siemens");
        assert_eq!(short_name("Bitcoin EUR", "CRYPTOCURRENCY"), "Bitcoin");
        assert_eq!(short_name("Nikkei 225", "INDEX"), "Nikkei 225");
        assert!(short_name("Münchener Rückversicherungs-Gesellschaft Aktiengesellschaft in München", "EQUITY").chars().count() <= 22);
    }

    #[test]
    fn currency_from_venue() {
        assert_eq!(infer_currency("EUNL.DE", "GER", "ETF"), "EUR");
        assert_eq!(infer_currency("AAPL", "NMS", "EQUITY"), "USD");
        assert_eq!(infer_currency("IWDA.L", "LSE", "ETF"), "");
        assert_eq!(infer_currency("BTC-USD", "CCC", "CRYPTOCURRENCY"), "USD");
        assert_eq!(infer_currency("EURUSD=X", "CCY", "CURRENCY"), "USD");
        assert_eq!(infer_currency("^GDAXI", "GER", "INDEX"), "");
    }

    #[test]
    fn collapses_listings_to_the_best_venue() {
        // Yahoo's answer for "msci world" (2026-11-29), without aliases
        let name = "iShares Core MSCI World UCITS ETF USD (Acc)";
        let hits = vec![
            h("IWDA.AS", name, "ETF", "yahoo"),
            h("^990100-USD-STRD", "MSCI WORLD", "INDEX", "yahoo"),
            h("EUNL.DE", name, "ETF", "yahoo"),
            h("URTH", "iShares MSCI World ETF", "ETF", "yahoo"),
            h("IWDA.L", name, "ETF", "yahoo"),
        ];
        let out = rank("msci world", hits);
        assert_eq!(symbols(&out), ["EUNL.DE", "URTH", "^990100-USD-STRD"]);
    }

    #[test]
    fn aliases_lead_and_absorb_their_listings() {
        let name = "iShares Core MSCI World UCITS ETF USD (Acc)";
        let mut hits = crate::aliases::lookup("msci world");
        hits.extend([h("IWDA.AS", name, "ETF", "yahoo"), h("EUNL.DE", name, "ETF", "yahoo"), h("URTH", "iShares MSCI World ETF", "ETF", "yahoo")]);
        let out = rank("msci world", hits);
        assert_eq!(out[0].symbol, "EUNL.DE");
        assert_eq!(out[0].source, "alias");
        assert_eq!(out[0].isin.as_deref(), Some("IE00B4L5Y983"));
        assert!(!symbols(&out).contains(&"IWDA.AS"));
    }

    #[test]
    fn typed_symbol_ranks_first_and_keeps_its_venue() {
        let name = "Vanguard FTSE All-World UCITS ETF USD Accumulation";
        let hits = vec![h("VWCE.DE", name, "ETF", "yahoo"), h("VWCE.MI", name, "ETF", "yahoo"), h("VWCE.F", name, "ETF", "yahoo")];
        let out = rank("VWCE.MI", hits.clone());
        assert_eq!(symbols(&out), ["VWCE.MI", "VWCE.DE"]);
        let out = rank("VWCE", hits);
        assert_eq!(symbols(&out), ["VWCE.DE"]);
        // "AAPL": the exact symbol first even with an ETF in the results
        let out = rank("AAPL", vec![h("AAPX", "T-Rex 2X Long Apple Daily Target ETF", "ETF", "yahoo"), h("AAPL", "Apple Inc.", "EQUITY", "yahoo")]);
        assert_eq!(symbols(&out), ["AAPL", "AAPX"]);
    }

    #[test]
    fn plain_words_prefer_the_everyday_name_over_a_ticker_with_that_word() {
        let mut hits = crate::aliases::lookup("gold");
        hits.push(h("GOLD", "Gold.com Inc.", "EQUITY", "yahoo"));
        assert_eq!(rank("gold", hits.clone())[0].symbol, "4GLD.DE");
        // typed in capitals it reads as the ticker
        assert_eq!(rank("GOLD", hits)[0].symbol, "GOLD");
    }

    #[test]
    fn isin_results_collapse_to_one_row() {
        let isin = Some("IE00B4L5Y983".to_string());
        let figi = Hit { isin: isin.clone(), exchange: "Xetra".into(), ..h("EUNL.DE", "ISHARES CORE MSCI WORLD", "ETF", "openfigi") };
        let yahoo = Hit { isin: isin.clone(), ..h("IWDA.L", "iShares Core MSCI World UCITS ETF USD (Acc)", "ETF", "yahoo") };
        let out = rank("IE00B4L5Y983", vec![figi, yahoo]);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].symbol, "EUNL.DE");
        assert_eq!(out[0].source, "openfigi");
        // the readable name of the other listing replaces OpenFIGI's capitals
        assert_eq!(out[0].short, "MSCI World");
    }

    #[test]
    fn kinds_order_and_limit() {
        let hits: Vec<Hit> = (0..12).map(|i| h(&format!("F{i}=F"), &format!("Future {i}"), "FUTURE", "yahoo")).chain([h("IBIT", "iShares Bitcoin Trust ETF", "ETF", "yahoo")]).collect();
        let out = rank("bitcoin", hits);
        assert_eq!(out.len(), MAX_HITS);
        assert_eq!(out[0].symbol, "IBIT");
    }

    #[test]
    fn unrelated_companies_with_the_same_base_stay_apart() {
        let out = rank("air", vec![h("AIR", "AAR Corp.", "EQUITY", "yahoo"), h("AIR.DE", "Airbus SE", "EQUITY", "yahoo")]);
        assert_eq!(out.len(), 2);
    }

    /// Live check against Yahoo and OpenFIGI: `cargo test --lib live_search -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn live_search() {
        let http = client();
        let first = |q: &str| {
            let hits = tauri::async_runtime::block_on(search(&http, q)).unwrap();
            println!("{q:?}:");
            for h in &hits {
                println!("  {} | {} | {} | {} | {} | {:?} | {}", h.symbol, h.short, h.exchange, h.kind, h.currency, h.isin, h.source);
            }
            hits.first().map(|h| h.symbol.clone()).unwrap_or_default()
        };
        assert_eq!(first("IE00B4L5Y983"), "EUNL.DE");
        assert_eq!(first("A0RPWH"), "EUNL.DE");
        let wkn = tauri::async_runtime::block_on(search(&http, "A0RPWH")).unwrap();
        assert_eq!(wkn[0].isin.as_deref(), Some("IE00B4L5Y983"));
        assert_eq!(first("msci world"), "EUNL.DE");
        assert_eq!(first("apple"), "AAPL");
        assert_eq!(first("AAPL"), "AAPL");
        assert_eq!(first("bitcoin"), "BTC-EUR");
        assert_eq!(first("VWCE.MI"), "VWCE.MI");
        assert_eq!(first("https://www.justetf.com/de/etf-profile.html?isin=IE00BK5BQT80"), "VWCE.DE");
        assert_eq!(first("https://www.tradingview.com/symbols/XETR-EUNL/"), "EUNL.DE");
        assert_eq!(first("US0378331005"), "APC.DE");
        assert_eq!(tauri::async_runtime::block_on(search(&http, "IE00B4L5Y983\nA0RPWH\nUS0378331005\nmsci world")).unwrap().len(), 2);
    }

    #[test]
    fn openfigi_prefers_the_german_listing() {
        let f = |t: &str, e: &str| Figi { ticker: t.into(), exch: e.into(), security_type: "ETP".into(), name: "ISHARES CORE MSCI WORLD".into() };
        let pick = figi_pick(&[f("IWDA", "NA"), f("SWDA", "LN"), f("EUNL", "GR"), f("IRRRF", "US")]).unwrap();
        assert_eq!((pick.symbol.as_str(), pick.kind.as_str(), pick.currency.as_str()), ("EUNL.DE", "ETF", "EUR"));
        let pick = figi_pick(&[f("SWDA", "LN"), f("IRRRF", "US")]).unwrap();
        assert_eq!(pick.symbol, "SWDA.L");
        assert!(figi_pick(&[]).is_none());
    }
}
