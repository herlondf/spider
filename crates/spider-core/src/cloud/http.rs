//! The few HTTP calls of Google sign-in and Drive, with readable errors.

use std::time::Duration;

use serde_json::Value;

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(30)))
        .http_status_as_error(false)
        .user_agent("spider-git-client")
        .build()
        .into()
}

/// What came back: status and body text.
pub struct Reply {
    pub status: u16,
    pub text: String,
}

impl Reply {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    pub fn json(&self) -> Result<Value, String> {
        serde_json::from_str(&self.text).map_err(|_| "unexpected response from Google".into())
    }

    /// The body when the call worked, else a readable error.
    pub fn checked(self) -> Result<Reply, String> {
        if self.ok() {
            Ok(self)
        } else {
            Err(error(&self))
        }
    }
}

fn error(reply: &Reply) -> String {
    let body: Value = serde_json::from_str(&reply.text).unwrap_or(Value::Null);
    let detail = body
        .pointer("/error/message")
        .or_else(|| body.get("error_description"))
        .or_else(|| body.get("error"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    if reply.status == 403 && detail.contains("insufficient authentication scopes") {
        return super::oauth::NO_DRIVE.to_owned();
    }
    let hint = match reply.status {
        400 | 401 if detail.contains("invalid_grant") || body.get("error").is_some() => {
            " (sign in again)"
        }
        401 => " (sign in again)",
        403 => " (no permission; is the Drive API enabled?)",
        404 => " (not found)",
        _ => "",
    };
    format!("HTTP {}{hint}: {detail}", reply.status)
}

fn read(resp: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<Reply, String> {
    let mut resp = resp.map_err(|e| format!("network error: {e}"))?;
    let status = resp.status().as_u16();
    let text = resp.body_mut().read_to_string().unwrap_or_default();
    Ok(Reply { status, text })
}

pub fn form(url: &str, fields: &[(&str, &str)]) -> Result<Reply, String> {
    read(agent().post(url).send_form(fields.iter().copied()))
}

pub fn get(url: &str, token: &str) -> Result<Reply, String> {
    read(
        agent()
            .get(url)
            .header("Authorization", &format!("Bearer {token}"))
            .call(),
    )
}

/// POST (`patch = false`) or PATCH a body with its content type.
pub fn send(
    url: &str,
    token: &str,
    content_type: &str,
    body: &str,
    patch: bool,
) -> Result<Reply, String> {
    let agent = agent();
    let req = if patch {
        agent.patch(url)
    } else {
        agent.post(url)
    };
    read(
        req.header("Authorization", &format!("Bearer {token}"))
            .header("Content-Type", content_type)
            .send(body),
    )
}

/// A small file (a profile picture), at most `limit` bytes.
pub fn bytes(url: &str, limit: u64) -> Result<Vec<u8>, String> {
    let mut resp = agent()
        .get(url)
        .call()
        .map_err(|e| format!("network error: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status().as_u16()));
    }
    resp.body_mut()
        .with_config()
        .limit(limit)
        .read_to_vec()
        .map_err(|e| e.to_string())
}

pub fn delete(url: &str, token: &str) -> Result<Reply, String> {
    read(
        agent()
            .delete(url)
            .header("Authorization", &format!("Bearer {token}"))
            .call(),
    )
}

/// Percent-encodes a query value.
pub fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Decodes a `%XX` and `+` encoded query value.
pub fn decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len()
                && bytes[i + 1].is_ascii_hexdigit()
                && bytes[i + 2].is_ascii_hexdigit() =>
            {
                let hex = |b: u8| (b as char).to_digit(16).unwrap_or(0) as u8;
                out.push(hex(bytes[i + 1]) * 16 + hex(bytes[i + 2]));
                i += 2;
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
