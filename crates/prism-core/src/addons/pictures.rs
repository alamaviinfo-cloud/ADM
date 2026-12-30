//! Pictures of add-ons and of the works they find. ADM fetches them, not the window: their
//! addresses are held to the same rules as every other request of the add-on.

use std::collections::VecDeque;
use std::sync::Arc;

use anyhow::{Context, Result, bail};
use url::Url;

use super::OFF;
use super::net::{Ask, Sites};
use crate::hub::MISSING;
use crate::manager::Core;

/// A picture and what it is served as.
pub type Picture = (&'static str, Arc<Vec<u8>>);

/// The pictures shown last.
#[derive(Default)]
pub(super) struct Shown(VecDeque<(String, Picture)>);

const MAX_PICTURE: usize = 5 * 1024 * 1024;
const MAX_SHOWN: usize = 32 * 1024 * 1024;

impl Shown {
    fn find(&self, key: &str) -> Option<Picture> {
        let known = self.0.iter().find(|(k, _)| k == key);
        known.map(|(_, p)| p.clone())
    }

    fn keep(&mut self, key: String, picture: &Picture) {
        self.0.retain(|(k, _)| *k != key);
        self.0.push_back((key, picture.clone()));
        while self.0.iter().map(|(_, p)| p.1.len()).sum::<usize>() > MAX_SHOWN {
            self.0.pop_front();
        }
    }
}

/// What a file is by its first bytes. Never SVG: that is a page, not a picture.
fn sort_of(b: &[u8]) -> Option<&'static str> {
    match b {
        [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', ..] => Some("image/png"),
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => Some("image/gif"),
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => Some("image/webp"),
        [
            _,
            _,
            _,
            _,
            b'f',
            b't',
            b'y',
            b'p',
            b'a',
            b'v',
            b'i',
            b'f' | b's',
            ..,
        ] => Some("image/avif"),
        _ => None,
    }
}

impl Core {
    /// The icon of an add-on or of a draft, or a picture of a work an add-on found.
    pub async fn addon_picture(&self, id: &str, url: Option<&str>) -> Result<Picture> {
        let addons = &self.0.addons;
        let Some(url) = url else {
            let icon = self.addon_icon(id)?.context(MISSING)?;
            return Ok(("image/png", Arc::new(icon)));
        };
        let hosts = {
            let mut st = addons.state.lock();
            let i = st.find(id).filter(|i| i.record.on).context(OFF)?;
            i.record.manifest.hosts.clone()
        };
        let key = format!("{id} {url}");
        if let Some(p) = addons.state.lock().pictures.find(&key) {
            return Ok(p);
        }
        let ask = Ask::get(Url::parse(url)?, MAX_PICTURE);
        let reply = self.addon_fetch(Sites::Only(&hosts), ask).await?;
        if !(200..300).contains(&reply.status) {
            bail!(MISSING);
        }
        let sort = sort_of(&reply.body).context(MISSING)?;
        let picture = (sort, Arc::new(reply.body));
        addons.state.lock().pictures.keep(key, &picture);
        Ok(picture)
    }

    fn addon_icon(&self, id: &str) -> Result<Option<Vec<u8>>> {
        let draft = {
            let st = self.0.addons.state.lock();
            let draft = st.drafts.iter().find(|d| d.id == id);
            draft.map(|d| d.package.icon.clone())
        };
        match draft {
            Some(icon) => Ok(icon),
            None => Ok(self.addon_read(id, false)?.icon.clone()),
        }
    }
}
