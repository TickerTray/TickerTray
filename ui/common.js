/* TickerTray: shared UI code for the widget and the desk. Data comes from the Rust core (window.__TAURI__). */
(() => {
  const T = window.__TAURI__;
  const invoke = (cmd, args) => T.core.invoke(cmd, args);
  const listen = (ev, fn) => T.event.listen(ev, e => fn(e.payload));
  const LWC = window.LightweightCharts;

  // Candle sizes: longest range in days (owner decision 2026-11-29), widget span in days, the range presets and the candle each picks.
  const CANDLES = ['5m', '15m', '1H', '4H', '1D', '1W'];
  const CAP = { '5m': 31, '15m': 31, '1H': 365, '4H': 365, '1D': 1830, '1W': Infinity };
  const W_SPAN = { '5m': 1, '15m': 1, '1H': 7, '4H': 31, '1D': 92, '1W': 365 };
  const RANGES = { '1D': [1, '15m'], '1W': [7, '1H'], '1M': [31, '1H'], '3M': [92, '4H'], '1Y': [365, '1D'], '5Y': [1830, '1W'] };
  const BASE = { '5m': '5m', '15m': '15m', '1H': '1h', '4H': '1h', '1D': '1d', '1W': '1d' };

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
  // A number the user typed: the machine's decimal mark and the other one both work ("95,5" and "95.5"). One mark
  // that is not the machine's decimal mark and is followed by exactly three digits is a thousands separator.
  const DEC = (1.5).toLocaleString().replace(/\d/g, '') || '.';
  function parseNum(text) {
    const s = String(text ?? '').replace(/[^\d.,-]/g, '');
    if (!/\d/.test(s)) return NaN;
    const c = s.lastIndexOf(','), p = s.lastIndexOf('.');
    let dec;
    if (c >= 0 && p >= 0) dec = c > p ? ',' : '.';
    else if (c >= 0 || p >= 0) {
      const sep = c >= 0 ? ',' : '.', parts = s.split(sep);
      dec = parts.length > 2 || (sep !== DEC && parts[1].length === 3) ? null : sep;
    }
    const plain = dec ? s.split(dec === ',' ? '.' : ',').join('').replace(dec, '.') : s.replace(/[.,]/g, '');
    return Number(plain);
  }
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
      // the widget's small charts use nearly their full height (the library keeps 20 % free above and 10 % below)
      rightPriceScale: { visible: !mini, borderVisible: false, minimumWidth: 76, ...(mini ? { scaleMargins: { top: .05, bottom: .05 } } : {}) },
      // axis labels in the machine's time zone and language (the library itself labels in UTC)
      timeScale: { visible: !mini, borderVisible: false, timeVisible: true, secondsVisible: false, rightOffset: 3, tickMarkFormatter: localTick },
      crosshair: { mode: LWC.CrosshairMode.Normal, vertLine: { color: col('--line-strong'), labelBackgroundColor: col('--control-on') },
        horzLine: { visible: !mini, color: col('--line-strong'), labelBackgroundColor: col('--control-on') } },
      handleScale: true, handleScroll: true,   // full interaction: wheel zoom, drag pan, axis drag scale
      localization: { locale: navigator.language, priceFormatter: p => num(p),
        timeFormatter: t => new Date(t * 1000).toLocaleString(undefined, { day: '2-digit', month: '2-digit', year: '2-digit', hour: '2-digit', minute: '2-digit' }) },
    };
  }

  // ---------------------------------------------------------------- linked charts on one shared time axis
  // Every linked chart holds the same time slots: the union of the linked charts' bar times, with an empty slot where a
  // ticker has no bar (a missing bar, a shorter history, another market's hours). Slot i is the same moment in every
  // chart, so a move or zoom is copied unchanged and the crosshair stands on the same slot everywhere: nothing is mapped.
  // Daily and weekly candles are keyed by calendar day (local midnight of the market's date), so markets that open at
  // different hours share one slot per day.

  const dayFmt = new Map();
  function slotFn(candle, tz) {
    if (candle !== '1D' && candle !== '1W') return t => t;
    let f = dayFmt.get(tz);
    if (!f) {
      const opts = { year: 'numeric', month: 'numeric', day: 'numeric' };
      try { f = new Intl.DateTimeFormat('en-US', { ...opts, timeZone: tz || 'Europe/Berlin' }); } catch { f = new Intl.DateTimeFormat('en-US', { ...opts, timeZone: 'UTC' }); }
      dayFmt.set(tz, f);
    }
    return t => {
      const p = Object.fromEntries(f.formatToParts(new Date(t * 1000)).map(x => [x.type, x.value]));
      return new Date(+p.year, +p.month - 1, +p.day).getTime() / 1000;
    };
  }
  /** A get_series answer on slot times: its bars and the bar time of each alert. */
  function toSlots(out, candle, inst) {
    const s = slotFn(candle, inst?.market?.tz), bars = [];
    for (const b of out.bars) {
      const t = s(b.t);
      if (bars.length && bars.at(-1).t === t) bars[bars.length - 1] = { ...b, t }; else bars.push({ ...b, t });
    }
    return { ...out, bars, alarms: (out.alarms || []).map(a => ({ ...a, bar_t: s(a.bar_t) })) };
  }
  /** Day and week candles label the date only. */
  function dayAxis(chart, candle) {
    const days = candle === '1D' || candle === '1W';
    chart.applyOptions({ timeScale: { timeVisible: !days }, localization: { timeFormatter: t => new Date(t * 1000).toLocaleString(undefined,
      days ? { day: '2-digit', month: '2-digit', year: '2-digit' } : { day: '2-digit', month: '2-digit', year: '2-digit', hour: '2-digit', minute: '2-digit' }) } });
  }

  const toCandle = b => ({ time: b.t, open: b.o, high: b.h, low: b.l, close: b.c });
  const toLine = b => ({ time: b.t, value: b.c });
  /** First index with a[i] >= t. */
  function lowerBound(a, t, key = x => x) {
    let lo = 0, hi = a.length;
    while (lo < hi) { const mid = (lo + hi) >> 1; if (key(a[mid]) < t) lo = mid + 1; else hi = mid; }
    return lo;
  }
  /** The member's bar at slot t, or its last bar before it (an empty slot shows the price that stood then). */
  function barAt(m, t) {
    const bars = m.bars;
    if (!bars?.length || t == null) return null;
    const i = lowerBound(bars, t, b => b.t);
    return i < bars.length && bars[i].t === t ? bars[i] : bars[Math.max(0, i - 1)];
  }
  /** First bar at or after the slot at a logical index (for "change over the visible window"). */
  function firstBarFrom(m, logical) {
    const bars = m.bars, times = m.times;
    if (!bars?.length || !times?.length) return bars?.[0];
    const t = times[Math.max(0, Math.min(times.length - 1, Math.ceil(logical ?? 0)))];
    return bars[Math.min(bars.length - 1, lowerBound(bars, t, b => b.t))];
  }

  // ---------------------------------------------------------------- measure tool
  // TradingView's measure tool: Shift + click sets the start, the box follows the mouse, a click fixes it; a box in the
  // up or down colour with the change in percent and price, the number of bars and the time between. A further click
  // or Esc removes it. Drawn with the library's plugin API (a series primitive), so it moves and
  // scales with the chart. Points are kept as slot times and prices, so new data does not shift them.
  function fmtSpan(s) {
    const d = Math.floor(s / 86400), h = Math.floor(s % 86400 / 3600), m = Math.round(s % 3600 / 60);
    return d ? `${d}d${h ? ` ${h}h` : ''}` : h ? `${h}h${m ? ` ${m}m` : ''}` : `${m}m`;
  }
  class MeasureBox {
    constructor(m) { this.m = m; this.a = null; this.b = null; }
    attached({ chart, series, requestUpdate }) { this.chart = chart; this.series = series; this.req = requestUpdate; }
    detached() { this.req = null; }
    updateAllViews() {}
    set(a, b) { this.a = a; this.b = b; this.req?.(); }
    paneViews() { return [{ zOrder: () => 'top', renderer: () => ({ draw: target => this.draw(target) }) }]; }
    draw(target) {
      const { a, b, chart, series, m } = this;
      if (!a || !b || !chart) return;
      const ts = chart.timeScale();
      const xa = ts.timeToCoordinate(a.t), xb = ts.timeToCoordinate(b.t), ya = series.priceToCoordinate(a.p), yb = series.priceToCoordinate(b.p);
      if ([xa, xb, ya, yb].some(v => v == null)) return;
      // TradingView's look: blue when the price rose, red when it fell; a light box without border, a vertical and a
      // horizontal arrow through its middle pointing to the end point, and a solid label with three centred lines
      // (change with percent and ticks, bars and time, volume) above the box when up, below it when down
      const up = b.p >= a.p, c = up ? 'rgb(41, 98, 255)' : 'rgb(242, 54, 69)';
      const lo = Math.min(a.t, b.t), hi = Math.max(a.t, b.t);
      const inside = (m.bars || []).filter(x => x.t > lo && x.t <= hi);
      const vol = inside.reduce((s, x) => s + (x.v || 0), 0);
      const diff = b.p - a.p, ch = (b.p / a.p - 1) * 100, ticks = Math.round(diff / .01);
      // as TradingView writes it: a plain minus, bars and time negative when measured backwards, "Vol 3.63 M"
      const sign = v => (v < 0 ? '-' : '');
      const back = b.t < a.t ? '-' : '';
      const short = v => v >= 1e9 ? num(v / 1e9) + ' B' : v >= 1e6 ? num(v / 1e6) + ' M' : v >= 1e3 ? num(v / 1e3) + ' K' : Math.round(v).toString();
      const lines = [
        `${sign(diff)}${num(Math.abs(diff))} (${sign(ch)}${num(Math.abs(ch))}%) ${sign(ticks)}${Math.abs(ticks).toLocaleString()}`,
        `${back}${inside.length} ${inside.length === 1 ? 'bar' : 'bars'}, ${back}${fmtSpan(hi - lo)}`,
        `Vol ${short(vol)}`,
      ];
      target.useMediaCoordinateSpace(({ context: g, mediaSize }) => {
        const x0 = Math.min(xa, xb), y0 = Math.min(ya, yb), w = Math.abs(xb - xa), h = Math.abs(yb - ya);
        const mx = x0 + w / 2, my = y0 + h / 2;
        g.fillStyle = alpha(c, .2); g.fillRect(x0, y0, w, h);
        const arrow = (x1, y1, x2, y2) => {
          g.beginPath(); g.moveTo(x1, y1); g.lineTo(x2, y2); g.stroke();
          const len = Math.hypot(x2 - x1, y2 - y1);
          if (len < 8) return;
          const ux = (x2 - x1) / len, uy = (y2 - y1) / len, s = 5;
          g.beginPath(); g.moveTo(x2 - ux * s - uy * s, y2 - uy * s + ux * s); g.lineTo(x2, y2); g.lineTo(x2 - ux * s + uy * s, y2 - uy * s - ux * s); g.stroke();
        };
        g.strokeStyle = c; g.lineWidth = 1;
        arrow(mx, ya, mx, yb);   // price: from the start price to the end price
        arrow(xa, my, xb, my);   // time: from the start to the end
        g.font = '13px -apple-system, "Segoe UI", "DM Sans", sans-serif';
        const lh = 22, padX = 14, padY = 9, gap = 14;
        const tw = Math.max(...lines.map(l => g.measureText(l).width)) + 2 * padX, th = lines.length * lh + 2 * padY;
        // above the box when up, below when down; the other side when that side has no room; always inside the pane
        const above = y0 - th - gap, below = y0 + h + gap, H = mediaSize.height, W = mediaSize.width;
        let ly = up ? (above >= 2 ? above : below) : (below + th <= H - 2 ? below : above);
        ly = Math.max(2, Math.min(ly, H - th - 2));
        const lx = Math.max(2, Math.min(mx - tw / 2, W - tw - 2));
        g.fillStyle = c; g.beginPath(); g.roundRect(lx, ly, tw, th, 5); g.fill();
        g.fillStyle = '#fff'; g.textAlign = 'center'; g.textBaseline = 'middle';
        lines.forEach((l, i) => g.fillText(l, lx + tw / 2, ly + padY + lh * i + lh / 2));
      });
    }
  }
  /** TradingView's measure: Shift + click sets the start, the box then follows the mouse (no button held), the next
   *  click fixes it, and a click after that (or Esc) removes it. el is the element that holds the chart. */
  function measureTool(m, el) {
    let state = 'idle';   // 'measuring' while the box follows the mouse, 'done' once fixed
    const box = () => {
      if (!m.main) return null;
      if (m.measure?.series !== m.main) { m.measure = new MeasureBox(m); m.main.attachPrimitive(m.measure); }
      return m.measure;
    };
    const point = e => {
      const r = el.getBoundingClientRect(), x = e.clientX - r.left, y = e.clientY - r.top;
      const logical = m.chart.timeScale().coordinateToLogical(x), p = m.main?.coordinateToPrice(y);
      if (logical == null || p == null || !m.times?.length) return null;
      return { t: m.times[Math.max(0, Math.min(m.times.length - 1, Math.round(logical)))], p };
    };
    const clear = () => { state = 'idle'; el.style.cursor = ''; m.measure?.set(null, null); };
    let swallow = false;   // the click was ours: its mouse event must not start a pan either
    const down = e => {
      swallow = false;
      if (e.button !== 0) return;
      if (state === 'measuring') {   // second click: fix the box where the mouse is
        const p = point(e);
        if (p) m.measure.set(m.measure.a, p);
        state = 'done'; el.style.cursor = '';
        swallow = true; e.stopPropagation(); e.preventDefault();
        return;
      }
      if (e.shiftKey) {              // Shift + click: start here
        const p = point(e), b = box();
        if (!p || !b) return;
        b.set(p, p); state = 'measuring'; el.style.cursor = 'crosshair';
        swallow = true; e.stopPropagation(); e.preventDefault();
        return;
      }
      if (state === 'done') clear();   // a plain click removes a fixed box and pans as usual
    };
    el.addEventListener('pointerdown', down, true);
    el.addEventListener('mousedown', e => { if (swallow) { swallow = false; e.stopPropagation(); e.preventDefault(); } }, true);
    el.addEventListener('pointermove', e => { if (state === 'measuring') { const p = point(e); if (p) m.measure.set(m.measure.a, p); } });
    window.addEventListener('keydown', e => { if (e.key === 'Escape' && state !== 'idle') clear(); });
  }

  // A view is kept as times, so it survives a new axis (older history in front, a new bar, another chart's slots): the
  // slot at its left edge and its width in slots, or, when it showed the newest slot, its width and the space after it,
  // so it follows new bars.
  function anchor(times, r) {
    if (!r || !times?.length) return null;
    const n = times.length, w = r.to - r.from;
    if (r.to >= n - 1) return { follow: true, gap: r.to - (n - 1), w };
    const i = Math.max(0, Math.min(n - 1, Math.floor(r.from)));
    return { t: times[i], f: r.from - i, w };
  }
  function unanchor(times, a) {
    if (a.follow) { const to = times.length - 1 + a.gap; return { from: to - a.w, to }; }
    const from = lowerBound(times, a.t) + a.f;
    return { from, to: from + a.w };
  }
  /** Logical range that shows the time window win on these slots, with a little space after the last bar. */
  function rangeFor(times, win) {
    const from = lowerBound(times, win.from), to = Math.max(from, lowerBound(times, win.to + 1) - 1);
    return { from: from - .5, to: to + 2 };
  }
  const sameRange = (a, b) => !!a && !!b && Math.abs(a.from - b.from) < 1e-6 && Math.abs(a.to - b.to) < 1e-6;

  /** One group of charts. Members: { chart, linked, onHover } plus what the group sets (main, bars, times, byTime).
   *  defaultWindow(times) is the time window a fresh view shows. */
  function makeGroup(defaultWindow) {
    const members = [];
    let axis = [], view = null, auto = true, hoverBusy = false;
    const live = () => members.filter(m => m.linked && m.bars?.length);

    // A range we set reaches the chart's range event later (the chart applies it on its next frame), as do the interim
    // ranges of a data swap; those are not user moves. A chart is quiet for two frames after each change of ours, and
    // then checks that it still shows the group's view.
    function quiet(m) {
      m.prog = (m.prog || 0) + 1;
      requestAnimationFrame(() => requestAnimationFrame(() => {
        if (--m.prog || m.dead || !m.linked || !view || !m.bars?.length) return;
        if (!sameRange(m.chart.timeScale().getVisibleLogicalRange(), view)) setRange(m, view);
      }));
    }
    function setRange(m, r) { quiet(m); m.chart.timeScale().setVisibleLogicalRange(r); }
    function fill(m, times) {
      quiet(m);
      m.times = times;
      const mk = m.type === 'candles' ? toCandle : toLine, bars = m.bars, data = new Array(times.length);
      let j = 0;
      for (let i = 0; i < times.length; i++) {
        const t = times[i];
        while (j < bars.length && bars[j].t < t) j++;
        data[i] = j < bars.length && bars[j].t === t ? mk(bars[j]) : { time: t };
      }
      m.main.setData(data);
    }
    /** New union of slots: every linked chart gets it, the view keeps its times. */
    function rebuild(changed) {
      const a = anchor(axis, view), set = new Set();
      for (const m of live()) for (const b of m.bars) set.add(b.t);
      const next = [...set].sort((x, y) => x - y);
      const same = next.length === axis.length && next.every((t, i) => t === axis[i]);
      if (!same) axis = next;
      for (const m of live()) if (!same || m === changed || m.times !== axis) fill(m, axis);
      if (a) view = unanchor(axis, a);
      else if (auto && axis.length) view = rangeFor(axis, defaultWindow(axis));
      if (view) for (const m of live()) setRange(m, view);
    }
    /** An unlinked chart: its own slots and its own view. */
    function solo(m, a = anchor(m.times, m.own)) {
      fill(m, m.bars.map(b => b.t));
      m.own = a ? unanchor(m.times, a) : rangeFor(m.times, defaultWindow(m.times));
      setRange(m, m.own);
    }

    const g = {
      members,
      get axis() { return axis; },
      add(m) {
        members.push(m);
        m.chart.timeScale().subscribeVisibleLogicalRangeChange(r => {
          if (!r || m.prog || !m.bars?.length) return;
          if (!m.linked) { m.own = r; return; }
          if (sameRange(r, view)) return;
          view = { from: r.from, to: r.to };
          for (const o of live()) if (o !== m) setRange(o, view);
        });
        m.chart.subscribeCrosshairMove(p => {
          if (hoverBusy) return;
          const t = p.time ?? null;
          m.onHover?.(t);
          if (!m.linked) return;
          hoverBusy = true;
          for (const o of live()) {
            if (o === m) continue;
            const b = barAt(o, t);
            if (b && t != null) o.chart.setCrosshairPosition(b.c, t, o.main); else o.chart.clearCrosshairPosition();
            o.onHover?.(t);
          }
          hoverBusy = false;
        });
      },
      remove(m) { const i = members.indexOf(m); if (i >= 0) members.splice(i, 1); m.dead = true; rebuild(null); },
      /** Show bars on a member (type: 'candles', 'line' or 'area'); after() adds its other series before the view is set. */
      setData(m, bars, type, after) {
        if (m.main && m.type !== type) { m.chart.removeSeries(m.main); m.main = null; m.markers = null; }
        if (!m.main) {
          const c = col('--accent');
          if (type === 'line') m.main = m.chart.addSeries(LWC.LineSeries, { color: c, lineWidth: 2, priceLineVisible: false });
          else if (type === 'area') m.main = m.chart.addSeries(LWC.AreaSeries, { lineColor: c, topColor: alpha(c, .33), bottomColor: alpha(c, .02), lineWidth: 2, priceLineVisible: false });
          else m.main = m.chart.addSeries(LWC.CandlestickSeries, { upColor: col('--up'), downColor: col('--down'), wickUpColor: col('--up'), wickDownColor: col('--down'), borderVisible: false, priceLineVisible: false });
          m.type = type;
        }
        // lookups first: setData can fire crosshair events that already read them
        m.bars = bars;
        m.byTime = new Map(bars.map(b => [b.t, { close: b.c, open: b.o, high: b.h, low: b.l }]));
        if (!bars.length) { m.main.setData([]); m.times = []; after?.(); rebuild(null); return; }
        if (m.linked) { rebuild(m); after?.(); if (view) setRange(m, view); }
        else { solo(m); after?.(); setRange(m, m.own); }
      },
      /** Link or unlink a member: a linked chart takes the group's slots and view, an unlinked one keeps what it showed. */
      setLinked(m, on) {
        if (m.linked === on) return;
        const a = anchor(axis, view);
        m.linked = on;
        if (!on && m.bars?.length) solo(m, a);
        rebuild(null);
      },
      /** Start over (new candle size): no view until settle(), so the first answers do not decide the window. */
      reset() { view = null; auto = false; },
      /** Show the default window now (or with the first bars, if there are none yet). */
      settle() { auto = true; if (!view && axis.length) { view = rangeFor(axis, defaultWindow(axis)); for (const m of live()) setRange(m, view); } },
      /** Show a time window: on the linked charts, or on one chart only (an unlinked one). */
      show(win, only) {
        if (only && !only.linked) { if (only.times?.length) { only.own = rangeFor(only.times, win); setRange(only, only.own); } return; }
        if (!axis.length) return;
        view = rangeFor(axis, win);
        for (const m of live()) setRange(m, view);
      },
      /** The time window the linked charts show now (first and last visible slot), or null without a view. */
      visible() {
        if (!view || !axis.length) return null;
        const at = i => axis[Math.max(0, Math.min(axis.length - 1, Math.round(i)))];
        return { from: at(view.from + .5), to: at(Math.min(view.to, axis.length - 1)) };
      },
      /** The pointer left: no crosshair line anywhere (it shows only while hovering). */
      clearAll() { for (const o of members) { if (o.main) o.chart.clearCrosshairPosition(); o.onHover?.(null); } },
      /** Clear all crosshairs when the pointer leaves this element. */
      watchLeave(el) { el.addEventListener('mouseleave', () => g.clearAll()); },
    };
    (window.__chartGroups ||= []).push(g);   // read by the sync checks over DevTools
    return g;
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
  /** Default view: the span in days (1 = one trading day, 9 hours), but never fewer bars than that span holds on a full
   *  day (36 for 15m, 108 for 5m) and never fewer than 40: in the morning, after a weekend or a holiday the view reaches
   *  back over the closed hours instead of showing a handful of candles. */
  function windowFor(times, days) {
    const last = times.at(-1), span = days <= 1 ? 9 * 3600 : days * 86400;
    let step = Infinity;
    for (let i = Math.max(1, times.length - 20); i < times.length; i++) step = Math.min(step, times[i] - times[i - 1]);
    const want = Math.max(40, days <= 1 && step < Infinity ? Math.ceil(span / step) : 0);
    const from = Math.min(last - span, times[Math.max(0, times.length - want)]);
    return { from: Math.max(from, times[0]), to: last };
  }

  // ---------------------------------------------------------------- add box
  const DAY = 86400;
  const fold = s => String(s ?? '').normalize('NFD').replace(/\p{M}/gu, '').toLowerCase();
  /** Instrument to store for a search hit (the core fills the market itself). */
  const fromHit = h => ({ id: h.isin || h.symbol, isin: h.isin || null, name: h.short || h.name, full: h.name || h.short, yahoo: h.symbol, currency: h.currency || null });
  /** Several lines, tabs, commas or semicolons make a list; a single link stays one token even if it holds a comma. */
  function tokens(v) {
    const s = v.trim();
    if (!s) return [];
    if (/^(https?:\/\/|www\.)\S*$/i.test(s)) return [s];
    return [...new Set(s.split(/[,;\t\r\n]+/).map(x => x.trim()).filter(Boolean))];
  }

  /** Name-first add field with suggestions in listEl. Suggests from the first letter (150 ms debounce, a sequence number
   *  drops late answers), Up and Down move the highlight, Enter takes the highlighted row, Esc clears and a second Esc
   *  leaves the field. An empty field lists recently removed and popular tickers. A paste only fills the field; a list
   *  (several lines or commas) shows the best hit per token with one "Add all" row.
   *  opts: { instruments() current list, removed() settings.removed, presets() preset instruments,
   *          add(insts) append to the list, restore(id) bring back a removed ticker, show(id) jump to a ticker in the list }.
   *  Returns { refresh() after the list changed, focus() }. */
  function addBox(input, listEl, opts) {
    const spin = input.parentElement.querySelector('.ab-spin');
    const uid = listEl.id || 'ab';
    let seq = 0, timer = null, hi = 0, rows = [], wantEnter = 0;
    let st = { mode: 'empty' };

    const busy = on => { if (spin) spin.hidden = !on; listEl.setAttribute('aria-busy', String(on)); };
    const have = () => opts.instruments() || [];
    const existing = inst => have().find(i => i.id === inst.id || i.yahoo === inst.yahoo);
    const recent = () => {
      const now = Date.now() / 1000;
      return (opts.removed() || []).filter(r => now - r.at < 30 * DAY && !existing(r.inst)).reverse();
    };
    const popular = () => (opts.presets() || []).filter(p => !existing(p));
    const sub = inst => [inst.yahoo, inst.currency].filter(Boolean).join(' · ');

    // one selectable row per instrument: added ones jump to their chart, removed ones come back with their alert level
    function rowFor(inst, sublabel) {
      const ex = existing(inst);
      if (ex) return { name: ex.name, sub: sublabel ?? sub(ex), added: true, run: () => opts.show(ex.id), keep: true };
      const rem = (opts.removed() || []).find(r => r.inst.id === inst.id || r.inst.yahoo === inst.yahoo);
      if (rem) return { name: rem.inst.name, sub: sublabel ?? sub(rem.inst), inst: rem.inst, run: () => opts.restore(rem.inst.id) };
      return { name: inst.name, sub: sublabel ?? sub(inst), inst, run: () => opts.add([inst]) };
    }
    const hitRow = h => rowFor(fromHit(h), [h.symbol, h.exchange, h.currency].filter(Boolean).join(' · '));

    // local rows match typed words at once (no network): the list, recently removed and the presets
    function local(q) {
      const words = fold(q).split(/\s+/).filter(Boolean);
      const hit = i => { const hay = fold([i.name, i.full, i.yahoo, i.isin].join(' ')); return words.every(w => hay.includes(w)); };
      const seen = new Set(), out = [];
      for (const i of [...have(), ...recent().map(r => r.inst), ...(opts.presets() || [])]) {
        if (seen.has(i.id) || !hit(i)) continue;
        seen.add(i.id); out.push(i);
      }
      return out.slice(0, 8);
    }

    function render() {
      const before = listEl.offsetHeight;
      rows = [];
      const html = [];
      const sel = r => { const i = rows.push(r) - 1;
        return `<li id="${uid}-o${i}" class="ab-row" role="option" data-i="${i}"><span class="pm-text"><span class="ab-name">${esc(r.name)}</span>${r.sub ? `<span class="pm-os">${esc(r.sub)}</span>` : ''}</span>`
          + (r.added ? '<span class="hb-badge">Added</span>' : `<span class="ab-plus" aria-hidden="true">${ICON.plus}</span>`) + '</li>'; };
      const group = t => html.push(`<li class="ab-group ms-group" role="presentation">${esc(t)}</li>`);
      const note = (t, retry, detail) => html.push(`<li class="ab-note" role="presentation"${detail ? ` title="${esc(detail)}"` : ''}><span>${esc(t)}</span>`
        + (retry ? '<button class="hb-action hb-action--secondary hb-action--small ab-retry" type="button">Retry</button>' : '') + '</li>');

      if (st.mode === 'empty') {
        const all = recent(), rem = all.slice(0, 5), pop = popular().filter(p => !all.some(r => r.inst.id === p.id));
        if (rem.length) { group('Recently removed'); for (const r of rem) html.push(sel(rowFor(r.inst))); }
        if (pop.length) { group('Popular'); for (const p of pop) html.push(sel(rowFor(p))); }
      } else if (st.mode === 'one') {
        const loc = local(st.q), hits = st.hits || [];
        if (hits.length) { const seen = new Set(); for (const h of hits) if (!seen.has(h.symbol)) { seen.add(h.symbol); html.push(sel(hitRow(h))); } }
        else for (const i of loc) html.push(sel(rowFor(i)));
        if (st.offline) note('Offline. Search needs a connection.');
        else if (st.error) note('Search unavailable.', true, st.error);
        else if (st.hits && !hits.length && !loc.length) note(`No ticker found for '${st.q}'.`);
      } else {
        // a pasted list: the best hit per token in the pasted order, one "Add all" row first
        const found = [], seen = new Set();
        st.res.forEach((r, k) => { if (r?.hit && !seen.has(r.hit.symbol)) { seen.add(r.hit.symbol); found.push({ k, row: hitRow(r.hit) }); } });
        const todo = found.filter(f => !f.row.added && f.row.inst);
        const done = st.res.every(r => r !== undefined);
        if (done && todo.length > 1) html.push(sel({ name: 'Add all', sub: `${todo.length} tickers`, run: () => opts.add(todo.map(f => f.row.inst)) }));
        st.toks.forEach((t, k) => {
          const f = found.find(x => x.k === k), r = st.res[k];
          if (f) html.push(sel(f.row));
          else if (r === null) note(`No ticker found for '${t}'.`);
          else if (r?.error) note(`Search unavailable for '${t}'.`, true, r.error);
        });
        if (st.offline) note('Offline. Search needs a connection.');
      }
      listEl.innerHTML = html.join('');
      // no layout jumps while searching (owner): from the first letter on, the list keeps the tallest height it has had,
      // so the sections below stay put; an empty field lets it take its natural height again
      if (st.mode === 'empty') listEl.style.minHeight = '';
      else listEl.style.minHeight = Math.max(before, parseFloat(listEl.style.minHeight) || 0, listEl.offsetHeight) + 'px';
      hi = rows.length ? Math.max(0, Math.min(hi, rows.length - 1)) : -1;
      mark(false);
      // Enter pressed before the first results arrived takes the first row as soon as there is one
      if (wantEnter && wantEnter === seq && rows.length) { wantEnter = 0; act(rows[0]); }
    }

    function mark(scroll) {
      listEl.querySelectorAll('.ab-row').forEach(li => li.setAttribute('aria-selected', String(+li.dataset.i === hi)));
      const cur = hi >= 0 && document.getElementById(`${uid}-o${hi}`);
      if (cur) input.setAttribute('aria-activedescendant', cur.id); else input.removeAttribute('aria-activedescendant');
      if (cur && scroll) cur.scrollIntoView({ block: 'nearest' });
    }

    async function search(q) { return await invoke('search', { query: q }) || []; }

    function query() {
      clearTimeout(timer);
      const my = ++seq, toks = tokens(input.value);
      hi = 0; wantEnter = 0;
      const offline = navigator.onLine === false;
      if (!toks.length) { st = { mode: 'empty' }; busy(false); render(); return; }
      if (toks.length === 1) {
        st = { mode: 'one', q: toks[0], hits: null, offline };
        busy(false); render();   // local rows at once
        if (offline) return;
        timer = setTimeout(async () => {
          busy(true);
          try { const hits = await search(st.q); if (my !== seq) return; st.hits = hits; }
          catch (e) { if (my !== seq) return; st.error = String(e); }
          busy(false); render();
        }, 150);
        return;
      }
      st = { mode: 'list', toks, res: toks.map(() => undefined), offline };
      busy(false); render();
      if (offline) return;
      timer = setTimeout(async () => {
        busy(true);
        // one call for the whole list: the core looks up all ISINs and WKNs in batches (the lookup service allows only a
        // few requests a minute) and the rest one after another
        let res;
        try { res = (await invoke('search_list', { items: toks })).map(r => r.hit ? { hit: r.hit } : r.error ? { error: r.error } : null); }
        catch (e) { res = toks.map(() => ({ error: String(e) })); }
        if (my !== seq) return;
        st.res = res; busy(false); render();
      }, 150);
    }

    function act(r) {
      if (!r) return;
      r.run();
      if (r.keep) return;   // "Added": the desk shows that chart
      input.value = '';
      query();
      input.focus();
    }

    input.addEventListener('input', query);
    input.addEventListener('keydown', e => {
      if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
        if (!rows.length) return;
        e.preventDefault();
        hi = (hi + (e.key === 'ArrowDown' ? 1 : -1) + rows.length) % rows.length;
        mark(true);
      } else if (e.key === 'Enter') {
        e.preventDefault();
        if (rows[hi]) act(rows[hi]);
        else if (st.mode === 'one' && !st.hits && !st.error && !st.offline) wantEnter = seq;
      } else if (e.key === 'Escape') {
        e.preventDefault(); e.stopPropagation();   // the first Esc clears, the second leaves; neither closes the panel
        if (input.value) { input.value = ''; query(); } else input.blur();
      }
    });
    // A pasted document (a broker export, a copied depot page or statement) becomes its ISINs, which name every holding
    // exactly; a pasted list keeps its separators (a one-line field would join the lines). Nothing is added by the
    // paste itself: the list shows what was found, with "Add all".
    input.addEventListener('paste', async e => {
      const t = e.clipboardData?.getData('text') ?? '';
      if (!/[\r\n\t]/.test(t.trim()) && !/[A-Za-z]{2}[A-Za-z0-9]{9}\d/.test(t)) return;
      e.preventDefault();
      const [a, b] = [input.selectionStart, input.selectionEnd];
      const isins = await invoke('isins_in', { text: t }).catch(() => []);
      const text = isins.length ? isins.join(', ') : t.split(/[\r\n\t]+/).map(s => s.trim()).filter(Boolean).join(', ');
      input.setRangeText(text, a, b, 'end');
      query();
    });
    listEl.addEventListener('pointerdown', e => { if (document.activeElement === input) e.preventDefault(); });   // keep the field focused
    listEl.addEventListener('click', e => {
      if (e.target.closest('.ab-retry')) { query(); input.focus(); return; }
      const li = e.target.closest('.ab-row');
      if (li) act(rows[+li.dataset.i]);
    });
    window.addEventListener('online', () => { if (st.offline) query(); });
    window.addEventListener('offline', () => { if (st.mode !== 'empty') query(); });
    render();
    return {
      refresh: render,
      focus() { input.focus(); input.select(); input.scrollIntoView({ block: 'nearest' }); },
    };
  }

  const ICON = {
    link: '<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path d="M6.5 9.5l3-3M7 4.6l1-1a2.6 2.6 0 0 1 3.7 3.7l-1 1M9 11.4l-1 1a2.6 2.6 0 0 1-3.7-3.7l1-1" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round"/></svg>',
    bell: '<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path d="M4 11V7a4 4 0 0 1 8 0v4l1 1.2H3zM6.6 13.6a1.5 1.5 0 0 0 2.8 0" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round"/></svg>',
    max: '<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><rect x="2.5" y="2.5" width="11" height="11" rx="2" fill="none" stroke="currentColor" stroke-width="1.4"/></svg>',
    x: '<svg viewBox="0 0 16 16" width="12" height="12" aria-hidden="true"><path d="M4 4l8 8M12 4l-8 8" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/></svg>',
    plus: '<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path d="M8 3v10M3 8h10" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" fill="none"/></svg>',
  };

  window.App = { invoke, listen, LWC, CANDLES, CAP, W_SPAN, RANGES, BASE, eur, money, num, pct, parseNum, esc, col, alpha, chartOptions, makeGroup, toSlots, dayAxis, barAt, firstBarFrom, measureTool, seg, press, windowFor, toLine, ICON, addBox };
})();
