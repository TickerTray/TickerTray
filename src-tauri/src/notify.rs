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

// ---------------------------------------------------------------- linking a phone
// The app owns a random ntfy topic; the user never sees or types it. The QR code opens the website's phone page with
// the topic in the URL fragment (never sent to the web server). That page subscribes the ntfy app (Android: ntfy://
// link; iPhone: the app has no link support yet, ntfy issue 450, so the page copies the code to paste) and publishes
// one message titled LINK_TITLE, which `linked_since` polls for (it also lands on the phone as a first message).

pub const PHONE_PAGE: &str = "https://tebjan.github.io/TickerTray/phone.html";
const LINK_TITLE: &str = "TickerTray%20linked";

/// A new secret topic on ntfy.sh: 20 random characters from a 32-letter alphabet (100 bits).
pub fn new_topic() -> String {
    const ABC: &[u8; 32] = b"abcdefghijkmnpqrstuvwxyz23456789";
    let mut b = [0u8; 20];
    getrandom::fill(&mut b).expect("system random source");
    let s: String = b.iter().map(|x| ABC[*x as usize % 32] as char).collect();
    format!("ntfy.sh/tickertray_{s}")
}

/// The address the QR code holds: the phone page with "host/topic" as the fragment.
pub fn phone_link(url: &str) -> String {
    let t = url.trim().trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/');
    format!("{PHONE_PAGE}#{t}")
}

/// The QR code as SVG, dark on white in every theme so every camera reads it.
pub fn qr_svg(text: &str) -> anyhow::Result<String> {
    use qrcode::render::svg;
    let code = qrcode::QrCode::with_error_correction_level(text, qrcode::EcLevel::M).map_err(|e| anyhow::anyhow!("qr: {e:?}"))?;
    Ok(code.render().min_dimensions(184, 184).dark_color(svg::Color("#111")).light_color(svg::Color("#fff")).build())
}

/// Has the phone page published its link message since `since` (unix seconds)?
pub async fn linked_since(http: &reqwest::Client, url: &str, since: i64) -> anyhow::Result<bool> {
    let n = Ntfy { url: url.trim().to_string() };
    let r = http.get(format!("{}/json?poll=1&since={since}&title={LINK_TITLE}", n.endpoint())).send().await?;
    anyhow::ensure!(r.status().is_success(), "ntfy {}", r.status());
    let text = r.text().await?;
    Ok(text.lines().filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok()).any(|v| v["event"] == "message"))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn topics_are_random_and_valid_for_every_ntfy_app() {
        let (a, b) = (new_topic(), new_topic());
        assert_ne!(a, b);
        let topic = a.strip_prefix("ntfy.sh/").unwrap();
        // the iPhone app accepts ^[-_A-Za-z0-9]{1,64}$
        assert!(topic.len() <= 64 && topic.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'));
    }

    #[test]
    fn the_phone_link_carries_host_and_topic_in_the_fragment() {
        assert_eq!(phone_link("https://ntfy.example.org/abc/"), format!("{PHONE_PAGE}#ntfy.example.org/abc"));
        assert_eq!(phone_link("ntfy.sh/x"), format!("{PHONE_PAGE}#ntfy.sh/x"));
        assert!(qr_svg(&phone_link(&new_topic())).unwrap().starts_with("<?xml"));
    }
}
