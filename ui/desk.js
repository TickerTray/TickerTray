/* Chart desk: one full-width chart per ETF, linked, with the settings sidebar. */
(async () => {
  const A = App;
  let settings = await A.invoke('get_settings');
  let candle = settings.default_candle || '1H';
  let range = Object.keys(A.RANGES).filter(r => A.RANGES[r][1] === candle && A.RANGES[r][0] <= A.CAP[candle]).at(-1) || '1M';
  let unread = new Set();
  const IND = ['SMA 50', 'SMA 200', 'Bollinger', 'RSI', 'Volume'];
  const bus = A.makeBus();
  const grid = document.getElementById('d-grid');
  bus.watchLeave(grid);
  let members = [];

  // ---------------------------------------------------------------- one chart
  function showCard(m, t) {
    const out = m.out;
    if (!out?.bars.length) return;
    const last = out.bars.at(-1).c;
    m.card.querySelector('.c-px').textContent = A.money(last, out.currency);
    const el = m.card.querySelector('.c-ch');
    if (out.prev_close) { const ch = (last / out.prev_close - 1) * 100; el.textContent = A.pct(ch); el.className = 'c-ch ' + (ch >= 0 ? 'up' : 'down'); el.title = 'Change since the previous close'; }
    const b = t && m.byTime?.get(t);
    const id = m.card.querySelector('.c-id');
    if (b) id.textContent = `O ${A.num(b.open)}  H ${A.num(b.high)}  L ${A.num(b.low)}  C ${A.num(b.close)}`;
    else id.textContent = m.inst.yahoo.split('.')[0] + (out.stale ? '  ·  data from ' + (out.last_fetch ? new Date(out.last_fetch * 1000).toLocaleTimeString() : 'before this start') : '');
  }

  function bell(m) {
    const b = m.card.querySelector('.bell'), mine = (m.out?.alarms || []);
    b.dataset.armed = unread.has(m.inst.id) ? '1' : '0';
    b.title = mine.length ? 'Last alarm: ' + mine.at(-1).text + (unread.has(m.inst.id) ? ' (click: mark read)' : '') : 'No alarms yet';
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

  // Linked charts hold one shared time grid (A.unionTimes), so the same moment sits at the same place in every linked
  // chart even when markets differ; an unlinked chart keeps its own bars. Later data (a fill with older history, a
  // refresh) keeps the visible time window (keepView); a new candle or range sets it.
  let shared = null;
  function paint(m) {
    A.keepView(m, () => {
      A.setMain(m, m.out.bars, settings.chart_type, m.linked ? shared : null);
      indicators(m, m.out);
    });
  }
  /** Recompute the shared grid; repaint every linked chart (except `skip`) when it changed. */
  function regrid(skip) {
    const next = A.unionTimes(members.filter(o => o.linked));
    if (A.sameGrid(next, shared)) return;
    shared = next;
    for (const o of members) if (o !== skip && o.linked && o.out?.bars.length) paint(o);
  }

  function draw(m, out) {
    m.out = out;
    const bars = out.bars;
    if (!bars.length) { showCard(m, null); return; }
    const fresh = !m.viewSet;
    if (m.linked) regrid(m);
    paint(m);
    // alarm markers on the bar that contains the alarm's day
    const markers = out.alarms.map(a => {
      let i = bars.length - 1;
      while (i > 0 && bars[i].t > a.bar_t) i--;
      return { time: bars[i].t, position: 'belowBar', color: A.col('--energy'), shape: 'arrowUp', text: a.rule === 'drawdown' ? `-${Math.round(a.value)} % vs high` : a.rule === 'rsi' ? `RSI ${Math.round(a.value)}` : a.rule };
    }).filter((x, i, arr) => arr.findIndex(y => y.time === x.time) === i).sort((a, b) => a.time - b.time);
    if (m.markers) m.markers.setMarkers(markers); else m.markers = A.LWC.createSeriesMarkers(m.main, markers);
    if (fresh) { applyRange(m); m.viewSet = true; }   // every chart sets the same time window itself, so they line up
    showCard(m, null);
    bell(m);
  }

  // Oscillator pane (RSI): a quarter of the chart height (owner: at most a third). Set again on every resize, because
  // the desk loads while hidden (height 0) and "taller" changes the height.
  function oscHeight(m) {
    const h = m.card.querySelector('.c-chart').clientHeight, osc = m.chart.panes()[1];
    if (h > 0 && osc) osc.setHeight(Math.round(h / 4));
  }

  function applyRange(only) {
    for (const m of only ? [only] : members) {
      if (!m.out?.bars.length || (!only && !m.linked)) continue;
      A.setView(m, A.windowFor(m.out.bars, A.RANGES[range][0]));
    }
  }

  // gen: answers for an earlier candle size that arrive late are dropped
  let gen = 0;
  async function load(m, fill, g = gen) {
    const args = { id: m.inst.id, candle };
    const out = await A.invoke('get_series', { ...args, window: 'desk' });
    if (g !== gen) return;
    draw(m, out);
    if (!fill) return;
    const changed = await A.invoke('fill_series', args).catch(e => { console.warn(m.inst.id, e); return false; });
    if (!changed || g !== gen) return;
    const again = await A.invoke('get_series', { ...args, window: 'desk' });
    if (g === gen) draw(m, again);
  }

  function build() {
    for (const m of members) { bus.remove(m); m.chart.remove(); }
    grid.innerHTML = '';
    members = settings.instruments.map(inst => {
      const card = document.createElement('article'); card.className = 'card'; card.dataset.linked = '1'; card.dataset.id = inst.id;
      card.innerHTML = `<div class="c-head"><span class="c-name">${A.esc(inst.name)}</span><span class="c-id" title="${A.esc(inst.full)}${inst.isin ? ' · ' + inst.isin : ''} · ${A.esc(inst.yahoo)}"></span>
        <span class="hb-badge unlinked-tag">unlinked</span><span class="c-px"></span><span class="c-ch"></span>
        <span class="c-tools"><button class="hb-action hb-action--secondary hb-action--small hb-action--icon link" type="button" aria-pressed="true" aria-label="Linked to the group" title="Linked: moves with the group">${A.ICON.link}</button>
        <button class="hb-action hb-action--secondary hb-action--small hb-action--icon bell" type="button" data-armed="0" aria-label="Alarms">${A.ICON.bell}</button>
        <button class="hb-action hb-action--secondary hb-action--small hb-action--icon max" type="button" aria-label="Taller" title="Taller">${A.ICON.max}</button></span></div>
        <div class="c-chart"></div>`;
      grid.append(card);
      const chart = A.LWC.createChart(card.querySelector('.c-chart'), A.chartOptions(false));
      const m = { inst, chart, card, linked: true, ind: {} };
      m.onHover = t => showCard(m, t);
      A.track(m);
      card.querySelector('.link').onclick = () => { setLinked(m, !m.linked); syncLinkAll(); };
      card.querySelector('.bell').onclick = () => A.invoke('mark_read', { id: inst.id });
      card.querySelector('.max').onclick = () => { card.dataset.max = card.dataset.max === '1' ? '0' : '1'; };
      new ResizeObserver(() => oscHeight(m)).observe(card.querySelector('.c-chart'));
      bus.add(m);
      return m;
    });
    if (!members.length) grid.innerHTML = '<p class="hint">No ETFs yet: open the settings (top left) and add some.</p>';
    syncLinkAll();
  }

  async function loadAll() {
    const g = ++gen;
    shared = null;
    for (const m of members) { m.viewSet = false; m.times = []; m.view = null; m.out = null; }   // old candle's bars must not lead the new view
    for (const m of members) await load(m, false, g);       // from the store: instant
    await Promise.all(members.map(m => load(m, true, g)));  // then only the missing bars
  }

  document.getElementById('to-widget').onclick = () => A.invoke('open_widget');

  // ---------------------------------------------------------------- toolbar: candle and range steer each other
  const tfEl = document.getElementById('d-tf'), rangeEl = document.getElementById('d-range');
  A.seg(tfEl, A.CANDLES, candle, v => {
    candle = v;
    if (A.RANGES[range][0] > A.CAP[v]) { range = Object.keys(A.RANGES).filter(r => A.RANGES[r][0] <= A.CAP[v]).at(-1); A.press(rangeEl, range); }
    loadAll();
  });
  const capName = d => d === Infinity ? 'all history' : d >= 1830 ? 'up to 5 years' : d >= 365 ? 'up to 1 year' : 'up to 1 month';
  for (const b of tfEl.children) b.title = `${b.dataset.v} candles: ${capName(A.CAP[b.dataset.v])}`;
  A.seg(rangeEl, Object.keys(A.RANGES), range, v => {
    range = v;
    const tf = A.RANGES[v][1];
    if (tf !== candle) { candle = tf; A.press(tfEl, tf); loadAll(); } else applyRange();
  });
  for (const b of rangeEl.children) b.title = `${b.dataset.v} with ${A.RANGES[b.dataset.v][1]} candles`;
  // Link toggle: pressed while every chart is linked. Click: link all (each snaps to the group) or let every chart move alone.
  function setLinked(m, on) {
    m.linked = on;
    m.card.dataset.linked = on ? '1' : '0';
    const b = m.card.querySelector('.link');
    b.setAttribute('aria-pressed', String(on));
    b.title = on ? 'Linked: moves with the group' : 'Unlinked: moves alone; click to snap back';
    // joining or leaving the group changes the shared grid: repaint this chart on its new time points
    shared = null;
    regrid(m);
    if (m.out?.bars.length) paint(m);
    if (on) bus.snap(m);
  }
  const linkAll = document.getElementById('d-linkall');
  function syncLinkAll() {
    const all = members.length > 0 && members.every(m => m.linked);
    linkAll.setAttribute('aria-pressed', String(all));
    linkAll.title = all ? 'Linked: all charts move together. Click to let each chart move alone' : 'Click to link all charts';
  }
  linkAll.onclick = () => {
    const on = !members.every(m => m.linked);
    for (const m of members) setLinked(m, on);
    syncLinkAll();
  };

  // indicators: the kit's checkbox dropdown; the button shows only the count (owner: names are visual noise)
  const indEl = document.getElementById('d-ind'), indList = indEl.querySelector('.ms-list');
  function indSummary() {
    const on = settings.indicators;
    indEl.querySelector('.ms-v').textContent = on.length || '';
    indEl.title = on.join(', ') || 'No indicators';   // no highlighted state: only the count (owner)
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
    saveTimer = setTimeout(() => A.invoke('save_settings', { settings }).catch(e => console.warn(e)), 250);
  }
  const panel = document.getElementById('panel'), tog = document.getElementById('panel-toggle');
  const open = o => { panel.dataset.open = o ? '1' : '0'; panel.inert = !o; tog.setAttribute('aria-pressed', String(o)); if (o) panelInfo(); };
  tog.onclick = () => open(panel.dataset.open !== '1');
  document.addEventListener('keydown', e => { if (e.key === 'Escape') open(false); });
  document.addEventListener('pointerdown', e => { if (panel.dataset.open === '1' && !panel.contains(e.target) && !tog.contains(e.target)) open(false); });
  document.documentElement.style.setProperty('--header-h', document.querySelector('.site-header').offsetHeight + 'px');

  A.seg(document.getElementById('p-refresh'), ['auto', '1m', '5m', '15m', '1h'], settings.refresh, v => save({ refresh: v }), { auto: 'Auto', '1m': '1 min', '5m': '5 min', '15m': '15 min', '1h': '1 h' });
  A.seg(document.getElementById('p-tf'), A.CANDLES, settings.default_candle, v => save({ default_candle: v }));
  A.seg(document.getElementById('p-type'), ['candles', 'line', 'area'], settings.chart_type, v => { save({ chart_type: v }); for (const m of members) if (m.out) draw(m, m.out); }, { candles: 'Candles', line: 'Line', area: 'Area' });

  // instruments: remove, reorder by drag, price alarm per ETF
  const listEl = document.getElementById('p-list');
  function renderList() {
    listEl.innerHTML = settings.instruments.map((e, i) => `<li draggable="true" data-i="${i}"><span class="pm-text"><span class="pm-name">${A.esc(e.full)}</span><span class="pm-os">${A.esc(e.yahoo)}${e.isin ? ' · ' + e.isin : ''}</span></span>
      <input class="hb-field pm-level" type="text" inputmode="decimal" aria-label="Price alarm for ${A.esc(e.name)}" placeholder="${e.currency ? 'Alert, ' + A.esc(e.currency) : 'Alert price'}" value="${settings.alarms.levels[e.id] != null ? A.num(settings.alarms.levels[e.id]) : ''}">
      <button class="hb-action hb-action--secondary hb-action--small hb-action--icon" type="button" aria-label="Remove ${A.esc(e.full)}">${A.ICON.x}</button></li>`).join('');
    listEl.querySelectorAll('li').forEach(li => {
      const i = +li.dataset.i, inst = settings.instruments[i];
      li.querySelector('button').onclick = () => { const instruments = settings.instruments.filter((_, j) => j !== i); save({ instruments }); renderList(); renderFound(); build(); loadAll(); };
      li.querySelector('.pm-level').onchange = ev => {
        const v = parseFloat(ev.target.value.replace(/\./g, '').replace(',', '.'));
        const levels = { ...settings.alarms.levels };
        if (Number.isFinite(v) && v > 0) levels[inst.id] = v; else delete levels[inst.id];
        save({ alarms: { ...settings.alarms, levels } });
      };
      li.ondragstart = ev => { li.classList.add('dragging'); ev.dataTransfer.setData('text/plain', String(i)); };
      li.ondragend = () => li.classList.remove('dragging');
      li.ondragover = ev => ev.preventDefault();
      li.ondrop = ev => {
        ev.preventDefault();
        const from = +ev.dataTransfer.getData('text/plain'), to = i;
        if (from === to) return;
        const instruments = [...settings.instruments]; const [x] = instruments.splice(from, 1); instruments.splice(to, 0, x);
        save({ instruments }); renderList(); build(); loadAll();
      };
    });
  }

  // add: search Yahoo (name, ticker, ISIN); an empty field lists the popular ETFs not yet added
  const foundEl = document.getElementById('p-found'), searchEl = document.getElementById('p-search');
  const presets = await A.invoke('presets');
  let hits = [];
  function renderFound() {
    const have = new Set(settings.instruments.map(i => i.yahoo));
    const q = searchEl.value.trim();
    const rows = q ? hits.map(h => ({ name: h.name || h.short, sub: `${h.symbol} · ${h.exchange}${h.kind !== 'ETF' ? ' · ' + h.kind : ''}`, add: { id: h.symbol, isin: null, name: (h.short || h.name).slice(0, 22), full: h.name || h.short, yahoo: h.symbol } }))
      : presets.map(p => ({ name: p.full, sub: `${p.yahoo.split('.')[0]} · ${p.isin}`, add: p }));
    const list = rows.filter(r => !have.has(r.add.yahoo));
    foundEl.innerHTML = list.length ? list.map((r, i) => `<li><span class="pm-text"><span class="pm-name">${A.esc(r.name)}</span><span class="pm-os">${A.esc(r.sub)}</span></span><button class="hb-action hb-action--secondary hb-action--small hb-action--icon" type="button" data-i="${i}" aria-label="Add ${A.esc(r.name)}">${A.ICON.plus}</button></li>`).join('')
      : `<li><span class="pm-os">${q ? 'No matches' : 'All presets added'}</span></li>`;
    foundEl.querySelectorAll('button').forEach(b => b.onclick = () => {
      const inst = list[+b.dataset.i].add;
      save({ instruments: [...settings.instruments, inst] });
      renderList(); renderFound(); build(); loadAll();
    });
  }
  let searchTimer = null;
  searchEl.oninput = () => {
    clearTimeout(searchTimer);
    if (!searchEl.value.trim()) { hits = []; renderFound(); return; }
    searchTimer = setTimeout(async () => { hits = await A.invoke('search', { query: searchEl.value.trim() }).catch(() => []); renderFound(); }, 350);
  };

  // alarms and delivery
  const $ = id => document.getElementById(id);
  function bindAlarms() {
    const a = settings.alarms;
    $('a-dd').checked = a.drawdown; $('a-dd-levels').value = a.drawdown_levels.join(',');
    $('a-drop').checked = a.drop; $('a-drop-sigma').value = String(a.drop_sigma);
    $('a-rsi').checked = a.rsi; $('a-rsi-level').value = String(a.rsi_level);
    $('a-sma').checked = a.sma200;
    $('n-desktop').checked = settings.notify_desktop; $('n-ntfy').checked = settings.ntfy; $('n-url').value = settings.ntfy_url;
    $('d-provider').value = settings.provider; $('d-key').value = settings.twelve_key;
    $('sys-auto').checked = settings.autostart;
  }
  const alarmPatch = p => save({ alarms: { ...settings.alarms, ...p } });
  $('a-dd').onchange = e => alarmPatch({ drawdown: e.target.checked });
  $('a-dd-levels').onchange = e => alarmPatch({ drawdown_levels: e.target.value.split(',').map(Number) });
  $('a-drop').onchange = e => alarmPatch({ drop: e.target.checked });
  $('a-drop-sigma').onchange = e => alarmPatch({ drop_sigma: Number(e.target.value) });
  $('a-rsi').onchange = e => alarmPatch({ rsi: e.target.checked });
  $('a-rsi-level').onchange = e => alarmPatch({ rsi_level: Number(e.target.value) });
  $('a-sma').onchange = e => alarmPatch({ sma200: e.target.checked });
  $('n-desktop').onchange = e => save({ notify_desktop: e.target.checked });
  $('n-ntfy').onchange = e => save({ ntfy: e.target.checked });
  $('n-url').onchange = e => save({ ntfy_url: e.target.value.trim() });
  $('n-test').onclick = async () => {
    $('n-status').textContent = 'Sending…';
    try { await A.invoke('test_ntfy', { url: $('n-url').value.trim() }); $('n-status').textContent = 'Sent. Check your phone.'; }
    catch (e) { $('n-status').textContent = 'Failed: ' + e; }
  };
  $('d-provider').onchange = e => save({ provider: e.target.value });
  $('d-key').onchange = e => save({ twelve_key: e.target.value.trim() });
  $('sys-auto').onchange = e => save({ autostart: e.target.checked });
  $('s-clear').onclick = async () => { await A.invoke('clear_store'); panelInfo(); loadAll(); };
  $('s-refresh').onclick = () => A.invoke('refresh_now');

  async function panelInfo() {
    const [info, log] = await Promise.all([A.invoke('store_info'), A.invoke('alarm_log')]);
    const mb = (info.bytes / 1048576).toLocaleString(undefined, { maximumFractionDigits: 1 });
    $('s-info').textContent = `${mb} MB on disk · ${info.bars.toLocaleString()} bars · ${settings.instruments.length} ETFs. Charts open from here; only missing bars are downloaded.`;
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
    const rebuild = JSON.stringify(s.instruments) !== JSON.stringify(settings.instruments);
    settings = s;
    if (rebuild) { renderList(); renderFound(); build(); loadAll(); }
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
  document.addEventListener('kit:themechange', () => {
    for (const m of members) {
      m.chart.applyOptions(A.chartOptions(false));
      if (m.out) {
        // new theme colours: recreate the series
        for (const k of Object.keys(m.ind || {})) for (const s of m.ind[k]) m.chart.removeSeries(s);
        m.ind = {};
        m.chart.removeSeries(m.main); m.main = null; m.markers = null; m.mainType = null;
        draw(m, m.out);
      }
    }
  });

  bindAlarms();
  renderList();
  renderFound();
  build();
  refreshAlarms();
  loadAll();
  // the core creates this window on demand and passes what to show in the address (?focus=<id>, ?settings=1)
  const intent = new URLSearchParams(location.search);
  if (intent.get('settings')) open(true);
  if (intent.get('focus')) requestAnimationFrame(() => focusChart(intent.get('focus')));
})();
