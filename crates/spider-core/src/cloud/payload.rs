//! The synced document: settings in sections, each with the time it last
//! changed, and the secrets sealed with the sync password. Merging keeps
//! the newer copy of each section (last write wins per section).

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::crypto::{self, Kdf, Key, Sealed};

/// Version of the document format; a newer one is left alone.
pub const FORMAT: u32 = 1;
/// Name of the file in the Drive app folder.
pub const FILE_NAME: &str = "spider-settings.json";

/// One part of the settings and when it last changed (Unix milliseconds).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct Section {
    pub updated: u64,
    pub data: Value,
}

/// Tokens and keys, sealed with the key derived from the sync password.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Secrets {
    pub updated: u64,
    pub kdf: Kdf,
    pub sealed: Sealed,
}

/// Secrets by JSON pointer ("/accounts/accounts/0/token").
pub type SecretMap = BTreeMap<String, String>;

impl Secrets {
    pub fn seal(map: &SecretMap, key: &Key, kdf: &Kdf, updated: u64) -> Self {
        let plain = serde_json::to_vec(map).expect("a map of strings");
        Self {
            updated,
            kdf: kdf.clone(),
            sealed: crypto::seal(key, &plain),
        }
    }

    pub fn open(&self, key: &Key) -> Result<SecretMap, String> {
        let plain = crypto::open(key, &self.sealed)?;
        serde_json::from_slice(&plain).map_err(|_| "the synced secrets are damaged".into())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Document {
    pub format: u32,
    /// Grows by one with each upload.
    pub version: u64,
    /// The computer that uploaded it last.
    pub device: String,
    pub updated: u64,
    pub sections: BTreeMap<String, Section>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secrets: Option<Secrets>,
}

impl Default for Document {
    fn default() -> Self {
        Self {
            format: FORMAT,
            version: 0,
            device: String::new(),
            updated: 0,
            sections: BTreeMap::new(),
            secrets: None,
        }
    }
}

impl Document {
    pub fn parse(text: &str) -> Result<Self, String> {
        let doc: Self = serde_json::from_str(text)
            .map_err(|e| format!("the synced settings are damaged: {e}"))?;
        if doc.format > FORMAT {
            return Err(
                "the synced settings were written by a newer Spider; update Spider to sync".into(),
            );
        }
        Ok(doc)
    }
}

/// The outcome of merging this computer's sections with the synced ones.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Merged {
    /// What to upload.
    pub doc: Document,
    /// Newer sections from elsewhere, to apply here.
    pub take: BTreeMap<String, Section>,
    /// Newer secrets from elsewhere.
    pub take_secrets: Option<Secrets>,
    /// Something here is newer: `doc` must be uploaded.
    pub upload: bool,
}

/// Merges per section: the newer copy wins. `local` holds the sections this
/// computer syncs; synced sections it does not sync are kept untouched.
pub fn merge(
    local: &BTreeMap<String, Section>,
    local_secrets: Option<&Secrets>,
    remote: Option<&Document>,
    device: &str,
    now: u64,
) -> Merged {
    let mut doc = remote.cloned().unwrap_or_default();
    let mut out = Merged::default();
    // A time of 0 means "never changed since signing in here": on a new
    // computer, the synced copy wins.
    for (id, mine) in local {
        match doc.sections.get(id) {
            Some(theirs)
                if theirs.updated > mine.updated
                    || (mine.updated == 0 && theirs.data != mine.data) =>
            {
                out.take.insert(id.clone(), theirs.clone());
            }
            Some(theirs) if theirs.updated == mine.updated => {}
            _ => {
                doc.sections.insert(id.clone(), mine.clone());
                out.upload = true;
            }
        }
    }
    match (local_secrets, &doc.secrets) {
        (Some(mine), Some(theirs))
            if theirs.updated > mine.updated
                || (mine.updated == 0 && theirs.sealed != mine.sealed) =>
        {
            out.take_secrets = Some(theirs.clone());
        }
        (Some(mine), Some(theirs)) if theirs.updated == mine.updated => {}
        (Some(mine), _) => {
            doc.secrets = Some(mine.clone());
            out.upload = true;
        }
        (None, Some(theirs)) => out.take_secrets = Some(theirs.clone()),
        (None, None) => {}
    }
    if remote.is_none() {
        out.upload = true;
    }
    if out.upload {
        doc.format = FORMAT;
        doc.version = remote.map_or(0, |r| r.version) + 1;
        doc.device = device.to_owned();
        doc.updated = now;
    }
    out.doc = doc;
    out
}

/// Whether a settings field holds a secret (tokens, passwords, API keys).
/// Paths to key files (`ssh_key`, `signing_key`) are not secrets.
pub fn is_secret_key(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    if matches!(n.as_str(), "ssh_key" | "signing_key" | "extra_keys") {
        return false;
    }
    matches!(
        n.as_str(),
        "token" | "password" | "secret" | "key" | "api_key" | "apikey"
    ) || n.ends_with("_token")
        || n.ends_with("_secret")
        || n.ends_with("_password")
        || n.ends_with("_key")
}

/// Moves every non-empty secret string out of `value` into `out`, keyed
/// by `prefix` + its JSON pointer, and leaves an empty string in its place.
pub fn split_secrets(value: &mut Value, prefix: &str, out: &mut SecretMap) {
    match value {
        Value::Object(map) => {
            for (k, v) in map.iter_mut() {
                let path = format!("{prefix}/{}", escape(k));
                match v {
                    Value::String(s) if is_secret_key(k) => {
                        if !s.is_empty() {
                            out.insert(path, std::mem::take(s));
                        }
                    }
                    _ => split_secrets(v, &path, out),
                }
            }
        }
        Value::Array(items) => {
            for (i, v) in items.iter_mut().enumerate() {
                split_secrets(v, &format!("{prefix}/{i}"), out);
            }
        }
        _ => {}
    }
}

/// Puts secrets from `secrets` whose keys start with `prefix` back into
/// `value` (only where `value` has an empty string).
pub fn fill_secrets(value: &mut Value, prefix: &str, secrets: &SecretMap) {
    for (path, secret) in secrets {
        let Some(rel) = path.strip_prefix(prefix) else {
            continue;
        };
        if !rel.starts_with('/') {
            continue;
        }
        if let Some(Value::String(s)) = value.pointer_mut(rel)
            && s.is_empty()
        {
            *s = secret.clone();
        }
    }
}

/// The section ids of secrets in `map`.
pub fn secret_sections(map: &SecretMap) -> BTreeSet<String> {
    map.keys()
        .filter_map(|k| k.strip_prefix('/')?.split('/').next())
        .map(str::to_owned)
        .collect()
}

fn escape(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}
