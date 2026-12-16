//! Records and areas as the store keeps and the export writes them.

use serde::Serialize;
use sha2::{Digest, Sha256};

/// The state of a published record (decision 4). Pending is not a state of the export:
/// a version only on a branch is pending (decision 16).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Active,
    Replaced,
    /// A draft on a carrier (plan-cm, part 2); never exported.
    Pending,
    /// A draft whose carrier closed without landing.
    Dropped,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Active => "active",
            State::Replaced => "replaced",
            State::Pending => "pending",
            State::Dropped => "dropped",
        }
    }

    pub fn parse(s: &str) -> Option<State> {
        match s {
            "active" => Some(State::Active),
            "replaced" => Some(State::Replaced),
            "pending" => Some(State::Pending),
            "dropped" => Some(State::Dropped),
            _ => None,
        }
    }
}

/// The current version of one record.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Record {
    pub key: String,
    pub kind: String,
    pub number: Option<i64>,
    pub area: Option<String>,
    pub state: State,
    /// The hash of the content (see [`Record::content_version`]).
    pub version: String,
    pub seq: i64,
    /// The version this one was made from.
    pub base: Option<String>,
    pub author: String,
    pub human: bool,
    pub adr: bool,
    pub title: String,
    /// The short part as written; empty when the first paragraph of the body is the short part.
    pub short: String,
    pub replaces: Vec<String>,
    pub replaced_by: Option<String>,
    pub why: Vec<String>,
    /// Paths of the code the record is about.
    pub refs: Vec<String>,
    /// YYYY-MM-DD, or a UTC time YYYY-MM-DDTHH:MM:SSZ.
    pub at: String,
    pub body: String,
    /// Head fields of the kind that lb does not know, kept as they are.
    pub extra: toml::Table,
}

impl Record {
    /// The short part: as written, else the first paragraph of the body.
    pub fn short_text(&self) -> String {
        if !self.short.is_empty() {
            return self.short.clone();
        }
        crate::chunk::lead(&self.body).1
    }

    /// The version id of the content: a hash of everything but the life-cycle fields
    /// (state, replaced_by, version, seq, base, author, human, at).
    pub fn content_version(&self) -> String {
        let mut h = Sha256::new();
        let extra = toml::to_string(&self.extra).unwrap_or_default();
        let parts: [&str; 7] = [
            &self.kind,
            &self.key,
            self.area.as_deref().unwrap_or(""),
            &self.title,
            &self.short,
            &self.body,
            &extra,
        ];
        for p in parts {
            h.update(p.as_bytes());
            h.update([0]);
        }
        h.update([u8::from(self.adr)]);
        for list in [&self.replaces, &self.why, &self.refs] {
            for item in list {
                h.update(item.as_bytes());
                h.update([1]);
            }
            h.update([0]);
        }
        format!("v-{}", &hex::encode(h.finalize())[..16])
    }
}

/// One area of the memory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Area {
    pub key: String,
    pub title: String,
    pub position: i64,
    pub parent: Option<String>,
    /// Globs of the code that belongs to the area.
    pub paths: Vec<String>,
    pub about: String,
}
