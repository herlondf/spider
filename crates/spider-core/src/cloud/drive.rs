//! Files in the hidden app folder of the user's Google Drive
//! (`appDataFolder`): only Spider sees them, and they do not count as the
//! user's files. Drive API v3.

use serde_json::Value;

use super::crypto::{base64url, random};
use super::http::{self, encode};

pub struct Drive {
    /// `https://www.googleapis.com/drive/v3`.
    pub api: String,
    /// `https://www.googleapis.com/upload/drive/v3`.
    pub upload: String,
    pub token: String,
}

impl Drive {
    pub fn google(token: &str) -> Self {
        Self {
            api: "https://www.googleapis.com/drive/v3".into(),
            upload: "https://www.googleapis.com/upload/drive/v3".into(),
            token: token.to_owned(),
        }
    }

    /// The id of the app-folder file named `name`, if there is one.
    pub fn find(&self, name: &str) -> Result<Option<String>, String> {
        let q = format!("name = '{}' and trashed = false", name.replace('\'', "\\'"));
        let url = format!(
            "{}/files?spaces=appDataFolder&fields=files(id,name,modifiedTime)&orderBy=modifiedTime%20desc&q={}",
            self.api,
            encode(&q)
        );
        let body = http::get(&url, &self.token)?.checked()?.json()?;
        Ok(body
            .get("files")
            .and_then(Value::as_array)
            .and_then(|f| f.first())
            .and_then(|f| f.get("id"))
            .and_then(Value::as_str)
            .map(str::to_owned))
    }

    /// The file's content; `None` when it was deleted.
    pub fn download(&self, id: &str) -> Result<Option<String>, String> {
        let reply = http::get(&format!("{}/files/{id}?alt=media", self.api), &self.token)?;
        if reply.status == 404 {
            return Ok(None);
        }
        Ok(Some(reply.checked()?.text))
    }

    /// Creates `name` in the app folder; returns its id.
    pub fn create(&self, name: &str, content: &str) -> Result<String, String> {
        let boundary = format!("spider-{}", base64url(&random::<12>()));
        let meta = serde_json::json!({ "name": name, "parents": ["appDataFolder"] });
        let body = format!(
            "--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{meta}\r\n\
             --{boundary}\r\nContent-Type: application/json\r\n\r\n{content}\r\n--{boundary}--\r\n"
        );
        let reply = http::send(
            &format!("{}/files?uploadType=multipart&fields=id", self.upload),
            &self.token,
            &format!("multipart/related; boundary={boundary}"),
            &body,
            false,
        )?;
        reply
            .checked()?
            .json()?
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| "Google Drive sent no file id".into())
    }

    /// Replaces the content of file `id`. `Ok(false)` when it no longer exists.
    pub fn update(&self, id: &str, content: &str) -> Result<bool, String> {
        let reply = http::send(
            &format!("{}/files/{id}?uploadType=media&fields=id", self.upload),
            &self.token,
            "application/json",
            content,
            true,
        )?;
        if reply.status == 404 {
            return Ok(false);
        }
        reply.checked().map(|_| true)
    }

    pub fn delete(&self, id: &str) -> Result<(), String> {
        let reply = http::delete(&format!("{}/files/{id}", self.api), &self.token)?;
        if reply.status == 404 {
            return Ok(());
        }
        reply.checked().map(drop)
    }
}
