//! Alert rules on daily closes (owner-approved set, `docs/research-alerts.md`; event rates measured with
//! `scripts/alert_frequency.py`, whose logic the rules follow). Every alert is information, never advice, and every
//! rule with a direction treats both directions alike: the text names the move, the reference point and one line of
//! context from the ticker's own history.
//!
//! The automatic rules replay the stored history with their state machine. Only an event on the last (current) bar
//! notifies, and the same replay gives the context counts. `sent` remembers notified episodes, so a live daily close
//! that crosses a threshold and back during the day notifies once. The user's own prices keep an armed flag each.
//! State and the log of the last 100 alerts live in `alarms.json` in the app data folder.

use crate::indicators::{sma, std_dev};
use crate::series::{berlin_date, Bar};
use crate::settings::{Alarms, Instrument};
use chrono::{Datelike, Duration, NaiveDate};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

const DAY: i64 = 86_400;
const YEAR: f64 = 365.25 * 86_400.0;
/// Years of history behind the context lines ("2 times in the last 5 years").
const CONTEXT_YEARS: f64 = 5.0;
/// First bar a rule looks at: the volatility needs more than 30 daily returns (as in the script).
const WARM: usize = 32;
/// Daily returns behind the volatility: one trading year.
const VOL_WINDOW: usize = 250;
/// Yearly volatility of a broad equity ETF in percent; levels scale by max(1, volatility / this).
const BASE_VOL: f64 = 18.0;
/// Levels of "down from the high" before scaling, in percent.
const DOWN_LEVELS: [f64; 3] = [10.0, 20.0, 30.0];
/// Fall from the peak (before scaling) after which reaching the peak again is "back at the high".
const BACK_FALL: f64 = 10.0;
/// Standard deviations that make a move unusual.
const SIGMAS: f64 = 3.0;
/// Trading days between two "unusual day" alerts of one ticker.
const DAY_COOLDOWN: usize = 5;
/// Trading days between two "big week" (or "big month") alerts of one ticker.
const MOVE_COOLDOWN: usize = 21;
/// Days a "back at the high" stays worth a mention in the savings-plan note.
const BACK_RECENT_DAYS: i64 = 31;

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
    /// Short form for a notification that combines several alerts ("MSCI World fell 4.1 %").
    #[serde(default)]
    pub short: String,
    pub value: f64,
    #[serde(default)]
    pub read: bool,
}

#[derive(Serialize, Deserialize, Default, Debug)]
#[serde(default)]
pub struct AlarmState {
    /// Price alerts: false = fired and waiting to re-arm; a missing key is armed.
    pub armed: HashMap<String, bool>,
    /// Notified episodes of the automatic rules (key -> bar start), so each notifies once.
    pub sent: HashMap<String, i64>,
    pub log: Vec<AlarmEvent>,
}

/// One notification for a whole evaluation pass.
#[derive(Debug, PartialEq)]
pub struct Note {
    pub title: String,
    pub body: String,
}

/// Several alerts in one pass (a crash day across the watchlist) become one notification; each stays in the log.
pub fn note(fired: &[AlarmEvent]) -> Option<Note> {
    const SHOW: usize = 6;
    match fired {
        [] => None,
        [e] => Some(Note { title: e.name.clone(), body: e.text.clone() }),
        _ => {
            let parts: Vec<&str> = fired.iter().take(SHOW).map(|e| if e.short.is_empty() { e.text.trim_end_matches('.') } else { e.short.as_str() }).collect();
            let more = fired.len().saturating_sub(SHOW);
            let body = if more > 0 { format!("{}, and {more} more.", parts.join(", ")) } else { format!("{}.", parts.join(", ")) };
            Some(Note { title: format!("{} alerts", fired.len()), body })
        }
    }
}

/// What the savings-plan note needs from one ticker.
struct Status {
    name: String,
    /// Drawdown and the time of the high while a "down from the high" level is active.
    down: Option<(f64, i64)>,
    /// Bar time of a recent "back at the high".
    back: Option<i64>,
}

/// One event found by replaying a rule over the history.
struct Hit {
    i: usize,
    rule: &'static str,
    /// Episode key: an episode notifies once. With a cooldown it is a slot per rule instead.
    key: String,
    /// Trading days that must pass between two notifications of this key (0: once per key).
    cooldown: usize,
    value: f64,
    text: String,
    short: String,
}

/// Daily closes of one ticker with the per-bar volatility the rules share.
struct Hist<'a> {
    name: &'a str,
    t: Vec<i64>,
    c: Vec<f64>,
    /// Standard deviation of up to 250 daily returns before bar i (None while 30 or fewer).
    sd: Vec<Option<f64>>,
    /// Level factor max(1, yearly volatility / 18 %).
    f: Vec<f64>,
    today: NaiveDate,
}

impl<'a> Hist<'a> {
    fn new(name: &'a str, daily: &[Bar], now: i64) -> Self {
        let bars: Vec<&Bar> = daily.iter().filter(|b| b.c.is_finite() && b.c > 0.0).collect();
        let t: Vec<i64> = bars.iter().map(|b| b.t).collect();
        let c: Vec<f64> = bars.iter().map(|b| b.c).collect();
        let rets: Vec<f64> = c.windows(2).map(|w| w[1] / w[0] - 1.0).collect();
        // bar i's own return is rets[i - 1]; the window ends with the return before it
        let sd: Vec<Option<f64>> = (0..c.len())
            .map(|i| {
                let end = i.saturating_sub(1);
                let hist = &rets[end.saturating_sub(VOL_WINDOW)..end];
                (hist.len() > 30).then(|| std_dev(hist))
            })
            .collect();
        let f = sd.iter().map(|s| s.map_or(1.0, |s| (s * 252f64.sqrt() * 100.0 / BASE_VOL).max(1.0))).collect();
        Hist { name, t, c, sd, f, today: berlin_date(now) }
    }
    fn n(&self) -> usize {
        self.c.len()
    }
    /// First bar inside the context window that ends at bar i.
    fn since(&self, i: usize) -> usize {
        let from = self.t[i] - (CONTEXT_YEARS * YEAR) as i64;
        self.t.partition_point(|&x| x < from)
    }
    /// Years of history behind bar i's context line, at most five.
    fn years(&self, i: usize) -> f64 {
        ((self.t[i] - self.t[WARM.min(i)]) as f64 / YEAR).min(CONTEXT_YEARS)
    }
    /// How many of `earlier` (bar indexes) lie in bar i's context window.
    fn count_before(&self, earlier: &[usize], i: usize) -> usize {
        let from = self.since(i);
        earlier.iter().filter(|&&j| j >= from && j < i).count()
    }
    /// "today", "on Friday" or "on 3 March" for bar i.
    fn when(&self, i: usize) -> String {
        let d = berlin_date(self.t[i]);
        let ago = (self.today - d).num_days();
        if ago == 0 {
            "today".into()
        } else if (1..7).contains(&ago) {
            format!("on {}", d.format("%A"))
        } else {
            format!("on {}", d.format("%-d %B"))
        }
    }
}

fn date_text(t: i64, reference: i64) -> String {
    let d = berlin_date(t);
    if d.year() == berlin_date(reference).year() {
        d.format("%-d %B").to_string()
    } else {
        d.format("%-d %B %Y").to_string()
    }
}

fn plural(n: u32, unit: &str) -> String {
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

/// "3 weeks", "7 months", "2 years".
fn duration_text(secs: i64) -> String {
    let d = secs as f64 / DAY as f64;
    if d < 45.0 {
        plural((d / 7.0).round().max(1.0) as u32, "week")
    } else if d < 730.0 {
        plural((d / 30.44).round() as u32, "month")
    } else {
        plural((d / 365.25).round() as u32, "year")
    }
}

/// "in the last 5 years", "in the last year".
fn period(years: f64) -> String {
    match years.round().max(1.0) as u32 {
        1 => "in the last year".into(),
        n => format!("in the last {n} years"),
    }
}

/// Too little history for a fair context line.
fn short_history(years: f64) -> bool {
    years < 0.75
}

fn times(n: usize) -> String {
    if n == 1 { "once".into() } else { format!("{n} times") }
}

/// Context for "down from the high": how often the ticker was this far down before.
fn down_context(count: usize, years: f64) -> String {
    if short_history(years) {
        return String::new();
    }
    let p = period(years);
    if count == 0 { format!(" It was not this far down {p}.") } else { format!(" It was this far down {} {p}.", times(count)) }
}

/// Context for moves: how often a move this size happened, per year.
fn rate_context(count: usize, years: f64) -> String {
    if short_history(years) {
        return String::new();
    }
    if count == 0 {
        return format!(" There was no move this size {}.", period(years));
    }
    let r = count as f64 / years;
    if r >= 1.5 {
        format!(" A move this size happens about {} times a year.", r.round())
    } else if r >= 0.75 || (1.0 / r).round() <= 1.0 {
        " A move this size happens about once a year.".into()
    } else {
        format!(" A move this size happens about once every {} years.", (1.0 / r).round())
    }
}

/// "rose 4.2 %" or "fell 4.2 %" for a return r (fraction).
fn moved(r: f64) -> String {
    format!("{} {:.1} %", if r >= 0.0 { "rose" } else { "fell" }, r.abs() * 100.0)
}

/// Price in the ticker's currency, machine-independent: whole numbers without decimals, else two.
fn price_text(v: f64, currency: &str) -> String {
    let n = if (v - v.round()).abs() < 1e-9 { format!("{v:.0}") } else { format!("{v:.2}") };
    if currency.is_empty() { n } else { format!("{n} {currency}") }
}

/// Down from the high: 10 / 20 / 30 % (times the volatility factor) below the highest close of the last 253 bars.
/// Only the deepest newly reached level notifies; a level re-arms when the drawdown is back under half of it.
/// Also returns the drawdown and the high's time while the first level is active.
fn down_from_high(h: &Hist) -> (Vec<Hit>, Option<(f64, i64)>) {
    let mut hits = Vec::new();
    let mut armed = [true; 3];
    // the episode of a level starts when it (re-)armed; 0 = armed since the history starts
    let mut armed_at = [0i64; 3];
    let mut reached: [Vec<usize>; 3] = Default::default();
    let (mut dd, mut hi_t) = (0.0, 0);
    for i in WARM.min(h.n())..h.n() {
        let lo = i.saturating_sub(252);
        let hi_i = (lo..=i).fold(lo, |b, j| if h.c[j] > h.c[b] { j } else { b });
        dd = (1.0 - h.c[i] / h.c[hi_i]) * 100.0;
        hi_t = h.t[hi_i];
        let mut deepest = None;
        for (k, l) in DOWN_LEVELS.iter().enumerate() {
            let lvl = l * h.f[i];
            if dd >= lvl && armed[k] {
                armed[k] = false;
                reached[k].push(i);
                deepest = Some(k);
            } else if dd < lvl / 2.0 && !armed[k] {
                armed[k] = true;
                armed_at[k] = h.t[i];
            }
        }
        if let Some(k) = deepest {
            let before = h.count_before(&reached[k], i);
            hits.push(Hit {
                i,
                rule: "down_from_high",
                key: format!("down|{}|{}", DOWN_LEVELS[k], armed_at[k]),
                cooldown: 0,
                value: dd,
                text: format!("{} is {dd:.0} % below its high of {}.{}", h.name, date_text(hi_t, h.t[i]), down_context(before, h.years(i))),
                short: format!("{} {dd:.0} % below its high", h.name),
            });
        }
    }
    (hits, (!armed[0]).then_some((dd, hi_t)))
}

/// Back at the high: the close reaches the previous peak again after a fall of at least 10 % (times the
/// volatility factor of the day) from it.
fn back_at_high(h: &Hist) -> Vec<Hit> {
    let mut hits = Vec::new();
    let Some(&first) = h.c.first() else { return hits };
    let (mut peak, mut peak_i, mut worst, mut worst_scaled) = (first, 0, 0.0f64, 0.0f64);
    for i in 1..h.n() {
        if h.c[i] >= peak {
            if i >= WARM && worst_scaled >= BACK_FALL {
                hits.push(Hit {
                    i,
                    rule: "back_at_high",
                    key: format!("back|{}", h.t[peak_i]),
                    cooldown: 0,
                    value: worst,
                    text: format!("{} is back at its high, {} after falling {worst:.0} %.", h.name, duration_text(h.t[i] - h.t[peak_i])),
                    short: format!("{} back at its high", h.name),
                });
            }
            (peak, peak_i, worst, worst_scaled) = (h.c[i], i, 0.0, 0.0);
        } else {
            let dd = (1.0 - h.c[i] / peak) * 100.0;
            worst = worst.max(dd);
            worst_scaled = worst_scaled.max(dd / h.f[i]);
        }
    }
    hits
}

/// Unusual day: today's return beyond 3 standard deviations of the previous 250 daily returns, either direction,
/// at most once per 5 trading days.
fn unusual_day(h: &Hist) -> Vec<Hit> {
    let mut hits = Vec::new();
    let mut at: Vec<usize> = Vec::new();
    for i in WARM.min(h.n())..h.n() {
        let Some(sd) = h.sd[i].filter(|&s| s > 0.0) else { continue };
        let r = h.c[i] / h.c[i - 1] - 1.0;
        if r.abs() > SIGMAS * sd && at.last().map_or(true, |&l| i - l >= DAY_COOLDOWN) {
            let before = h.count_before(&at, i);
            hits.push(Hit {
                i,
                rule: "unusual_day",
                key: "day".into(),
                cooldown: DAY_COOLDOWN,
                value: r * 100.0,
                text: format!("{} {} {}.{}", h.name, moved(r), h.when(i), rate_context(before, h.years(i))),
                short: format!("{} {}", h.name, moved(r)),
            });
            at.push(i);
        }
    }
    hits
}

/// Big week or month: the 5-day (21-day) return beyond 3 standard deviations of the 5-day (21-day) returns of the
/// previous 250 bars, either direction, at most once per 21 trading days for each length.
fn big_move(h: &Hist) -> Vec<Hit> {
    let mut hits = Vec::new();
    for (len, rule, word) in [(5usize, "big_week", "week"), (21, "big_month", "month")] {
        if h.n() <= len {
            continue;
        }
        let r: Vec<f64> = (0..h.n()).map(|i| if i >= len { h.c[i] / h.c[i - len] - 1.0 } else { 0.0 }).collect();
        let mut at: Vec<usize> = Vec::new();
        for i in WARM.max(len + 31)..h.n() {
            let sd = std_dev(&r[(i - VOL_WINDOW.min(i)).max(len)..i]);
            if sd > 0.0 && r[i].abs() > SIGMAS * sd && at.last().map_or(true, |&l| i - l >= MOVE_COOLDOWN) {
                let before = h.count_before(&at, i);
                hits.push(Hit {
                    i,
                    rule,
                    key: rule.into(),
                    cooldown: MOVE_COOLDOWN,
                    value: r[i] * 100.0,
                    text: format!("{} {} over the last {word}.{}", h.name, moved(r[i]), rate_context(before, h.years(i))),
                    short: format!("{} {} in a {word}", h.name, moved(r[i])),
                });
                at.push(i);
            }
        }
    }
    hits
}

/// Monthly trend check: at the first close of a month, compare the close with the average of the last 10 month-end
/// closes; notify when it is on the other side than at last month's check.
fn trend_month(h: &Hist) -> Vec<Hit> {
    let mut hits = Vec::new();
    let mut ends: Vec<f64> = Vec::new();
    let mut prev: Option<bool> = None;
    for i in 1..h.n() {
        let (a, b) = (berlin_date(h.t[i - 1]), berlin_date(h.t[i]));
        if (a.year(), a.month()) == (b.year(), b.month()) {
            continue;
        }
        ends.push(h.c[i - 1]);
        if ends.len() < 10 {
            continue;
        }
        let avg = ends[ends.len() - 10..].iter().sum::<f64>() / 10.0;
        let above = h.c[i] > avg;
        if prev.is_some_and(|p| p != above) {
            let (now_side, was) = if above { ("above", "below") } else { ("below", "above") };
            hits.push(Hit {
                i,
                rule: "trend_month",
                key: format!("trend|{}", b.format("%Y-%m")),
                cooldown: 0,
                value: (h.c[i] / avg - 1.0) * 100.0,
                text: format!("{} moved {now_side} its average of the last 10 months. A month ago it was {was} it.", h.name),
                short: format!("{} {now_side} its 10-month average", h.name),
            });
        }
        prev = Some(above);
    }
    hits
}

/// 200-day average crossing, either direction: the close crosses the same 200-day average the chart draws.
fn avg200(h: &Hist) -> Vec<Hit> {
    let mut hits = Vec::new();
    let s = sma(&h.c, 200);
    // the episode of a direction starts at the last crossing the other way
    let mut last_t = [0i64; 2];
    for i in 1..h.n() {
        let (Some(a), Some(b)) = (s[i - 1], s[i]) else { continue };
        let up = h.c[i - 1] <= a && h.c[i] > b;
        let down = h.c[i - 1] >= a && h.c[i] < b;
        if !(up || down) {
            continue;
        }
        let (dir, side) = if up { (0, "above") } else { (1, "below") };
        hits.push(Hit {
            i,
            rule: "avg200",
            key: format!("avg200|{side}|{}", last_t[1 - dir]),
            cooldown: 0,
            value: (h.c[i] / b - 1.0) * 100.0,
            text: format!("{} moved {side} its 200-day average.", h.name),
            short: format!("{} {side} its 200-day average", h.name),
        });
        last_t[dir] = h.t[i];
    }
    hits
}

impl AlarmState {
    pub fn path(data_dir: &Path) -> PathBuf {
        data_dir.join("alarms.json")
    }
    pub fn load(data_dir: &Path) -> AlarmState {
        let mut st: AlarmState = std::fs::read_to_string(Self::path(data_dir)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        st.migrate();
        st
    }
    /// State written before the current rule set: RSI entries leave the log, the old one-sided price key becomes the
    /// lower price, and flags of removed rules go.
    fn migrate(&mut self) {
        self.log.retain(|e| e.rule != "rsi");
        self.armed = std::mem::take(&mut self.armed)
            .into_iter()
            .map(|(k, v)| (k.replace("|level|", "|below|"), v))
            .filter(|(k, _)| k.contains("|below|") || k.contains("|above|"))
            .collect();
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

    /// Evaluate every rule for every listed ticker (with its daily bars, oldest first) and the savings-plan note;
    /// returns the alerts that fired now. Each is logged on its own; `note` combines them for delivery.
    pub fn evaluate_all(&mut self, items: &[(Instrument, Vec<Bar>)], cfg: &Alarms, now: i64) -> Vec<AlarmEvent> {
        let mut fired = Vec::new();
        let mut status = Vec::new();
        for (inst, daily) in items {
            fired.extend(self.evaluate(inst, daily, cfg, now, &mut status));
        }
        fired.extend(self.savings_note(&status, cfg, now));
        // keep the state small: price flags only for prices still set, episodes for about a year
        let keep: HashSet<String> = cfg
            .levels
            .iter()
            .flat_map(|(id, p)| [p.below.map(|v| format!("{id}|below|{v}")), p.above.map(|v| format!("{id}|above|{v}"))])
            .flatten()
            .collect();
        self.armed.retain(|k, _| keep.contains(k));
        self.sent.retain(|_, &mut t| t >= now - 400 * DAY);
        self.log.extend(fired.iter().cloned());
        let extra = self.log.len().saturating_sub(100);
        self.log.drain(..extra);
        fired
    }

    fn evaluate(&mut self, inst: &Instrument, daily: &[Bar], cfg: &Alarms, now: i64, status: &mut Vec<Status>) -> Vec<AlarmEvent> {
        let mut fired = Vec::new();
        let h = Hist::new(&inst.name, daily, now);
        let Some(last) = h.n().checked_sub(1) else { return fired };
        let id = inst.id.as_str();
        let event = |rule: &str, text: String, short: String, value: f64| AlarmEvent {
            at: now,
            bar_t: h.t[last],
            id: id.to_string(),
            name: inst.name.clone(),
            rule: rule.into(),
            text,
            short,
            value,
            read: false,
        };

        // automatic rules: "down" and "back" always run, the savings-plan note reads their state
        let (down, active) = down_from_high(&h);
        let back = back_at_high(&h);
        let recent_back = back.last().filter(|x| h.t[x.i] >= now - BACK_RECENT_DAYS * DAY).map(|x| h.t[x.i]);
        status.push(Status { name: inst.name.clone(), down: active, back: recent_back });
        let mut hits = Vec::new();
        if cfg.down_from_high {
            hits.extend(down);
        }
        if cfg.back_at_high {
            hits.extend(back);
        }
        if cfg.unusual_day {
            hits.extend(unusual_day(&h));
        }
        if cfg.big_move {
            hits.extend(big_move(&h));
        }
        if cfg.trend_month {
            hits.extend(trend_month(&h));
        }
        if cfg.avg200 {
            hits.extend(avg200(&h));
        }
        for x in hits.into_iter().filter(|x| x.i == last) {
            let key = format!("{id}|{}", x.key);
            let blocked = match self.sent.get(&key) {
                None => false,
                Some(&t) if x.cooldown > 0 => h.t.iter().filter(|&&b| b > t).count() < x.cooldown,
                Some(_) => true,
            };
            if blocked {
                continue;
            }
            self.sent.insert(key, h.t[last]);
            fired.push(event(x.rule, x.text, x.short, x.value));
        }

        // the user's own prices: lower re-arms 1 % above it, upper 1 % below it
        if let Some(p) = cfg.levels.get(id) {
            let close = h.c[last];
            let cur = inst.currency.as_deref().unwrap_or("");
            if let Some(lv) = p.below {
                let k = format!("{id}|below|{lv}");
                if close <= lv && self.is_armed(&k) {
                    self.armed.insert(k, false);
                    let px = price_text(lv, cur);
                    fired.push(event("price_below", format!("{} fell below your {px}.", inst.name), format!("{} below your {px}", inst.name), close));
                } else if close > lv * 1.01 {
                    self.armed.insert(k, true);
                }
            }
            if let Some(lv) = p.above {
                let k = format!("{id}|above|{lv}");
                if close >= lv && self.is_armed(&k) {
                    self.armed.insert(k, false);
                    let px = price_text(lv, cur);
                    fired.push(event("price_above", format!("{} rose above your {px}.", inst.name), format!("{} above your {px}", inst.name), close));
                } else if close < lv * 0.99 {
                    self.armed.insert(k, true);
                }
            }
        }
        fired
    }

    /// Two days before the savings plan day, one note on the tickers that are down from or back at their high. It
    /// states where they stand and gives no advice.
    fn savings_note(&mut self, status: &[Status], cfg: &Alarms, now: i64) -> Option<AlarmEvent> {
        if !cfg.savings_plan {
            return None;
        }
        let plan = berlin_date(now) + Duration::days(2);
        if plan.day() != cfg.savings_day.clamp(1, 28) {
            return None;
        }
        let key = format!("savings|{plan}");
        if self.sent.contains_key(&key) {
            return None;
        }
        let parts: Vec<String> = status
            .iter()
            .filter_map(|s| match (s.down, s.back) {
                (Some((dd, hi_t)), _) => Some(format!("{} is {dd:.0} % below its high of {}.", s.name, date_text(hi_t, now))),
                (None, Some(_)) => Some(format!("{} is back at its high.", s.name)),
                _ => None,
            })
            .collect();
        if parts.is_empty() {
            return None;
        }
        self.sent.insert(key, now);
        let day = plan.format("%-d %B");
        Some(AlarmEvent {
            at: now,
            bar_t: now,
            id: "savings".into(),
            name: "Savings plan".into(),
            rule: "savings".into(),
            text: format!("Your savings plan runs on {day}. {}", parts.join(" ")),
            short: format!("Your savings plan runs on {day}"),
            value: 0.0,
            read: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::series::session_start;
    use crate::settings::PriceLevels;

    const T0: i64 = 1_767_600_000; // 2026-01-05, about the first test bar

    fn daily(closes: &[f64]) -> Vec<Bar> {
        let d0 = NaiveDate::from_ymd_opt(2026, 1, 5).unwrap();
        closes.iter().enumerate().map(|(i, &c)| Bar { t: session_start(d0) + i as i64 * DAY, o: c, h: c, l: c, c, v: 1.0 }).collect()
    }

    fn inst() -> Instrument {
        crate::settings::presets().remove(0) // MSCI World, EUR
    }

    /// Only the named rules on.
    fn only(f: impl FnOnce(&mut Alarms)) -> Alarms {
        let mut a = Alarms { down_from_high: false, back_at_high: false, unusual_day: false, ..Alarms::default() };
        f(&mut a);
        a
    }

    /// Evaluate the current series as the app does, an hour after its last bar opened.
    fn eval(st: &mut AlarmState, cfg: &Alarms, c: &[f64]) -> Vec<AlarmEvent> {
        let bars = daily(c);
        let now = bars.last().map_or(T0, |b| b.t + 3600);
        st.evaluate_all(&[(inst(), bars)], cfg, now)
    }

    /// Add closes one day at a time, evaluating after each, and collect what fired.
    fn feed(st: &mut AlarmState, cfg: &Alarms, c: &mut Vec<f64>, new: impl IntoIterator<Item = f64>) -> Vec<AlarmEvent> {
        let mut out = Vec::new();
        for v in new {
            c.push(v);
            out.extend(eval(st, cfg, c));
        }
        out
    }

    /// Straight line from the last close to `to` in `steps` days.
    fn ramp(c: &[f64], to: f64, steps: usize) -> Vec<f64> {
        let from = *c.last().unwrap();
        (1..=steps).map(|k| from + (to - from) * k as f64 / steps as f64).collect()
    }

    /// Calm market: `n` days alternating by 0.5 %.
    fn calm(n: usize) -> Vec<f64> {
        (0..n).map(|i| if i % 2 == 0 { 100.0 } else { 100.5 }).collect()
    }

    /// Continue the 0.5 % alternation for `n` days from the last close.
    fn wiggle(c: &[f64], n: usize) -> Vec<f64> {
        let base = *c.last().unwrap();
        (1..=n).map(|k| if k % 2 == 1 { base * 1.005 } else { base }).collect()
    }

    #[test]
    fn down_from_high_fires_once_then_rearms() {
        let cfg = only(|a| a.down_from_high = true);
        let mut st = AlarmState::default();
        let mut c = vec![100.0; 320];
        let f = feed(&mut st, &cfg, &mut c, ramp(&[100.0], 84.0, 16));
        assert_eq!(f.len(), 1, "{f:?}");
        assert_eq!(f[0].rule, "down_from_high");
        assert!((10.0..12.0).contains(&f[0].value), "{}", f[0].value);
        assert!(f[0].text.starts_with(&format!("MSCI World is {:.0} % below its high of ", f[0].value)), "{}", f[0].text);
        assert!(f[0].text.ends_with("It was not this far down in the last year."), "{}", f[0].text);
        assert!(eval(&mut st, &cfg, &c).is_empty(), "fires only once");
        // back up to 3 % below: level 10 re-arms; down to 11 % below: it fires again, with the first time as context
        let up = ramp(&c, 97.0, 13);
        assert!(feed(&mut st, &cfg, &mut c, up).is_empty());
        let down = ramp(&c, 89.0, 8);
        let f = feed(&mut st, &cfg, &mut c, down);
        assert_eq!(f.len(), 1, "{f:?}");
        assert!(f[0].text.ends_with("It was this far down once in the last year."), "{}", f[0].text);
    }

    #[test]
    fn down_from_high_notifies_only_the_deepest_level() {
        let cfg = only(|a| a.down_from_high = true);
        let mut st = AlarmState::default();
        let mut c = vec![100.0; 300];
        let f = feed(&mut st, &cfg, &mut c, [75.0]);
        assert_eq!(f.len(), 1);
        assert!(f[0].text.starts_with("MSCI World is 25 % below its high"), "{}", f[0].text);
        assert_eq!(f[0].short, "MSCI World 25 % below its high");
        assert!(st.sent.keys().any(|k| k.contains("|down|20|")));
        assert!(feed(&mut st, &cfg, &mut c, [76.0, 74.0]).is_empty(), "levels 10 and 20 stay fired");
    }

    #[test]
    fn down_from_high_scales_with_volatility() {
        let cfg = only(|a| a.down_from_high = true);
        // a wild ticker: daily swings of 4 % (yearly volatility about 63 %, levels about 35 / 71 / 106 %)
        let wild: Vec<f64> = (0..300).map(|i| if i % 2 == 0 { 100.0 } else { 104.0 }).collect();
        let mut st = AlarmState::default();
        let mut c = wild.clone();
        assert!(feed(&mut st, &cfg, &mut c, [78.0]).is_empty(), "25 % is ordinary for this ticker");
        let mut st = AlarmState::default();
        let mut c = wild;
        let f = feed(&mut st, &cfg, &mut c, [60.0]);
        assert_eq!(f.len(), 1);
        assert!(f[0].text.starts_with("MSCI World is 42 % below its high"), "{}", f[0].text);
        // the same 25 % fall fires on a calm ticker
        let mut st = AlarmState::default();
        let mut c = vec![104.0; 300];
        assert_eq!(feed(&mut st, &cfg, &mut c, [78.0]).len(), 1);
    }

    #[test]
    fn back_at_high_after_a_fall() {
        let cfg = only(|a| a.back_at_high = true);
        let mut st = AlarmState::default();
        let mut c = vec![100.0; 300];
        // a 5 % fall and recovery is no event
        assert!(feed(&mut st, &cfg, &mut c, ramp(&[100.0], 95.0, 5).into_iter().chain(ramp(&[95.0], 100.0, 5))).is_empty());
        // a 12 % fall and recovery is
        let mut f = feed(&mut st, &cfg, &mut c, ramp(&[100.0], 88.0, 12));
        f.extend(feed(&mut st, &cfg, &mut c, ramp(&[88.0], 100.0, 12)));
        assert_eq!(f.len(), 1, "{f:?}");
        assert_eq!(f[0].text, "MSCI World is back at its high, 3 weeks after falling 12 %.");
        assert!(eval(&mut st, &cfg, &c).is_empty(), "fires only once");
    }

    #[test]
    fn unusual_day_both_directions_with_cooldown() {
        let cfg = only(|a| a.unusual_day = true);
        let mut st = AlarmState::default();
        let mut c = calm(330);
        let quiet = wiggle(&c, 4);
        assert!(feed(&mut st, &cfg, &mut c, quiet).is_empty(), "ordinary days are quiet");
        let up = c.last().unwrap() * 1.042;
        let f = feed(&mut st, &cfg, &mut c, [up]);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].text, "MSCI World rose 4.2 % today. There was no move this size in the last year.");
        assert_eq!(f[0].short, "MSCI World rose 4.2 %");
        assert!(eval(&mut st, &cfg, &c).is_empty(), "once per day");
        // another big day two days later: inside the 5-day cooldown
        let mut next = wiggle(&c, 2);
        next.push(next.last().unwrap() * 1.05);
        assert!(feed(&mut st, &cfg, &mut c, next).is_empty(), "at most once per 5 trading days");
        // a big fall a week later fires, with the first one as context
        let mut next = wiggle(&c, 6);
        next.push(next.last().unwrap() * 0.95);
        let f = feed(&mut st, &cfg, &mut c, next);
        assert_eq!(f.len(), 1, "{f:?}");
        assert!(f[0].text.starts_with("MSCI World fell 5.0 % today. A move this size happens about"), "{}", f[0].text);
    }

    #[test]
    fn unusual_day_cooldown_holds_when_the_live_close_moves_back() {
        let cfg = only(|a| a.unusual_day = true);
        let mut st = AlarmState::default();
        let mut c = calm(330);
        let up = c.last().unwrap() * 1.04;
        assert_eq!(feed(&mut st, &cfg, &mut c, [up]).len(), 1);
        // the day closes calm after all (the replay no longer sees an event), and the next day is big again
        *c.last_mut().unwrap() = c[c.len() - 2] * 1.005;
        let up = c.last().unwrap() * 1.04;
        assert!(feed(&mut st, &cfg, &mut c, [up]).is_empty(), "the notified slot still counts");
    }

    #[test]
    fn my_prices_fire_and_rearm() {
        let id = inst().id;
        let cfg = only(|a| {
            a.levels.insert(id.clone(), PriceLevels { below: Some(95.5), above: Some(110.0) });
        });
        let mut st = AlarmState::default();
        let mut c = vec![100.0; 40];
        assert!(feed(&mut st, &cfg, &mut c, [99.0, 96.0]).is_empty());
        let f = feed(&mut st, &cfg, &mut c, [95.0]);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].text, "MSCI World fell below your 95.50 EUR.");
        assert_eq!(f[0].rule, "price_below");
        assert!(feed(&mut st, &cfg, &mut c, [94.0, 96.0]).is_empty(), "96 is not 1 % above: still waiting");
        assert!(feed(&mut st, &cfg, &mut c, [97.0]).is_empty(), "re-armed");
        assert_eq!(feed(&mut st, &cfg, &mut c, [95.0]).len(), 1, "fires again");
        assert!(feed(&mut st, &cfg, &mut c, [100.0, 109.0]).is_empty());
        let f = feed(&mut st, &cfg, &mut c, [111.0]);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].text, "MSCI World rose above your 110 EUR.");
        assert!(feed(&mut st, &cfg, &mut c, [112.0, 109.5]).is_empty(), "109.5 is not 1 % below");
        assert!(feed(&mut st, &cfg, &mut c, [108.0]).is_empty(), "re-armed");
        assert_eq!(feed(&mut st, &cfg, &mut c, [110.0]).len(), 1, "fires again");
    }

    #[test]
    fn big_week_fires_once_per_window() {
        let cfg = only(|a| a.big_move = true);
        let mut st = AlarmState::default();
        let mut c = calm(330);
        let quiet = wiggle(&c, 6);
        assert!(feed(&mut st, &cfg, &mut c, quiet).is_empty());
        let mut down = Vec::new();
        let mut x = *c.last().unwrap();
        for _ in 0..10 {
            x *= 0.98;
            down.push(x);
        }
        let f = feed(&mut st, &cfg, &mut c, down);
        let weeks: Vec<_> = f.iter().filter(|e| e.rule == "big_week").collect();
        assert_eq!(weeks.len(), 1, "{f:?}");
        assert!(weeks[0].text.contains("fell") && weeks[0].text.contains("over the last week."), "{}", weeks[0].text);
        assert!(f.iter().filter(|e| e.rule == "big_month").count() <= 1);
    }

    #[test]
    fn monthly_trend_check_notifies_a_cross() {
        let cfg = only(|a| a.trend_month = true);
        let mut st = AlarmState::default();
        let mut c: Vec<f64> = (0..400).map(|i| 100.0 * 1.001f64.powi(i)).collect();
        assert!(eval(&mut st, &cfg, &c).is_empty());
        let low = c.last().unwrap() * 0.7;
        let f = feed(&mut st, &cfg, &mut c, vec![low; 40]);
        assert_eq!(f.len(), 1, "{f:?}");
        assert_eq!(f[0].text, "MSCI World moved below its average of the last 10 months. A month ago it was above it.");
    }

    #[test]
    fn avg200_crossing_both_directions() {
        let cfg = only(|a| a.avg200 = true);
        let mut st = AlarmState::default();
        let mut c: Vec<f64> = (0..260).map(|i| 100.0 * 1.001f64.powi(i)).collect();
        let low = c.last().unwrap() * 0.8;
        let f = feed(&mut st, &cfg, &mut c, [low]);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].text, "MSCI World moved below its 200-day average.");
        assert!(eval(&mut st, &cfg, &c).is_empty());
        let up: Vec<f64> = (1..=30).map(|k| low * 1.01f64.powi(k)).collect();
        let f = feed(&mut st, &cfg, &mut c, up);
        assert_eq!(f.len(), 1, "{f:?}");
        assert_eq!(f[0].text, "MSCI World moved above its 200-day average.");
    }

    #[test]
    fn savings_note_two_days_before_the_plan_day() {
        let cfg = Alarms { savings_plan: true, savings_day: 28, ..Alarms::default() };
        let mut st = AlarmState::default();
        let mut c = vec![100.0; 300];
        feed(&mut st, &cfg, &mut c, ramp(&[100.0], 85.0, 15));
        let bars = daily(&c);
        let at = |d: u32| NaiveDate::from_ymd_opt(2026, 11, d).unwrap().and_hms_opt(12, 0, 0).unwrap().and_utc().timestamp();
        let items = [(inst(), bars)];
        assert!(st.evaluate_all(&items, &cfg, at(25)).is_empty(), "not three days before");
        let f = st.evaluate_all(&items, &cfg, at(26));
        assert_eq!(f.len(), 1, "{f:?}");
        assert_eq!(f[0].rule, "savings");
        assert!(f[0].text.starts_with("Your savings plan runs on 28 November. MSCI World is 15 % below its high of "), "{}", f[0].text);
        assert!(st.evaluate_all(&items, &cfg, at(26)).is_empty(), "once");
        // nothing down or back: no note
        let mut st = AlarmState::default();
        assert!(st.evaluate_all(&[(inst(), daily(&[100.0; 300]))], &cfg, at(26)).is_empty());
    }

    #[test]
    fn calm_flat_market_is_quiet() {
        let cfg = Alarms { big_move: true, trend_month: true, avg200: true, ..Alarms::default() };
        let mut st = AlarmState::default();
        let mut c = vec![100.0; 300];
        assert!(feed(&mut st, &cfg, &mut c, vec![100.0; 60]).is_empty());
    }

    fn ev(name: &str, text: &str, short: &str) -> AlarmEvent {
        AlarmEvent { at: 0, bar_t: 0, id: name.into(), name: name.into(), rule: "x".into(), text: text.into(), short: short.into(), value: 0.0, read: false }
    }

    #[test]
    fn one_notification_per_pass() {
        assert_eq!(note(&[]), None);
        let one = ev("Gold", "Gold rose above your 110 EUR.", "Gold above your 110 EUR");
        assert_eq!(note(&[one.clone()]), Some(Note { title: "Gold".into(), body: "Gold rose above your 110 EUR.".into() }));
        let four = [
            ev("MSCI World", "", "MSCI World fell 4.1 %"),
            ev("Nasdaq 100", "", "Nasdaq 100 fell 5.2 %"),
            ev("S&P 500", "", "S&P 500 12 % below its high"),
            one,
        ];
        let n = note(&four).unwrap();
        assert_eq!(format!("{}: {}", n.title, n.body), "4 alerts: MSCI World fell 4.1 %, Nasdaq 100 fell 5.2 %, S&P 500 12 % below its high, Gold above your 110 EUR.");
        let many: Vec<AlarmEvent> = (0..8).map(|i| ev("X", "", &format!("X{i}"))).collect();
        assert_eq!(note(&many).unwrap().body, "X0, X1, X2, X3, X4, X5, and 2 more.");
    }

    #[test]
    fn old_alarm_state_migrates() {
        let old = r#"{"armed": {"IE00B4L5Y983|level|95": false, "IE00B4L5Y983|rsi": false, "IE00B4L5Y983|dd|10": false},
            "log": [{"at": 1, "bar_t": 1, "id": "a", "name": "A", "rule": "rsi", "text": "x", "value": 28.0},
                    {"at": 2, "bar_t": 2, "id": "a", "name": "A", "rule": "drawdown", "text": "y", "value": 12.0}]}"#;
        let mut st: AlarmState = serde_json::from_str(old).unwrap();
        st.migrate();
        assert_eq!(st.armed, HashMap::from([("IE00B4L5Y983|below|95".to_string(), false)]));
        assert_eq!(st.log.len(), 1);
        assert_eq!(st.log[0].rule, "drawdown");
    }
}
