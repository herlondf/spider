//! Spider's settings in the user's Google Drive: sign-in ([`oauth`]), the
//! hidden app folder ([`drive`]), the synced document and its merge
//! ([`payload`]), and the encryption of secrets ([`crypto`]). There is no
//! Spider server: the file lives in the user's own Drive.

pub mod crypto;
pub mod drive;
mod http;
pub mod oauth;
pub mod payload;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use payload::{Document, FILE_NAME, Merged, Secrets, Section};

/// Where a sync goes; tests point it at local servers.
#[derive(Debug, Clone)]
pub struct Service {
    pub endpoints: oauth::Endpoints,
    pub client: oauth::Client,
    /// Drive API and upload base URLs; Google's when `None`.
    pub drive: Option<(String, String)>,
}

/// One sync: this computer's sections, merged with the synced file.
pub struct Request {
    pub service: Service,
    pub refresh_token: String,
    pub device: String,
    /// The synced file's id from the last sync (looked up when empty).
    pub file_id: String,
    pub local: BTreeMap<String, Section>,
    pub local_secrets: Option<Secrets>,
    pub now: u64,
}

#[derive(Debug, Clone)]
pub struct Outcome {
    pub merged: Merged,
    pub file_id: String,
    pub uploaded: bool,
}

/// Downloads the synced document, merges and uploads what is newer here.
pub fn sync(req: Request) -> Result<Outcome, String> {
    let tokens = oauth::refresh(
        &req.service.endpoints,
        &req.service.client,
        &req.refresh_token,
    )?;
    let mut drive = drive::Drive::google(&tokens.access);
    if let Some((api, upload)) = &req.service.drive {
        drive.api = api.clone();
        drive.upload = upload.clone();
    }

    let mut file_id = req.file_id.clone();
    let mut text = None;
    if !file_id.is_empty() {
        text = drive.download(&file_id)?;
    }
    if text.is_none() {
        file_id = drive.find(FILE_NAME)?.unwrap_or_default();
        if !file_id.is_empty() {
            text = drive.download(&file_id)?;
        }
    }
    let remote = text.as_deref().map(Document::parse).transpose()?;
    let merged = payload::merge(
        &req.local,
        req.local_secrets.as_ref(),
        remote.as_ref(),
        &req.device,
        req.now,
    );
    let mut uploaded = false;
    if merged.upload {
        let body = serde_json::to_string_pretty(&merged.doc).map_err(|e| e.to_string())?;
        if file_id.is_empty() || !drive.update(&file_id, &body)? {
            file_id = drive.create(FILE_NAME, &body)?;
        }
        uploaded = true;
    }
    Ok(Outcome {
        merged,
        file_id,
        uploaded,
    })
}

/// Deletes the synced file (Account & Sync > "Delete synced data").
pub fn delete(service: &Service, refresh_token: &str) -> Result<(), String> {
    let tokens = oauth::refresh(&service.endpoints, &service.client, refresh_token)?;
    let mut drive = drive::Drive::google(&tokens.access);
    if let Some((api, upload)) = &service.drive {
        drive.api = api.clone();
        drive.upload = upload.clone();
    }
    while let Some(id) = drive.find(FILE_NAME)? {
        drive.delete(&id)?;
    }
    Ok(())
}

/// The account picture (Google serves it publicly), up to 1 MB.
pub fn fetch_picture(url: &str) -> Result<Vec<u8>, String> {
    if !url.starts_with("https://") {
        return Err("not an https address".into());
    }
    http::bytes(url, 1024 * 1024)
}

/// A fingerprint of a settings value that does not depend on the order of
/// map keys, to notice changes.
pub fn fingerprint(value: &serde_json::Value) -> u64 {
    use sha2::{Digest, Sha256};
    fn canonical(v: &serde_json::Value, out: &mut String) {
        match v {
            serde_json::Value::Object(map) => {
                let mut keys: Vec<&String> = map.keys().collect();
                keys.sort();
                out.push('{');
                for k in keys {
                    out.push_str(&serde_json::Value::String(k.clone()).to_string());
                    out.push(':');
                    canonical(&map[k], out);
                    out.push(',');
                }
                out.push('}');
            }
            serde_json::Value::Array(items) => {
                out.push('[');
                for i in items {
                    canonical(i, out);
                    out.push(',');
                }
                out.push(']');
            }
            other => out.push_str(&other.to_string()),
        }
    }
    let mut text = String::new();
    canonical(value, &mut text);
    let digest = Sha256::digest(text.as_bytes());
    u64::from_le_bytes(digest[..8].try_into().expect("8 bytes"))
}

/// `https://github.com/a/b.git`, `git@github.com:a/b` and
/// `ssh://git@github.com/a/b` all become `github.com/a/b`, so a repository
/// is recognised on another computer whatever URL form it was cloned with.
pub fn normalize_remote(url: &str) -> String {
    let mut s = url.trim().trim_end_matches('/').to_owned();
    if let Some((_, rest)) = s.split_once("://") {
        s = rest.to_owned();
    } else if let Some((host, path)) = s.split_once(':')
        && !host.contains('/')
    {
        // scp-like: user@host:path
        s = format!("{host}/{path}");
    }
    if let Some((user, rest)) = s.split_once('@')
        && !user.contains('/')
    {
        s = rest.to_owned();
    }
    let s = s.strip_suffix(".git").unwrap_or(&s).to_owned();
    match s.split_once('/') {
        Some((host, path)) => {
            // Drop a port: ssh://host:22/path.
            let host = host.split(':').next().unwrap_or(host);
            format!("{}/{}", host.to_ascii_lowercase(), path)
        }
        None => s.to_ascii_lowercase(),
    }
}
