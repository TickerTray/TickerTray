//! Indicators used by both the charts and the alerts, so the two never disagree. Output is aligned with the input
//! (None during warm-up).

/// Performance over 1 day, 1 week, 1 month and 1 year from daily bars (oldest first), in percent: the latest close
/// against the previous close (1D) and against the last close at least 7, 30 and 365 days before the latest bar.
/// None when the history is too short.
pub fn performance(daily: &[crate::series::Bar]) -> Vec<(&'static str, Option<f64>)> {
    let Some(last) = daily.last() else { return ["1D", "1W", "1M", "1Y"].map(|l| (l, None)).to_vec() };
    let change = |base: Option<f64>| base.filter(|b| *b > 0.0).map(|b| (last.c / b - 1.0) * 100.0);
    let back = |days: i64| daily.iter().rev().find(|b| b.t <= last.t - days * 86_400).map(|b| b.c);
    let prev = daily.len().checked_sub(2).map(|i| daily[i].c);
    vec![("1D", change(prev)), ("1W", change(back(7))), ("1M", change(back(30))), ("1Y", change(back(365)))]
}

pub fn sma(x: &[f64], n: usize) -> Vec<Option<f64>> {
    let mut out = vec![None; x.len()];
    if n == 0 {
        return out;
    }
    let mut sum = 0.0;
    for i in 0..x.len() {
        sum += x[i];
        if i >= n {
            sum -= x[i - n];
        }
        if i + 1 >= n {
            out[i] = Some(sum / n as f64);
        }
    }
    out
}

/// Bollinger bands (n, k standard deviations): (upper, lower).
pub fn bollinger(x: &[f64], n: usize, k: f64) -> (Vec<Option<f64>>, Vec<Option<f64>>) {
    let mid = sma(x, n);
    let mut up = vec![None; x.len()];
    let mut lo = vec![None; x.len()];
    for i in 0..x.len() {
        if let Some(m) = mid[i] {
            let var = x[i + 1 - n..=i].iter().map(|v| (v - m).powi(2)).sum::<f64>() / n as f64;
            let sd = var.sqrt();
            up[i] = Some(m + k * sd);
            lo[i] = Some(m - k * sd);
        }
    }
    (up, lo)
}

/// RSI with Wilder smoothing.
pub fn rsi(x: &[f64], n: usize) -> Vec<Option<f64>> {
    let mut out = vec![None; x.len()];
    if x.len() <= n || n == 0 {
        return out;
    }
    let (mut g, mut l) = (0.0, 0.0);
    for i in 1..=n {
        let d = x[i] - x[i - 1];
        if d > 0.0 { g += d } else { l -= d }
    }
    g /= n as f64;
    l /= n as f64;
    let val = |g: f64, l: f64| if l == 0.0 { 100.0 } else { 100.0 - 100.0 / (1.0 + g / l) };
    out[n] = Some(val(g, l));
    for i in n + 1..x.len() {
        let d = x[i] - x[i - 1];
        g = (g * (n as f64 - 1.0) + d.max(0.0)) / n as f64;
        l = (l * (n as f64 - 1.0) + (-d).max(0.0)) / n as f64;
        out[i] = Some(val(g, l));
    }
    out
}

/// Population standard deviation, as in `scripts/alert_frequency.py` (`statistics.pstdev`), which measured the alert rates.
pub fn std_dev(x: &[f64]) -> f64 {
    if x.len() < 2 {
        return 0.0;
    }
    let m = x.iter().sum::<f64>() / x.len() as f64;
    (x.iter().map(|v| (v - m).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sma_and_rsi() {
        let x = [1.0, 2.0, 3.0, 4.0, 5.0];
        assert_eq!(sma(&x, 3), vec![None, None, Some(2.0), Some(3.0), Some(4.0)]);
        let up: Vec<f64> = (0..30).map(|i| i as f64).collect();
        assert_eq!(rsi(&up, 14)[29], Some(100.0));
        let down: Vec<f64> = (0..30).map(|i| -(i as f64)).collect();
        assert!(rsi(&down, 14)[29].unwrap() < 1.0);
    }

    #[test]
    fn performance_over_day_week_month_year() {
        use crate::series::Bar;
        let day = 86_400;
        // a trading day every day for 400 days, the close rising by 1 a day from 100
        let daily: Vec<Bar> = (0..400).map(|i| Bar { t: i * day, o: 0.0, h: 0.0, l: 0.0, c: 100.0 + i as f64, v: 0.0 }).collect();
        let p = performance(&daily);
        let last = 499.0;
        let pct = |base: f64| Some((last / base - 1.0) * 100.0);
        assert_eq!(p, vec![("1D", pct(498.0)), ("1W", pct(492.0)), ("1M", pct(469.0)), ("1Y", pct(134.0))]);
        // a weekend gap: the week compares with the last close on or before 7 days back
        let gap: Vec<Bar> = [0, 2, 10].iter().map(|&d| Bar { t: d * day, o: 0.0, h: 0.0, l: 0.0, c: 100.0 + d as f64, v: 0.0 }).collect();
        assert_eq!(performance(&gap)[1], ("1W", Some((110.0 / 102.0 - 1.0) * 100.0)));
        // too short a history
        assert_eq!(performance(&daily[..10])[3], ("1Y", None));
        assert!(performance(&[]).iter().all(|(_, v)| v.is_none()));
    }
}
