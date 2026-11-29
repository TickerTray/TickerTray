//! Bars, stored resolutions, candle sizes with their range limits, aggregation and Xetra trading hours.

use chrono::{Datelike, NaiveDate, TimeZone, Timelike, Utc, Weekday};
use chrono_tz::Europe::Berlin;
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
    M15,
    H1,
    D1,
}

impl Res {
    pub fn key(self) -> &'static str {
        match self {
            Res::M15 => "15m",
            Res::H1 => "1h",
            Res::D1 => "1d",
        }
    }
    pub fn secs(self) -> i64 {
        match self {
            Res::M15 => 900,
            Res::H1 => 3600,
            Res::D1 => 86_400,
        }
    }
    /// How far back the provider serves this resolution (Yahoo: 15m about 60 days, 1h about 730 days).
    pub fn provider_window(self) -> Option<i64> {
        match self {
            Res::M15 => Some(59 * 86_400),
            Res::H1 => Some(729 * 86_400),
            Res::D1 => None,
        }
    }
    /// Bar start for a provider timestamp: intraday floored to the bar, daily to the Berlin session date at 09:00.
    pub fn normalize(self, t: i64) -> i64 {
        match self {
            Res::D1 => {
                let d = Berlin.timestamp_opt(t, 0).single().map(|d| d.date_naive()).unwrap_or_default();
                session_start(d)
            }
            _ => t - t.rem_euclid(self.secs()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Candle {
    M15,
    H1,
    H4,
    D1,
    W1,
}

impl Candle {
    pub fn parse(s: &str) -> Option<Candle> {
        Some(match s {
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
            Candle::M15 => Res::M15,
            Candle::H1 | Candle::H4 => Res::H1,
            Candle::D1 | Candle::W1 => Res::D1,
        }
    }
    /// Longest range this candle may show (owner decision 2026-11-29); None means all history.
    pub fn cap_days(self) -> Option<i64> {
        match self {
            Candle::M15 => Some(31),
            Candle::H1 | Candle::H4 => Some(365),
            Candle::D1 => Some(1830),
            Candle::W1 => None,
        }
    }
    /// Auto refresh interval while the candle is on screen.
    pub fn refresh_secs(self) -> i64 {
        match self {
            Candle::M15 => 60,
            Candle::H1 => 300,
            Candle::H4 | Candle::D1 => 900,
            Candle::W1 => 3600,
        }
    }
    /// Approximate bar length, for indicator warm-up.
    pub fn approx_secs(self) -> i64 {
        match self {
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

/// 4H blocks of the Xetra day in Berlin time: 09:00, 13:00, 17:00.
fn key_4h(t: i64) -> i64 {
    let d = berlin(t);
    let mins = d.hour() as i64 * 60 + d.minute() as i64 - 9 * 60;
    d.date_naive().num_days_from_ce() as i64 * 10 + mins.div_euclid(240)
}

fn key_week(t: i64) -> i64 {
    let w = berlin(t).iso_week();
    w.year() as i64 * 100 + w.week() as i64
}

/// Bars of a candle size from bars of its base resolution (sorted by time).
pub fn aggregate(bars: &[Bar], candle: Candle) -> Vec<Bar> {
    let key: fn(i64) -> i64 = match candle {
        Candle::H4 => key_4h,
        Candle::W1 => key_week,
        _ => return bars.to_vec(),
    };
    let mut out: Vec<Bar> = Vec::new();
    let mut last_key = i64::MIN;
    for b in bars {
        let k = key(b.t);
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

/// Xetra session of a day in UTC seconds (09:00 to 17:30 Berlin), weekdays only. Holidays are not modelled:
/// a holiday request returns no bars and its span is then covered.
pub fn session(day: NaiveDate) -> Option<(i64, i64)> {
    if matches!(day.weekday(), Weekday::Sat | Weekday::Sun) {
        return None;
    }
    let at = |h, m| Berlin.with_ymd_and_hms(day.year(), day.month(), day.day(), h, m, 0).single().map(|d| d.timestamp());
    Some((at(9, 0)?, at(17, 30)?))
}

pub fn session_start(day: NaiveDate) -> i64 {
    Berlin.with_ymd_and_hms(day.year(), day.month(), day.day(), 9, 0, 0).single().map(|d| d.timestamp()).unwrap_or(0)
}

/// True when any Xetra session overlaps (a, b).
pub fn trading_between(a: i64, b: i64) -> bool {
    if b <= a {
        return false;
    }
    if b - a > 4 * 86_400 {
        return true;
    }
    let mut d = berlin(a).date_naive();
    let end = berlin(b).date_naive();
    loop {
        if let Some((s, e)) = session(d) {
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

pub fn now() -> i64 {
    Utc::now().timestamp()
}

pub fn market_open(t: i64) -> bool {
    session(berlin(t).date_naive()).is_some_and(|(s, e)| t >= s && t < e)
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
        let out = aggregate(&bars, Candle::H4);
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
        let out = aggregate(&bars, Candle::W1);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].c, 6.0); // Sunday 29.11 still belongs to the first ISO week
    }

    #[test]
    fn weekend_has_no_trading() {
        let sat = session_start(NaiveDate::from_ymd_opt(2026, 11, 28).unwrap());
        assert!(!trading_between(sat, sat + 86_400));
        let fri = session_start(NaiveDate::from_ymd_opt(2026, 11, 27).unwrap());
        assert!(trading_between(fri, fri + 3600));
        assert!(!trading_between(fri + 9 * 3600, fri + 20 * 3600)); // 18:00 Friday to Saturday 05:00
    }

    #[test]
    fn daily_bars_normalize_to_session_start() {
        let fri = session_start(NaiveDate::from_ymd_opt(2026, 11, 27).unwrap());
        assert_eq!(Res::D1.normalize(fri + 5 * 3600 + 17), fri);
        assert_eq!(Res::M15.normalize(fri + 1000), fri + 900);
    }
}
