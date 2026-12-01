//! TickerTray core: candle store, providers, refresh scheduler, alarms, tray and windows.

mod alarms;
mod aliases;
mod indicators;
mod notify;
mod portfolio;
mod providers;
mod series;
mod settings;
mod store;
mod updates;

use alarms::{AlarmEvent, AlarmState};
use serde::Serialize;
use series::{aggregate, now, Bar, Candle, Market, Res};
use settings::{Instrument, Settings};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use store::Store;
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow, WindowEvent, Wry};
use tauri_plugin_window_state::{AppHandleExt, StateFlags};

const DAY: i64 = 86_400;
/// Daily history the alerts read: five years for the context lines plus a year for the 52-week and volatility windows.
const ALERT_HISTORY_DAYS: i64 = 6 * 366;

pub struct Core {
    settings: Mutex<Settings>,
    store: Store,
    http: reqwest::Client,
    alarms: Mutex<AlarmState>,
    /// Candle size each window shows (window label -> candle), for the refresh plan.
    active: Mutex<HashMap<String, Candle>>,
    locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    calls: Mutex<(chrono::NaiveDate, HashMap<String, u32>)>,
    last_ok: Mutex<HashMap<String, i64>>,
    paused_until: Mutex<i64>,
    /// true while the desk (not the widget) is the current view
    desk_mode: Mutex<bool>,
    wake: tokio::sync::Notify,
    /// Last housekeeping run (unix seconds); the scheduler runs it again a day later.
    housekept: Mutex<i64>,
    config_dir: PathBuf,
    data_dir: PathBuf,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

struct TrayPin(CheckMenuItem<Wry>);

impl Core {
    fn settings(&self) -> Settings {
        lock(&self.settings).clone()
    }

    fn instrument(&self, id: &str) -> Option<Instrument> {
        lock(&self.settings).instruments.iter().find(|i| i.id == id).cloned()
    }

    /// Trading hours of a ticker. A ticker without them (added by search, or saved before 0.2) gets them from the
    /// provider once, and they are saved with it. If the provider cannot be reached the ticker counts as always
    /// open, so no gap is wrongly marked as closed (that would lose its bars for good); the cost is a few requests.
    async fn market_of(&self, inst: &Instrument) -> Market {
        if let Some(m) = &inst.market {
            return m.clone();
        }
        match providers::market(&self.http, &inst.yahoo).await {
            Ok((currency, m)) => {
                self.remember_market(&inst.id, currency, m.clone());
                m
            }
            Err(_) => Market::round_the_clock("UTC", true),
        }
    }

    fn remember_market(&self, id: &str, currency: String, m: Market) {
        let s = {
            let mut s = lock(&self.settings);
            let Some(i) = s.instruments.iter_mut().find(|i| i.id == id) else { return };
            i.market = Some(m);
            if !currency.is_empty() {
                i.currency = Some(currency);
            }
            s.clone()
        };
        let _ = settings::save(&self.config_dir, &s);
    }

    fn key_lock(&self, key: &str) -> Arc<tokio::sync::Mutex<()>> {
        lock(&self.locks).entry(key.to_string()).or_default().clone()
    }

    fn count_call(&self, provider: &str) {
        let mut c = lock(&self.calls);
        let today = series::berlin_date(now());
        if c.0 != today {
            *c = (today, HashMap::new());
        }
        *c.1.entry(provider.to_string()).or_default() += 1;
    }

    /// Try the providers in order; the first that answers wins.
    async fn fetch(&self, inst: &Instrument, res: Res, from: i64, to: i64) -> anyhow::Result<Vec<Bar>> {
        let s = self.settings();
        let mut last_err = anyhow::anyhow!("no provider");
        for p in providers::chain(&s.provider, &s.twelve_key) {
            self.count_call(p.name());
            match p.candles(&self.http, inst, res, from, to).await {
                Ok(bars) => return Ok(bars),
                Err(e) => last_err = e,
            }
        }
        Err(last_err)
    }

    /// Make sure the store covers [from, now] for one instrument and resolution, downloading only what is missing.
    /// Gaps without a session of the ticker's market are marked covered without a request. The tail (the last hour of a
    /// trading day, see `series::final_until`) is never marked covered, so every refresh downloads it again; a caller's
    /// tail is skipped when it is shorter than `min_tail` seconds or this key was downloaded less than `min_tail` ago (the
    /// scheduler passes 0). Returns true when bars arrived.
    async fn ensure(&self, inst: &Instrument, res: Res, from: i64, min_tail: i64) -> anyhow::Result<bool> {
        let now = now();
        let floor = res.provider_window().map(|w| now - w).unwrap_or(0);
        let a = from.max(floor).max(0);
        if a >= now {
            return Ok(false);
        }
        let key = format!("{}|{}", inst.id, res.key());
        let guard = self.key_lock(&key);
        let market = self.market_of(inst).await;
        // the fetch normalises daily bars to this market's session, so it must see the resolved hours
        let resolved = Instrument { market: Some(market.clone()), ..inst.clone() };
        let inst = &resolved;
        let _g = guard.lock().await;
        let recent = lock(&self.last_ok).get(&key).is_some_and(|&t| now - t < min_tail);
        let mut need = Vec::new();
        for (ga, gb) in self.store.missing(&inst.id, res, a, now) {
            if !market.trading_between(ga, gb) {
                self.store.add_coverage(&inst.id, res, ga, gb)?;
            } else if !(gb >= now && (gb - ga < min_tail || recent)) {
                need.push((ga, gb));
            }
        }
        let (Some(first), Some(last)) = (need.first(), need.last()) else { return Ok(false) };
        // one request from the first gap to the last, starting one bar early (so the bar that was open is replaced) at a
        // bar start. Yahoo cuts the first bar of a request short (only trades after the start; even at a bar start some
        // volume is missing), so the request begins one more bar earlier and that seam bar is dropped
        let fa = res.normalize((first.0 - res.secs()).max(floor).max(0), &market);
        let fb = last.1;
        let mut bars = self.fetch(inst, res, (fa - res.secs()).max(floor).max(0), fb).await?;
        bars.retain(|b| b.t >= fa);
        self.store.replace(&inst.id, res, fa, &bars)?;
        let done = series::final_until(res, &market, &bars, fb, now);
        if done > fa {
            self.store.add_coverage(&inst.id, res, fa, done)?;
        }
        lock(&self.last_ok).insert(key, now);
        Ok(!bars.is_empty())
    }

    fn window_from(candle: Candle, now: i64) -> i64 {
        match candle.cap_days() {
            Some(d) => now - d * DAY - 210 * candle.approx_secs(),
            None => 0,
        }
    }

    fn refresh_secs(&self, candle: Candle) -> i64 {
        match self.settings().refresh.as_str() {
            "1m" => 60,
            "5m" => 300,
            "15m" => 900,
            "1h" => 3600,
            _ => candle.refresh_secs(),
        }
    }
}

#[derive(Serialize)]
struct Perf {
    label: &'static str,
    pct: Option<f64>,
}

#[derive(Serialize)]
struct SeriesOut {
    id: String,
    candle: String,
    bars: Vec<Bar>,
    sma50: Vec<Option<f64>>,
    sma200: Vec<Option<f64>>,
    bb_up: Vec<Option<f64>>,
    bb_lo: Vec<Option<f64>>,
    rsi: Vec<Option<f64>>,
    prev_close: Option<f64>,
    /// Change in percent over 1D, 1W, 1M and 1Y from the daily closes (`indicators::performance`).
    perf: Vec<Perf>,
    /// ISO currency of the prices ("EUR", "USD"); empty while unknown
    currency: String,
    last_fetch: Option<i64>,
    stale: bool,
    alarms: Vec<AlarmEvent>,
}

// ---------------------------------------------------------------- commands

#[tauri::command]
fn get_settings(core: State<'_, Core>) -> Settings {
    core.settings()
}

#[tauri::command]
fn save_settings(app: AppHandle, core: State<'_, Core>, mut settings: Settings) -> Result<(), String> {
    use tauri_plugin_autostart::ManagerExt;
    let old = core.settings();
    // the page's copy of a ticker may predate the core's market lookup: keep what the core already knows
    for i in settings.instruments.iter_mut() {
        if let Some(known) = old.instruments.iter().find(|o| o.id == i.id) {
            if i.market.is_none() {
                i.market = known.market.clone();
            }
            if i.currency.is_none() {
                i.currency = known.currency.clone();
            }
        }
    }
    if old.autostart != settings.autostart {
        let al = app.autolaunch();
        let r = if settings.autostart { al.enable() } else { al.disable() };
        r.map_err(|e| e.to_string())?;
    }
    if old.widget_pinned != settings.widget_pinned {
        apply_pin(&app, settings.widget_pinned);
    }
    // the core owns "Recently removed": re-added ids leave it, tickers dropped by this save join it
    settings.keep_removed_from(&old, now());
    // each window's candle size and range change only through set_view: a page's older copy must not undo the other
    // window's choice
    settings.default_candle = old.default_candle.clone();
    settings.desk_range = old.desk_range.clone();
    settings.widget_candle = old.widget_candle.clone();
    settings::save(&core.config_dir, &settings).map_err(|e| e.to_string())?;
    *lock(&core.settings) = settings.clone();
    let _ = app.emit("settings", settings);
    core.wake.notify_one();
    Ok(())
}

/// One window's chart view: the desk's candle size and range, or the widget's candle size. Unknown values are refused.
#[tauri::command]
fn set_view(app: AppHandle, core: State<'_, Core>, desk_candle: Option<String>, desk_range: Option<String>, widget_candle: Option<String>) -> Result<(), String> {
    let ok = |v: &Option<String>, list: &[&str]| v.as_deref().is_none_or(|v| list.contains(&v));
    if !ok(&desk_candle, settings::CANDLES) || !ok(&widget_candle, settings::CANDLES) || !ok(&desk_range, settings::RANGES) {
        return Err("unknown candle size or range".into());
    }
    update_settings(&app, &core, "", |s| {
        let before = (s.default_candle.clone(), s.desk_range.clone(), s.widget_candle.clone());
        if let Some(v) = desk_candle {
            s.default_candle = v;
        }
        if let Some(v) = desk_range {
            s.desk_range = v;
        }
        if let Some(v) = widget_candle {
            s.widget_candle = v;
        }
        before != (s.default_candle.clone(), s.desk_range.clone(), s.widget_candle.clone())
    })
    .or_else(|e| if e.is_empty() { Ok(()) } else { Err(e) })
}

/// Apply a change to the core's settings, save them and tell every window. `change` returns false (with nothing
/// changed) when there is nothing to do; `missing` is then the error.
fn update_settings(app: &AppHandle, core: &Core, missing: &str, change: impl FnOnce(&mut Settings) -> bool) -> Result<(), String> {
    let s = {
        let mut s = lock(&core.settings);
        if !change(&mut s) {
            return Err(missing.to_string());
        }
        s.clone()
    };
    settings::save(&core.config_dir, &s).map_err(|e| e.to_string())?;
    let _ = app.emit("settings", s);
    Ok(())
}

/// Remove a ticker at once (no confirmation): it goes to "Recently removed" with its position and price alert
/// level; its candles stay in the store for 30 days.
#[tauri::command]
fn remove_ticker(app: AppHandle, core: State<'_, Core>, id: String) -> Result<(), String> {
    update_settings(&app, &core, "unknown ticker", |s| s.remove_ticker(&id, now()))
}

/// Undo a removal: the ticker returns to its old position with its price alert level.
#[tauri::command]
fn restore_ticker(app: AppHandle, core: State<'_, Core>, id: String) -> Result<(), String> {
    update_settings(&app, &core, "not recently removed", |s| s.restore_ticker(&id))?;
    core.wake.notify_one();
    Ok(())
}

/// Delete one ticker's stored candles so the next fill downloads them again.
#[tauri::command]
fn reload_ticker(core: State<'_, Core>, id: String) -> Result<(), String> {
    core.store.delete_inst(&id).map_err(|e| e.to_string())?;
    let prefix = format!("{id}|");
    lock(&core.last_ok).retain(|k, _| !k.starts_with(&prefix));
    core.wake.notify_one();
    Ok(())
}

/// Delete one ticker's stored candles now. A listed ticker downloads them again when its chart next needs them; a
/// removed one stays empty.
#[tauri::command]
fn clear_ticker(core: State<'_, Core>, id: String) -> Result<(), String> {
    core.store.delete_inst(&id).map_err(|e| e.to_string())?;
    let prefix = format!("{id}|");
    lock(&core.last_ok).retain(|k, _| !k.starts_with(&prefix));
    Ok(())
}

/// Show the data folder (candle store, alarm log) in the system file manager.
#[tauri::command]
fn open_data_folder(core: State<'_, Core>) -> Result<(), String> {
    let opener = if cfg!(target_os = "windows") {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(opener).arg(&core.data_dir).spawn().map(|_| ()).map_err(|e| format!("{opener}: {e}"))
}

#[tauri::command]
fn presets() -> Vec<Instrument> {
    settings::presets()
}

#[tauri::command]
async fn search(core: State<'_, Core>, query: String) -> Result<Vec<providers::Hit>, String> {
    providers::search(&core.http, &query).await.map_err(|e| e.to_string())
}

/// The ISINs of a pasted document (broker export, copied depot page or statement); empty for a short typed list.
#[tauri::command]
fn isins_in(text: String) -> Vec<String> {
    providers::isins_in_document(&text)
}

#[derive(Serialize)]
struct ListHit {
    hit: Option<providers::Hit>,
    error: Option<String>,
}

/// One result per piece of a pasted list, in order, with all ISINs and WKNs looked up in batches.
#[tauri::command]
async fn search_list(core: State<'_, Core>, items: Vec<String>) -> Result<Vec<ListHit>, String> {
    Ok(providers::search_list(&core.http, &items)
        .await
        .into_iter()
        .map(|r| match r {
            Ok(hit) => ListHit { hit, error: None },
            Err(e) => ListHit { hit: None, error: Some(e.to_string()) },
        })
        .collect())
}

/// Bars and indicators of one instrument from the store, at once. `window` names the asking window for the refresh plan.
#[tauri::command]
fn get_series(core: State<'_, Core>, id: String, candle: String, window: Option<String>) -> Result<SeriesOut, String> {
    let c = Candle::parse(&candle).ok_or("unknown candle")?;
    if let Some(w) = window {
        lock(&core.active).insert(w, c);
    }
    let now = now();
    let raw = core.store.bars(&id, c.base(), Core::window_from(c, now), now + DAY);
    let inst = core.instrument(&id);
    let market = inst.as_ref().map(|i| i.market()).unwrap_or_default();
    let bars = aggregate(&raw, c, &market);
    let closes: Vec<f64> = bars.iter().map(|b| b.c).collect();
    let (bb_up, bb_lo) = indicators::bollinger(&closes, 20, 2.0);
    let daily = core.store.bars(&id, Res::D1, now - 400 * DAY, now + DAY);
    let prev_close = daily.len().checked_sub(2).map(|i| daily[i].c);
    let perf = indicators::performance(&daily).into_iter().map(|(label, pct)| Perf { label, pct }).collect();
    let last_fetch = lock(&core.last_ok).get(&format!("{}|{}", id, c.base().key())).copied();
    let stale = market.open_at(now) && last_fetch.map_or(true, |t| now - t > 2 * core.refresh_secs(c));
    let alarms = lock(&core.alarms).log.iter().filter(|e| e.id == id).cloned().collect();
    Ok(SeriesOut {
        id,
        candle,
        sma50: indicators::sma(&closes, 50),
        sma200: indicators::sma(&closes, 200),
        rsi: indicators::rsi(&closes, 14),
        bb_up,
        bb_lo,
        bars,
        prev_close,
        perf,
        currency: inst.and_then(|i| i.currency).unwrap_or_default(),
        last_fetch,
        stale,
        alarms,
    })
}

/// Download what the store lacks for this chart; true when new bars arrived (then call get_series again).
#[tauri::command]
async fn fill_series(core: State<'_, Core>, id: String, candle: String) -> Result<bool, String> {
    let c = Candle::parse(&candle).ok_or("unknown candle")?;
    let inst = core.instrument(&id).ok_or("unknown instrument")?;
    let now = now();
    let a = core.ensure(&inst, c.base(), Core::window_from(c, now), core.refresh_secs(c)).await.map_err(|e| e.to_string())?;
    let b = core.ensure(&inst, Res::D1, now - 30 * DAY, 900).await.unwrap_or(false);
    Ok(a || b)
}

#[tauri::command]
fn refresh_now(core: State<'_, Core>) {
    lock(&core.last_ok).clear();
    core.wake.notify_one();
}

#[tauri::command]
fn alarm_log(core: State<'_, Core>) -> Vec<AlarmEvent> {
    lock(&core.alarms).log.iter().rev().cloned().collect()
}

/// Mark alarms read (all, or of one instrument) and clear the tray dot when none is left.
#[tauri::command]
fn mark_read(app: AppHandle, core: State<'_, Core>, id: Option<String>) {
    let unread = {
        let mut st = lock(&core.alarms);
        for e in st.log.iter_mut().filter(|e| id.as_ref().map_or(true, |i| &e.id == i)) {
            e.read = true;
        }
        st.save(&core.data_dir);
        st.unread()
    };
    tray_alert(&app, unread > 0);
    let _ = app.emit("alarms-read", ());
}

#[derive(Serialize)]
struct TickerStore {
    id: String,
    /// Bars of all resolutions.
    bars: i64,
    /// First and last daily bar (unix seconds, 0 without daily bars).
    first: i64,
    last: i64,
}

#[derive(Serialize)]
struct StoreInfo {
    bytes: u64,
    bars: i64,
    calls: HashMap<String, u32>,
    path: String,
    tickers: Vec<TickerStore>,
    /// Ids with candles in the store that are not in the ticker list (removed, kept for 30 days).
    removed_kept: usize,
}

#[tauri::command]
fn store_info(core: State<'_, Core>) -> StoreInfo {
    let (bytes, bars) = core.store.info();
    let listed: HashSet<String> = lock(&core.settings).instruments.iter().map(|i| i.id.clone()).collect();
    let tickers: Vec<TickerStore> = core.store.per_inst().into_iter().map(|x| TickerStore { id: x.id, bars: x.bars, first: x.first, last: x.last }).collect();
    let removed_kept = tickers.iter().filter(|t| !listed.contains(&t.id)).count();
    StoreInfo { bytes, bars, calls: lock(&core.calls).1.clone(), path: core.data_dir.display().to_string(), tickers, removed_kept }
}

#[tauri::command]
fn clear_store(core: State<'_, Core>) -> Result<(), String> {
    core.store.clear().map_err(|e| e.to_string())?;
    lock(&core.last_ok).clear();
    core.wake.notify_one();
    Ok(())
}

#[tauri::command]
async fn test_ntfy(core: State<'_, Core>, url: String) -> Result<(), String> {
    notify::test_ntfy(&core.http, url).await.map_err(|e| e.to_string())
}

#[derive(Serialize)]
struct PhoneLink {
    link: String,
    svg: String,
}

/// The QR code for linking a phone; the topic is created on first use.
#[tauri::command]
fn phone_link(app: AppHandle, core: State<'_, Core>) -> Result<PhoneLink, String> {
    if core.settings().ntfy_url.trim().is_empty() {
        update_settings(&app, &core, "", |s| {
            s.ntfy_url = notify::new_topic();
            true
        })?;
    }
    let link = notify::phone_link(&core.settings().ntfy_url);
    let svg = notify::qr_svg(&link).map_err(|e| e.to_string())?;
    Ok(PhoneLink { link, svg })
}

/// Polled while the QR code shows: true once the phone page has reported in, and phone push is then on.
#[tauri::command]
async fn phone_linked(app: AppHandle, core: State<'_, Core>, since: i64) -> Result<bool, String> {
    let url = core.settings().ntfy_url;
    if url.trim().is_empty() || !notify::linked_since(&core.http, &url, since).await.map_err(|e| e.to_string())? {
        return Ok(false);
    }
    let _ = update_settings(&app, &core, "", |s| !std::mem::replace(&mut s.ntfy, true));
    Ok(true)
}

/// Stop phone push and retire the topic, so the old phone gets nothing more.
#[tauri::command]
fn phone_unlink(app: AppHandle, core: State<'_, Core>) -> Result<(), String> {
    update_settings(&app, &core, "", |s| {
        s.ntfy = false;
        s.ntfy_url = String::new();
        true
    })
}

// ---------------------------------------------------------------- updates

/// Version, update state and the update setting in effect, for the settings panel.
#[tauri::command]
fn update_status(app: AppHandle) -> updates::View {
    updates::view(&app)
}

/// "Check now": also with scheduled checks off; the answer is the new state.
#[tauri::command]
async fn update_check(app: AppHandle) -> updates::View {
    updates::check(&app, true).await
}

/// "Restart now": install the waiting update and start the new version.
#[tauri::command]
async fn update_install(app: AppHandle) -> Result<(), String> {
    updates::install(&app).await
}

// ---------------------------------------------------------------- settings file (another computer, later the phone apps)

/// A file picked in the system dialog, as a local path. The dialog blocks, so it runs off the async workers.
async fn pick_file(app: &AppHandle, save_as: Option<String>) -> Result<Option<PathBuf>, String> {
    use tauri_plugin_dialog::DialogExt;
    let app = app.clone();
    let picked = tauri::async_runtime::spawn_blocking(move || {
        let d = app.dialog().file().add_filter("TickerTray settings", &["json"]);
        match save_as {
            Some(name) => d.set_file_name(name).blocking_save_file(),
            None => d.blocking_pick_file(),
        }
    })
    .await
    .map_err(|e| e.to_string())?;
    picked.map(|p| p.into_path().map_err(|e| e.to_string())).transpose()
}

/// Write the settings file to a place the user picks; the path, or nothing when the dialog was cancelled.
#[tauri::command]
async fn export_settings(app: AppHandle, core: State<'_, Core>) -> Result<Option<String>, String> {
    let name = format!("TickerTray_{}.json", chrono::Local::now().format("%Y%m%d"));
    let Some(path) = pick_file(&app, Some(name)).await? else { return Ok(None) };
    let file = core.settings().to_portable(now(), env!("CARGO_PKG_VERSION"));
    let text = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| e.to_string())?;
    Ok(Some(path.display().to_string()))
}

#[derive(Serialize)]
struct Imported {
    tickers: usize,
    /// Tickers of this machine that the file does not have; they went to "Recently removed".
    removed: usize,
    backup: Option<String>,
}

/// Take over a settings file the user picks: the current settings are backed up first (to the second), then the
/// file's tickers, alerts, phone link and chart choices replace them; this machine's own choices stay.
#[tauri::command]
async fn import_settings(app: AppHandle, core: State<'_, Core>) -> Result<Option<Imported>, String> {
    let Some(path) = pick_file(&app, None).await? else { return Ok(None) };
    let text = std::fs::read_to_string(&path).map_err(|e| format!("could not read the file ({e})"))?;
    let file = settings::parse_portable(&text).map_err(|e| e.to_string())?;
    let stamp = chrono::Local::now().format("%Y%m%d_%H%M%S").to_string();
    let backup = settings::backup(&core.config_dir, &stamp).map_err(|e| e.to_string())?;
    let before: HashSet<String> = core.settings().instruments.iter().map(|i| i.id.clone()).collect();
    let tickers = file.instruments.len();
    let removed = before.iter().filter(|id| !file.instruments.iter().any(|i| &i.id == *id)).count();
    update_settings(&app, &core, "", |s| {
        s.apply_portable(file, now());
        true
    })?;
    core.wake.notify_one();
    Ok(Some(Imported { tickers, removed, backup: backup.map(|p| p.display().to_string()) }))
}

#[tauri::command]
fn win_pin(app: AppHandle, core: State<'_, Core>, on: bool) -> Result<(), String> {
    apply_pin(&app, on);
    let s = {
        let mut s = lock(&core.settings);
        s.widget_pinned = on;
        s.clone()
    };
    settings::save(&core.config_dir, &s).map_err(|e| e.to_string())?;
    let _ = app.emit("settings", s);
    Ok(())
}

// Window commands are async so the window work never runs on the main thread (see show_widget).
#[tauri::command]
async fn win_hide(app: AppHandle, window: WebviewWindow) {
    hide_window(&app, &window);
}

#[tauri::command]
async fn open_desk(app: AppHandle, id: Option<String>) {
    show_desk(&app, id, false);
}

/// The desk's "back to widget" icon.
#[tauri::command]
async fn open_widget(app: AppHandle) {
    show_widget(&app);
}

// ---------------------------------------------------------------- windows and tray

fn set_widget_visible(app: &AppHandle, visible: bool) {
    let core = app.state::<Core>();
    let s = {
        let mut s = lock(&core.settings);
        if s.widget_visible == visible {
            return;
        }
        s.widget_visible = visible;
        s.clone()
    };
    let _ = settings::save(&core.config_dir, &s);
}

// The widget and the desk replace each other: one is visible at a time (owner, 2026-11-29). A window exists only
// while it is shown: each one costs a WebView2 renderer process (about 50 to 65 MB), so a hidden window is destroyed
// and built again from its config entry when it is shown. Hidden in the tray, the app runs no renderer at all.

/// The window with this label, built from its tauri.conf.json entry if it does not exist. `query` is appended to the
/// page address so a freshly built page knows what to show (the page reads it on load).
fn window(app: &AppHandle, label: &str, query: &str) -> Option<WebviewWindow> {
    if let Some(w) = app.get_webview_window(label) {
        return Some(w);
    }
    let mut cfg = app.config().app.windows.iter().find(|c| c.label == label)?.clone();
    if !query.is_empty() {
        if let tauri::WebviewUrl::App(path) = &cfg.url {
            cfg.url = tauri::WebviewUrl::App(format!("{}?{query}", path.display()).into());
        }
    }
    // the widget is built already visible: with "focus": false Windows then shows it without activating it, while a
    // later show() would take focus from the user's current window
    if label == "widget" {
        cfg.visible = true;
    }
    #[allow(unused_mut)]
    let mut b = tauri::WebviewWindowBuilder::from_config(app, &cfg).ok()?;
    // the desk draws its own title bar (owner: the system frame only takes height):
    // on Windows without the system frame (the header carries minimize, maximize and close), on macOS the content
    // runs under a hidden title bar and keeps the traffic lights; Linux keeps its frame (Wayland and KDE problems)
    #[cfg(windows)]
    if label == "desk" {
        b = b.decorations(false);
    }
    #[cfg(target_os = "macos")]
    if label == "desk" {
        b = b.title_bar_style(tauri::TitleBarStyle::Overlay).hidden_title(true);
    }
    let w = b.build().ok()?;
    if label == "widget" {
        let _ = w.set_always_on_top(lock(&app.state::<Core>().settings).widget_pinned);
    }
    Some(w)
}

/// What the window-state plugin keeps per window: position, size, maximized and so on, but not whether it is visible
/// (the core decides) and not the frame (the core sets it per system in `window`; a saved frame from an older version
/// would bring the system title bar back).
pub(crate) fn window_state_flags() -> StateFlags {
    StateFlags::all() & !StateFlags::VISIBLE & !StateFlags::DECORATIONS
}

/// Destroy a window (after saving its position and size) so its renderer process ends.
fn drop_window(app: &AppHandle, label: &str) {
    if let Some(w) = app.get_webview_window(label) {
        let _ = app.save_window_state(window_state_flags());
        let _ = w.destroy();
    }
}

// On Windows, building a webview from the main thread (synchronous commands, tray, menu and window event handlers)
// deadlocks (wry#583). These entry points therefore run the window work on a background task.
fn show_widget(app: &AppHandle) {
    let a = app.clone();
    tauri::async_runtime::spawn(async move { show_widget_now(&a) });
}

fn show_desk(app: &AppHandle, focus: Option<String>, settings_panel: bool) {
    let a = app.clone();
    tauri::async_runtime::spawn(async move { show_desk_now(&a, focus, settings_panel) });
}

fn toggle_widget(app: &AppHandle) {
    let a = app.clone();
    tauri::async_runtime::spawn(async move { toggle_widget_now(&a) });
}

fn show_widget_now(app: &AppHandle) {
    drop_window(app, "desk");
    // shown without taking focus: the widget sits on the desktop and must never pull focus from the user's work
    if let Some(w) = window(app, "widget", "") {
        if !w.is_visible().unwrap_or(false) || w.is_minimized().unwrap_or(false) {
            let _ = w.unminimize();
            let _ = w.show();
        }
    }
    *lock(&app.state::<Core>().desk_mode) = false;
    set_widget_visible(app, true);
    app.state::<Core>().wake.notify_one();
}

fn hide_window(app: &AppHandle, w: &WebviewWindow) {
    if w.label() == "widget" {
        set_widget_visible(app, false);
    }
    drop_window(app, w.label());
}

/// Tray click: hide whatever is shown, or bring back the last one (widget or desk).
fn toggle_widget_now(app: &AppHandle) {
    if app.get_webview_window("desk").is_some() {
        drop_window(app, "desk");
    } else if let Some(w) = app.get_webview_window("widget") {
        hide_window(app, &w);
    } else if *lock(&app.state::<Core>().desk_mode) {
        show_desk_now(app, None, false);
    } else {
        show_widget_now(app);
    }
}

fn show_desk_now(app: &AppHandle, focus: Option<String>, settings_panel: bool) {
    drop_window(app, "widget");
    *lock(&app.state::<Core>().desk_mode) = true;
    let existed = app.get_webview_window("desk").is_some();
    let mut query = Vec::new();
    if let Some(id) = &focus {
        query.push(format!("focus={}", urlencoding_min(id)));
    }
    if settings_panel {
        query.push("settings=1".to_string());
    }
    if let Some(w) = window(app, "desk", &query.join("&")) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        if existed {
            if let Some(id) = focus {
                let _ = app.emit_to("desk", "focus-chart", id);
            }
            if settings_panel {
                let _ = app.emit_to("desk", "open-settings", ());
            }
        }
    }
    app.state::<Core>().wake.notify_one();
}

/// Percent-encodes the characters of an instrument id that would break a query string.
fn urlencoding_min(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii_alphanumeric() || "-._~".contains(c) { c.to_string() } else { format!("%{:02X}", c as u32) }).collect()
}

fn apply_pin(app: &AppHandle, on: bool) {
    if let Some(w) = app.get_webview_window("widget") {
        let _ = w.set_always_on_top(on);
    }
    if let Some(p) = app.try_state::<TrayPin>() {
        let _ = p.0.set_checked(on);
    }
}

/// Tray icon with an energy-coloured dot while an alarm is unread.
fn tray_alert(app: &AppHandle, on: bool) {
    let (Some(tray), Some(icon)) = (app.tray_by_id("main"), app.default_window_icon().cloned()) else { return };
    let img = if on {
        let (w, h) = (icon.width(), icon.height());
        let mut px = icon.rgba().to_vec();
        let r = w as f32 * 0.2;
        let (cx, cy) = (w as f32 - r - 1.0, r + 1.0);
        for y in 0..h {
            for x in 0..w {
                if ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt() <= r {
                    let i = ((y * w + x) * 4) as usize;
                    px[i..i + 4].copy_from_slice(&[0xe8, 0xff, 0x3d, 0xff]);
                }
            }
        }
        Image::new_owned(px, w, h)
    } else {
        icon
    };
    let _ = tray.set_icon(Some(img));
    let _ = tray.set_tooltip(Some(if on { "TickerTray: new alert" } else { "TickerTray" }));
}

fn build_tray(app: &AppHandle, pinned: bool) -> tauri::Result<()> {
    let pin = CheckMenuItem::with_id(app, "pin", "Pin on top", true, pinned, None::<&str>)?;
    let item = |id: &str, text: &str| MenuItem::with_id(app, id, text, true, None::<&str>);
    let update = item("update", "Check for updates")?;
    let menu = Menu::with_items(
        app,
        &[
            &item("show", "Show widget")?,
            &item("desk", "Open chart desk")?,
            &pin,
            &PredefinedMenuItem::separator(app)?,
            &item("refresh", "Refresh now")?,
            &item("pause1h", "Pause alerts for 1 hour")?,
            &item("pauseday", "Pause alerts until tomorrow")?,
            &PredefinedMenuItem::separator(app)?,
            &item("settings", "Settings")?,
            &update,
            &item("quit", "Quit")?,
        ],
    )?;
    app.manage(TrayPin(pin));
    app.manage(updates::TrayUpdate(update));
    let icon = app.default_window_icon().cloned().ok_or_else(|| tauri::Error::AssetNotFound("icon".into()))?;
    TrayIconBuilder::with_id("main")
        .icon(icon)
        .tooltip("TickerTray")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| {
            let core = app.state::<Core>();
            match e.id.as_ref() {
                "show" => show_widget(app),
                "desk" => show_desk(app, None, false),
                "pin" => {
                    let on = !core.settings().widget_pinned;
                    let _ = win_pin(app.clone(), core, on);
                }
                "refresh" => refresh_now(core),
                "pause1h" => *lock(&core.paused_until) = now() + 3600,
                "pauseday" => {
                    let tomorrow = series::berlin_date(now()).succ_opt().map(series::session_start).unwrap_or(now() + DAY);
                    *lock(&core.paused_until) = tomorrow - 2 * 3600; // 07:00 Berlin
                }
                "settings" => show_desk(app, None, true),
                // ready: restart into the new version; otherwise check now (the entry shows the result)
                "update" => {
                    let a = app.clone();
                    tauri::async_runtime::spawn(async move {
                        if matches!(updates::view(&a).status, updates::Status::Ready { .. }) {
                            let _ = updates::install(&a).await;
                        } else {
                            updates::check(&a, true).await;
                        }
                    });
                }
                // a downloaded update installs on the way out, so the next start runs the new version
                "quit" => {
                    let a = app.clone();
                    tauri::async_runtime::spawn(async move {
                        updates::install_on_quit(&a).await;
                        a.exit(0);
                    });
                }
                _ => {}
            }
        })
        .on_tray_icon_event(|tray, e| {
            tauri_plugin_positioner::on_tray_event(tray.app_handle(), &e);
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                toggle_widget(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

// ---------------------------------------------------------------- scheduler

fn visible(app: &AppHandle, label: &str) -> bool {
    app.get_webview_window(label).and_then(|w| w.is_visible().ok()).unwrap_or(false)
}

/// Seconds until the next refresh and the base resolutions to refresh.
fn plan(app: &AppHandle, core: &Core) -> (i64, HashSet<Res>) {
    let active = lock(&core.active).clone();
    let mut secs = 900; // nothing visible: alarms only
    let mut res: HashSet<Res> = HashSet::from([Res::D1]);
    for (label, c) in active {
        if visible(app, &label) {
            secs = secs.min(core.refresh_secs(c));
            res.insert(c.base());
        }
    }
    (secs, res)
}

#[derive(Serialize, Clone)]
struct BarsChanged {
    id: String,
    res: String,
}

async fn refresh_all(app: &AppHandle) {
    let core = app.state::<Core>();
    let (_, res_set) = plan(app, &core);
    let s = core.settings();
    let now = now();
    let mut changed = Vec::new();
    for inst in &s.instruments {
        for &res in &res_set {
            // daily: the alert history (context lines count the last 5 years); intraday: only the tail, older gaps fill when viewed
            let from = if res == Res::D1 { now - ALERT_HISTORY_DAYS * DAY } else { now - 3 * DAY };
            match core.ensure(inst, res, from, 0).await {
                Ok(true) => changed.push(BarsChanged { id: inst.id.clone(), res: res.key().into() }),
                Ok(false) => {}
                Err(e) => eprintln!("refresh {} {}: {e}", inst.id, res.key()),
            }
        }
    }
    if !changed.is_empty() {
        let _ = app.emit("bars", &changed);
    }
    // alerts on daily bars: each is logged and marked on its chart, and the pass sends one notification
    let items: Vec<(Instrument, Vec<Bar>)> =
        s.instruments.iter().map(|inst| (inst.clone(), core.store.bars(&inst.id, Res::D1, now - ALERT_HISTORY_DAYS * DAY, now + DAY))).collect();
    let fired: Vec<AlarmEvent> = {
        let mut st = lock(&core.alarms);
        let armed = st.armed.clone();
        let fired = st.evaluate_all(&items, &s.alarms, now);
        // save on alerts and when a price alert re-armed, so a restart keeps it armed
        if !fired.is_empty() || st.armed != armed {
            st.save(&core.data_dir);
        }
        fired
    };
    let Some(note) = alarms::note(&fired) else { return };
    tray_alert(app, true);
    let _ = app.emit("alarm", &fired);
    if *lock(&core.paused_until) > now {
        return;
    }
    for n in notify::channels(&s) {
        if let Err(err) = n.send(app, &core.http, &note).await {
            eprintln!("notify: {err}");
        }
    }
}

/// WebView2 often misses the mouse leaving a frameless window, which left the widget's top bar and crosshair showing.
/// Five times a second, while the widget is visible, compare the cursor with the widget's frame and tell the page
/// when it went outside ("pointer-left").
async fn pointer_watch(app: AppHandle) {
    let mut inside = false;
    loop {
        tokio::time::sleep(Duration::from_millis(200)).await;
        let Some(w) = app.get_webview_window("widget") else { continue };
        if !w.is_visible().unwrap_or(false) {
            inside = false;
            continue;
        }
        let (Ok(c), Ok(p), Ok(s)) = (app.cursor_position(), w.outer_position(), w.outer_size()) else { continue };
        let now_inside = c.x >= p.x as f64 && c.y >= p.y as f64 && c.x < (p.x + s.width as i32) as f64 && c.y < (p.y + s.height as i32) as f64;
        if inside && !now_inside {
            let _ = app.emit_to("widget", "pointer-left", ());
        }
        inside = now_inside;
    }
}

/// Automatic cache upkeep, at start and once a day: removals older than 30 days are forgotten and their candles
/// deleted, intraday bars older than any chart shows are pruned, and the WAL is checkpointed.
fn housekeeping(app: &AppHandle) {
    let core = app.state::<Core>();
    let now = now();
    *lock(&core.housekept) = now;
    let (s, expired) = {
        let mut s = lock(&core.settings);
        let expired = s.expire_removed(now);
        (s.clone(), expired)
    };
    if expired {
        let _ = settings::save(&core.config_dir, &s);
        let _ = app.emit("settings", &s);
    }
    let keep: HashSet<String> = s.instruments.iter().map(|i| i.id.clone()).chain(s.removed.iter().map(|r| r.inst.id.clone())).collect();
    match core.store.housekeep(&keep, now) {
        Ok(done) if !done.deleted_ids.is_empty() || done.pruned_bars > 0 => eprintln!("housekeeping: deleted {:?}, pruned {} bars", done.deleted_ids, done.pruned_bars),
        Ok(_) => {}
        Err(e) => eprintln!("housekeeping: {e}"),
    }
}

fn spawn_housekeeping(app: &AppHandle) {
    let a = app.clone();
    tauri::async_runtime::spawn_blocking(move || housekeeping(&a));
}

async fn scheduler(app: AppHandle) {
    loop {
        refresh_all(&app).await;
        let due = {
            let core = app.state::<Core>();
            let mut last = lock(&core.housekept);
            let due = now() - *last >= DAY;
            if due {
                *last = now();
            }
            due
        };
        if due {
            spawn_housekeeping(&app);
        }
        let secs = {
            let core = app.state::<Core>();
            plan(&app, &core).0
        };
        let core = app.state::<Core>();
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(secs as u64)) => {}
            _ = core.wake.notified() => { tokio::time::sleep(Duration::from_millis(300)).await; }
        }
    }
}

// ---------------------------------------------------------------- app

pub fn run() {
    use tauri_plugin_autostart::MacosLauncher;


    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_widget(app)))
        .plugin(tauri_plugin_positioner::init())
        .plugin(tauri_plugin_window_state::Builder::default().with_state_flags(window_state_flags()).build())
        .plugin(tauri_plugin_autostart::init(MacosLauncher::LaunchAgent, Some(vec!["--autostart"])))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(updates::Updates::default())
        .setup(|app| {
            // folder names: no spaces or hyphens (owner rule for file names)
            let config_dir = app.path().config_dir()?.join("TickerTray");
            let data_dir = app.path().data_dir()?.join("TickerTray");
            std::fs::create_dir_all(&data_dir)?;
            let mut s = settings::load(&config_dir);
            let store = Store::open(data_dir.join("candles.sqlite")).map_err(|e| e.to_string())?;
            let alarms = AlarmState::load(&data_dir);
            let unread = alarms.unread() > 0;
            let first_run = s.first_run;
            s.first_run = false;
            let _ = settings::save(&config_dir, &s);
            // "Start with the computer" is on by default (owner, 2026-11-29): register it with the system on the first
            // start only, so a later choice in the system's own startup list is respected
            {
                use tauri_plugin_autostart::ManagerExt;
                let al = app.autolaunch();
                // later starts: an entry that is still on is written again with this executable's path, so an app
                // that moved (the installer after a dev build, a new AppImage) keeps starting; one turned off stays off
                if s.autostart && (first_run || al.is_enabled().unwrap_or(false)) {
                    let _ = al.enable();
                }
            }
            app.manage(Core {
                settings: Mutex::new(s.clone()),
                store,
                http: providers::client(),
                alarms: Mutex::new(alarms),
                active: Mutex::new(HashMap::new()),
                locks: Mutex::new(HashMap::new()),
                calls: Mutex::new((series::berlin_date(now()), HashMap::new())),
                last_ok: Mutex::new(HashMap::new()),
                paused_until: Mutex::new(0),
                desk_mode: Mutex::new(false),
                wake: tokio::sync::Notify::new(),
                housekept: Mutex::new(now()),
                config_dir,
                data_dir,
            });
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            // windows are created only now (so their pages never call the core before it exists) and only when shown
            build_tray(app.handle(), s.widget_pinned)?;
            tray_alert(app.handle(), unread);
            if s.widget_visible || first_run {
                if let Some(w) = window(app.handle(), "widget", "") {
                    if first_run {
                        use tauri_plugin_positioner::{Position, WindowExt};
                        let _ = w.as_ref().window().move_window(Position::BottomRight);
                    }
                }
            }
            // cache upkeep in the background, off the start path; the scheduler repeats it daily
            spawn_housekeeping(app.handle());
            tauri::async_runtime::spawn(scheduler(app.handle().clone()));
            tauri::async_runtime::spawn(pointer_watch(app.handle().clone()));
            tauri::async_runtime::spawn(updates::run(app.handle().clone()));
            Ok(())
        })
        .on_window_event(|window, event| {
            // the widget opens its bars while focused; the core's focus event is the reliable signal on all systems
            if let WindowEvent::Focused(on) = event {
                if window.label() == "widget" {
                    let _ = window.emit_to("widget", "widget-focus", *on);
                }
            }
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                if window.label() == "desk" {
                    show_widget(window.app_handle()); // closing the desk goes back to the widget
                } else {
                    set_widget_visible(window.app_handle(), false);
                    drop_window(window.app_handle(), window.label());
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_settings,
            save_settings,
            set_view,
            presets,
            search,
            get_series,
            fill_series,
            refresh_now,
            alarm_log,
            mark_read,
            store_info,
            clear_store,
            remove_ticker,
            restore_ticker,
            reload_ticker,
            clear_ticker,
            open_data_folder,
            test_ntfy,
            phone_link,
            phone_linked,
            phone_unlink,
            export_settings,
            import_settings,
            update_status,
            update_check,
            update_install,
            isins_in,
            search_list,
            win_pin,
            win_hide,
            open_desk,
            open_widget
        ])
        .build(tauri::generate_context!())
        .expect("error while building TickerTray")
        .run(|_app, event| {
            // a tray app keeps running with no window open; only Quit (an explicit exit code) ends it
            if let tauri::RunEvent::ExitRequested { api, code: None, .. } = event {
                api.prevent_exit();
            }
        });
}
