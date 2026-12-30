//! What a licence lets people do, read from its address or its name.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct License {
    pub name: String,
    pub url: String,
    /// `None`: the name says nothing about it.
    pub commercial: Option<bool>,
    pub changes: Option<bool>,
    /// The maker has to be named.
    pub credit: Option<bool>,
}

/// Whether a name is one of the usual open source licences, all of which let everybody use the
/// program for anything and change it. What has to be done when it is passed on differs.
fn open_source(low: &str) -> bool {
    const FAMILIES: [&str; 19] = [
        "gpl",
        "agpl",
        "lgpl",
        "mpl",
        "epl",
        "eupl",
        "apache",
        "bsd",
        "mit",
        "isc",
        "zlib",
        "unlicense",
        "artistic",
        "bsl-1.0",
        "0bsd",
        "ms-pl",
        "cddl",
        "osl",
        "wtfpl",
    ];
    let low = low.strip_prefix("gnu-").unwrap_or(low);
    // One licence only: "MIT and proprietary" isn't one.
    let parts: Vec<&str> = low
        .split("-or-")
        .filter(|p| !matches!(*p, "later" | "any-later-version"))
        .collect();
    !low.contains("-and-")
        && !low.contains("-with-")
        && !low.contains("commons-clause")
        && !parts.is_empty()
        && parts.iter().all(|p| {
            FAMILIES.iter().any(|f| {
                p.strip_prefix(f).is_some_and(|rest| {
                    rest.is_empty()
                        || rest.starts_with(['-', 'v', '+'])
                        || rest.starts_with(|c: char| c.is_ascii_digit())
                })
            })
        })
}

impl License {
    pub fn read(url: &str, name: &str) -> Option<License> {
        let link = super::address(url);
        let l = link.to_lowercase();
        let n = super::tidy(name);
        let low = n.to_lowercase().replace(['_', ' '], "-");
        let free = |name: &str| License {
            name: name.into(),
            url: link.clone(),
            commercial: Some(true),
            changes: Some(true),
            credit: Some(false),
        };
        if l.contains("/publicdomain/zero")
            || matches!(low.as_str(), "cc0" | "cc-zero" | "zero")
            || low.starts_with("cc0-")
        {
            return Some(free("CC0"));
        }
        if l.contains("creativecommons.org") && l.contains("publicdomain")
            // Free in one country says nothing about the others.
            || low.starts_with("public-domain") && !low.starts_with("public-domain-in")
            || matches!(low.as_str(), "pd" | "pdm" | "cc-pdm" | "cc-pd")
        {
            return Some(free("Public domain"));
        }
        // "by-nc-nd" and "4.0", from ".../licenses/by-nc-nd/4.0/" or "CC BY-NC-ND 4.0".
        let code = l
            .split_once("creativecommons.org/licenses/")
            .map(|(_, r)| r.replace('/', "-"))
            .or_else(|| low.strip_prefix("cc-").map(str::to_string));
        if let Some(code) = code {
            let parts: Vec<&str> = code.split('-').filter(|p| !p.is_empty()).collect();
            let terms: Vec<&str> = parts
                .iter()
                .copied()
                .take_while(|p| matches!(*p, "by" | "nc" | "nd" | "sa"))
                .collect();
            if !terms.is_empty() {
                let version = parts
                    .get(terms.len())
                    .filter(|v| v.starts_with(|c: char| c.is_ascii_digit()));
                return Some(License {
                    name: format!(
                        "CC {}{}",
                        terms.join("-").to_uppercase(),
                        version.map(|v| format!(" {v}")).unwrap_or_default()
                    ),
                    url: link,
                    commercial: Some(!terms.contains(&"nc")),
                    changes: Some(!terms.contains(&"nd")),
                    credit: Some(terms.contains(&"by")),
                });
            }
        }
        // What GitHub says when it can't tell.
        if matches!(low.as_str(), "noassertion" | "none" | "unknown" | "other") && link.is_empty() {
            return None;
        }
        if open_source(&low) {
            return Some(License {
                name: n,
                url: link,
                commercial: Some(true),
                changes: Some(true),
                credit: None,
            });
        }
        let name = if n.is_empty() || n.contains("://") {
            url::Url::parse(&link).ok()?.host_str()?.to_string()
        } else {
            n
        };
        Some(License {
            name,
            url: link,
            ..Default::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::License;

    #[test]
    fn licences_are_told_from_addresses_and_names() {
        let is = |url: &str, name: &str| {
            let l = License::read(url, name).unwrap();
            (l.name, l.commercial, l.changes)
        };
        let (y, n) = (Some(true), Some(false));
        assert_eq!(
            is("http://creativecommons.org/licenses/by-nc-nd/3.0/", ""),
            ("CC BY-NC-ND 3.0".into(), n, n)
        );
        assert_eq!(
            is(
                "https://creativecommons.org/licenses/by-sa/4.0",
                "CC BY-SA 4.0"
            ),
            ("CC BY-SA 4.0".into(), y, y)
        );
        assert_eq!(is("", "cc-by-4.0"), ("CC BY 4.0".into(), y, y));
        assert_eq!(is("", "cc by"), ("CC BY".into(), y, y));
        assert_eq!(is("", "cc-zero"), ("CC0".into(), y, y));
        assert_eq!(
            is("http://creativecommons.org/licenses/publicdomain/", ""),
            ("Public domain".into(), y, y)
        );
        assert_eq!(
            is("https://creativecommons.org/publicdomain/mark/1.0/", ""),
            ("Public domain".into(), y, y)
        );
        assert_eq!(
            is("https://creativecommons.org/publicdomain/zero/1.0/", ""),
            ("CC0".into(), y, y)
        );
    }

    #[test]
    fn open_source_licences_are_known_and_others_are_not() {
        for n in [
            "MIT",
            "GPL-3.0-or-later",
            "GPL-2.0+",
            "Apache-2.0",
            "BSD-3-Clause",
            "GPLv3",
            "AGPL-3.0",
            "MIT OR Apache-2.0",
            "0BSD",
        ] {
            let l = License::read("", n).unwrap();
            assert_eq!((l.name.as_str(), l.commercial), (n, Some(true)), "{n}");
        }
        for n in [
            "Proprietary",
            "Freeware",
            "Mitre",
            "MIT with Commons Clause",
            "BSL-1.1",
            "MIT and Proprietary",
            "BUSL-1.1",
        ] {
            assert_eq!(License::read("", n).unwrap().commercial, None, "{n}");
        }
        assert_eq!(License::read("", "NOASSERTION"), None);
    }

    #[test]
    fn an_unknown_licence_promises_nothing() {
        let l = License::read("", "Public domain in the USA.").unwrap();
        assert_eq!(l.commercial, None);
        let l = License::read("", "NASA").unwrap();
        assert_eq!(
            (l.name.as_str(), l.commercial, l.changes),
            ("NASA", None, None)
        );
        assert_eq!(
            License::read("https://www.gnu.org/copyleft/fdl.html", "")
                .unwrap()
                .name,
            "www.gnu.org"
        );
        assert_eq!(License::read("", ""), None);
        assert_eq!(License::read("javascript:alert(1)", ""), None);
    }
}
