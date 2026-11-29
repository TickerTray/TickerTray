/* Widget: one linked mini chart per ETF on one time axis. */
(async () => {
  const A = App;
  let settings = await A.invoke('get_settings');
  let candle = settings.widget_candle || '1H';
  let unread = new Set();
  const bus = A.makeBus();
  const rowsEl = document.getElementById('w-rows');
  let members = [];

  // the shared time axis in the bottom card: a chart with an invisible series and no own crosshair label
  const axisOpts = () => ({
    ...A.chartOptions(true), handleScale: false, handleScroll: false,
    timeScale: { ...A.chartOptions(true).timeScale, visible: true },
    crosshair: { vertLine: { visible: false, labelVisible: false }, horzLine: { visible: false, labelVisible: false } },
  });
  const axisEl = document.getElementById('w-axis'), pillEl = document.getElementById('w-pill');
  const axis = A.LWC.createChart(axisEl, axisOpts());
  const axisM = { chart: axis, main: axis.addSeries(A.LWC.LineSeries, { visible: false }), linked: true, follower: true, times: [], byTime: new Map() };
  // the hovered time as a rounded pill over the axis (the chart's own label is square)
  axisM.onHover = t => {
    const x = t != null ? axis.timeScale().timeToCoordinate(t) : null;
    if (x == null) { pillEl.hidden = true; return; }
    const d = new Date(t * 1000), intraday = !['1D', '1W'].includes(candle);
    pillEl.textContent = d.toLocaleString(undefined, intraday
      ? { weekday: 'short', day: '2-digit', month: '2-digit', hour: '2-digit', minute: '2-digit' }
      : { weekday: 'short', day: '2-digit', month: '2-digit', year: '2-digit' });
    pillEl.hidden = false;
    const half = pillEl.offsetWidth / 2, foot = pillEl.parentElement.clientWidth;
    pillEl.style.left = Math.max(half, Math.min(foot - half, axisEl.offsetLeft + x)) + 'px';
  };
  bus.add(axisM);
  // hover state: shown while the mouse is inside; cleared on leave, and when the core sees the cursor outside the window
  // (WebView2 often misses the leave event of a frameless window)
  // The chart library keeps drawing its crosshair where the mouse was when it misses the leave, so the line itself is
  // switched off while the mouse is outside and on again when it comes back.
  const widgetEl = document.querySelector('.widget');
  let hovering = false;
  const crosshair = on => members.forEach(m => m.chart.applyOptions({ crosshair: { vertLine: { visible: on } } }));
  const leave = () => { hovering = false; bus.clearAll(); crosshair(false); pillEl.hidden = true; };
  widgetEl.addEventListener('mousemove', () => { if (!hovering) { hovering = true; crosshair(true); } });
  // The top bar and the time axis open only while the window has focus (a click on the widget), never on mere hover:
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
      + (unread.has(m.inst.id) ? '<i class="flag" title="New alarm"></i>' : '')
      + (m.out?.stale ? `<i class="stale-mark" title="Data from ${m.out.last_fetch ? new Date(m.out.last_fetch * 1000).toLocaleTimeString() : 'before this start'}"></i>` : '');
  }

  // All rows and the axis hold one shared time grid (A.unionTimes), so the same moment sits at the same place in every
  // row even when markets differ. Every row sets its own view by time (the same window for all); later data keeps the
  // view (keepView). When a row brings new times, every row is redrawn on the larger grid.
  let grid = null;
  function paint(m) {
    // the data swap itself is marked as ours (keepView), so its interim range never reaches the linked rows
    A.keepView(m, () => A.setMain(m, m.out.bars, 'candles', grid));
    if (!m.viewSet) { A.setView(m, A.windowFor(m.out.bars, A.W_SPAN[candle])); m.viewSet = true; }
    showRow(m, null);
  }
  function draw(m, out) {
    m.out = out;
    if (!out.bars.length) { marks(m); return; }
    const next = A.unionTimes(members);
    if (A.sameGrid(next, grid)) paint(m);
    else {
      grid = next;
      for (const o of members) if (o.out?.bars.length) paint(o);
      axisM.main.setData(grid.map(t => ({ time: t, value: 0 })));
      axisM.times = grid;
      axisM.byTime = new Map(grid.map(t => [t, { close: 0 }]));
    }
    const lead = members.find(o => o.view);
    if (lead) axis.timeScale().setVisibleRange(lead.view);   // the axis shows the rows' window
    marks(m);
  }

  // gen: answers for an earlier candle size that arrive late are dropped
  let gen = 0;
  async function load(m, fill, g = gen) {
    const args = { id: m.inst.id, candle };
    const out = await A.invoke('get_series', { ...args, window: 'widget' });
    if (g !== gen) return;
    draw(m, out);
    if (!fill) return;
    const changed = await A.invoke('fill_series', args).catch(e => { console.warn(m.inst.id, e); return false; });
    if (!changed || g !== gen) return;
    const again = await A.invoke('get_series', { ...args, window: 'widget' });
    if (g === gen) draw(m, again);
  }

  function build() {
    for (const m of members) { bus.remove(m); m.chart.remove(); }
    rowsEl.innerHTML = '';
    members = settings.instruments.map(inst => {
      const row = document.createElement('div'); row.className = 'w-row';
      row.innerHTML = `<div class="w-meta" title="${A.esc(inst.full)}: open in the chart desk"><span class="w-name"></span><span class="w-ch"></span></div><div class="w-chart"></div>`;
      rowsEl.append(row);
      const chart = A.LWC.createChart(row.querySelector('.w-chart'), A.chartOptions(true));
      const m = { inst, chart, row, linked: true };
      m.onHover = t => showRow(m, t);
      A.track(m);
      row.querySelector('.w-meta').onclick = () => { A.invoke('open_desk', { id: inst.id }); A.invoke('mark_read', { id: inst.id }); };
      bus.add(m);
      marks(m);
      return m;
    });
    if (!members.length) rowsEl.innerHTML = '<p class="w-empty">No ETFs yet. Add some in the chart desk settings.</p>';
    crosshair(hovering);
    fitHeight();
  }

  // The window holds the top bar, the rows and the time axis (at most 80 % of the screen; more rows scroll); the width
  // stays the user's. The bars are transparent at rest, so only the rows card is seen.
  function fitHeight() {
    const gap = parseFloat(getComputedStyle(widgetEl).rowGap) || 0;
    // the real content height of the rows (sub-pixel rows and the missing last separator included), plus 1 px slack
    // so rounding never leaves the rows a pixel short
    const card = getComputedStyle(document.querySelector('.w-card'));
    const h = document.querySelector('.w-head').offsetHeight + document.querySelector('.w-foot').offsetHeight + 2 * gap
      + parseFloat(card.paddingTop) + parseFloat(card.paddingBottom) + rowsEl.scrollHeight + 1;
    const target = Math.min(Math.ceil(h), Math.round(screen.availHeight * .8));
    if (target > innerHeight || target < innerHeight - 2) {
      const T = window.__TAURI__;
      T.window.getCurrentWindow().setSize(new T.dpi.LogicalSize(innerWidth, target)).catch(e => console.warn('fit', e));
    }
  }

  async function loadAll() {
    const g = ++gen;
    grid = null;
    for (const m of members) { m.times = []; m.viewSet = false; m.view = null; m.out = null; }
    for (const m of members) await load(m, false, g);       // from the store first: instant
    await Promise.all(members.map(m => load(m, true, g)));  // then only what is missing
  }

  async function refreshAlarms() {
    const log = await A.invoke('alarm_log');
    unread = new Set(log.filter(e => !e.read).map(e => e.id));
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
    const rebuild = JSON.stringify(s.instruments) !== JSON.stringify(settings.instruments);
    settings = s; showPin();
    const recandle = s.widget_candle !== candle;
    if (recandle) { candle = s.widget_candle; A.press(document.getElementById('w-tf'), candle); }
    if (rebuild) build();
    if (rebuild || recandle) loadAll();
  });
  A.listen('alarm', refreshAlarms);
  A.listen('alarms-read', refreshAlarms);
  document.addEventListener('kit:themechange', () => {
    for (const m of members) m.chart.applyOptions(A.chartOptions(true));
    crosshair(hovering);
    axis.applyOptions(axisOpts());
    for (const m of members) if (m.out) { m.mainType = null; m.chart.removeSeries(m.main); m.main = null; draw(m, m.out); }
  });
  showPin();
  build();
  refreshAlarms();
  loadAll();
  // the axis follows every linked move, so the row values (change over the visible window) update from here
  axis.timeScale().subscribeVisibleLogicalRangeChange(() => members.forEach(m => showRow(m, null)));
})();
