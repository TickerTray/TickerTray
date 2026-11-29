//! Indicators used by both the charts and the alerts, so the two never disagree. Output is aligned with the input
//! (None during warm-up).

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
}
