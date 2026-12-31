//! What ADM and the film window tell each other: one JSON line each. When ADM's end closes, the
//! window closes too.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// From ADM.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FromAdm {
    Open(Open),
    /// How the download stands; only the page reads it.
    Adm(Value),
    /// A button pressed by a test; only with `--loud`.
    Press(FromPage),
    /// Come to the front.
    Front,
    End,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Open {
    /// ADM's name for this opening; places are told with it.
    pub session: String,
    pub url: String,
    /// The film's sound, when it comes in a file of its own.
    #[serde(default)]
    pub sound: Option<String>,
    pub title: String,
    #[serde(default)]
    pub at_ms: i64,
    #[serde(default)]
    pub subtitles: Vec<PathBuf>,
    /// Texts, language and the like, for the page.
    pub page: Value,
}

/// To ADM.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ToAdm {
    Ready,
    Place {
        session: String,
        at_ms: i64,
        length_ms: i64,
    },
    /// The film stands at a place that isn't there: open it anew at this one.
    Anew {
        at_ms: i64,
    },
    Resume,
    Retry,
    Show,
    Closed,
}

/// From the page with the controls.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
pub enum FromPage {
    Ready,
    Drag,
    Subfile,
    Resume,
    Retry,
    Show,
    Close,
    Pause { on: bool },
    Mute { on: bool },
    Full { on: bool },
    Controls { on: bool },
    Seek { ms: f64 },
    Volume { to: f64 },
    Rate { to: f32 },
    Audio { id: i32 },
    Sub { id: i32 },
}

pub fn say(what: &ToAdm) {
    use std::io::Write;
    if let Ok(line) = serde_json::to_string(what) {
        let mut out = std::io::stdout().lock();
        // When nobody listens any more, the closed input ends the window.
        let _ = writeln!(out, "{line}").and_then(|()| out.flush());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_read_and_written() {
        let open: FromAdm = serde_json::from_str(
            r#"{"open":{"session":"s","url":"http://127.0.0.1:1/k/f","sound":"http://127.0.0.1:1/k/s","title":"F","atMs":5,"subtitles":["/a.srt"],"page":{"lang":"tr"}}}"#,
        )
        .unwrap();
        let FromAdm::Open(o) = open else { panic!() };
        assert_eq!(
            (o.at_ms, o.subtitles.len(), &o.page["lang"]),
            (5, 1, &"tr".into())
        );
        assert!(o.sound.is_some_and(|s| s.ends_with("/s")));
        assert_eq!(
            serde_json::from_str::<FromAdm>("\"end\"").unwrap(),
            FromAdm::End
        );
        let place = ToAdm::Place {
            session: "s".into(),
            at_ms: 1,
            length_ms: 2,
        };
        assert_eq!(
            serde_json::to_string(&place).unwrap(),
            r#"{"place":{"session":"s","atMs":1,"lengthMs":2}}"#
        );
        assert_eq!(serde_json::to_string(&ToAdm::Closed).unwrap(), "\"closed\"");
        assert_eq!(
            serde_json::to_string(&ToAdm::Anew { at_ms: 7 }).unwrap(),
            r#"{"anew":{"atMs":7}}"#
        );
        let page = |s: &str| serde_json::from_str::<FromPage>(s).unwrap();
        assert_eq!(
            page(r#"{"do":"seek","ms":1500}"#),
            FromPage::Seek { ms: 1500.0 }
        );
        assert_eq!(page(r#"{"do":"close"}"#), FromPage::Close);
        assert!(serde_json::from_str::<FromPage>(r#"{"do":"rm"}"#).is_err());
    }
}
