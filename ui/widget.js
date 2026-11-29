/* Widget: one linked mini chart per ETF on one time axis. */
(async () => {
  const A = App;
  let settings = await A.invoke('get_settings');
  let candle = settings.widget_candle || '1H';
  let unread = new Set();
  const bus = A.makeBus();
  const rowsEl = document.getElementById('w-rows');
  let members = [];

  // the shared time axis under the last row: a chart with an invisible series
  const axis = A.LWC.createChart(document.getElementById('w-axis'), {
    ...A.chartOptions(true), handleScale: false, handleScroll: false,
    timeScale: { visible: true, borderVisible: false, timeVisible: true, rightOffset: 3 }, crosshair: { vertLine: { visible: false }, horzLine: { visible: false } },
  });
  const axisM = { chart: axis, main: axis.addSeries(A.LWC.LineSeries, { visible: false }), linked: true, follower: true, times: [], byTime: new Map() };
  bus.add(axisM);

  function showRow(m, t) {
    const bars = m.out?.bars;
    if (!bars?.length) return;
    const r = m.chart.timeScale().getVisibleLogicalRange();
    const firstVisible = bars[Math.max(0, Math.min(bars.length - 1, Math.ceil(r?.from ?? 0)))];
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
      + (m.out?.stale ? `<i class="stale-mark" title="Data from ${m.out.last_fetch ? new Date(m.out.last_fetch * 1000).toLocaleTimeString('de-DE') : 'before this start'}"></i>` : '');
  }

  // Every row sets its own view by time (the same window for all, so they line up); later data keeps the view (keepView).
  function draw(m, out) {
    m.out = out;
    if (!out.bars.length) { marks(m); return; }
    // the data swap itself is marked as ours (keepView), so its interim range never reaches the linked rows
    A.keepView(m, () => A.setMain(m, out.bars, 'candles'));
    if (!m.viewSet) { A.setView(m, A.windowFor(out.bars, A.W_SPAN[candle])); m.viewSet = true; }
    if (m === members[0]) {
      axisM.main.setData(out.bars.map(A.toLine));
      axisM.times = m.times;
      axisM.byTime = m.byTime;
      if (m.view) axis.timeScale().setVisibleRange(m.view);   // the axis shows the first row's window
    }
    showRow(m, null);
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
    fitHeight();
  }

  // The window is as tall as its rows (at most 80 % of the screen; more rows scroll); the width stays the user's.
  function fitHeight() {
    const w = document.querySelector('.widget'), cs = getComputedStyle(w);
    const rowH = rowsEl.firstElementChild?.getBoundingClientRect().height || 0;
    const h = parseFloat(cs.paddingTop) + parseFloat(cs.paddingBottom) + document.querySelector('.w-head').getBoundingClientRect().height
      + parseFloat(getComputedStyle(document.querySelector('.w-head')).marginBottom) + rowH * Math.max(1, members.length) + document.getElementById('w-axis').getBoundingClientRect().height;
    const target = Math.min(Math.ceil(h), Math.round(screen.availHeight * .8));
    if (Math.abs(target - innerHeight) > 2) {
      const T = window.__TAURI__;
      T.window.getCurrentWindow().setSize(new T.dpi.LogicalSize(innerWidth, target)).catch(e => console.warn('fit', e));
    }
  }

  async function loadAll() {
    const g = ++gen;
    for (const m of members) { m.times = []; m.viewSet = false; m.view = null; }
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
    for (const m of [...members, axisM]) m.chart.applyOptions(A.chartOptions(true));
    axis.applyOptions({ timeScale: { visible: true }, handleScale: false, handleScroll: false });
    for (const m of members) if (m.out) { m.mainType = null; m.chart.removeSeries(m.main); m.main = null; draw(m, m.out); }
  });
  showPin();
  build();
  refreshAlarms();
  loadAll();
  // the axis follows every linked move, so the row values (change over the visible window) update from here
  axis.timeScale().subscribeVisibleLogicalRangeChange(() => members.forEach(m => showRow(m, null)));
})();
