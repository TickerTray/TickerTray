//! Alert delivery behind one trait: desktop notification and ntfy push. A new channel (email, Telegram) is one more
//! implementation added in `channels()`. Each evaluation pass sends one note (`alarms::note`), however many alerts
//! fired; automatic alerts carry no urgency (no sound flags, default priority).

use crate::alarms::Note;
use crate::providers::BoxFut;
use crate::settings::Settings;
use tauri::AppHandle;
use tauri_plugin_notification::NotificationExt;

pub trait Notifier: Send + Sync {
    fn send<'a>(&'a self, app: &'a AppHandle, http: &'a reqwest::Client, note: &'a Note) -> BoxFut<'a, ()>;
}

pub struct Desktop;

impl Notifier for Desktop {
    fn send<'a>(&'a self, app: &'a AppHandle, _http: &'a reqwest::Client, note: &'a Note) -> BoxFut<'a, ()> {
        Box::pin(async move {
            app.notification().builder().title(&note.title).body(&note.body).show()?;
            Ok(())
        })
    }
}

pub struct Ntfy {
    pub url: String,
}

/// HTTP header values must be ASCII; the body carries the full text.
fn ascii(s: &str) -> String {
    s.chars().map(|c| if c.is_ascii() && !c.is_ascii_control() { c } else { ' ' }).collect()
}

impl Ntfy {
    fn endpoint(&self) -> String {
        if self.url.starts_with("http") { self.url.clone() } else { format!("https://{}", self.url) }
    }
}

impl Notifier for Ntfy {
    fn send<'a>(&'a self, _app: &'a AppHandle, http: &'a reqwest::Client, note: &'a Note) -> BoxFut<'a, ()> {
        Box::pin(async move {
            let r = http.post(self.endpoint()).header("Title", ascii(&note.title)).body(note.body.clone()).send().await?;
            anyhow::ensure!(r.status().is_success(), "ntfy {}", r.status());
            Ok(())
        })
    }
}

/// Send a test push; needs no app handle, ntfy only uses HTTP.
pub async fn test_ntfy(http: &reqwest::Client, url: String) -> anyhow::Result<()> {
    let n = Ntfy { url };
    let r = http.post(n.endpoint()).header("Title", "TickerTray: test").body("Test push: alerts reach this device.").send().await?;
    anyhow::ensure!(r.status().is_success(), "ntfy {}", r.status());
    Ok(())
}

pub fn channels(s: &Settings) -> Vec<Box<dyn Notifier>> {
    let mut out: Vec<Box<dyn Notifier>> = Vec::new();
    if s.notify_desktop {
        out.push(Box::new(Desktop));
    }
    if s.ntfy && !s.ntfy_url.trim().is_empty() {
        out.push(Box::new(Ntfy { url: s.ntfy_url.trim().to_string() }));
    }
    out
}
