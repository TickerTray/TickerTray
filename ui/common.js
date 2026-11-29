/* TickerTray: shared UI code for the widget and the desk. Data comes from the Rust core (window.__TAURI__). */
(() => {
  const T = window.__TAURI__;
  const invoke = (cmd, args) => T.core.invoke(cmd, args);
  const listen = (ev, fn) => T.event.listen(ev, e => fn(e.payload));
  const LWC = window.LightweightCharts;

  // Candle sizes: longest range in days (owner decision 2026-11-29), widget span in days, the range presets and the candle each picks.
  const CANDLES = ['15m', '1H', '4H', '1D', '1W'];
  const CAP = { '15m': 31, '1H': 365, '4H': 365, '1D': 1830, '1W': Infinity };
  const W_SPAN = { '15m': 1, '1H': 7, '4H': 31, '1D': 92, '1W': 365 };
  const RANGES = { '1D': [1, '15m'], '1W': [7, '1H'], '1M': [31, '1H'], '3M': [92, '4H'], '1Y': [365, '1D'], '5Y': [1830, '1W'] };
  const BASE = { '15m': '15m', '1H': '1h', '4H': '1h', '1D': '1d', '1W': '1d' };

  const eur = new Intl.NumberFormat(undefined, { style: 'currency', currency: 'EUR', minimumFractionDigits: 2, maximumFractionDigits: 2 });
  // Price in the ticker's own currency (the core reads it from the provider). Two decimals, more for prices below 1
  // (small coins, forex pairs); a plain number while the currency is not known yet.
  const fmtCache = new Map();
  const money = (v, currency) => {
    const digits = Math.abs(v) >= 1 ? 2 : Math.abs(v) >= 0.01 ? 4 : 8;
    const key = (currency || '') + digits;
    if (!fmtCache.has(key)) {
      let f;
      try { f = currency ? new Intl.NumberFormat(undefined, { style: 'currency', currency, minimumFractionDigits: 2, maximumFractionDigits: digits }) : null; } catch { f = null; }
      fmtCache.set(key, f || new Intl.NumberFormat(undefined, { minimumFractionDigits: 2, maximumFractionDigits: digits }));
    }
    return fmtCache.get(key).format(v);
  };
  const num = v => v.toLocaleString(undefined, { minimumFractionDigits: 2, maximumFractionDigits: 2 });
  const pct = v => (v >= 0 ? '+' : '') + v.toLocaleString(undefined, { minimumFractionDigits: 1, maximumFractionDigits: 1 }) + ' %';
  const esc = s => String(s ?? '').replace(/[&<>"]/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);

  // Theme tokens can resolve to color(srgb ...) (color-mix in dark mode), which Lightweight Charts cannot parse: it then throws
  // on every crosshair move and that aborts drag panning. Every colour handed to a chart goes through a canvas to plain rgba().
  const probe = document.createElement('canvas').getContext('2d', { willReadFrequently: true });
  function rgba(c) {
    probe.clearRect(0, 0, 1, 1);
    probe.fillStyle = '#000';
    probe.fillStyle = c;
    probe.fillRect(0, 0, 1, 1);
    const [r, g, b, a] = probe.getImageData(0, 0, 1, 1).data;
    return `rgba(${r}, ${g}, ${b}, ${+(a / 255).toFixed(3)})`;
  }
  const col = n => rgba(KitUI.cssColor(n) || '#888');
  function alpha(c, a) {   // cssColor gives rgb() or hex; the chart needs rgba()
    const n = c.startsWith('#') ? [1, 3, 5].map(i => parseInt(c.slice(i, i + 2), 16)) : (c.match(/[\d.]+/g) || [128, 128, 128]).slice(0, 3);
    return `rgba(${n.join(', ')}, ${a})`;
  }

  // Tick labels in local time: year, month name, day of month, or hour and minute (the library's TickMarkType 0 to 4).
  function localTick(t, type) {
    const d = new Date(t * 1000);
    if (type === 0) return String(d.getFullYear());
    if (type === 1) return d.toLocaleString(undefined, { month: 'short' });
    if (type === 2) return String(d.getDate());
    return d.toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' });
  }

  function chartOptions(mini) {
    return {
      autoSize: true,
      layout: { background: { type: 'solid', color: 'transparent' }, textColor: col('--muted'), fontFamily: 'DM Sans', fontSize: 11, attributionLogo: !mini,
        panes: { separatorColor: col('--line'), separatorHoverColor: col('--line-strong') } },
      grid: { vertLines: { color: mini ? 'transparent' : col('--line') }, horzLines: { color: mini ? 'transparent' : col('--line') } },
      // fixed axis width: label length changes while zooming must not shift the plot sideways, and stacked charts stay aligned
      rightPriceScale: { visible: !mini, borderVisible: false, minimumWidth: 76 },
      // axis labels in the machine's time zone and language (the library itself labels in UTC)
      timeScale: { visible: !mini, borderVisible: false, timeVisible: true, secondsVisible: false, rightOffset: 3, tickMarkFormatter: localTick },
      crosshair: { mode: LWC.CrosshairMode.Normal, vertLine: { color: col('--line-strong'), labelBackgroundColor: col('--control-on') },
        horzLine: { visible: !mini, color: col('--line-strong'), labelBackgroundColor: col('--control-on') } },
      handleScale: true, handleScroll: true,   // full interaction: wheel zoom, drag pan, axis drag scale
      localization: { locale: navigator.language, priceFormatter: p => num(p),
        timeFormatter: t => new Date(t * 1000).toLocaleString(undefined, { day: '2-digit', month: '2-digit', year: '2-digit', hour: '2-digit', minute: '2-digit' }) },
    };
  }

  // Charts of different ETFs can have different bars (a missing bar, a shorter history), so a logical position is mapped
  // through its bar time: same time, same place; beyond the last bar the bar distance is kept.
  function idxOf(times, t) {
    const n = times.length;
    if (t <= times[0]) return -(times[0] - t) / Math.max(1, (times[1] ?? times[0] + 1) - times[0]);
    if (t >= times[n - 1]) return n - 1;
    let lo = 0, hi = n - 1;
    while (hi - lo > 1) { const mid = (lo + hi) >> 1; if (times[mid] <= t) lo = mid; else hi = mid; }
    return lo;
  }
  function mapIdx(a, b, x) {
    const ta = a.times, tb = b.times;
    if (!ta?.length || !tb?.length) return x;
    const n = ta.length - 1;
    if (x >= n) return (tb.length - 1) + (x - n);
    if (x <= 0) return idxOf(tb, ta[0]) + x;
    const i = Math.floor(x);
    return idxOf(tb, ta[i]) + (x - i);
  }
  const mapRange = (a, b, r) => ({ from: mapIdx(a, b, r.from), to: mapIdx(a, b, r.to) });

  /** Linked charts share the visible range (by time) and the crosshair time. Members: { chart, main, times, byTime, linked, onHover }. */
  function makeBus() {
    const members = []; let busy = false;
    return {
      members,
      add(m) {
        members.push(m);
        m.chart.timeScale().subscribeVisibleLogicalRangeChange(r => {
          // a follower (the widget's shared time axis) never moves the others
          // and a chart in the middle of our own data or view change (m.updating) does not either: only user moves propagate
          if (busy || !r || !m.linked || !m.main || m.follower || m.updating) return; busy = true;
          for (const o of members) if (o !== m && o.linked && o.main) o.chart.timeScale().setVisibleLogicalRange(mapRange(m, o, r));
          busy = false;
        });
        m.chart.subscribeCrosshairMove(p => {
          m.onHover?.(p.time);
          if (busy || !m.linked) return; busy = true;
          for (const o of members) {
            if (o === m || !o.linked || !o.main) continue;
            const b = p.time && o.byTime?.get(p.time);
            if (b) o.chart.setCrosshairPosition(b.close, p.time, o.main); else o.chart.clearCrosshairPosition();
            o.onHover?.(p.time);
          }
          busy = false;
        });
      },
      remove(m) { const i = members.indexOf(m); if (i >= 0) members.splice(i, 1); },
      /** The pointer left: no crosshair line anywhere (it shows only while hovering). */
      clearAll() { for (const o of members) { if (o.main) o.chart.clearCrosshairPosition(); o.onHover?.(null); } },
      /** Clear all crosshairs when the pointer leaves this element. */
      watchLeave(el) { el.addEventListener('mouseleave', () => this.clearAll()); },
      lead(except) { return members.find(o => o !== except && o.linked && !o.follower && o.main && o.times?.length); },
      /** Move one chart to the group's view (after its data arrived, or when relinked). */
      snap(m) {
        const lead = this.lead(m), r = lead?.chart.timeScale().getVisibleLogicalRange();
        if (!r || !m.times?.length) return false;
        busy = true; m.chart.timeScale().setVisibleLogicalRange(mapRange(lead, m, r)); busy = false;
        return true;
      },
    };
  }

  const toCandle = b => ({ time: b.t, open: b.o, high: b.h, low: b.l, close: b.c });
  const toLine = b => ({ time: b.t, value: b.c });

  // One time grid for linked charts. Lightweight Charts places bars by index, not by clock time, so charts of different
  // markets (crypto trades nights and weekends, New York trades when Xetra is closed) only line up when they all hold
  // the same time points: the union of every linked chart's bar times. A chart shows empty space where its market was
  // closed. `grid` is that sorted list; `sameGrid` is a cheap equality check (length, ends and sum).
  function unionTimes(list) {
    const s = new Set();
    for (const m of list) for (const b of m.out?.bars ?? []) s.add(b.t);
    return [...s].sort((a, b) => a - b);
  }
  const gridKey = g => g ? `${g.length}|${g[0]}|${g.at(-1)}|${g.reduce((a, t) => a + t, 0)}` : '';
  const sameGrid = (a, b) => gridKey(a) === gridKey(b);
  /** First real bar at or after the grid point at a logical index (for "change over the visible window"). */
  function firstBarFrom(m, logical) {
    const bars = m.out?.bars, times = m.times;
    if (!bars?.length || !times?.length) return bars?.[0];
    const t = times[Math.max(0, Math.min(times.length - 1, Math.ceil(logical ?? 0)))];
    let lo = 0, hi = bars.length - 1;
    while (lo < hi) { const mid = (lo + hi) >> 1; if (bars[mid].t < t) lo = mid + 1; else hi = mid; }
    return bars[lo];
  }

  /** (Re)create the main series in the chosen chart type and fill it; with a grid, closed times become empty space. */
  function setMain(m, bars, type, grid) {
    if (m.main && m.mainType !== type) { m.chart.removeSeries(m.main); m.main = null; m.markers = null; }
    if (!m.main) {
      const c = col('--accent');
      if (type === 'line') m.main = m.chart.addSeries(LWC.LineSeries, { color: c, lineWidth: 2, priceLineVisible: false });
      else if (type === 'area') m.main = m.chart.addSeries(LWC.AreaSeries, { lineColor: c, topColor: alpha(c, .33), bottomColor: alpha(c, .02), lineWidth: 2, priceLineVisible: false });
      else m.main = m.chart.addSeries(LWC.CandlestickSeries, { upColor: col('--up'), downColor: col('--down'), wickUpColor: col('--up'), wickDownColor: col('--down'), borderVisible: false, priceLineVisible: false });
      m.mainType = type;
    }
    // lookups first: setData can fire crosshair events that already read them
    m.byTime = new Map(bars.map(b => [b.t, { close: b.c, open: b.o, high: b.h, low: b.l }]));
    const mk = type === 'candles' ? toCandle : toLine;
    if (!grid?.length) {
      m.times = bars.map(b => b.t);
      m.main.setData(bars.map(mk));
      return;
    }
    m.times = grid;
    const data = new Array(grid.length);
    let j = 0;
    for (let i = 0; i < grid.length; i++) {
      while (j < bars.length && bars[j].t < grid[i]) j++;
      data[i] = j < bars.length && bars[j].t === grid[i] ? mk(bars[j]) : { time: grid[i] };   // whitespace: market closed
    }
    m.main.setData(data);
  }

  // Each chart keeps its intended view as a time window in m.view. The chart applies a new range only on its next frame,
  // so reading it back right after a change returns the old one; m.view is updated from the chart's own range events only
  // while no change of ours is pending (user drags, wheel zoom, linked moves).
  function track(m) {
    m.chart.timeScale().subscribeVisibleTimeRangeChange(r => { if (r && !m.updating) m.view = { from: r.from, to: r.to }; });
  }
  function quiet(m) {
    m.updating = (m.updating || 0) + 1;
    requestAnimationFrame(() => requestAnimationFrame(() => { m.updating--; }));
  }
  /** Show a time window. */
  function setView(m, win) {
    quiet(m);
    m.view = win;
    m.chart.timeScale().setVisibleRange(win);
  }
  /** Replace a chart's data without moving its view: the time window stays (a fill that adds older history in front would
   *  otherwise shift the bar-index view to the oldest bars); a view that showed the newest bar follows new bars. */
  function keepView(m, update) {
    const lastT = m.times?.at(-1), v = m.view;
    quiet(m);
    update();
    if (!v) return false;
    let { from, to } = v;
    const newLast = m.times?.at(-1);
    if (lastT && newLast > lastT && to >= lastT) { from += newLast - lastT; to += newLast - lastT; }
    setView(m, { from, to });
    return true;
  }

  function seg(el, values, current, onPick, labels) {
    el.innerHTML = '';
    for (const v of values) {
      const b = document.createElement('button'); b.type = 'button'; b.dataset.v = v; b.textContent = labels?.[v] ?? v; b.setAttribute('aria-pressed', String(v === current));
      b.onclick = () => { press(el, v); onPick(v); };
      el.append(b);
    }
  }
  const press = (el, v) => { for (const b of el.children) b.setAttribute('aria-pressed', String(b.dataset.v === v)); };

  /** Visible time window for a range in days, ending at the last bar; 1 day shows the last trading day. */
  function windowFor(bars, days) {
    const last = bars.at(-1).t;
    const from = days <= 1 ? last - 9 * 3600 : last - days * 86400;
    return { from: Math.max(from, bars[0].t), to: last };
  }

  const ICON = {
    link: '<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path d="M6.5 9.5l3-3M7 4.6l1-1a2.6 2.6 0 0 1 3.7 3.7l-1 1M9 11.4l-1 1a2.6 2.6 0 0 1-3.7-3.7l1-1" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/></svg>',
    bell: '<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path d="M4 11V7a4 4 0 0 1 8 0v4l1 1.2H3zM6.6 13.6a1.5 1.5 0 0 0 2.8 0" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round"/></svg>',
    max: '<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><rect x="2.5" y="2.5" width="11" height="11" rx="2" fill="none" stroke="currentColor" stroke-width="1.4"/></svg>',
    x: '<svg viewBox="0 0 16 16" width="12" height="12" aria-hidden="true"><path d="M4 4l8 8M12 4l-8 8" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/></svg>',
    plus: '<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path d="M8 3v10M3 8h10" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" fill="none"/></svg>',
  };

  window.App = { invoke, listen, LWC, CANDLES, CAP, W_SPAN, RANGES, BASE, eur, money, num, pct, esc, col, alpha, chartOptions, makeBus, unionTimes, sameGrid, firstBarFrom, setMain, track, setView, keepView, seg, press, windowFor, toLine, ICON };
})();
