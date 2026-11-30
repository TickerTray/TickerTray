//! Updates from GitHub Releases through the official updater plugin (design: docs/research-auto-update.md).
//! The check runs in the core, 60 seconds after start and then every 6 hours, because the windows are often closed.
//! An update downloads quietly and then waits: the tray menu and the settings offer "Restart to update", and Quit
//! installs it. The app never restarts on its own. The setting `updates` is "auto" (download in the background),
//! "notify" (show it, download on the click) or "off" (no scheduled check; "Check now" still works). A .deb install
//! updates through the system password prompt, so it behaves as "notify".

use crate::{lock, now, Core};
use serde::Serialize;
use std::sync::Mutex;
use std::time::Duration;
use tauri::menu::MenuItem;
use tauri::{AppHandle, Emitter, Manager, Wry};
use tauri_plugin_updater::{Update, UpdaterExt};

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Status {
    #[default]
    Idle,
    Checking,
    UpToDate { checked_at: i64 },
    Downloading { done: u64, total: Option<u64> },
    /// `downloaded`: the package is here and installs at once; otherwise the click downloads it first.
    Ready { version: String, notes: String, downloaded: bool },
    Failed { message: String, at: i64 },
}

/// What the settings panel shows: this version, the state and the setting in effect.
#[derive(Serialize, Clone)]
pub struct View {
    pub current: String,
    pub status: Status,
    pub mode: String,
    pub last_check: Option<i64>,
}

#[derive(Default)]
pub struct Updates {
    status: Mutex<Status>,
    last_check: Mutex<Option<i64>>,
    /// The update found last and its verified package once downloaded.
    pending: tokio::sync::Mutex<Option<(Update, Option<Vec<u8>>)>>,
    /// Version a notification was sent for (one per version).
    notified: Mutex<Option<String>>,
    /// One check or install at a time.
    busy: tokio::sync::Mutex<()>,
}

/// Tray menu entry that shows the update state ("Check for updates", "Restart to update to 0.3.1").
pub struct TrayUpdate(pub MenuItem<Wry>);

fn is_deb() -> bool {
    matches!(tauri::utils::platform::bundle_type(), Some(tauri::utils::config::BundleType::Deb))
}

/// The setting in effect: "auto", "notify" or "off".
pub fn mode(app: &AppHandle) -> String {
    let m = app.state::<Core>().settings().updates;
    match m.as_str() {
        "off" | "notify" => m,
        _ if is_deb() => "notify".into(),
        _ => "auto".into(),
    }
}

pub fn view(app: &AppHandle) -> View {
    let u = app.state::<Updates>();
    let (status, last_check) = (lock(&u.status).clone(), *lock(&u.last_check));
    View { current: app.package_info().version.to_string(), status, mode: mode(app), last_check }
}

fn set(app: &AppHandle, s: Status) {
    *lock(&app.state::<Updates>().status) = s.clone();
    let (text, enabled) = match &s {
        Status::Checking => ("Checking for updates".to_string(), false),
        Status::Downloading { done, total } => match total {
            Some(t) if *t > 0 => (format!("Downloading update ({} %)", done * 100 / t), false),
            _ => ("Downloading update".to_string(), false),
        },
        Status::Ready { version, .. } => (format!("Restart to update to {version}"), true),
        _ => ("Check for updates".to_string(), true),
    };
    if let Some(item) = app.try_state::<TrayUpdate>() {
        let _ = item.0.set_text(text);
        let _ = item.0.set_enabled(enabled);
    }
    if let Some(tray) = app.tray_by_id("main") {
        if let Status::Ready { version, .. } = &s {
            let _ = tray.set_tooltip(Some(format!("TickerTray: update {version} ready")));
        }
    }
    let _ = app.emit("update", view(app));
}

/// On Windows the installer ends the app at once: save the window positions first, then the plugin's own cleanup.
fn updater(app: &AppHandle) -> tauri_plugin_updater::Result<tauri_plugin_updater::Updater> {
    let a = app.clone();
    app.updater_builder()
        .on_before_exit(move || {
            use tauri_plugin_window_state::{AppHandleExt, StateFlags};
            let _ = a.save_window_state(StateFlags::all() & !StateFlags::VISIBLE);
            a.cleanup_before_exit();
        })
        .build()
}

/// Download the package of the pending update, with progress in the status.
async fn download(app: &AppHandle, update: &Update) -> Result<Vec<u8>, String> {
    let mut done: u64 = 0;
    let mut last_pct = u64::MAX;
    let a = app.clone();
    update
        .download(
            move |chunk, total| {
                done += chunk as u64;
                let pct = total.map(|t| done * 100 / t.max(1)).unwrap_or(0);
                if pct != last_pct {
                    last_pct = pct;
                    set(&a, Status::Downloading { done, total });
                }
            },
            || {},
        )
        .await
        .map_err(|e| e.to_string())
}

/// Ask the release server for a newer version. `manual` (Check now) also runs with updates off and in debug builds.
/// In "auto" a found update downloads at once; a background failure is only recorded, never notified.
pub async fn check(app: &AppHandle, manual: bool) -> View {
    let u = app.state::<Updates>();
    let Ok(_busy) = u.busy.try_lock() else { return view(app) };
    if let Status::Ready { downloaded: true, .. } = &*lock(&u.status) {
        if !manual {
            return view(app); // the package is here; nothing to do until the user restarts
        }
    }
    set(app, Status::Checking);
    let found = match updater(app) {
        Ok(up) => up.check().await,
        Err(e) => Err(e),
    };
    *lock(&u.last_check) = Some(now());
    match found {
        Ok(None) => {
            *u.pending.lock().await = None;
            set(app, Status::UpToDate { checked_at: now() });
        }
        Ok(Some(update)) => {
            let version = update.version.clone();
            let notes = update.body.clone().unwrap_or_default();
            let bytes = if mode(app) == "auto" {
                match download(app, &update).await {
                    Ok(b) => Some(b),
                    Err(e) => {
                        *u.pending.lock().await = Some((update, None));
                        set(app, Status::Failed { message: e, at: now() });
                        return view(app);
                    }
                }
            } else {
                None
            };
            let downloaded = bytes.is_some();
            *u.pending.lock().await = Some((update, bytes));
            set(app, Status::Ready { version: version.clone(), notes, downloaded });
            notify_once(app, &version);
        }
        Err(e) => set(app, Status::Failed { message: e.to_string(), at: now() }),
    }
    view(app)
}

/// One desktop notification per version, only when desktop notifications are on.
fn notify_once(app: &AppHandle, version: &str) {
    let u = app.state::<Updates>();
    if lock(&u.notified).as_deref() == Some(version) || !app.state::<Core>().settings().notify_desktop {
        return;
    }
    *lock(&u.notified) = Some(version.to_string());
    use tauri_plugin_notification::NotificationExt;
    let _ = app
        .notification()
        .builder()
        .title(format!("TickerTray {version} is ready"))
        .body("Restart from the tray menu or the settings when it suits you.")
        .show();
}

/// Install the pending update and start the new version: Windows hands over to the installer (which ends this
/// process and starts the new one); macOS and Linux replace the app, then restart it.
pub async fn install(app: &AppHandle) -> Result<(), String> {
    let u = app.state::<Updates>();
    let _busy = u.busy.lock().await;
    let mut pending = u.pending.lock().await;
    let Some((update, bytes)) = pending.as_mut() else { return Err("no update waiting".into()) };
    let bytes = match bytes.take() {
        Some(b) => b,
        None => match download(app, update).await {
            Ok(b) => b,
            Err(e) => {
                set(app, Status::Failed { message: e.clone(), at: now() });
                return Err(e);
            }
        },
    };
    if let Err(e) = update.install(&bytes) {
        let msg = e.to_string();
        set(app, Status::Failed { message: msg.clone(), at: now() });
        return Err(msg);
    }
    app.restart();
}

/// Quit with a downloaded update waiting: install it without starting the app again, so the next start runs the new
/// version. Returns false when there is nothing to install (the caller then just exits).
pub async fn install_on_quit(app: &AppHandle) -> bool {
    let u = app.state::<Updates>();
    let Some((update, Some(bytes))) = u.pending.lock().await.take() else { return false };
    let update = update.restart_after_install(false);
    update.install(&bytes).is_ok()
}

/// Background checks: 60 seconds after start, then every 6 hours (plus up to 30 minutes, so many installs do not
/// ask at the same second). Debug builds have no bundle and never check on their own.
pub async fn run(app: AppHandle) {
    if cfg!(debug_assertions) {
        return;
    }
    tokio::time::sleep(Duration::from_secs(60)).await;
    loop {
        if mode(&app) != "off" {
            check(&app, false).await;
        }
        let jitter = (now() as u64 * 7919) % 1800;
        tokio::time::sleep(Duration::from_secs(6 * 3600 + jitter)).await;
    }
}
