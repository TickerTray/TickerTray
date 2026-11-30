//! Bars, stored resolutions, candle sizes with their range limits, aggregation and per-ticker trading hours.

use chrono::{Datelike, NaiveDate, TimeZone, Timelike, Utc, Weekday};
use chrono_tz::{Europe::Berlin, Tz};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    pub t: i64,
    pub o: f64,
    pub h: f64,
    pub l: f64,
    pub c: f64,
    pub v: f64,
}

/// Resolutions kept in the store; 4H and 1W are built from 1h and 1d when read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Res {
    M5,
    M15,
    H1,
    D1,
}

impl Res {
    pub fn key(self) -> &'static str {
        match self {
            Res::M5 => "5m",
            Res::M15 => "15m",
            Res::H1 => "1h",
            Res::D1 => "1d",
        }
    }
    pub fn secs(self) -> i64 {
        match self {
            Res::M5 => 300,
            Res::M15 => 900,
            Res::H1 => 3600,
            Res::D1 => 86_400,
        }
    }
    /// How far back the provider serves this resolution (Yahoo: 5m and 15m about 60 days, 1h about 730 days).
    pub fn provider_window(self) -> Option<i64> {
        match self {
            Res::M5 | Res::M15 => Some(59 * 86_400),
            Res::H1 => Some(729 * 86_400),
            Res::D1 => None,
        }
    }
    /// Bar start for a provider timestamp: intraday floored to the bar, daily to the session open of the market's date.
    pub fn normalize(self, t: i64, m: &Market) -> i64 {
        match self {
            Res::D1 => m.session_start(m.date(t)),
            _ => t - t.rem_euclid(self.secs()),
        }
    }
    /// When a bar stops changing: at its period end, or at the session close if that comes first (a daily bar ends
    /// at the close, a 17:00 hourly bar on Xetra at 17:30).
    pub fn bar_end(self, t: i64, m: &Market) -> i64 {
        let end = t + self.secs();
        match m.session(m.date(t)) {
            Some((_, close)) if close > t => end.min(close),
            _ => end,
        }
    }
}

/// Provider data is late (Yahoo's Xetra bars by about 15 minutes) and the open bar still changes, so a download of a
/// span counts as final only up to this long before now.
pub const SETTLE: i64 = 3600;

/// How far a download of the span up to `to` may be marked as stored for good: up to `now - SETTLE`, and never past the
/// start of a returned bar that had not ended by then, so the next refresh downloads that bar again. Without a session
/// between that point and `to` (evening, weekend) nothing can change any more and the whole span counts.
pub fn final_until(res: Res, m: &Market, bars: &[Bar], to: i64, now: i64) -> i64 {
    let cut = now - SETTLE;
    let mut end = to.min(cut);
    for b in bars.iter().rev() {
        if b.t >= end {
            continue;
        }
        if res.bar_end(b.t, m) > cut {
            end = b.t;
        } else {
            break;
        }
    }
    if m.trading_between(end, to) { end } else { to }
}

/// Where and when a ticker trades: the exchange time zone, the regular session in local minutes, and whether it
/// trades on weekends (crypto). Read from the provider when a ticker is added; `Market::default()` is Xetra, which
/// is what tickers saved before this field existed are.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Market {
    /// IANA time zone, for example "Europe/Berlin", "America/New_York", "UTC".
    pub tz: String,
    /// Regular session open and close in minutes after local midnight; 0 and 1440 for round the clock.
    pub open: u16,
    pub close: u16,
    pub weekends: bool,
}

impl Default for Market {
    fn default() -> Self {
        Market { tz: "Europe/Berlin".into(), open: 9 * 60, close: 17 * 60 + 30, weekends: false }
    }
}

impl Market {
    pub fn round_the_clock(tz: &str, weekends: bool) -> Self {
        Market { tz: tz.into(), open: 0, close: 1440, weekends }
    }
    fn zone(&self) -> Tz {
        self.tz.parse().unwrap_or(Berlin)
    }
    fn local(&self, t: i64) -> chrono::DateTime<Tz> {
        let z = self.zone();
        z.timestamp_opt(t, 0).single().unwrap_or_else(|| z.timestamp_opt(0, 0).unwrap())
    }
    /// Local calendar date of a time.
    pub fn date(&self, t: i64) -> NaiveDate {
        self.local(t).date_naive()
    }
    fn at_minute(&self, day: NaiveDate, min: u16) -> Option<i64> {
        let start = self.zone().with_ymd_and_hms(day.year(), day.month(), day.day(), 0, 0, 0).earliest()?.timestamp();
        Some(start + min as i64 * 60)
    }
    /// Regular session of a day in UTC seconds; none on weekends unless the market trades then. Holidays are not
    /// modelled: a holiday request returns no bars and its span is then covered.
    pub fn session(&self, day: NaiveDate) -> Option<(i64, i64)> {
        if !self.weekends && matches!(day.weekday(), Weekday::Sat | Weekday::Sun) {
            return None;
        }
        Some((self.at_minute(day, self.open)?, self.at_minute(day, self.close)?))
    }
    pub fn session_start(&self, day: NaiveDate) -> i64 {
        self.at_minute(day, self.open).unwrap_or(0)
    }
    /// True when any session overlaps (a, b).
    pub fn trading_between(&self, a: i64, b: i64) -> bool {
        if b <= a {
            return false;
        }
        if b - a > 4 * 86_400 {
            return true;
        }
        let mut d = self.date(a).pred_opt().unwrap_or(self.date(a));
        let end = self.date(b);
        loop {
            if let Some((s, e)) = self.session(d) {
                if s < b && e > a {
                    return true;
                }
            }
            match d.succ_opt() {
                Some(n) if d < end => d = n,
                _ => return false,
            }
        }
    }
    pub fn open_at(&self, t: i64) -> bool {
        self.session(self.date(t)).is_some_and(|(s, e)| t >= s && t < e)
    }
    /// 4H blocks counted from the session open (09:00, 13:00, 17:00 on Xetra; 00:00, 04:00 ... round the clock).
    fn key_4h(&self, t: i64) -> i64 {
        let d = self.local(t);
        let mins = d.hour() as i64 * 60 + d.minute() as i64 - self.open as i64;
        d.date_naive().num_days_from_ce() as i64 * 10 + mins.div_euclid(240)
    }
    fn key_week(&self, t: i64) -> i64 {
        let w = self.local(t).iso_week();
        w.year() as i64 * 100 + w.week() as i64
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Candle {
    M5,
    M15,
    H1,
    H4,
    D1,
    W1,
}

impl Candle {
    pub fn parse(s: &str) -> Option<Candle> {
        Some(match s {
            "5m" => Candle::M5,
            "15m" => Candle::M15,
            "1H" => Candle::H1,
            "4H" => Candle::H4,
            "1D" => Candle::D1,
            "1W" => Candle::W1,
            _ => return None,
        })
    }
    pub fn base(self) -> Res {
        match self {
            Candle::M5 => Res::M5,
            Candle::M15 => Res::M15,
            Candle::H1 | Candle::H4 => Res::H1,
            Candle::D1 | Candle::W1 => Res::D1,
        }
    }
    /// Longest range this candle may show (owner decision 2026-11-29); None means all history.
    pub fn cap_days(self) -> Option<i64> {
        match self {
            Candle::M5 | Candle::M15 => Some(31),
            Candle::H1 | Candle::H4 => Some(365),
            Candle::D1 => Some(1830),
            Candle::W1 => None,
        }
    }
    /// Auto refresh interval while the candle is on screen.
    pub fn refresh_secs(self) -> i64 {
        match self {
            Candle::M5 | Candle::M15 => 60,
            Candle::H1 => 300,
            Candle::H4 | Candle::D1 => 900,
            Candle::W1 => 3600,
        }
    }
    /// Approximate bar length, for indicator warm-up.
    pub fn approx_secs(self) -> i64 {
        match self {
            Candle::M5 => 300,
            Candle::M15 => 900,
            Candle::H1 => 3600,
            Candle::H4 => 4 * 3600,
            Candle::D1 => 86_400,
            Candle::W1 => 7 * 86_400,
        }
    }
}

fn berlin(t: i64) -> chrono::DateTime<chrono_tz::Tz> {
    Berlin.timestamp_opt(t, 0).single().unwrap_or_else(|| Berlin.timestamp_opt(0, 0).unwrap())
}

/// Bars of a candle size from bars of its base resolution (sorted by time), grouped in the market's local time.
pub fn aggregate(bars: &[Bar], candle: Candle, m: &Market) -> Vec<Bar> {
    let week = matches!(candle, Candle::W1);
    if !matches!(candle, Candle::H4 | Candle::W1) {
        return bars.to_vec();
    }
    let mut out: Vec<Bar> = Vec::new();
    let mut last_key = i64::MIN;
    for b in bars {
        let k = if week { m.key_week(b.t) } else { m.key_4h(b.t) };
        match out.last_mut() {
            Some(cur) if k == last_key => {
                cur.h = cur.h.max(b.h);
                cur.l = cur.l.min(b.l);
                cur.c = b.c;
                cur.v += b.v;
            }
            _ => {
                out.push(*b);
                last_key = k;
            }
        }
    }
    out
}

/// Xetra session start of a day (09:00 Berlin): the app's own daily rhythm (alert pause, request counting).
pub fn session_start(day: NaiveDate) -> i64 {
    Market::default().session_start(day)
}

pub fn now() -> i64 {
    Utc::now().timestamp()
}

pub fn berlin_date(t: i64) -> NaiveDate {
    berlin(t).date_naive()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(t: i64, c: f64) -> Bar {
        Bar { t, o: c, h: c + 1.0, l: c - 1.0, c, v: 1.0 }
    }

    #[test]
    fn four_hour_blocks_follow_the_xetra_day() {
        let d = NaiveDate::from_ymd_opt(2026, 11, 27).unwrap();
        let s = session_start(d);
        let bars: Vec<Bar> = (0..9).map(|i| bar(s + i * 3600, i as f64)).collect();   // 09:00 .. 17:00
        let out = aggregate(&bars, Candle::H4, &Market::default());
        assert_eq!(out.len(), 3);
        assert_eq!(out[0].t, s);
        assert_eq!(out[1].t, s + 4 * 3600);
        assert_eq!(out[2].t, s + 8 * 3600);
        assert_eq!(out[0].c, 3.0);
        assert_eq!(out[0].v, 4.0);
    }

    #[test]
    fn weeks_start_on_monday() {
        let mon = NaiveDate::from_ymd_opt(2026, 11, 23).unwrap();
        let bars: Vec<Bar> = (0..10).map(|i| bar(session_start(mon) + i * 86_400, i as f64)).collect();
        let out = aggregate(&bars, Candle::W1, &Market::default());
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].c, 6.0); // Sunday 29.11 still belongs to the first ISO week
    }

    #[test]
    fn weekend_has_no_trading() {
        let x = Market::default();
        let sat = session_start(NaiveDate::from_ymd_opt(2026, 11, 28).unwrap());
        assert!(!x.trading_between(sat, sat + 86_400));
        let fri = session_start(NaiveDate::from_ymd_opt(2026, 11, 27).unwrap());
        assert!(x.trading_between(fri, fri + 3600));
        assert!(!x.trading_between(fri + 9 * 3600, fri + 20 * 3600)); // 18:00 Friday to Saturday 05:00
    }

    #[test]
    fn daily_bars_normalize_to_session_start() {
        let x = Market::default();
        let fri = session_start(NaiveDate::from_ymd_opt(2026, 11, 27).unwrap());
        assert_eq!(Res::D1.normalize(fri + 5 * 3600 + 17, &x), fri);
        assert_eq!(Res::M15.normalize(fri + 1000, &x), fri + 900);
    }

    fn nyse() -> Market {
        Market { tz: "America/New_York".into(), open: 9 * 60 + 30, close: 16 * 60, weekends: false }
    }

    #[test]
    fn new_york_afternoon_is_trading_time() {
        // Friday 2026-11-27, 19:00 to 20:00 UTC is 14:00 to 15:00 in New York: Xetra is closed, NYSE is open
        let fri_19 = Utc.with_ymd_and_hms(2026, 11, 27, 19, 0, 0).unwrap().timestamp();
        assert!(!Market::default().trading_between(fri_19, fri_19 + 3600));
        assert!(nyse().trading_between(fri_19, fri_19 + 3600));
        assert!(nyse().open_at(fri_19));
        // the US daily bar starts at the New York open (14:30 UTC in winter)
        let open = Utc.with_ymd_and_hms(2026, 11, 27, 14, 30, 0).unwrap().timestamp();
        assert_eq!(Res::D1.normalize(fri_19, &nyse()), open);
    }

    #[test]
    fn crypto_trades_on_weekends_round_the_clock() {
        let c = Market::round_the_clock("UTC", true);
        let sat_3 = Utc.with_ymd_and_hms(2026, 11, 28, 3, 0, 0).unwrap().timestamp();
        assert!(c.trading_between(sat_3, sat_3 + 900));
        assert!(c.open_at(sat_3));
        // 4H blocks start at midnight: 00:00, 04:00, ...
        let bars: Vec<Bar> = (0..8).map(|i| bar(sat_3 - 3 * 3600 + i * 3600, i as f64)).collect();
        assert_eq!(aggregate(&bars, Candle::H4, &c).len(), 2);
    }

    #[test]
    fn downloads_count_as_final_only_once_settled() {
        let x = Market::default();
        let mon = session_start(NaiveDate::from_ymd_opt(2026, 11, 30).unwrap()); // Monday 09:00
        let fifteen: Vec<Bar> = (0..4).map(|i| bar(mon + i * 900, 1.0)).collect(); // 09:00 .. 09:45
        // 10:01 on a trading day: the last hour is downloaded again next time (cut 09:01 falls inside the 09:00 bar)
        let now = mon + 3600 + 60;
        assert_eq!(final_until(Res::M15, &x, &fifteen, now, now), mon);
        // a past span with a later session stays whole
        assert_eq!(final_until(Res::M15, &x, &fifteen, mon + 3600, mon + 10 * 3600), mon + 3600);
        // the daily bar stays open until an hour after the close, then the span counts up to the evening
        let day = [bar(mon, 1.0)];
        assert_eq!(final_until(Res::D1, &x, &day, mon + 8 * 3600, mon + 8 * 3600), mon);
        let evening = mon + 10 * 3600; // 19:00
        assert_eq!(final_until(Res::D1, &x, &day, evening, evening), evening);
        // the weekend: Friday's bars are final, the whole span to Saturday counts
        let fri = session_start(NaiveDate::from_ymd_opt(2026, 11, 27).unwrap());
        let sat = fri + 30 * 3600;
        assert_eq!(final_until(Res::M15, &x, &[bar(fri + 8 * 3600, 1.0)], sat, sat), sat);
        // the hourly 17:00 bar ends at the 17:30 close
        assert_eq!(Res::H1.bar_end(fri + 8 * 3600, &x), fri + 8 * 3600 + 1800);
    }

    #[test]
    fn market_without_a_saved_entry_is_xetra() {
        let m: Market = Default::default();
        assert_eq!((m.tz.as_str(), m.open, m.close, m.weekends), ("Europe/Berlin", 540, 1050, false));
    }
}
