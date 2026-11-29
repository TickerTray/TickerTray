/* Widget: one linked mini chart per ticker. Each row packs its own bars without gaps (owner: a market's closed hours
   are noise) and all rows show the same time window; no time axis (owner: visual noise). */
(async () => {
  const A = App;
  let settings = await A.invoke('get_settings');
  let candle = settings.widget_candle || '1H';
  let unread = new Map();   // ticker id -> text of its latest unread alert
  const bus = A.makeBus();
  const rowsEl = document.getElementById('w-rows');
  let members = [];
  // hover state: shown while the mouse is inside; cleared on leave, and when the core sees the cursor outside the window
  // (WebView2 often misses the leave event of a frameless window)
  // The chart library keeps drawing its crosshair where the mouse was when it misses the leave, so the line itself is
  // switched off while the mouse is outside and on again when it comes back.
  const widgetEl = document.querySelector('.widget');
  let hovering = false;
  const crosshair = on => members.forEach(m => m.chart.applyOptions({ crosshair: { vertLine: { visible: on } } }));
  const leave = () => { hovering = false; bus.clearAll(); crosshair(false); };
  widgetEl.addEventListener('mousemove', () => { if (!hovering) { hovering = true; crosshair(true); } });
  // The top bar opens only while the window has focus (a click on the widget), never on mere hover:
  // a widget on the desktop must not jump open whenever the mouse crosses it. Clicking elsewhere closes them.
  // The window is already focused when the core creates it, so a focus event alone never arrives on the first click:
  // pressing inside the widget opens the bars, and losing focus (page blur or the core's window event) closes them.
  const setActive = on => widgetEl.classList.toggle('active', on);
  widgetEl.addEventListener('pointerdown', () => setActive(true));
  window.addEventListener('focus', () => setActive(true));
  window.addEventListener('blur', () => setActive(false));
  A.listen('widget-focus', on => setActive(!!on));
  widgetEl.addEventListener('mouseleave', leave);
  A.listen('pointer-left', leave);

  function showRow(m, t) {
    const bars = m.out?.bars;
    if (!bars?.length) return;
    const r = m.chart.timeScale().getVisibleLogicalRange();
    const firstVisible = A.firstBarFrom(m, r?.from);
    // no price in the widget (owner: prices say little here); only the change over the visible window, or up to the hovered bar
    const hovered = t && m.byTime?.get(t);
    const close = hovered ? hovered.close : bars.at(-1).c;
    const ch = (close / firstVisible.c - 1) * 100, el = m.row.querySelector('.w-ch');
    el.textContent = A.pct(ch); el.className = 'w-ch ' + (ch >= 0 ? 'up' : 'down');
  }

  function marks(m) {
    const name = m.row.querySelector('.w-name');
    name.innerHTML = A.esc(m.inst.name)
      + (unread.has(m.inst.id) ? `<i class="flag" title="${A.esc(unread.get(m.inst.id))}"></i>` : '')
      + (m.out?.stale ? `<i class="stale-mark" title="Data from ${m.out.last_fetch ? new Date(m.out.last_fetch * 1000).toLocaleTimeString() : 'before this start'}"></i>` : '');
  }

  // Every row sets its own view by time (the same window for all, so they show the same period); later data keeps the
  // view (keepView). Linked moves map through bar times (makeBus), so markets with different hours still move together.
  function draw(m, out) {
    m.out = out;
    if (!out.bars.length) { marks(m); return; }
    // the data swap itself is marked as ours (keepView), so its interim range never reaches the linked rows
    A.keepView(m, () => A.setMain(m, out.bars, 'candles'));
    if (!m.viewSet) {
      // a row added later takes the rows' current window instead of the default span
      const lead = m.snapIn && bus.lead(m);
      A.setView(m, lead?.view || A.windowFor(out.bars, A.W_SPAN[candle]));
      m.snapIn = false; m.viewSet = true;
    }
    showRow(m, null);
    marks(m);
  }

  // gen: answers for an earlier candle size that arrive late are dropped
  let gen = 0;
  async function load(m, fill, g = gen) {
    const args = { id: m.inst.id, candle };
    const out = await A.invoke('get_series', { ...args, window: 'widget' });
    if (g !== gen || m.dead) return;   // dead: the ticker was removed meanwhile
    draw(m, out);
    if (!fill) return;
    const changed = await A.invoke('fill_series', args).catch(e => { console.warn(m.inst.id, e); return false; });
    if (!changed || g !== gen || m.dead) return;
    const again = await A.invoke('get_series', { ...args, window: 'widget' });
    if (g === gen && !m.dead) draw(m, again);
  }

  const EMPTY = '<p class="w-empty">No tickers yet. Add them in the chart desk settings.</p>';
  /** One row, appended to the rows card. */
  function makeRow(inst) {
    const row = document.createElement('div'); row.className = 'w-row';
    row.innerHTML = `<div class="w-meta" title="${A.esc(inst.full)}: open in the chart desk"><span class="w-name"></span><span class="w-ch"></span></div><div class="w-chart"></div>`;
    rowsEl.append(row);
    const chart = A.LWC.createChart(row.querySelector('.w-chart'), A.chartOptions(true));
    const m = { inst, chart, row, linked: true };
    m.onHover = t => showRow(m, t);
    A.track(m);
    // the row value (change over the visible window) follows every move of the row, its own or a linked one
    chart.timeScale().subscribeVisibleLogicalRangeChange(() => showRow(m, null));
    row.querySelector('.w-meta').onclick = () => { A.invoke('open_desk', { id: m.inst.id }); A.invoke('mark_read', { id: m.inst.id }); };
    bus.add(m);
    marks(m);
    return m;
  }

  function build() {
    for (const m of members) { m.dead = true; bus.remove(m); m.chart.remove(); }
    rowsEl.innerHTML = '';
    members = settings.instruments.map(makeRow);
    if (!members.length) rowsEl.innerHTML = EMPTY;
    crosshair(hovering);
    fitHeight();
  }

  /** Bring the rows in line with settings.instruments without rebuilding the others: a removed ticker's row goes, an
   *  added one is created and loads on its own, a new order moves the rows. The other rows keep their data and view. */
  function sync() {
    const want = new Map(settings.instruments.map(i => [i.id, i]));
    const byId = new Map();
    for (const m of members) {
      const w = want.get(m.inst.id);
      if (!w || w.yahoo !== m.inst.yahoo) { m.dead = true; bus.remove(m); m.chart.remove(); m.row.remove(); }
      else byId.set(m.inst.id, m);
    }
    rowsEl.querySelector(':scope > .w-empty')?.remove();
    const fresh = [];
    members = settings.instruments.map(inst => {
      let m = byId.get(inst.id);
      if (m) { m.inst = inst; m.row.querySelector('.w-meta').title = `${inst.full}: open in the chart desk`; marks(m); }
      else { m = makeRow(inst); m.snapIn = true; fresh.push(m); }
      return m;
    });
    let at = rowsEl.firstElementChild;
    for (const m of members) { if (m.row !== at) rowsEl.insertBefore(m.row, at); at = m.row.nextElementSibling; }
    if (!members.length) rowsEl.innerHTML = EMPTY;
    crosshair(hovering);
    fitHeight();
    for (const m of fresh) load(m, true);
  }

  // The window holds the top bar and the rows (at most 80 % of the screen; more rows scroll); the width stays the
  // user's. The top bar is transparent at rest, so only the rows card is seen.
  function fitHeight() {
    const gap = parseFloat(getComputedStyle(widgetEl).rowGap) || 0;
    // the real content height of the rows (sub-pixel rows and the missing last separator included), plus 1 px slack
    // so rounding never leaves the rows a pixel short
    const card = getComputedStyle(document.querySelector('.w-card'));
    const h = document.querySelector('.w-head').offsetHeight + gap
      + parseFloat(card.paddingTop) + parseFloat(card.paddingBottom) + rowsEl.scrollHeight + 1;
    const target = Math.min(Math.ceil(h), Math.round(screen.availHeight * .8));
    if (target > innerHeight || target < innerHeight - 2) {
      const T = window.__TAURI__;
      T.window.getCurrentWindow().setSize(new T.dpi.LogicalSize(innerWidth, target)).catch(e => console.warn('fit', e));
    }
  }

  async function loadAll() {
    const g = ++gen;
    for (const m of members) { m.times = []; m.viewSet = false; m.snapIn = false; m.view = null; m.out = null; }
    for (const m of members) await load(m, false, g);       // from the store first: instant
    await Promise.all(members.map(m => load(m, true, g)));  // then only what is missing
  }

  async function refreshAlarms() {
    // newest first: each ticker's dot names its latest unread alert
    const log = await A.invoke('alarm_log');
    unread = new Map();
    for (const e of log) if (!e.read && !unread.has(e.id)) unread.set(e.id, e.text);
    members.forEach(marks);
  }

  // header
  A.seg(document.getElementById('w-tf'), A.CANDLES, candle, async v => {
    candle = v;
    settings = { ...settings, widget_candle: v };
    A.invoke('save_settings', { settings });
    await loadAll();
  });
  for (const b of document.getElementById('w-tf').children) b.title = `${b.dataset.v} candles`;
  const pin = document.getElementById('w-pin');
  const showPin = () => { pin.setAttribute('aria-pressed', String(settings.widget_pinned)); pin.title = settings.widget_pinned ? 'Pinned: always on top' : 'Pin on top'; };
  pin.onclick = () => A.invoke('win_pin', { on: !settings.widget_pinned });
  document.getElementById('w-desk').onclick = () => A.invoke('open_desk', { id: null });
  document.getElementById('w-hide').onclick = () => A.invoke('win_hide');

  // core events
  A.listen('bars', changed => {
    const ids = new Set(changed.filter(c => c.res === A.BASE[candle] || c.res === '1d').map(c => c.id));
    for (const m of members) if (ids.has(m.inst.id)) load(m, false);
  });
  A.listen('settings', s => {
    const changed = JSON.stringify(s.instruments) !== JSON.stringify(settings.instruments);
    settings = s; showPin();
    const recandle = s.widget_candle !== candle;
    if (recandle) { candle = s.widget_candle; A.press(document.getElementById('w-tf'), candle); }
    if (changed) sync();   // only the added, removed or moved rows change
    if (recandle) loadAll();
  });
  A.listen('alarm', refreshAlarms);
  A.listen('alarms-read', refreshAlarms);
  document.addEventListener('kit:themechange', () => {
    for (const m of members) m.chart.applyOptions(A.chartOptions(true));
    crosshair(hovering);
    for (const m of members) if (m.out) { m.mainType = null; m.chart.removeSeries(m.main); m.main = null; draw(m, m.out); }
  });
  showPin();
  build();
  refreshAlarms();
  loadAll();
})();
