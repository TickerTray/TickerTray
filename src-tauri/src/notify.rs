//! Alarm delivery behind one trait: desktop notification and ntfy push. A new channel (email, Telegram) is one more
//! implementation added in `channels()`.

use crate::alarms::AlarmEvent;
use crate::providers::BoxFut;
use crate::settings::Settings;
use tauri::AppHandle;
use tauri_plugin_notification::NotificationExt;

pub trait Notifier: Send + Sync {
    fn send<'a>(&'a self, app: &'a AppHandle, http: &'a reqwest::Client, e: &'a AlarmEvent) -> BoxFut<'a, ()>;
}

pub struct Desktop;

impl Notifier for Desktop {
    fn send<'a>(&'a self, app: &'a AppHandle, _http: &'a reqwest::Client, e: &'a AlarmEvent) -> BoxFut<'a, ()> {
        Box::pin(async move {
            app.notification().builder().title(format!("{}: buy signal", e.name)).body(&e.text).show()?;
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

impl Notifier for Ntfy {
    fn send<'a>(&'a self, _app: &'a AppHandle, http: &'a reqwest::Client, e: &'a AlarmEvent) -> BoxFut<'a, ()> {
        Box::pin(async move {
            let url = if self.url.starts_with("http") { self.url.clone() } else { format!("https://{}", self.url) };
            let r = http
                .post(url)
                .header("Title", ascii(&format!("{}: buy signal", e.name)))
                .header("Tags", "chart_with_downwards_trend")
                .header("Priority", "high")
                .body(e.text.clone())
                .send()
                .await?;
            anyhow::ensure!(r.status().is_success(), "ntfy {}", r.status());
            Ok(())
        })
    }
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
