//! Making a package to give to others: out of a folder, or out of one of the user's own sources.

use std::path::Path;

use anyhow::{Result, anyhow, bail};
use serde_json::json;

use super::manifest::API;
use super::package::{CARD, Files, RECIPE, folder_files, pack};
use super::works::PREFIX;
use super::{BAD, PROGRAMS, SECRET, write_whole};
use crate::hub::recipe::Recipe;
use crate::manager::Core;

/// The names of what sites give to one person only, in an address.
const KEYS: [&str; 11] = [
    "key",
    "api_key",
    "apikey",
    "api-key",
    "token",
    "access_token",
    "auth",
    "secret",
    "password",
    "sid",
    "session",
];

/// Whether an address of the recipe has something like a key in it.
fn has_key(recipe: &str) -> bool {
    recipe.split(['?', '&']).skip(1).any(|part| {
        part.split_once('=').is_some_and(|(name, value)| {
            KEYS.contains(&name.to_ascii_lowercase().as_str()) && !value.starts_with('{')
        })
    })
}

/// Sites a card may name.
const MAX_HOSTS: usize = 10;

impl Core {
    /// Packs the folder an add-on is written in.
    pub fn addon_pack_folder(&self, folder: &Path, to: &Path) -> Result<()> {
        let files = folder_files(folder).map_err(|e| anyhow!("{BAD}: {e}"))?;
        write_whole(to, &pack(&files)?, true)
    }

    /// Packs one of the user's own sources, and says which sites it added for its pictures.
    /// `sure`: something that looks like a key may go with it.
    pub async fn addon_pack_source(
        &self,
        source: &str,
        card: &SourceCard,
        sure: bool,
        to: &Path,
    ) -> Result<Vec<String>> {
        let mut recipe = Recipe::parse(&self.hub_recipe(source)?)?;
        if recipe.kinds().contains(&"program") {
            bail!(PROGRAMS);
        }
        if !sure && has_key(&serde_json::to_string(&recipe)?) {
            bail!(SECRET);
        }
        recipe.name = card.name.trim().into();
        // Looked for the way the package will be asked, by the rules for packages.
        let as_addon = Recipe {
            id: format!("{PREFIX}{}", recipe.id),
            ..recipe.clone()
        };
        let free = MAX_HOSTS.saturating_sub(recipe.hosts.len());
        let mut added = self.hub_picture_sites(&as_addon).await;
        added.truncate(free);
        recipe.hosts.extend(added.iter().cloned());
        let own = json!({
            "id": recipe.id, "name": recipe.name, "version": "1.0.0", "api": API,
            "author": card.author.trim(), "home": recipe.home, "hosts": recipe.hosts,
            // Of the package; what the works are free for is another matter.
            "license": recipe.license.as_deref().unwrap_or("Unspecified"),
            "about": { "en": card.about.trim() },
            "source": { "kinds": recipe.kinds() },
        });
        let files: Files = [
            (CARD.to_string(), serde_json::to_vec_pretty(&own)?),
            (RECIPE.to_string(), serde_json::to_vec_pretty(&recipe)?),
        ]
        .into();
        write_whole(to, &pack(&files)?, true)?;
        Ok(added)
    }
}

/// What the user says about a source they pack.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceCard {
    pub name: String,
    pub author: String,
    pub about: String,
}
