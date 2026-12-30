//! "From your phone": a link sent from a phone, wherever it is, downloads on this computer.
//!
//! The phone opens a web page (`phone/` in the repository) from a QR code. The code carries a
//! key that only the phone and this computer know, behind the `#` of the address, which a
//! browser never sends to a server. The page seals each link with it and leaves it at a relay,
//! which keeps it for about 12 hours: the computer can be asleep. `phone/relay.mjs` is both the
//! page and the relay; an ntfy server of one's own can be the relay too (ntfy.sh itself takes
//! nothing from web pages). The relay sees neither the links nor the answers, only sealed
//! text in a mailbox whose name is derived from the key.
//!
//! Sealed text: `base64url(nonce (12 bytes) || AES-256-GCM(JSON))`, with "link" (phone to
//! computer) or "answer" (back) as the associated data, so one can't be passed off as the other.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use parking_lot::Mutex;
use ring::aead;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::events::CoreEvent;
use crate::manager::Core;
use crate::manager::capture::is_video_page;
use crate::manager::pages::PageRequest;
use crate::model::{DownloadItem, Status, Timestamp, now_ms};

/// Where the phone's page is, for whoever builds the app with one. Without it the window asks
/// for the address.
const PAGE: Option<&str> = option_env!("ADM_PHONE_PAGE");

const SAVED_AS: &str = "phone";
pub const LINK: &str = "link";
pub const ANSWER: &str = "answer";
/// Links shown in the window.
const SHOWN: usize = 100;
/// Links remembered, so that one the relay hands out again isn't taken twice.
const REMEMBER: usize = 500;
/// Older than this is not a link somebody waits for: a relay keeps them for hours.
const OLDEST_MS: i64 = 3 * 24 * 60 * 60 * 1000;
/// The relay says something at least every 45 seconds; without that the line is dead.
const SILENCE: Duration = Duration::from_secs(100);
/// A line of the relay is a few KB.
const MAX_LINE: usize = 256 * 1024;
/// Links looked at at the same time.
const AT_ONCE: usize = 3;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LinkState {
    /// Here; being read or downloading.
    #[default]
    Received,
    Done,
    Failed,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PhoneLink {
    pub id: String,
    pub url: String,
    /// What to make of it: "auto", "video", "audio" or "page".
    #[serde(rename = "as")]
    pub want: String,
    pub title: Option<String>,
    pub at: Timestamp,
    pub state: LinkState,
    pub error: Option<String>,
    /// The downloads it became.
    pub downloads: Vec<String>,
}

/// What is kept between starts.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Mailbox {
    enabled: bool,
    /// 32 random bytes, base64url.
    key: String,
    /// "" = at the page's address.
    relay: String,
    /// "" = the one the app was built with.
    page: String,
    /// The relay's id of the last message read.
    last: Option<String>,
    seen: Vec<String>,
    links: Vec<PhoneLink>,
}

#[derive(Default)]
pub struct Phone {
    mailbox: Mutex<Mailbox>,
    online: AtomicBool,
    changed: tokio::sync::Notify,
}

/// "From your phone" as its window shows it.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneState {
    pub enabled: bool,
    /// Whether the address of the phone's page is known.
    pub ready: bool,
    /// Whether the relay is being listened to right now.
    pub online: bool,
    pub relay: String,
    pub page: String,
    /// What the QR code says. Whoever has it can send links here.
    pub link: Option<String>,
    pub qr: Option<QrCode>,
    pub links: Vec<PhoneLink>,
}

/// A QR code as one SVG path, a unit per module, without the quiet zone.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct QrCode {
    pub size: usize,
    pub path: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PhoneSetup {
    pub enabled: Option<bool>,
    pub relay: Option<String>,
    pub page: Option<String>,
    /// A new code: phones with the old one can't send any more.
    pub new_code: bool,
}

/// What the phone sends.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Sent {
    id: String,
    url: String,
    #[serde(rename = "as")]
    want: String,
    title: Option<String>,
    at: Timestamp,
}

fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).expect("the system's random numbers");
    b
}

fn sealer(key: &str) -> Result<aead::LessSafeKey> {
    let bytes = B64.decode(key)?;
    let key = aead::UnboundKey::new(&aead::AES_256_GCM, &bytes).map_err(|_| anyhow!("bad key"))?;
    Ok(aead::LessSafeKey::new(key))
}

pub fn seal(key: &str, purpose: &str, value: &Value) -> Result<String> {
    let nonce = random::<12>();
    let mut data = serde_json::to_vec(value)?;
    sealer(key)?
        .seal_in_place_append_tag(
            aead::Nonce::assume_unique_for_key(nonce),
            aead::Aad::from(purpose.as_bytes()),
            &mut data,
        )
        .map_err(|_| anyhow!("sealing failed"))?;
    Ok(B64.encode([&nonce[..], &data].concat()))
}

pub fn open(key: &str, purpose: &str, text: &str) -> Result<Value> {
    let mut data = B64.decode(text.trim())?;
    if data.len() < 12 + 16 {
        bail!("too short");
    }
    let mut sealed = data.split_off(12);
    let nonce = aead::Nonce::try_assume_unique_for_key(&data).map_err(|_| anyhow!("bad nonce"))?;
    let plain = sealer(key)?
        .open_in_place(nonce, aead::Aad::from(purpose.as_bytes()), &mut sealed)
        .map_err(|_| anyhow!("not sealed with this key"))?;
    Ok(serde_json::from_slice(plain)?)
}

/// The mailbox at the relay. Its name gives nothing away about the key.
pub fn topic(key: &str, purpose: &str) -> String {
    let hash = Sha256::digest(format!("adm-{purpose}:{key}"));
    format!("adm{}", hex::encode(&hash[..16]))
}

fn web_address(text: &str) -> Result<String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(String::new());
    }
    let url = url::Url::parse(text).map_err(|_| anyhow!("this is not a web address"))?;
    if !matches!(url.scheme(), "http" | "https") || url.host().is_none() {
        bail!("this is not a web address");
    }
    Ok(text.split('#').next().unwrap_or(text).to_string())
}

/// This computer's name, for the phone.
fn computer_name() -> String {
    #[cfg(target_os = "macos")]
    let name = std::process::Command::new("/usr/sbin/scutil")
        .args(["--get", "ComputerName"])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
    #[cfg(windows)]
    let name = std::env::var("COMPUTERNAME").ok();
    #[cfg(not(any(windows, target_os = "macos")))]
    let name = std::fs::read_to_string("/etc/hostname").ok();
    name.map(|n| n.trim().chars().take(30).collect::<String>())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "ADM".into())
}

fn qr(text: &str) -> Option<QrCode> {
    let code = qrcode::QrCode::with_error_correction_level(text, qrcode::EcLevel::M).ok()?;
    let size = code.width();
    let dark: Vec<bool> = code
        .to_colors()
        .into_iter()
        .map(|c| c == qrcode::Color::Dark)
        .collect();
    let mut path = String::new();
    for y in 0..size {
        let mut x = 0;
        while x < size {
            let run = (x..size).take_while(|&i| dark[y * size + i]).count();
            if run > 0 {
                path += &format!("M{x} {y}h{run}v1h-{run}z");
            }
            x += run.max(1);
        }
    }
    Some(QrCode { size, path })
}

impl Mailbox {
    fn page(&self) -> Option<&str> {
        Some(self.page.as_str()).filter(|p| !p.is_empty()).or(PAGE)
    }

    fn relay(&self) -> Option<String> {
        let at = match self.relay.as_str() {
            "" => self.page()?,
            r => r,
        };
        Some(at.trim_end_matches('/').to_string())
    }

    fn link(&self) -> Option<String> {
        if !self.enabled || self.key.is_empty() {
            return None;
        }
        let part = |s: &str| {
            percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string()
        };
        let mut link = format!(
            "{}#k={}&n={}",
            self.page()?,
            self.key,
            part(&computer_name())
        );
        if !self.relay.is_empty() {
            link += &format!("&s={}", part(&self.relay()?));
        }
        Some(link)
    }
}

impl Core {
    pub(crate) fn start_phone(&self) {
        if let Some(saved) = self
            .0
            .db
            .get_setting(SAVED_AS)
            .ok()
            .flatten()
            .and_then(|s| serde_json::from_str(&s).ok())
        {
            *self.0.phone.mailbox.lock() = saved;
        }
        tokio::spawn(self.clone().phone_loop());
        tokio::spawn(self.clone().phone_watch());
    }

    /// Changes the mailbox and keeps it.
    fn with_mailbox<T>(&self, f: impl FnOnce(&mut Mailbox) -> T) -> T {
        let (out, saved) = {
            let mut m = self.0.phone.mailbox.lock();
            let out = f(&mut m);
            (out, serde_json::to_string(&*m))
        };
        if let Ok(saved) = saved
            && let Err(e) = self.0.db.set_setting(SAVED_AS, &saved)
        {
            tracing::warn!("saving the phone's mailbox: {e}");
        }
        out
    }

    pub fn phone(&self) -> PhoneState {
        let m = self.0.phone.mailbox.lock().clone();
        let link = m.link();
        PhoneState {
            enabled: m.enabled && link.is_some(),
            ready: m.page().is_some(),
            online: m.enabled && self.0.phone.online.load(Ordering::Relaxed),
            relay: m.relay.clone(),
            page: m.page.clone(),
            qr: link.as_deref().and_then(qr),
            link,
            links: m.links,
        }
    }

    fn phone_changed(&self) {
        self.emit(CoreEvent::PhoneChanged(Box::new(self.phone())));
    }

    pub fn set_phone(&self, s: PhoneSetup) -> Result<PhoneState> {
        let relay = s.relay.as_deref().map(web_address).transpose()?;
        let page = s.page.as_deref().map(web_address).transpose()?;
        self.with_mailbox(|m| {
            if let Some(on) = s.enabled {
                m.enabled = on;
            }
            if let Some(relay) = relay {
                m.relay = relay;
                m.last = None;
            }
            if let Some(page) = page {
                m.page = page;
                m.last = None;
            }
            if s.new_code || (m.enabled && m.key.is_empty()) {
                m.key = B64.encode(random::<32>());
                m.last = None;
            }
        });
        self.0.phone.changed.notify_one();
        self.phone_changed();
        Ok(self.phone())
    }

    /// Takes the links off the window's list; their downloads stay.
    pub fn clear_phone_links(&self) {
        self.with_mailbox(|m| m.links.retain(|l| l.state == LinkState::Received));
        self.phone_changed();
    }

    fn phone_client(&self, relay: &str) -> Result<reqwest::Client> {
        let mut b = reqwest::Client::builder()
            .user_agent("ADM")
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(SILENCE);
        if let Some(proxy) = self.proxy_url_for(relay) {
            b = b.proxy(reqwest::Proxy::all(&proxy)?);
        }
        Ok(b.build()?)
    }

    /// Listens to the relay while the feature is on.
    async fn phone_loop(self) {
        // What was read just before the app closed.
        let unread: Vec<PhoneLink> = {
            let m = self.0.phone.mailbox.lock();
            m.links
                .iter()
                .filter(|l| l.state == LinkState::Received && l.downloads.is_empty())
                .cloned()
                .collect()
        };
        let turns = std::sync::Arc::new(tokio::sync::Semaphore::new(AT_ONCE));
        for l in unread {
            tokio::spawn(self.clone().phone_take(l, turns.clone()));
        }
        let mut wait = Duration::from_secs(2);
        loop {
            let m = self.0.phone.mailbox.lock().clone();
            if !m.enabled || m.key.is_empty() || m.relay().is_none() {
                self.0.phone.changed.notified().await;
                continue;
            }
            tokio::select! {
                _ = self.0.phone.changed.notified() => {
                    self.phone_online(false);
                    wait = Duration::from_secs(2);
                    continue;
                }
                r = self.phone_listen(&m, &turns) => {
                    if self.phone_online(false) {
                        wait = Duration::from_secs(2);
                    }
                    if let Err(e) = r {
                        tracing::debug!("phone relay: {e:#}");
                    }
                }
            }
            tokio::select! {
                _ = self.0.phone.changed.notified() => {}
                _ = tokio::time::sleep(wait) => {}
            }
            wait = (wait * 2).min(Duration::from_secs(120));
        }
    }

    /// Returns what it was before.
    fn phone_online(&self, on: bool) -> bool {
        let was = self.0.phone.online.swap(on, Ordering::Relaxed);
        if was != on {
            self.phone_changed();
        }
        was
    }

    /// One connection to the relay, until it ends.
    async fn phone_listen(
        &self,
        m: &Mailbox,
        turns: &std::sync::Arc<tokio::sync::Semaphore>,
    ) -> Result<()> {
        let relay = m.relay().ok_or_else(|| anyhow!("no relay"))?;
        // A message the relay no longer has stands for "everything you have".
        let since = m.last.clone().unwrap_or_else(|| "all".into());
        let url = format!("{relay}/{}/json?since={since}", topic(&m.key, LINK));
        let mut resp = self
            .phone_client(&relay)?
            .get(&url)
            .send()
            .await?
            .error_for_status()?;
        let mut buf: Vec<u8> = Vec::new();
        while let Some(chunk) = resp.chunk().await? {
            self.phone_online(true);
            buf.extend_from_slice(&chunk);
            while let Some(end) = buf.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = buf.drain(..=end).collect();
                if let Ok(v) = serde_json::from_slice::<Value>(&line)
                    && v["event"] == "message"
                {
                    self.phone_message(m, &v, turns);
                }
            }
            if buf.len() > MAX_LINE {
                bail!("the relay sends something else");
            }
        }
        Ok(())
    }

    fn phone_message(
        &self,
        m: &Mailbox,
        v: &Value,
        turns: &std::sync::Arc<tokio::sync::Semaphore>,
    ) {
        let sent = v["message"]
            .as_str()
            .ok_or_else(|| anyhow!("empty"))
            .and_then(|t| open(&m.key, LINK, t))
            .and_then(|v| Ok(serde_json::from_value::<Sent>(v)?));
        let id = v["id"].as_str().map(String::from);
        let sent = match sent {
            Ok(s) => Some(s),
            // Somebody else's text in this mailbox.
            Err(e) => {
                tracing::debug!("phone message left out: {e:#}");
                None
            }
        };
        let now = now_ms();
        let link = self.with_mailbox(|b| {
            // The code was changed meanwhile.
            if b.key != m.key {
                return None;
            }
            if id.is_some() {
                b.last = id;
            }
            let s = sent?;
            if s.id.is_empty() || s.id.len() > 64 || b.seen.contains(&s.id) {
                return None;
            }
            if now - s.at > OLDEST_MS {
                return None;
            }
            b.seen.insert(0, s.id.clone());
            b.seen.truncate(REMEMBER);
            let link = PhoneLink {
                id: s.id,
                url: s.url.trim().to_string(),
                want: s.want,
                title: s.title.filter(|t| !t.trim().is_empty()),
                at: now,
                ..Default::default()
            };
            b.links.insert(0, link.clone());
            b.links.truncate(SHOWN);
            Some(link)
        });
        if let Some(link) = link {
            self.phone_changed();
            tokio::spawn(self.clone().phone_take(link, turns.clone()));
        }
    }

    /// Reads a link and starts its download.
    async fn phone_take(self, link: PhoneLink, turns: std::sync::Arc<tokio::sync::Semaphore>) {
        self.phone_answer(&link).await;
        let _turn = turns.acquire_owned().await;
        match self.phone_add(&link).await {
            Ok(items) => {
                let ids: Vec<String> = items.iter().map(|i| i.id.clone()).collect();
                let name = items.first().map(|i| i.file_name.clone());
                self.with_link(&link.id, |l| {
                    l.downloads = ids;
                    l.title = name.or(l.title.take());
                });
                // One that finished before its id was written down above.
                self.phone_progress(&link.id).await;
            }
            Err(e) => {
                tracing::info!("a link from the phone failed: {e:#}");
                let failed = self.with_link(&link.id, |l| {
                    l.state = LinkState::Failed;
                    l.error = Some(format!("{e:#}"));
                });
                if let Some(l) = failed {
                    self.phone_answer(&l).await;
                }
            }
        }
    }

    fn with_link(&self, id: &str, f: impl FnOnce(&mut PhoneLink)) -> Option<PhoneLink> {
        let changed = self.with_mailbox(|m| {
            let l = m.links.iter_mut().find(|l| l.id == id)?;
            f(l);
            Some(l.clone())
        });
        self.phone_changed();
        changed
    }

    async fn phone_add(&self, link: &PhoneLink) -> Result<Vec<DownloadItem>> {
        let url = link.url.clone();
        let lower = url.to_ascii_lowercase();
        let web = lower.starts_with("https://") || lower.starts_with("http://");
        // Never a path on this computer, which the same function takes from scripts.
        if !web && !lower.starts_with("magnet:") && !lower.starts_with("ftp") {
            bail!("this is not a web address");
        }
        if url.chars().any(char::is_whitespace) {
            bail!("this is not a web address");
        }
        let quality = match link.want.as_str() {
            "audio" => "audio".to_string(),
            _ => match self.settings().video.preferred_height {
                0 => "best".to_string(),
                h => h.to_string(),
            },
        };
        let is_page = web
            && match link.want.as_str() {
                "page" => true,
                "video" | "audio" => false,
                _ => !is_video_page(&url) && self.phone_is_html(&url).await,
            };
        if is_page {
            let item = self
                .freeze_page(PageRequest {
                    url,
                    title: link.title.clone(),
                    ..Default::default()
                })
                .await?;
            return Ok(vec![item]);
        }
        if web && matches!(link.want.as_str(), "video" | "audio") {
            let now = crate::manager::StartMode::Now;
            let mut added = self
                .add_video(url.clone(), &quality, None, None, now.clone())
                .await;
            // A site that doesn't tell how high its video is.
            if quality != "audio" && matches!(&added, Err(("not_found", _))) {
                added = self.add_video(url, "best", None, None, now).await;
            }
            return added.map_err(|(_, e)| anyhow!(e));
        }
        let mut reply = self
            .control_add(&json!({"url": url, "quality": quality}))
            .await;
        if matches!(&reply, Err(("not_found", _))) {
            reply = self
                .control_add(&json!({"url": url, "quality": "best"}))
                .await;
        }
        let reply = reply.map_err(|(_, e)| anyhow!(e))?;
        Ok(reply["added"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|i| self.item(i["id"].as_str()?))
            .collect())
    }

    /// Whether the address is a page to read, not a file.
    async fn phone_is_html(&self, url: &str) -> bool {
        let Ok(client) = self.phone_client(url) else {
            return false;
        };
        let answer = client
            .get(url)
            .header("user-agent", crate::DEFAULT_USER_AGENT)
            .timeout(Duration::from_secs(20))
            .send()
            .await;
        answer.is_ok_and(|r| {
            r.headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .is_some_and(|t| t.starts_with("text/html") || t.contains("xhtml"))
                && r.headers().get("content-disposition").is_none()
        })
    }

    /// Tells the phone how far a link is.
    async fn phone_answer(&self, link: &PhoneLink) {
        let m = self.0.phone.mailbox.lock().clone();
        if !m.enabled {
            return;
        }
        let answer = json!({
            "id": link.id,
            "state": link.state,
            "title": link.title.as_deref().map(|t| t.chars().take(200).collect::<String>()),
            "error": link.error.as_deref().map(|t| t.chars().take(300).collect::<String>()),
        });
        let sent = async {
            let relay = m.relay().ok_or_else(|| anyhow!("no relay"))?;
            self.phone_client(&relay)?
                .post(format!("{relay}/{}", topic(&m.key, ANSWER)))
                .timeout(Duration::from_secs(20))
                .body(seal(&m.key, ANSWER, &answer)?)
                .send()
                .await?
                .error_for_status()?;
            anyhow::Ok(())
        };
        if let Err(e) = sent.await {
            tracing::debug!("answering the phone: {e:#}");
        }
    }

    /// Looks at the downloads of a link, and tells the phone once they are over.
    async fn phone_progress(&self, id: &str) {
        let Some(link) = self
            .0
            .phone
            .mailbox
            .lock()
            .links
            .iter()
            .find(|l| l.id == id)
            .cloned()
        else {
            return;
        };
        let items: Vec<DownloadItem> = link.downloads.iter().filter_map(|d| self.item(d)).collect();
        let failed = items.iter().find(|i| i.status == Status::Failed);
        let state = if failed.is_some() {
            LinkState::Failed
        } else if !items.is_empty() && items.iter().all(|i| i.status == Status::Completed) {
            LinkState::Done
        } else {
            LinkState::Received
        };
        if state == link.state {
            return;
        }
        let error = failed.and_then(|i| i.error.clone());
        let name = items.first().map(|i| i.file_name.clone());
        if let Some(l) = self.with_link(id, |l| {
            l.state = state;
            l.error = error;
            l.title = name.or(l.title.take());
        }) {
            self.phone_answer(&l).await;
        }
    }

    async fn phone_watch(self) {
        let mut events = self.subscribe();
        loop {
            let item = match events.recv().await {
                Ok(CoreEvent::Completed(i) | CoreEvent::Failed(i)) => i,
                Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => return,
            };
            let link = {
                let m = self.0.phone.mailbox.lock();
                m.links
                    .iter()
                    .find(|l| l.downloads.contains(&item.id))
                    .map(|l| l.id.clone())
            };
            if let Some(id) = link {
                self.phone_progress(&id).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_key_opens_a_link() {
        let (a, b) = (B64.encode(random::<32>()), B64.encode(random::<32>()));
        let v = json!({"url": "https://a.b/ş"});
        let text = seal(&a, LINK, &v).unwrap();
        assert!(!text.contains("a.b"));
        assert_eq!(open(&a, LINK, &text).unwrap(), v);
        assert!(open(&b, LINK, &text).is_err());
        // The relay can't hand a computer's answer back to it as a link.
        assert!(open(&a, ANSWER, &text).is_err());
        assert!(open(&a, LINK, "hello").is_err());
        assert_ne!(topic(&a, LINK), topic(&b, LINK));
        assert_ne!(topic(&a, LINK), topic(&a, ANSWER));
    }

    /// The same sealed text is opened by the page's test (`phone/test.mjs`).
    #[test]
    fn agrees_with_the_page() {
        let key = B64.encode([7u8; 32]);
        assert_eq!(topic(&key, LINK), PAGE_TOPIC);
        assert_eq!(
            open(&key, LINK, PAGE_TEXT).unwrap(),
            json!({"id": "1", "url": "https://ç.example/ü"})
        );
    }
    const PAGE_TOPIC: &str = "adma88c0bb288512208bd08219adbc83178";
    const PAGE_TEXT: &str = "AQEBAQEBAQEBAQEBDcPg07KFzj_z-P5UAltSC4qTYIBo5AE8d_LkTAPMV9ay3m2fX6-n_aR1GIonEwN0-1F9Oa-nP7o";

    #[test]
    fn the_code_holds_the_key_behind_the_hash() {
        let m = Mailbox {
            enabled: true,
            key: B64.encode([7u8; 32]),
            page: "https://my.page/phone/".into(),
            relay: "https://my.relay/".into(),
            ..Default::default()
        };
        let link = m.link().unwrap();
        let (page, rest) = link.split_once('#').unwrap();
        assert_eq!(page, "https://my.page/phone/");
        assert!(rest.starts_with(&format!("k={}", m.key)), "{rest}");
        assert!(rest.ends_with("&s=https%3A%2F%2Fmy%2Erelay"), "{rest}");
        let code = qr(&link).unwrap();
        assert!(
            code.size >= 33 && code.path.starts_with("M0 0h7v1h-7z"),
            "{}",
            code.size
        );
        assert!(web_address("javascript:alert(1)").is_err());
        assert_eq!(web_address(" https://x.y/p#k=1 ").unwrap(), "https://x.y/p");
    }
}
