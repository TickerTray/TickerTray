# How often would each alert rule fire? Daily closes of the last 5 years: the user's stored ETFs (read-only from the
# candle store) plus Bitcoin and Xetra-Gold from Yahoo. Prints events per year for each candidate rule.
import json, os, sqlite3, statistics, time, urllib.request

DB = os.path.join(os.environ["APPDATA"], "TickerTray", "candles.sqlite")
YEARS = 5
since = time.time() - YEARS * 365.25 * 86400 - 400 * 86400  # one extra year of warm-up for 52-week and 200-day windows


def stored():
    con = sqlite3.connect(f"file:{DB}?mode=ro", uri=True)
    out = {}
    for (inst,) in con.execute("SELECT DISTINCT inst FROM bars WHERE res='1d'"):
        out[inst] = [(t, c) for t, c in con.execute("SELECT t, c FROM bars WHERE inst=? AND res='1d' AND t>=? ORDER BY t", (inst, since))]
    return out


def yahoo(sym):
    req = urllib.request.Request(f"https://query1.finance.yahoo.com/v8/finance/chart/{sym}?interval=1d&range=6y", headers={"User-Agent": "Mozilla/5.0"})
    r = json.load(urllib.request.urlopen(req, timeout=20))["chart"]["result"][0]
    return [(t, c) for t, c in zip(r["timestamp"], r["indicators"]["quote"][0]["close"]) if c]


def rsi(closes, n=14):
    out = [None] * len(closes)
    gains = losses = 0.0
    for i in range(1, len(closes)):
        d = closes[i] - closes[i - 1]
        g, l = max(d, 0), max(-d, 0)
        if i <= n:
            gains += g; losses += l
            if i == n:
                gains /= n; losses /= n
                out[i] = 100 - 100 / (1 + gains / losses) if losses else 100
        else:
            gains = (gains * (n - 1) + g) / n; losses = (losses * (n - 1) + l) / n
            out[i] = 100 - 100 / (1 + gains / losses) if losses else 100
    return out


def count(series):
    t = [x[0] for x in series]; c = [x[1] for x in series]
    start = next(i for i, ts in enumerate(t) if ts >= time.time() - YEARS * 365.25 * 86400)
    years = (t[-1] - t[start]) / (365.25 * 86400)
    ev = {k: 0 for k in ["new_52w_high_days", "back_at_high_after_10pct", "back_at_high_after_20pct", "dd10_15_20_now", "dd_scaled",
                         "move_2sd_down", "move_2sd_up", "move_3sd_down", "move_3sd_up", "rsi_below_30", "rsi_above_70", "sma200_down", "sma200_up"]}
    armed = {10: True, 15: True, 20: True}; armed_scaled = {1: True, 2: True, 3: True}
    armed_prop = {10: True, 20: True, 30: True}; last_unusual = [-99]
    ev["prop_down_from_high"] = 0; ev["prop_unusual_day"] = 0
    peak = c[0]; worst_since_peak = 0.0
    r = rsi(c); rsi_lo = rsi_hi = True
    rets = [c[i] / c[i - 1] - 1 for i in range(1, len(c))]
    for i in range(1, len(c)):
        if c[i] >= peak:
            if i >= start and worst_since_peak >= 10: ev["back_at_high_after_10pct"] += 1
            if i >= start and worst_since_peak >= 20: ev["back_at_high_after_20pct"] += 1
            peak = c[i]; worst_since_peak = 0.0
        else:
            worst_since_peak = max(worst_since_peak, (1 - c[i] / peak) * 100)
        if i < start:
            continue
        hi = max(c[max(0, i - 252):i])
        if c[i] > hi: ev["new_52w_high_days"] += 1
        dd = (1 - c[i] / max(c[max(0, i - 252):i + 1])) * 100
        deepest = None
        for l in (10, 15, 20):
            if dd >= l and armed[l]: armed[l] = False; deepest = l
            elif dd < l / 2: armed[l] = True
        if deepest: ev["dd10_15_20_now"] += 1
        # drawdown levels scaled to the ticker: 1, 2 and 3 times its typical yearly swing (annual volatility)
        hist = rets[max(0, i - 251):i - 1]
        sd = statistics.pstdev(hist) if len(hist) > 30 else 0
        vol = sd * (252 ** 0.5) * 100
        deepest = None
        for m in (1, 2, 3):
            lvl = m * max(vol, 5)
            if dd >= lvl and armed_scaled[m]: armed_scaled[m] = False; deepest = m
            elif dd < lvl / 2: armed_scaled[m] = True
        if deepest: ev["dd_scaled"] += 1
        # proposed: 10/20/30 % below the 52-week high, widened for volatile tickers (factor = yearly volatility / 18 %)
        f = max(1.0, vol / 18.0) if vol else 1.0
        deepest = None
        for l in (10, 20, 30):
            lvl = l * f
            if dd >= lvl and armed_prop[l]: armed_prop[l] = False; deepest = l
            elif dd < lvl / 2: armed_prop[l] = True
        if deepest: ev["prop_down_from_high"] += 1
        ret = rets[i - 1]
        # proposed: unusual day beyond 3 sd, either direction, at most once per 5 trading days
        if sd and abs(ret) > 3 * sd and i - last_unusual[0] >= 5:
            ev["prop_unusual_day"] += 1; last_unusual[0] = i
        if sd:
            if ret < -2 * sd: ev["move_2sd_down"] += 1
            if ret > 2 * sd: ev["move_2sd_up"] += 1
            if ret < -3 * sd: ev["move_3sd_down"] += 1
            if ret > 3 * sd: ev["move_3sd_up"] += 1
        if r[i] is not None:
            if r[i] < 30 and rsi_lo: ev["rsi_below_30"] += 1; rsi_lo = False
            elif r[i] > 35: rsi_lo = True
            if r[i] > 70 and rsi_hi: ev["rsi_above_70"] += 1; rsi_hi = False
            elif r[i] < 65: rsi_hi = True
        if i >= 201:
            s0 = sum(c[i - 201:i - 1]) / 200; s1 = sum(c[i - 200:i]) / 200
            if c[i - 1] >= s0 and c[i] < s1: ev["sma200_down"] += 1
            if c[i - 1] <= s0 and c[i] > s1: ev["sma200_up"] += 1
    return {k: round(v / years, 1) for k, v in ev.items()}


data = stored()
names = {"IE00B4L5Y983": "MSCI World", "IE00BK5BQT80": "FTSE All-World", "IE00BKM4GZ66": "EM IMI", "IE00B5BMR087": "S&P 500", "IE00B53SZB19": "Nasdaq 100"}
for sym, name in (("BTC-EUR", "Bitcoin"), ("4GLD.DE", "Gold")):
    data[sym] = yahoo(sym); names[sym] = name
rows = {names.get(k, k): count(v) for k, v in data.items() if len(v) > 600}
keys = list(next(iter(rows.values())).keys())
print("per year".ljust(26) + "".join(n[:10].rjust(11) for n in rows))
for k in keys:
    print(k.ljust(26) + "".join(str(rows[n][k]).rjust(11) for n in rows))
