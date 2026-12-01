/* Chart desk: one full-width chart per ticker, linked, with the settings panel. */
(async () => {
  const A = App;
  let settings = await A.invoke('get_settings');
  // the desk opens on its own last candle size and range (the widget keeps its own)
  const fitRange = c => Object.keys(A.RANGES).filter(r => A.RANGES[r][1] === c && A.RANGES[r][0] <= A.CAP[c]).at(-1) || '1M';
  const viewOf = s => {
    const c = A.CANDLES.includes(s.default_candle) ? s.default_candle : '1H';
    return [c, A.RANGES[s.desk_range] && A.RANGES[s.desk_range][0] <= A.CAP[c] ? s.desk_range : fitRange(c)];
  };
  let [candle, range] = viewOf(settings);
  let unread = new Set();
  const IND = ['SMA 50', 'SMA 200', 'Bollinger', 'RSI', 'Volume'];
  const bus = A.makeGroup(times => A.windowFor(times, A.RANGES[range][0]));
  const grid = document.getElementById('d-grid');
  bus.watchLeave(grid);
  let members = [];

  // ---------------------------------------------------------------- one chart
  function showCard(m, t) {
    const out = m.out;
    if (!out?.bars.length) return;
    const last = out.bars.at(-1).c;
    m.card.querySelector('.c-px').textContent = A.money(last, out.currency);
    // performance over a day, a week, a month and a year (from the daily closes; a missing span is left out)
    m.card.querySelector('.c-perf').innerHTML = (out.perf || []).filter(p => p.pct != null)
      .map(p => `<span class="c-pf"><i>${p.label}</i><b class="${p.pct >= 0 ? 'up' : 'down'}">${A.pct(p.pct)}</b></span>`).join('');
    const b = t && m.byTime?.get(t);
    const id = m.card.querySelector('.c-id');
    if (b) id.textContent = `O ${A.num(b.open)}  H ${A.num(b.high)}  L ${A.num(b.low)}  C ${A.num(b.close)}`;
    else id.textContent = m.inst.yahoo.split('.')[0] + (out.stale ? '  ·  data from ' + (out.last_fetch ? new Date(out.last_fetch * 1000).toLocaleTimeString() : 'before this start') : '');
  }

  function bell(m) {
    const b = m.card.querySelector('.bell'), mine = (m.out?.alarms || []);
    b.dataset.armed = unread.has(m.inst.id) ? '1' : '0';
    b.title = mine.length ? mine.at(-1).text : '';
  }

  const lineOpts = (c, extra) => ({ color: c, lineWidth: 1, priceLineVisible: false, lastValueVisible: false, crosshairMarkerVisible: false, ...extra });
  const pts = (bars, vals) => bars.flatMap((b, i) => vals[i] == null ? [] : [{ time: b.t, value: vals[i] }]);

  // Indicator series are created once and then only get new data, so the RSI pane keeps its height across candle switches;
  // a series is removed only when its indicator is switched off.
  const IND_DEF = {
    'SMA 50': (m) => [m.chart.addSeries(A.LWC.LineSeries, lineOpts(A.col('--data-2')))],
    'SMA 200': (m) => [m.chart.addSeries(A.LWC.LineSeries, lineOpts(A.col('--data-5')))],
    'Bollinger': (m) => [0, 1].map(() => m.chart.addSeries(A.LWC.LineSeries, lineOpts(A.col('--data-7'), { lineStyle: 2 }))),
    'Volume': (m) => {
      const s = m.chart.addSeries(A.LWC.HistogramSeries, { priceScaleId: 'vol', color: A.col('--dim'), priceLineVisible: false, lastValueVisible: false, priceFormat: { type: 'volume' } });
      s.priceScale().applyOptions({ scaleMargins: { top: .82, bottom: 0 } });
      return [s];
    },
    'RSI': (m) => {
      const s = m.chart.addSeries(A.LWC.LineSeries, { color: A.col('--accent'), lineWidth: 1, priceLineVisible: false, lastValueVisible: true }, 1);
      s.createPriceLine({ price: 30, color: A.col('--down'), lineStyle: 2, lineWidth: 1, axisLabelVisible: false });
      s.createPriceLine({ price: 70, color: A.col('--line-strong'), lineStyle: 2, lineWidth: 1, axisLabelVisible: false });
      requestAnimationFrame(() => oscHeight(m));
      return [s];
    },
  };
  function indicators(m, out) {
    const bars = out.bars, on = new Set(settings.indicators);
    m.ind ??= {};
    for (const k of Object.keys(m.ind)) if (!on.has(k)) { for (const s of m.ind[k]) m.chart.removeSeries(s); delete m.ind[k]; }
    for (const k of IND) {
      if (!on.has(k)) continue;
      const s = m.ind[k] ??= IND_DEF[k](m);
      if (k === 'SMA 50') s[0].setData(pts(bars, out.sma50));
      else if (k === 'SMA 200') s[0].setData(pts(bars, out.sma200));
      else if (k === 'Bollinger') { s[0].setData(pts(bars, out.bb_up)); s[1].setData(pts(bars, out.bb_lo)); }
      else if (k === 'Volume') s[0].setData(bars.map(b => ({ time: b.t, value: b.v })));
      else if (k === 'RSI') s[0].setData(pts(bars, out.rsi));
    }
  }

  // Chart marker per alert rule: [short neutral label, is a rise]. Older rule names keep their markers; RSI has none.
  const side = (v, what) => [(v >= 0 ? 'above ' : 'below ') + what, v >= 0];
  const fromHigh = a => [`-${Math.round(a.value)} % from high`, false];
  const yourPrice = up => () => ['your price', up];
  const MARK = {
    down_from_high: fromHigh, drawdown: fromHigh,
    back_at_high: () => ['back at high', true],
    unusual_day: a => [A.pct(a.value), a.value >= 0], drop: a => [A.pct(a.value), a.value >= 0],
    big_week: a => [A.pct(a.value) + ' week', a.value >= 0], big_month: a => [A.pct(a.value) + ' month', a.value >= 0],
    trend_month: a => side(a.value, '10-month avg'), avg200: a => side(a.value, '200-day avg'), sma200: () => ['below 200-day avg', false],
    price_below: yourPrice(false), level: yourPrice(false), price_above: yourPrice(true),
  };

  // Linked charts share one time axis (makeGroup): the same slot is the same moment in every chart, a chart without a
  // bar there shows an empty slot, and they move together without any mapping. Later data (older history, a refresh)
  // keeps the view; a new candle or range sets it.
  function draw(m, out) {
    m.out = out;
    const bars = out.bars;
    A.dayAxis(m.chart, candle);
    bus.setData(m, bars, settings.chart_type, () => indicators(m, out));
    if (!bars.length) { showCard(m, null); return; }
    // alert markers on the bar that contains the alert's day: one neutral style for both directions, rises above
    // the bar and falls below it
    const markers = out.alarms.flatMap(a => {
      const mk = MARK[a.rule]?.(a);
      if (!mk) return [];
      let i = bars.length - 1;
      while (i > 0 && bars[i].t > a.bar_t) i--;
      return [{ time: bars[i].t, position: mk[1] ? 'aboveBar' : 'belowBar', color: A.col('--energy'), shape: 'circle', text: mk[0] }];
    }).filter((x, i, arr) => arr.findIndex(y => y.time === x.time && y.text === x.text) === i).sort((a, b) => a.time - b.time);
    if (m.markers) m.markers.setMarkers(markers); else m.markers = A.LWC.createSeriesMarkers(m.main, markers);
    showCard(m, null);
    bell(m);
  }

  // Oscillator pane (RSI): a quarter of the chart height (owner: at most a third). Set again on every resize, because
  // the desk loads while hidden (height 0) and "taller" changes the height.
  function oscHeight(m) {
    const h = m.card.querySelector('.c-chart').clientHeight, osc = m.chart.panes()[1];
    if (h > 0 && osc) osc.setHeight(Math.round(h / 4));
  }

  /** The chosen range on the linked charts (one window on the shared axis), or on one chart. */
  function applyRange(only) {
    const days = A.RANGES[range][0];
    if (only) { if (only.times?.length) bus.show(A.windowFor(only.linked ? bus.axis : only.times, days), only); return; }
    if (bus.axis.length) bus.show(A.windowFor(bus.axis, days));
  }

  // gen: answers for an earlier candle size that arrive late are dropped
  let gen = 0;
  async function load(m, fill, g = gen) {
    const args = { id: m.inst.id, candle };
    const out = await A.invoke('get_series', { ...args, window: 'desk' });
    if (g !== gen || m.dead) return;   // dead: the ticker was removed meanwhile
    draw(m, A.toSlots(out, candle, m.inst));
    if (!fill) return;
    const changed = await A.invoke('fill_series', args).catch(e => { console.warn(m.inst.id, e); return false; });
    if (!changed || g !== gen || m.dead) return;
    const again = await A.invoke('get_series', { ...args, window: 'desk' });
    if (g === gen && !m.dead) draw(m, A.toSlots(again, candle, m.inst));
  }

  const EMPTY = '<p class="hint">No tickers yet. Add them in the settings (top left).</p>';

  /** One chart card, appended to the grid. */
  function makeMember(inst) {
    const card = document.createElement('article'); card.className = 'card'; card.dataset.linked = '1'; card.dataset.id = inst.id;
    card.innerHTML = `<div class="c-head"><span class="c-name">${A.esc(inst.name)}</span><span class="c-id"></span>
      <span class="hb-badge unlinked-tag">unlinked</span><span class="c-px"></span><span class="c-perf"></span>
      <span class="c-tools"><button class="hb-action hb-action--secondary hb-action--small hb-action--icon link" type="button" aria-pressed="true" aria-label="Linked to the group" title="Linked">${A.ICON.link}</button>
      <button class="hb-action hb-action--secondary hb-action--small hb-action--icon bell" type="button" data-armed="0" aria-label="Alerts">${A.ICON.bell}</button>
      <button class="hb-action hb-action--secondary hb-action--small hb-action--icon max" type="button" aria-label="Taller" title="Taller">${A.ICON.max}</button></span></div>
      <div class="c-chart"></div>`;
    grid.append(card);
    const chart = A.LWC.createChart(card.querySelector('.c-chart'), A.chartOptions(false));
    const m = { inst, chart, card, linked: true, ind: {} };
    m.onHover = t => showCard(m, t);
    A.measureTool(m, card.querySelector('.c-chart'));   // Shift + click, move, click: change in %, price, bars and time
    card.querySelector('.link').onclick = () => { setLinked(m, !m.linked); syncLinkAll(); };
    card.querySelector('.bell').onclick = () => A.invoke('mark_read', { id: m.inst.id });
    card.querySelector('.max').onclick = () => { card.dataset.max = card.dataset.max === '1' ? '0' : '1'; };
    new ResizeObserver(() => oscHeight(m)).observe(card.querySelector('.c-chart'));
    bus.add(m);
    return m;
  }
  function dropMember(m) { bus.remove(m); m.chart.remove(); m.card.remove(); }

  function build() {
    for (const m of members) { bus.remove(m); m.chart.remove(); }
    grid.innerHTML = '';
    members = settings.instruments.map(makeMember);
    if (!members.length) grid.innerHTML = EMPTY;
    syncLinkAll();
  }

  /** Bring the charts in line with settings.instruments without rebuilding the others: a removed ticker's card goes, an
   *  added one is created and loads on its own, a new order moves the cards. Every other chart keeps its data and view. */
  function sync() {
    const want = new Map(settings.instruments.map(i => [i.id, i]));
    const byId = new Map();
    for (const m of members) {
      const w = want.get(m.inst.id);
      if (!w || w.yahoo !== m.inst.yahoo) dropMember(m); else byId.set(m.inst.id, m);
    }
    grid.querySelector(':scope > .hint')?.remove();
    const fresh = [];
    members = settings.instruments.map(inst => {
      let m = byId.get(inst.id);
      if (m) {
        m.inst = inst;   // the core may have filled in the currency or the market
        const nm = m.card.querySelector('.c-name');
        if (nm.textContent !== inst.name) nm.textContent = inst.name;
      } else { m = makeMember(inst); fresh.push(m); }
      return m;
    });
    // the DOM order follows the list; only cards out of place move
    let at = grid.firstElementChild;
    for (const m of members) { if (m.card !== at) grid.insertBefore(m.card, at); at = m.card.nextElementSibling; }
    if (!members.length) grid.innerHTML = EMPTY;
    syncLinkAll();
    for (const m of fresh) load(m, true);
  }

  /** Load every chart for the current candle size. keep: a time window to show again (a new candle size keeps what
   *  was on screen); without it the chosen range is shown. */
  async function loadAll(keep) {
    const g = ++gen;
    bus.reset();                                            // the old candle's slots must not carry over
    for (const m of members) { m.own = null; m.out = null; }
    for (const m of members) await load(m, false, g);       // from the store: instant
    if (g !== gen) return;
    if (keep && bus.axis.length) bus.show(keep); else bus.settle();
    await Promise.all(members.map(m => load(m, true, g)));  // then only the missing bars; the view keeps its times
  }

  document.getElementById('to-widget').onclick = () => A.invoke('open_widget');

  // the header is the title bar: on Windows (no system frame) it carries the window buttons; on macOS the traffic
  // lights sit in its left corner; Linux keeps the system frame (src-tauri/src/lib.rs `window`)
  {
    const ua = navigator.userAgent, win = window.__TAURI__.window.getCurrentWindow();
    if (/Windows/.test(ua)) {
      document.querySelector('.win-ctl').hidden = false;
      document.getElementById('w-min').onclick = () => win.minimize();
      document.getElementById('w-max').onclick = () => win.toggleMaximize();
      document.getElementById('w-close').onclick = () => win.close();   // the core turns closing the desk into "back to the widget"
    } else if (/Macintosh|Mac OS X/.test(ua)) document.documentElement.classList.add('mac-titlebar');
  }

  // ---------------------------------------------------------------- toolbar: candle and range steer each other
  const tfEl = document.getElementById('d-tf'), rangeEl = document.getElementById('d-range');
  // A new candle size keeps the time window on screen (owner: switching candles must not move the view), cut only to
  // what that size can hold (31 days of 5-minute candles). A range keeps the candle size when it reaches that far and
  // otherwise takes the smallest size that does (5 years needs daily candles); data only ever grows.
  A.seg(tfEl, A.CANDLES, candle, v => {
    const win = bus.visible();
    candle = v;
    if (A.RANGES[range][0] > A.CAP[v]) { range = Object.keys(A.RANGES).filter(r => A.RANGES[r][0] <= A.CAP[v]).at(-1); A.press(rangeEl, range); }
    const keep = win && { from: Math.max(win.from, win.to - A.CAP[v] * 86400), to: win.to };
    saveView();
    loadAll(keep);
  });
  A.seg(rangeEl, Object.keys(A.RANGES), range, v => {
    range = v;
    const days = A.RANGES[v][0];
    if (days <= A.CAP[candle]) { saveView(); applyRange(); return; }
    candle = A.CANDLES.find(c => A.CAP[c] >= days);
    A.press(tfEl, candle);
    saveView();
    loadAll();
  });
  const saveView = () => A.invoke('set_view', { deskCandle: candle, deskRange: range }).catch(e => console.warn(e));
  // Link toggle: pressed while every chart is linked. Click: link all (each snaps to the group) or let every chart move alone.
  function setLinked(m, on) {
    m.linked = on;
    m.card.dataset.linked = on ? '1' : '0';
    const b = m.card.querySelector('.link');
    b.setAttribute('aria-pressed', String(on));
    b.title = on ? 'Linked' : 'Unlinked';
    bus.setLinked(m, on);
  }
  const linkAll = document.getElementById('d-linkall');
  function syncLinkAll() {
    const all = members.length > 0 && members.every(m => m.linked);
    linkAll.setAttribute('aria-pressed', String(all));  }
  linkAll.onclick = () => {
    const on = !members.every(m => m.linked);
    for (const m of members) setLinked(m, on);
    syncLinkAll();
  };
  // Reset view: every chart (linked or not) back to the chosen range, each price axis fitted again
  function resetView() {
    applyRange();
    for (const m of members) {
      if (!m.linked) applyRange(m);
      m.chart.panes().forEach((_, i) => m.chart.priceScale('right', i).applyOptions({ autoScale: true }));
    }
  }
  document.getElementById('d-reset').onclick = resetView;

  // indicators: the kit's checkbox dropdown; the button shows only the count (owner: names are visual noise)
  const indEl = document.getElementById('d-ind'), indList = indEl.querySelector('.ms-list');
  function indSummary() {
    const on = settings.indicators;
    indEl.querySelector('.ms-v').textContent = on.length || '';
  }
  for (const k of IND) {
    const l = document.createElement('label');
    l.innerHTML = `<input type="checkbox"${settings.indicators.includes(k) ? ' checked' : ''}><span class="ms-name">${k}</span>`;
    l.querySelector('input').onchange = e => {
      const on = new Set(settings.indicators);
      e.target.checked ? on.add(k) : on.delete(k);
      save({ indicators: IND.filter(x => on.has(x)) });
      indSummary();
      for (const m of members) if (m.out) draw(m, m.out);
    };
    indList.append(l);
  }
  indSummary();
  KitUI.anchoredPopup?.(indEl, indEl.querySelector('.ms-pop'));
  document.addEventListener('pointerdown', e => { if (indEl.open && !indEl.contains(e.target)) indEl.open = false; });

  // ---------------------------------------------------------------- settings sidebar (machine tracker behaviour)
  let saveTimer = null;
  function save(patch) {
    settings = { ...settings, ...patch };
    clearTimeout(saveTimer);
    saveTimer = setTimeout(() => { saveTimer = null; A.invoke('save_settings', { settings }).catch(e => console.warn(e)); }, 250);
  }
  /** Send a pending save now: before a core command changes the list, so a late save cannot undo it. */
  function flushSave() {
    if (!saveTimer) return Promise.resolve();
    clearTimeout(saveTimer); saveTimer = null;
    return A.invoke('save_settings', { settings }).catch(e => console.warn(e));
  }
  // The panel covers the chart area while open; the charts stay underneath untouched, so closing shows them as they were.
  const panel = document.getElementById('panel'), tog = document.getElementById('panel-toggle');
  const isOpen = () => panel.dataset.open === '1';
  function open(o) {
    const was = isOpen();
    panel.dataset.open = o ? '1' : '0'; panel.inert = !o; tog.setAttribute('aria-pressed', String(o));
    if (o) { panelInfo(); if (!was) panel.focus({ preventScroll: true }); }
    else if (was && (panel.contains(document.activeElement) || document.activeElement === document.body)) tog.focus();
  }
  tog.onclick = () => open(!isOpen());
  /** Calm scrollbar (app.css .sb-calm): the thumb shows while scrolling and with the pointer near the scrollbar. */
  function calmScrollbar(el, scroller, rightEdge) {
    let t = 0;
    el.classList.add('sb-calm');
    scroller.addEventListener('scroll', () => { el.classList.add('sb-on'); clearTimeout(t); t = setTimeout(() => el.classList.remove('sb-on'), 1200); }, { passive: true });
    el.addEventListener('pointermove', e => el.classList.toggle('sb-near', rightEdge() - e.clientX < 24), { passive: true });
    el.addEventListener('pointerleave', () => el.classList.remove('sb-near'));
  }
  calmScrollbar(document.documentElement, window, () => document.documentElement.clientWidth + 14);
  calmScrollbar(panel, panel, () => panel.getBoundingClientRect().right);
  document.documentElement.style.setProperty('--header-h', document.querySelector('.site-header').offsetHeight + 'px');

  A.seg(document.getElementById('p-refresh'), ['auto', '1m', '5m', '15m', '1h'], settings.refresh, v => save({ refresh: v }), { auto: 'Auto', '1m': '1 min', '5m': '5 min', '15m': '15 min', '1h': '1 h' });
  A.seg(document.getElementById('p-type'), ['candles', 'line', 'area'], settings.chart_type, v => { save({ chart_type: v }); for (const m of members) if (m.out) draw(m, m.out); }, { candles: 'Candles', line: 'Line', area: 'Area' });

  // tickers: remove (at once, with Undo for 6 s), reorder by drag or Alt+Up/Down, price alert per ticker
  const listEl = document.getElementById('p-list');
  const ghosts = new Map();   // id -> { inst, pos, timer }: a removed row stays in place as a muted line with Undo
  function renderList() {
    // keep the focus (and the caret in a price field) across a re-render: the core updates the list while it is used
    const act = document.activeElement, li0 = listEl.contains(act) ? act.closest('li') : null;
    const kept = li0 ? { id: li0.dataset.id, sel: ['pm-below', 'pm-above', 'undo', 'rm'].find(c => act.classList.contains(c)), value: act.value, s: act.selectionStart, e: act.selectionEnd } : null;
    const priceField = (e, side, label) => {
      const v = settings.alarms.levels[e.id]?.[side];
      return `<input class="hb-field pm-level pm-${side}" type="text" inputmode="decimal" data-side="${side}" aria-label="${label} price for ${A.esc(e.name)}"        placeholder="${label}${e.currency ? ', ' + A.esc(e.currency) : ''}" value="${v != null ? A.num(v) : ''}">`;
    };
    const items = settings.instruments.filter(i => !ghosts.has(i.id)).map(inst => ({ inst }));
    for (const g of [...ghosts.values()].sort((a, b) => a.pos - b.pos)) items.splice(Math.min(g.pos, items.length), 0, { inst: g.inst, ghost: true });
    listEl.innerHTML = items.map(({ inst: e, ghost }) => ghost
      ? `<li class="pm-ghost" data-id="${A.esc(e.id)}"><span class="pm-text"><span class="pm-name">${A.esc(e.full)}</span><span class="pm-os">Removed</span></span>
        <button class="hb-action hb-action--secondary hb-action--small undo" type="button">Undo</button></li>`
      : `<li draggable="true" tabindex="0" data-id="${A.esc(e.id)}"><span class="pm-text"><span class="pm-name">${A.esc(e.full)}</span><span class="pm-os">${A.esc(e.yahoo)}${e.isin ? ' · ' + e.isin : ''}</span></span>
        ${priceField(e, 'below', 'Below')}${priceField(e, 'above', 'Above')}
        <button class="hb-action hb-action--secondary hb-action--small hb-action--icon rm" type="button" aria-label="Remove ${A.esc(e.full)}" title="Remove">${A.ICON.x}</button></li>`).join('');
    listEl.querySelectorAll('li').forEach(li => {
      const id = li.dataset.id;
      if (li.classList.contains('pm-ghost')) { li.querySelector('.undo').onclick = () => undoRemove(id); return; }
      li.querySelector('.rm').onclick = () => removeTicker(id);
      // your own prices: an empty or unreadable field clears that side
      li.querySelectorAll('.pm-level').forEach(f => f.onchange = ev => {
        const v = A.parseNum(ev.target.value), side = ev.target.dataset.side;
        const p = { ...(settings.alarms.levels[id] || {}) };
        if (Number.isFinite(v) && v > 0) p[side] = v; else delete p[side];
        const levels = { ...settings.alarms.levels };
        if (p.below == null && p.above == null) delete levels[id]; else levels[id] = p;
        save({ alarms: { ...settings.alarms, levels } });
      });
      li.onkeydown = ev => {
        if (ev.target !== li) return;
        if (ev.altKey && (ev.key === 'ArrowUp' || ev.key === 'ArrowDown')) { ev.preventDefault(); const i = settings.instruments.findIndex(x => x.id === id); move(id, i + (ev.key === 'ArrowUp' ? -1 : 1)); listEl.querySelector(`li[data-id="${CSS.escape(id)}"]`)?.focus(); }
        else if (ev.key === 'Delete') { ev.preventDefault(); removeTicker(id); }
      };
      li.ondragstart = ev => { li.classList.add('dragging'); ev.dataTransfer.setData('text/plain', id); };
      li.ondragend = () => li.classList.remove('dragging');
      li.ondragover = ev => ev.preventDefault();
      li.ondrop = ev => { ev.preventDefault(); move(ev.dataTransfer.getData('text/plain'), settings.instruments.findIndex(x => x.id === id)); };
    });
    if (kept) {
      const li = listEl.querySelector(`li[data-id="${CSS.escape(kept.id)}"]`), f = li && (kept.sel && li.querySelector('.' + kept.sel) || li);
      f?.focus();
      if (f && kept.sel?.startsWith('pm-')) { f.value = kept.value; f.setSelectionRange(kept.s, kept.e); }
    }
  }
  function move(id, to) {
    const from = settings.instruments.findIndex(x => x.id === id);
    if (from < 0 || to < 0 || to >= settings.instruments.length || from === to) return;
    const instruments = [...settings.instruments]; const [x] = instruments.splice(from, 1); instruments.splice(to, 0, x);
    save({ instruments }); renderList(); sync();   // the cards move, their charts keep their views
  }
  async function removeTicker(id) {
    const pos = settings.instruments.findIndex(i => i.id === id);
    if (pos < 0) return;
    await flushSave();
    clearTimeout(ghosts.get(id)?.timer);
    ghosts.set(id, { inst: settings.instruments[pos], pos, timer: setTimeout(() => { ghosts.delete(id); renderList(); }, 6000) });
    renderList();
    listEl.querySelector(`li[data-id="${CSS.escape(id)}"] .undo`)?.focus();
    // the core removes it, keeps its alert level for Undo and sends the new list (settings event: that card goes)
    try { await A.invoke('remove_ticker', { id }); }
    catch (e) { console.warn('remove', e); clearTimeout(ghosts.get(id)?.timer); ghosts.delete(id); renderList(); }
  }
  async function undoRemove(id) {
    const g = ghosts.get(id);
    if (!g) return;
    clearTimeout(g.timer); ghosts.delete(id);
    await flushSave();
    await A.invoke('restore_ticker', { id }).catch(e => console.warn('restore', e));
    renderList();
  }

  // add: name-first suggestions (shared add box); the new card loads on its own, the other charts stay as they are
  const presets = await A.invoke('presets').catch(() => []);
  const addBox = A.addBox(document.getElementById('p-search'), document.getElementById('p-found'), {
    instruments: () => settings.instruments,
    removed: () => settings.removed || [],
    presets: () => presets,
    async add(insts) {
      const ids = new Set(settings.instruments.map(i => i.id)), yahoo = new Set(settings.instruments.map(i => i.yahoo));
      const add = insts.filter(i => !ids.has(i.id) && !yahoo.has(i.yahoo) && ids.add(i.id) && yahoo.add(i.yahoo));
      if (!add.length) return;
      save({ instruments: [...settings.instruments, ...add] });
      renderList(); addBox.refresh();
      await flushSave();   // the core knows the ticker before its chart asks for bars
      sync();
    },
    async restore(id) { await flushSave(); await A.invoke('restore_ticker', { id }).catch(e => console.warn('restore', e)); },
    show(id) { open(false); focusChart(id); },
  });

  // alarms and delivery
  const $ = id => document.getElementById(id);
  // one checkbox per rule (element id -> settings field); the automatic rules have no thresholds
  const RULES = { 'a-down': 'down_from_high', 'a-back': 'back_at_high', 'a-day': 'unusual_day', 'a-big': 'big_move', 'a-trend': 'trend_month', 'a-avg200': 'avg200', 'a-plan': 'savings_plan' };
  const ordinal = n => n + ({ 1: 'st', 2: 'nd', 3: 'rd', 21: 'st', 22: 'nd', 23: 'rd' }[n] || 'th');
  $('a-plan-day').innerHTML = Array.from({ length: 28 }, (_, i) => `<option value="${i + 1}">${ordinal(i + 1)} of the month</option>`).join('');
  function bindAlarms() {
    const a = settings.alarms;
    for (const [el, k] of Object.entries(RULES)) $(el).checked = !!a[k];
    $('a-plan-day').value = String(a.savings_day || 1);
    $('n-desktop').checked = settings.notify_desktop; renderPhone();
    $('d-provider').value = settings.provider; $('d-key').value = settings.twelve_key;
    $('sys-auto').checked = settings.autostart;
    $('u-mode').value = settings.updates || 'auto';
  }
  const alarmPatch = p => save({ alarms: { ...settings.alarms, ...p } });
  for (const [el, k] of Object.entries(RULES)) $(el).onchange = e => alarmPatch({ [k]: e.target.checked });
  $('a-plan-day').onchange = e => alarmPatch({ savings_day: Number(e.target.value) });
  $('n-desktop').onchange = e => save({ notify_desktop: e.target.checked });
  // phone: "Link phone" shows a QR code; the phone page reports in through ntfy and the core turns phone push on
  let phoneWait = null;
  const phoneStatus = (t, err = '') => { const st = $('n-status'); st.textContent = t || ' '; st.title = err; };
  function renderPhone() {
    const linked = settings.ntfy && !!settings.ntfy_url, waiting = !!phoneWait;
    $('n-on').hidden = !linked; $('n-off').hidden = linked; $('n-qr').hidden = linked || !waiting;
    $('n-link').textContent = waiting ? 'Cancel' : 'Link phone';
  }
  function stopPhoneWait() { clearInterval(phoneWait?.timer); phoneWait = null; renderPhone(); }
  $('n-link').onclick = async () => {
    if (phoneWait) { stopPhoneWait(); phoneStatus(''); return; }
    await flushSave();
    let qr;
    try { qr = await A.invoke('phone_link'); } catch (e) { phoneStatus('Could not make the QR code.', String(e)); return; }
    $('n-qr-img').innerHTML = qr.svg;
    const since = Math.floor(Date.now() / 1000) - 5, until = Date.now() + 15 * 60e3;
    phoneWait = { timer: setInterval(async () => {
      if (Date.now() > until) { stopPhoneWait(); phoneStatus('Not linked yet. Click Link phone to try again.'); return; }
      try {
        if (await A.invoke('phone_linked', { since })) { stopPhoneWait(); phoneStatus('Linked. Alerts now reach your phone too.'); }
      } catch (e) { phoneStatus('Waiting for your phone (offline?)', String(e)); }
    }, 3000) };
    phoneStatus('Waiting for your phone…');
    renderPhone();
  };
  $('n-test').onclick = async () => {
    phoneStatus('Sending…');
    try { await A.invoke('test_ntfy', { url: settings.ntfy_url }); phoneStatus('Sent. Check your phone.'); }
    catch (e) { phoneStatus('Push failed. Check the connection.', String(e)); }
  };
  $('n-unlink').onclick = async () => {
    await flushSave();
    try { await A.invoke('phone_unlink'); phoneStatus('Unlinked. Your phone gets no more alerts.'); }
    catch (e) { phoneStatus('Could not unlink.', String(e)); }
  };
  $('d-provider').onchange = e => save({ provider: e.target.value });
  $('d-key').onchange = e => save({ twelve_key: e.target.value.trim() });
  $('sys-auto').onchange = e => save({ autostart: e.target.checked });
  $('s-refresh').onclick = () => A.invoke('refresh_now');

  // updates: the core checks on its own; this row shows the state and offers the one fitting action
  let upd = null;
  const hhmm = t => new Date(t * 1000).toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit' });
  function renderUpdate(v) {
    if (!v) return;
    upd = v;
    const s = v.status, btn = $('u-act');
    let line = `Version ${v.current}`, label = 'Check now', note = ' ', busy = false, err = '';
    if (s.state === 'checking') { line += ', checking'; busy = true; }
    else if (s.state === 'up_to_date') { line += ', up to date'; note = `Checked at ${hhmm(s.checked_at)}`; }
    else if (s.state === 'downloading') { line = 'Downloading update' + (s.total ? ` (${Math.floor(s.done * 100 / s.total)} %)` : ''); busy = true; }
    else if (s.state === 'ready') { line = `Version ${s.version} is ready`; label = s.downloaded ? 'Restart now' : 'Install'; note = s.notes || ' '; }
    else if (s.state === 'failed') { line += ', update failed'; label = 'Try again'; note = 'Could not reach the update server or install the update.'; err = s.message; }
    $('u-line').textContent = line;
    btn.textContent = label; btn.disabled = busy;
    $('u-note').textContent = note; $('u-note').title = err;
  }
  $('u-act').onclick = async () => {
    if (upd?.status.state === 'ready') {
      $('u-act').disabled = true;
      try { await A.invoke('update_install'); } catch (e) { renderUpdate(await A.invoke('update_status')); }
    } else renderUpdate(await A.invoke('update_check'));
  };
  $('u-mode').onchange = e => save({ updates: e.target.value });
  A.listen('update', renderUpdate);
  A.invoke('update_status').then(renderUpdate);

  // settings file: everything but this machine's own choices, for another computer or (later) the phone apps
  const fileStatus = (t, err = '') => { const st = $('f-status'); st.textContent = t || ' '; st.title = err; };
  $('f-export').onclick = async () => {
    await flushSave();
    try { const p = await A.invoke('export_settings'); if (p) fileStatus(`Saved to ${p}`); }
    catch (e) { fileStatus('Could not save the file.', String(e)); }
  };
  $('f-import').onclick = async () => {
    await flushSave();
    try {
      const r = await A.invoke('import_settings');
      if (r) fileStatus(`Imported ${r.tickers} ${r.tickers === 1 ? 'ticker' : 'tickers'}` + (r.removed ? `, ${r.removed} moved to Recently removed.` : '.'));
    } catch (e) { fileStatus(String(e).replace(/^./, c => c.toUpperCase()) + '.', String(e)); }
  };

  // stored data: one line, per-ticker details with Reload, the folder, and Clear all behind a confirm step
  const mbText = b => (b / 1048576).toLocaleString(undefined, { maximumFractionDigits: b < 10 * 1048576 ? 1 : 0 }) + ' MB';
  const day = t => new Date(t * 1000).toLocaleDateString();
  let storeBytes = 0;
  function renderStore(info) {
    const list = info.tickers || [];
    storeBytes = info.bytes;
    const n = info.tickers ? list.length : settings.instruments.length;
    $('s-info').textContent = `${mbText(info.bytes)} · ${n.toLocaleString()} ${n === 1 ? 'ticker' : 'tickers'}`;
    $('s-folder').title = info.path || '';
    const nameOf = id => settings.instruments.find(i => i.id === id)?.name || (settings.removed || []).find(r => r.inst.id === id)?.inst.name || id;
    const listed = new Set(settings.instruments.map(i => i.id));
    const offline = navigator.onLine === false;
    $('s-list').innerHTML = list.length ? list.map(t => `<li data-id="${A.esc(t.id)}"><span class="pm-text"><span class="pm-name">${A.esc(nameOf(t.id))}</span>
        <span class="pm-os">${t.bars.toLocaleString()} bars${t.bars ? ` · ${day(t.first)} to ${day(t.last)}` : ''}${listed.has(t.id) ? '' : ' · removed'}</span></span>
        <span class="s-acts">${listed.has(t.id) ? `<button class="hb-action hb-action--secondary hb-action--small reload" type="button"${offline ? ' disabled title="Needs a connection"' : ''}>Reload</button>` : ''}
        <button class="hb-action hb-action--secondary hb-action--small clear" type="button">Clear</button></span></li>`).join('')
      : '<li><span class="pm-os">Nothing stored</span></li>';
    $('s-list').querySelectorAll('.clear').forEach(b => b.onclick = async () => {
      const id = b.closest('li').dataset.id;
      b.disabled = true;
      try { await A.invoke('clear_ticker', { id }); } catch (e) { console.warn('clear', e); b.title = 'Clear failed: ' + e; }
      panelInfo();
    });
    $('s-list').querySelectorAll('.reload').forEach(b => b.onclick = async () => {
      const id = b.closest('li').dataset.id;
      b.disabled = true;
      try {
        await A.invoke('reload_ticker', { id });
        const m = members.find(x => x.inst.id === id);
        if (m) await load(m, true);   // refill now; the chart keeps its view
      } catch (e) { console.warn('reload', e); b.title = 'Reload failed: ' + e; }
      b.disabled = false;
      panelInfo();
    });
  }
  const confirmClear = on => { $('s-confirm').hidden = !on; $('s-clear').parentElement.hidden = on; if (on) $('s-clear-no').focus(); };
  $('s-folder').onclick = () => A.invoke('open_data_folder').catch(e => console.warn('folder', e));
  $('s-clear').onclick = () => { $('s-confirm-text').textContent = `Delete all stored data (${mbText(storeBytes)})?`; confirmClear(true); };
  $('s-clear-no').onclick = () => { confirmClear(false); $('s-clear').focus(); };
  $('s-clear-yes').onclick = async () => { confirmClear(false); await A.invoke('clear_store').catch(e => console.warn('clear', e)); panelInfo(); loadAll(); };
  $('s-details').addEventListener('toggle', () => { if ($('s-details').open) panelInfo(); else confirmClear(false); });

  async function panelInfo() {
    const [info, log] = await Promise.all([A.invoke('store_info'), A.invoke('alarm_log')]);
    renderStore(info);
    $('d-calls').textContent = `Today: ${info.calls.yahoo || 0} Yahoo calls, ${info.calls.twelvedata || 0} Twelve Data of 800.`;
    $('p-log').innerHTML = log.length ? log.slice(0, 10).map(e => `<li><span class="pm-text"><span class="pm-name">${A.esc(e.text)}</span><span class="pm-os">${new Date(e.at * 1000).toLocaleString()}</span></span></li>`).join('') : '<li><span class="pm-os">None yet</span></li>';
  }

  async function refreshAlarms() {
    const log = await A.invoke('alarm_log');
    unread = new Set(log.filter(e => !e.read).map(e => e.id));
    for (const m of members) bell(m);
    if (panel.dataset.open === '1') panelInfo();
  }

  // ---------------------------------------------------------------- core events
  A.listen('bars', changed => {
    const ids = new Set(changed.filter(c => c.res === A.BASE[candle] || c.res === '1d').map(c => c.id));
    for (const m of members) if (ids.has(m.inst.id)) load(m, false);
  });
  A.listen('settings', s => {
    const prev = settings, same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
    settings = s;
    const list = !same(s.instruments, prev.instruments), levels = !same(s.alarms?.levels, prev.alarms?.levels);
    if (list || levels) renderList();
    if (list) sync();   // only the added, removed or moved cards change
    if (list || !same(s.removed, prev.removed)) addBox.refresh();
    if (s.ntfy !== prev.ntfy || s.ntfy_url !== prev.ntfy_url) renderPhone();
    // choices changed outside this page (an imported settings file): every control shows the new value
    if (!same(s.alarms, prev.alarms) || s.notify_desktop !== prev.notify_desktop || s.provider !== prev.provider || s.twelve_key !== prev.twelve_key || s.autostart !== prev.autostart) bindAlarms();
    A.press($('p-refresh'), s.refresh); A.press($('p-type'), s.chart_type);
    // the desk's view changed outside this page (an imported settings file): the toolbar follows
    const [c, r] = viewOf(s);
    if (c !== candle || r !== range) {
      const recandle = c !== candle;
      candle = c; range = r; A.press(tfEl, candle); A.press(rangeEl, range);
      if (recandle) loadAll(); else applyRange();
    }
    const indChanged = !same(s.indicators, prev.indicators);
    if (indChanged) { for (const l of indList.querySelectorAll('label')) l.querySelector('input').checked = s.indicators.includes(l.querySelector('.ms-name').textContent); indSummary(); }
    if (indChanged || s.chart_type !== prev.chart_type) for (const m of members) if (m.out) draw(m, m.out);
  });
  A.listen('alarm', async () => { await refreshAlarms(); for (const m of members) load(m, false); });
  A.listen('alarms-read', refreshAlarms);
  const focusChart = id => {
    const m = members.find(x => x.inst.id === id);
    if (!m) return;
    m.card.scrollIntoView({ behavior: 'smooth', block: 'center' });
    m.card.classList.add('flash'); setTimeout(() => m.card.classList.remove('flash'), 1200);
    A.invoke('mark_read', { id });
  };
  A.listen('focus-chart', focusChart);
  A.listen('open-settings', () => open(true));
  // keys: Ctrl+K opens the settings with the add field focused (no visible control); Ctrl+Z undoes the last remove while
  // its Undo row shows (a text field with text keeps its own undo); Esc closes the panel (the add field uses Esc first)
  document.addEventListener('keydown', e => {
    const mod = (e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey, k = e.key.toLowerCase();
    if (mod && k === 'k') { e.preventDefault(); open(true); addBox.focus(); }
    else if (mod && k === 'z' && isOpen() && ghosts.size) {
      const a = document.activeElement;
      if (a?.matches?.('input, textarea') && a.value) return;
      e.preventDefault();
      undoRemove([...ghosts.keys()].at(-1));
    } else if (e.key === 'Escape' && isOpen()) open(false);
    else if (k === 'r' && !e.ctrlKey && !e.metaKey && !e.altKey && !isOpen() && !document.activeElement?.matches?.('input, textarea, select')) resetView();
  });
  document.addEventListener('kit:themechange', () => {
    for (const m of members) {
      m.chart.applyOptions(A.chartOptions(false));
      if (m.out) {
        // new theme colours: recreate the series
        for (const k of Object.keys(m.ind || {})) for (const s of m.ind[k]) m.chart.removeSeries(s);
        m.ind = {};
        if (m.main) m.chart.removeSeries(m.main);
        m.main = null; m.markers = null; m.type = null;
        draw(m, m.out);
      }
    }
  });

  bindAlarms();
  renderList();
  build();
  refreshAlarms();
  loadAll();
  // the core creates this window on demand and passes what to show in the address (?focus=<id>, ?settings=1)
  const intent = new URLSearchParams(location.search);
  if (intent.get('settings')) open(true);
  if (intent.get('focus')) requestAnimationFrame(() => focusChart(intent.get('focus')));
})();
