//! What ADM and the box say to each other: one JSON object a line.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The longest line the box reads: a whole page may be in it.
pub const MAX_LINE: usize = 64 * 1024 * 1024;
/// The longest one ADM reads. The box says no before that, see [`MAX_RESULT`] and `prelude.js`.
pub const MAX_FROM: usize = 8 * 1024 * 1024;
/// The longest result of a call as text: ADM's own memory holds many times that while it reads it.
pub const MAX_RESULT: usize = 2 * 1024 * 1024;

/// What a box is given before anything is asked of it.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Start {
    /// The add-on's modules by path; `main.js` is the first.
    pub modules: BTreeMap<String, String>,
    /// The language of the windows.
    pub lang: String,
    /// What the user chose for it.
    #[serde(default)]
    pub settings: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "is", rename_all = "camelCase")]
pub enum ToBox {
    Load(Start),
    Call {
        name: String,
        args: Vec<Value>,
    },
    Answer {
        id: u32,
        ok: Option<Value>,
        error: Option<String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "is", rename_all = "camelCase")]
pub enum FromBox {
    Ready { locked: bool, exports: Vec<String> },
    Need { id: u32, need: Need },
    Log { text: String },
    Done { value: Value },
    Failed { stop: Stop },
}

/// What code may ask ADM for.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "do", rename_all = "camelCase")]
pub enum Need {
    Fetch {
        method: String,
        url: String,
        #[serde(default)]
        headers: BTreeMap<String, String>,
        #[serde(default)]
        body: Option<String>,
    },
    StoreGet {
        key: String,
    },
    StoreSet {
        key: String,
        value: Value,
    },
    StoreRemove {
        key: String,
    },
}

/// Why a call ended without a result.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "why", rename_all = "camelCase")]
pub enum Stop {
    /// The code threw; `at` is the file and the line, where they are known.
    Thrown { message: String, at: String },
    /// It worked for too long.
    Slow,
    /// It used too much memory.
    Memory,
    /// The system didn't lock the box, so it was given no code.
    NoLock,
    /// The box itself is gone.
    Gone,
}
