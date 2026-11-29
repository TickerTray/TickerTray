/* kithelpers for tool pages (no dependencies): window.KitUI.
   cssVar(name, el)     the raw design token or addon variable
   cssColor(name, el)   a resolved CSS color for canvas
   chipText(hex)        '#050506' or '#ffffff', whichever has the higher WCAG contrast on that fill (>= 4.5:1 needed)
   auditScrollbars()    in the browser pane: [] when every overflow container has a styled scrollbar, else the offenders
   range(el)            syncs a range slider's filled track (--fill) after its value was set in code
   rangeControl(input, {scale, format, value, onInput, keyStep})  slider over any value scale, fixed-width value output
   figures(el, text)    sets el's text with every digit in an equal-width .fig cell, so dates, times and numbers line up in
                        columns (DM Sans has no tabular digits) */
(function () {
  const cssVar = (name, el = document.documentElement) => getComputedStyle(el).getPropertyValue(name).trim();

  function cssColor(name, el = document.documentElement) {
    const value = cssVar(name, el);
    if (!CSS.supports('color', value)) return '';
    const probe = document.createElement('span');
    probe.hidden = true;
    probe.style.setProperty('display', 'none', 'important');
    probe.style.setProperty('background-color', value, 'important');
    // Canvas and form controls cannot reliably style a child probe. Resolve
    // their token here while carrying over their computed color context.
    const { color, colorScheme } = getComputedStyle(el);
    const parent = el.parentElement || el;
    probe.style.setProperty('color', color, 'important');
    probe.style.setProperty('color-scheme', colorScheme, 'important');
    parent.append(probe);
    try {
      return getComputedStyle(probe).backgroundColor;
    } finally {
      probe.remove();
    }
  }

  const root = document.documentElement;
  const themeKey = 'kit-theme';
  const systemTheme = window.matchMedia('(prefers-color-scheme: dark)');
  const validTheme = value => ['light', 'dark', 'system'].includes(value);
  const effectiveTheme = () => systemTheme.matches ? 'dark' : 'light';
  function readTheme() {
    try {
      const value = localStorage.getItem(themeKey);
      return validTheme(value) ? value : null;
    } catch {
      return null;
    }
  }

  let preference = readTheme();
  let appliedTheme;
  const boundButtons = new WeakSet();
  const selectGroups = new WeakSet();
  const getTheme = () => root.dataset.theme === 'dark' || root.dataset.theme === 'light'
    ? root.dataset.theme : effectiveTheme();

  function applyTheme(value) {
    const theme = value === 'system' ? effectiveTheme() : value;
    const changed = preference !== value || appliedTheme !== theme || root.dataset.theme !== theme;
    preference = value;
    appliedTheme = theme;
    if (root.dataset.theme !== theme) root.dataset.theme = theme;
    if (changed) document.dispatchEvent(new CustomEvent('kit:themechange', {
      detail: { theme, preference },
    }));
    return theme;
  }

  const theme = {
    get: getTheme,
    set(value) {
      if (!validTheme(value)) throw new RangeError('Expected light, dark or system');
      try {
        localStorage.setItem(themeKey, value);
      } catch {
        // The current page can still switch themes if storage is unavailable.
      }
      return applyTheme(value);
    },
    toggle() {
      return theme.set(getTheme() === 'light' ? 'dark' : 'light');
    },
    // The saved choice: 'light', 'dark' or 'system' (follows the computer).
    preference() {
      return preference ?? 'system';
    },
    // Light | System | Dark selector on a group element. An empty group gets the three buttons.
    select(group) {
      if (selectGroups.has(group)) return;
      selectGroups.add(group);
      if (!group.querySelector('button')) {
        group.classList.add('seg', 'seg--compact');
        group.setAttribute('role', 'group');
        group.setAttribute('aria-label', 'Theme');
        // Icons, not words (Lucide, ISC): sun, monitor (follows the computer), moon. The label is the accessible name.
        const icons = {
          light: '<circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2 12h2M20 12h2M6.34 17.66l-1.41 1.41M19.07 4.93l-1.41 1.41"/>',
          system: '<rect width="20" height="14" x="2" y="3" rx="2"/><path d="M8 21h8M12 17v4"/>',
          dark: '<path d="M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z"/>',
        };
        for (const [value, label] of [['light', 'Light theme'], ['system', 'Follow the computer'], ['dark', 'Dark theme']]) {
          const button = document.createElement('button');
          button.type = 'button';
          button.dataset.themePref = value;
          button.title = label;
          button.setAttribute('aria-label', label);
          button.innerHTML = '<svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">' + icons[value] + '</svg>';
          group.append(button);
        }
      }
      const sync = () => group.querySelectorAll('button[data-theme-pref]').forEach(button => {
        button.setAttribute('aria-pressed', String(button.dataset.themePref === theme.preference()));
      });
      group.addEventListener('click', event => {
        const button = event.target.closest('button[data-theme-pref]');
        if (!button) return;
        theme.set(button.dataset.themePref);
        sync();
      });
      document.addEventListener('kit:themechange', sync);
      sync();
    },
    bind(button) {
      if (boundButtons.has(button)) return;
      boundButtons.add(button);
      if (preference === null) applyTheme('system');
      const sync = () => button.setAttribute('aria-pressed', String(getTheme() === 'light'));
      sync();
      button.addEventListener('click', theme.toggle);
      document.addEventListener('kit:themechange', sync);
    },
  };

  // Overlay placement: a popup positioned absolutely against its host (the host is its containing block) never
  // leaves the viewport. It opens on its CSS side (or options.side: 'above' | 'below'), flips to the other side when
  // that side has more room, shrinks to the room left (and scrolls, unless options.scroll is false) and shifts
  // sideways to stay on screen. The gap between host and popup is the one the CSS sets.
  function placePopup(host, popup, options = {}) {
    const style = popup.style;
    const scrolled = popup.scrollTop;  // re-placing never moves the reader's scroll position
    style.insetBlockStart = style.insetBlockEnd = style.maxHeight = style.maxWidth = style.translate = style.overflowY = '';
    // A host can replace the anchored popup with its own fixed mobile sheet.
    if (getComputedStyle(popup).position !== 'absolute') return;
    const gutter = options.gutter ?? 8;
    const viewport = document.documentElement;
    const anchor = host.getBoundingClientRect();
    const maxWidth = Math.max(0, viewport.clientWidth - 2 * gutter);
    if (popup.getBoundingClientRect().width > maxWidth) style.maxWidth = maxWidth + 'px';
    let box = popup.getBoundingClientRect();
    const cssAbove = box.bottom <= anchor.top + 1;
    const gap = Math.max(0, cssAbove ? anchor.top - box.bottom : box.top - anchor.bottom);
    const room = {above: anchor.top - gap - gutter, below: viewport.clientHeight - anchor.bottom - gap - gutter};
    const preferred = options.side || (cssAbove ? 'above' : 'below');
    const other = preferred === 'above' ? 'below' : 'above';
    const side = box.height > room[preferred] && room[other] > room[preferred] ? other : preferred;
    style.insetBlockStart = side === 'above' ? 'auto' : `calc(100% + ${gap}px)`;
    style.insetBlockEnd = side === 'above' ? `calc(100% + ${gap}px)` : 'auto';
    style.maxHeight = Math.max(0, room[side]) + 'px';
    if (options.scroll !== false && box.height > room[side]) style.overflowY = 'auto';
    if (scrolled) popup.scrollTop = scrolled;
    // Translate from the host's resolved inline offset, including RTL.
    box = popup.getBoundingClientRect();
    const left = Math.max(gutter, Math.min(box.left, viewport.clientWidth - gutter - box.width));
    if (left !== box.left) style.translate = (left - box.left) + 'px';
  }

  // Keep a <details> popup placed while it is open: on opening, on scroll and resize, and when its content changes size.
  const anchoredPopups = new WeakMap();
  function anchoredPopup(details, popup, options = {}) {
    if (anchoredPopups.has(details)) return anchoredPopups.get(details);
    let frame = 0;
    let listeners;
    const update = () => { if (details.open) placePopup(details, popup, options); };
    const schedule = () => { if (!frame) frame = requestAnimationFrame(() => { frame = 0; update(); }); };
    // Scrolling inside the popup is the reader's own; only the page or an outer container moving re-places it.
    const pageScrolled = (event) => { if (!(event.target instanceof Node && popup.contains(event.target))) schedule(); };
    const resized = new ResizeObserver(schedule);
    function toggled() {
      listeners?.abort(); resized.disconnect(); cancelAnimationFrame(frame); frame = 0;
      if (!details.open) return;
      update();
      listeners = new AbortController();
      const passive = {signal: listeners.signal, passive: true};
      window.addEventListener('resize', schedule, passive);
      window.addEventListener('scroll', pageScrolled, {...passive, capture: true});
      resized.observe(popup.firstElementChild || popup);
    }
    details.addEventListener('toggle', toggled);
    toggled();
    const handle = {update, stop() { details.removeEventListener('toggle', toggled); listeners?.abort(); resized.disconnect(); anchoredPopups.delete(details); }};
    anchoredPopups.set(details, handle);
    return handle;
  }

  let pickerSequence = 0;
  const enhancedSelects = new WeakMap();
  function searchSelect(select, options = {}) {
    if (enhancedSelects.has(select)) return enhancedSelects.get(select);
    if (!(select instanceof HTMLSelectElement) || select.multiple) throw new TypeError('Expected a single select');
    const label = options.label || select.getAttribute('aria-label') || 'Choose';
    const originalHidden = select.hidden;
    const details = document.createElement('details'); details.className = 'ms';
    const summary = document.createElement('summary');
    const caption = document.createElement('span'); caption.className = 'ms-l'; caption.textContent = label;
    const value = document.createElement('span'); value.className = 'ms-v';
    summary.append(caption, value);
    const popup = document.createElement('div'); popup.className = 'ms-pop ms-pop--fit';
    const search = document.createElement('input'); search.type = 'search'; search.className = 'ms-q';
    search.placeholder = options.searchPlaceholder || 'Search ' + label.toLowerCase();
    search.setAttribute('aria-label', search.placeholder);
    const list = document.createElement('div'); list.className = 'ms-list';
    list.setAttribute('role', 'radiogroup'); list.setAttribute('aria-label', label);
    popup.append(search, list); details.append(summary, popup);
    select.hidden = true; select.after(details);
    const group = 'kit-picker-' + (++pickerSequence);
    const collator = new Intl.Collator(undefined, {numeric: true, sensitivity: 'base'});
    const normalize = text => String(text).normalize('NFKD').replace(/[\u0300-\u036f]/g, '').toLowerCase().replace(/[^\p{L}\p{N}]+/gu, ' ').trim();
    const describe = option => ({
      label: option.dataset.label || option.label,
      count: option.dataset.count,
      search: option.dataset.search || '',
    });
    let placementListeners;
    let placementFrame = 0;
    // The list scrolls inside the popup, so the popup itself only gets its height limit.
    function fitPopup() { placePopup(details, popup, {scroll: false}); }
    function schedulePlacement(event) {
      if (event.target === list || event.target === popup || placementFrame) return;
      placementFrame = requestAnimationFrame(() => {
        placementFrame = 0;
        if (details.open) fitPopup();
      });
    }
    function stopPlacement() {
      placementListeners?.abort();
      cancelAnimationFrame(placementFrame);
      placementFrame = 0;
    }
    function choose(option) {
      select.value = option.value;
      select.dispatchEvent(new Event('change', {bubbles: true}));
      refresh(); details.open = false; summary.focus({preventScroll: true});
    }
    function render() {
      list.replaceChildren();
      const terms = normalize(search.value).split(/\s+/).filter(Boolean);
      const items = [...select.options].map(option => ({option, ...describe(option)}))
        .filter(item => {
          if (!terms.length) return true;
          const compact = normalize(item.label + ' ' + item.search).replaceAll(' ', '');
          return terms.every(term => compact.includes(term));
        })
        .sort((a, b) => (a.option.value === '' ? -1 : b.option.value === '' ? 1 : collator.compare(a.label, b.label)));
      for (const item of items) {
        const row = document.createElement('label');
        const radio = document.createElement('input'); radio.type = 'radio'; radio.name = group;
        radio.value = item.option.value; radio.checked = select.value === item.option.value;
        radio.disabled = select.disabled || item.option.disabled || !!item.option.closest('optgroup[disabled]');
        radio.addEventListener('change', () => { if (radio.checked) choose(item.option); });
        const name = document.createElement('span'); name.className = 'ms-name'; name.textContent = item.label;
        row.append(radio, name);
        if (item.count != null) {
          const count = document.createElement('span'); count.className = 'n'; count.textContent = item.count;
          count.setAttribute('aria-label', item.count + ' records'); row.append(count);
        }
        list.append(row);
      }
      if (!items.length) {
        const empty = document.createElement('p'); empty.className = 'hb-empty';
        empty.setAttribute('role', 'status'); empty.textContent = 'No matches'; list.append(empty);
      }
    }
    function refresh() {
      const selected = select.selectedOptions[0];
      value.textContent = selected ? describe(selected).label : options.placeholder || 'Choose';
      details.classList.toggle('on', !!select.value);
      details.setAttribute('aria-disabled', String(select.disabled)); details.inert = select.disabled;
      if (select.disabled) details.open = false;
      if (details.open) render();
    }
    function opened() {
      stopPlacement();
      if (!details.open) return;
      document.querySelectorAll('details.ms[open]').forEach(other => { if (other !== details) other.open = false; });
      search.value = ''; render(); fitPopup(); search.focus({preventScroll: true});
      placementListeners = new AbortController();
      const listenerOptions = {signal: placementListeners.signal, passive: true};
      window.addEventListener('resize', schedulePlacement, listenerOptions);
      window.addEventListener('scroll', schedulePlacement, {...listenerOptions, capture: true});
    }
    search.addEventListener('input', render);
    details.addEventListener('toggle', opened);
    details.addEventListener('keydown', event => {
      if (event.key === 'Escape') { event.preventDefault(); details.open = false; summary.focus({preventScroll: true}); }
      if (event.target === search && event.key === 'ArrowDown') { event.preventDefault(); list.querySelector('input:enabled')?.focus(); }
      if (event.target === search && event.key === 'Enter') { event.preventDefault(); list.querySelector('input:enabled')?.click(); }
    });
    select.addEventListener('change', refresh);
    const observer = new MutationObserver(refresh);
    observer.observe(select, {childList: true, subtree: true, attributes: true,
      attributeFilter: ['label', 'value', 'disabled', 'selected', 'data-label', 'data-count', 'data-search']});
    const controller = {element: details, refresh, destroy() {
      stopPlacement();
      observer.disconnect(); select.removeEventListener('change', refresh);
      details.remove(); select.hidden = originalHidden; enhancedSelects.delete(select);
    }};
    enhancedSelects.set(select, controller); refresh(); return controller;
  }

  const luminance = hex => {
    const c = [1, 3, 5].map(i => parseInt(hex.slice(i, i + 2), 16) / 255)
      .map(v => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
    return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
  };

  function chipText(hex) {
    const L = luminance(hex);
    const contrast = other => (Math.max(L, other) + 0.05) / (Math.min(L, other) + 0.05);
    return contrast(luminance('#050506')) >= contrast(1) ? '#050506' : '#ffffff';
  }

  // Geometry rules (owner, 2026-11-23): innermost rounded rectangles use the one --radius (pills and circles excepted);
  // an outer surface holding inner elements at an inset has the concentric radius (--radius + that inset), so the gap
  // stays constant around the corner; every filled surface has the same padding on all four sides. Returns [] when clean.
  function auditGeometry(scope = document) {
    const bad = [];
    const radius = parseFloat(getComputedStyle(root).getPropertyValue('--radius')) || 4;
    const name = el => (el.id ? '#' + el.id : el.tagName.toLowerCase() + (el.className && typeof el.className === 'string' ? '.' + el.className.trim().split(/\s+/).join('.') : ''));
    for (const el of scope.querySelectorAll('*')) {
      const box = el.getBoundingClientRect();
      if (!box.width || !box.height) continue;
      const cs = getComputedStyle(el);
      if (cs.visibility === 'hidden' || cs.display === 'none') continue;
      const radii = ['TopLeft', 'TopRight', 'BottomRight', 'BottomLeft'].map(k => parseFloat(cs['border' + k + 'Radius']) || 0);
      const filled = cs.backgroundColor !== 'rgba(0, 0, 0, 0)' && cs.backgroundColor !== 'transparent';
      const pad = [cs.paddingTop, cs.paddingRight, cs.paddingBottom, cs.paddingLeft].map(parseFloat);
      // Valid: the one radius, or a concentric outer corner (radius + the padding the inner elements sit at), or a pill.
      const concentric = radius + Math.min(...pad);
      const round = r => r > 0 && Math.abs(r - radius) > 0.5 && Math.abs(r - concentric) > 0.5 && r < Math.min(box.width, box.height) / 2 - 0.5;
      if (radii.some(round)) bad.push(name(el) + ' corner radius ' + radii.find(round) + 'px, expected ' + radius + 'px or ' + Math.round(concentric * 10) / 10 + 'px (radius + padding)');
      if (filled && el.children.length > 1 && Math.max(...pad) > 0 && Math.max(...pad) - Math.min(...pad) > 0.5 && !['BUTTON', 'SELECT', 'INPUT', 'SUMMARY', 'TD', 'TH', 'TR', 'TABLE'].includes(el.tagName)) {
        bad.push(name(el) + ' padding ' + pad.map(v => Math.round(v * 10) / 10).join(' / ') + ' is not equal on all sides');
      }
    }
    return bad;
  }

  function auditScrollbars() {
    const bad = [];
    const scrolls = v => v === 'auto' || v === 'scroll' || v === 'overlay';
    for (const el of [document.documentElement, ...document.querySelectorAll('*')]) {
      const cs = getComputedStyle(el);
      const overflowing = el === document.documentElement || scrolls(cs.overflowX) || scrolls(cs.overflowY);
      const styled = CSS.supports('selector(::-webkit-scrollbar)') ? getComputedStyle(el, '::-webkit-scrollbar').width !== 'auto' : (cs.scrollbarColor !== 'auto' && cs.scrollbarWidth !== 'auto');
      if (overflowing && !styled) {
        bad.push((el.id ? '#' + el.id : el.tagName.toLowerCase() + (el.className ? '.' + String(el.className).trim().split(/\s+/).join('.') : '')) + ' scrollbar not styled');
      }
      if ((el.tagName === 'AUDIO' || el.tagName === 'VIDEO') && el.hasAttribute('controls')) bad.push(el.tagName.toLowerCase() + ' has native controls');
    }
    return bad;
  }

  function figures(el, text) {
    el.replaceChildren(...String(text).split(/(\d)/).filter(Boolean).map(part => {
      if (!/^\d$/.test(part)) return document.createTextNode(part);
      const cell = document.createElement('span');
      cell.className = 'fig';
      cell.textContent = part;
      return cell;
    }));
    el.setAttribute('aria-label', String(text));
  }

  // Range sliders: --fill is the filled share of the track (WebKit has no progress pseudo-element). Inputs from the
  // user update it through the delegated listener; call range(el) after setting a value in code.
  function range(el) {
    const min = el.min === '' ? 0 : +el.min;
    const max = el.max === '' ? 100 : +el.max;
    el.style.setProperty('--fill', `${max > min ? ((+el.value - min) / (max - min)) * 100 : 0}%`);
  }
  document.addEventListener('input', event => { if (event.target?.matches?.('input[type="range"]')) range(event.target); }, true);
  const rangeAll = () => document.querySelectorAll('input[type="range"]').forEach(range);
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', rangeAll, { once: true }); else rangeAll();

  // Range control: the slider runs over 0..steps and a scale maps its position t in [0, 1] to a value and back.
  // linear(min, max); log(min, max, zero) with t = 0 meaning 0 when zero is true; ends(min, max) with fine steps near
  // both ends (for shares like 99.9 %). The output gets the formatted value with equal-width digits.
  const rangeScales = {
    linear: (min = 0, max = 1) => ({ toValue: t => min + (max - min) * t, toPos: v => (v - min) / (max - min) }),
    log: (min, max, zero = false) => {
      const a = Math.log10(min), b = Math.log10(max), off = zero ? 0.02 : 0;
      return {
        toValue: t => (zero && t < off ? 0 : 10 ** (a + (b - a) * (t - off) / (1 - off))),
        toPos: v => (zero && v <= 0 ? 0 : off + (1 - off) * (Math.log10(Math.max(v, min)) - a) / (b - a)),
      };
    },
    ends: (min = 0, max = 1) => ({
      toValue: t => { const u = 2 * t - 1; return min + (max - min) * (0.5 + 0.5 * Math.sign(u) * (1 - (1 - Math.abs(u)) ** 3)); },
      toPos: v => { const d = 2 * (v - min) / (max - min) - 1; return (1 + Math.sign(d) * (1 - (1 - Math.min(1, Math.abs(d))) ** (1 / 3))) / 2; },
    }),
  };
  // double click on any range slider resets it: rangeControl sliders to their default value, plain sliders to data-default or the value attribute
  const rangeControllers = new WeakMap();
  function rangeControl(input, options = {}) {
    let opts = { scale: rangeScales.linear(), format: v => String(v), steps: 1000, ...options };
    const output = opts.output || input.closest('.hb-range')?.querySelector('output');
    // ticks: [{ value, label? }] marks under the track, for example block boundaries; positions follow the scale
    const drawTicks = () => {
      let box = input.parentElement.classList.contains('hb-range-slot') ? input.parentElement : null;
      if (!opts.ticks?.length) return;
      if (!box) {
        box = document.createElement('span');
        box.className = 'hb-range-slot';
        input.replaceWith(box);
        box.append(input);
      }
      let marks = box.querySelector('.hb-range-ticks');
      if (!marks) { marks = document.createElement('span'); marks.className = 'hb-range-ticks'; marks.setAttribute('aria-hidden', 'true'); box.append(marks); }
      marks.replaceChildren(...opts.ticks.map(t => {
        const tick = typeof t === 'number' ? { value: t } : t;
        const mark = document.createElement('i');
        mark.style.setProperty('--at', `${Math.max(0, Math.min(1, opts.scale.toPos(tick.value))) * 100}%`);
        if (tick.label) mark.dataset.label = tick.label;
        return mark;
      }));
    };
    drawTicks();
    const read = () => opts.scale.toValue(+input.value / opts.steps);
    const show = v => {
      const text = opts.format(v);
      if (output) figures(output, text);
      input.setAttribute('aria-valuetext', text);
      range(input);
    };
    const set = v => {
      input.min = '0'; input.max = String(opts.steps); input.step = '1';
      input.value = String(Math.round(Math.max(0, Math.min(1, opts.scale.toPos(v))) * opts.steps));
      show(v);
    };
    set(opts.value ?? read());
    let current = opts.value ?? read();
    let defaultValue = opts.default ?? current;
    input.addEventListener('input', () => { current = read(); show(current); opts.onInput?.(current); });
    // keyStep: arrow keys move the value by this amount (Shift: ten times), or a function (value, direction, shift)
    input.addEventListener('keydown', event => {
      const dir = { ArrowRight: 1, ArrowUp: 1, ArrowLeft: -1, ArrowDown: -1 }[event.key];
      if (!dir || opts.keyStep === undefined) return;
      event.preventDefault();
      const step = opts.keyStep;
      const lo = opts.scale.toValue(0), hi = opts.scale.toValue(1);
      const next = typeof step === 'function' ? step(current, dir, event.shiftKey) : current + dir * step * (event.shiftKey ? 10 : 1);
      current = Math.min(hi, Math.max(lo, next));
      set(current);
      opts.onInput?.(current);
    });
    const controller = {
      get value() { return current; },
      get default() { return defaultValue; },
      set(v) { current = v; set(v); },
      // back to the default value (double click on the slider); fires onInput like a drag does
      reset() { current = defaultValue; set(current); opts.onInput?.(current); },
      // configure({ scale, value, default }): a new value becomes the new default unless default is given
      configure(next) {
        opts = { ...opts, ...next };
        if (next.default !== undefined) defaultValue = next.default;
        else if (next.value !== undefined) defaultValue = next.value;
        current = next.value ?? current; set(current); drawTicks();
      },
    };
    rangeControllers.set(input, controller);
    return controller;
  }
  rangeControl.scales = rangeScales;

  document.addEventListener('dblclick', event => {
    const el = event.target instanceof Element ? event.target.closest('input[type="range"]') : null;
    if (!el || el.disabled) return;
    const controller = rangeControllers.get(el);
    if (controller) { controller.reset(); return; }
    const fallback = el.dataset.default ?? el.getAttribute('value');
    if (fallback === null) return;
    el.value = fallback;
    range(el);
    el.dispatchEvent(new Event('input', { bubbles: true }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
  });
  window.KitUI = { cssVar, cssColor, chipText, auditScrollbars, auditGeometry, figures, theme, searchSelect, placePopup, anchoredPopup, range, rangeControl };

  // Explicit legacy defaults keep working until a page adopts the controller.
  if (preference !== null || !['light', 'dark'].includes(root.dataset.theme)) {
    applyTheme(preference ?? 'system');
  }
  systemTheme.addEventListener('change', () => {
    if (preference === 'system') applyTheme('system');
  });
  window.addEventListener('storage', event => {
    if (event.key === themeKey || event.key === null) applyTheme(readTheme() ?? 'system');
  });
  // Every marked toggle button becomes the Light | System | Dark selector by default; the original button stays
  // in the page (hidden, still bound) so ids and handlers keep working. data-kit-theme-toggle="button" opts out.
  function bindMarkedButtons() {
    document.querySelectorAll('button[data-kit-theme-toggle]').forEach(button => {
      theme.bind(button);
      if (button.dataset.kitThemeToggle === 'button' || button.nextElementSibling?.hasAttribute('data-kit-theme-select')) return;
      const group = document.createElement('div');
      group.setAttribute('data-kit-theme-select', '');
      button.after(group);
      button.hidden = true;
    });
    document.querySelectorAll('[data-kit-theme-select]').forEach(theme.select);
  }
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', bindMarkedButtons, { once: true });
  } else {
    bindMarkedButtons();
  }
})();
