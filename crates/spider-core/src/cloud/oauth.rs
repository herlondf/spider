//! Google sign-in for a desktop app: the system browser, a redirect to a
//! loopback port on this computer, PKCE (S256) and a `state` check.
//! <https://developers.google.com/identity/protocols/oauth2/native-app>

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::Value;
use sha2::{Digest, Sha256};

use super::crypto::{base64url, random};
use super::http::{self, decode, encode};

/// The profile and the hidden app folder of Drive, nothing else.
pub const SCOPES: &str = "openid email profile https://www.googleapis.com/auth/drive.appdata";
/// The scope that lets Spider keep its file in Drive.
const DRIVE_SCOPE: &str = "https://www.googleapis.com/auth/drive.appdata";
/// Google signed in without Drive access: the user left its box unticked on
/// the consent page (Google lets them pick each permission).
pub const NO_DRIVE: &str = "Google did not allow access to Spider's folder in Drive";

/// The app's OAuth client ("Desktop app" in Google Cloud). Google calls
/// the second part a secret, but a desktop app cannot keep one; the
/// protection is PKCE and the loopback redirect.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Client {
    pub id: String,
    pub secret: String,
}

impl Client {
    pub fn is_set(&self) -> bool {
        !self.id.trim().is_empty()
    }
}

/// Where the requests go (test servers replace Google's).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoints {
    pub auth: String,
    pub token: String,
    pub revoke: String,
    pub userinfo: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            auth: "https://accounts.google.com/o/oauth2/v2/auth".into(),
            token: "https://oauth2.googleapis.com/token".into(),
            revoke: "https://oauth2.googleapis.com/revoke".into(),
            userinfo: "https://openidconnect.googleapis.com/v1/userinfo".into(),
        }
    }
}

/// Proof Key for Code Exchange: the verifier stays here, its hash goes
/// in the browser URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pkce {
    pub verifier: String,
    pub challenge: String,
}

impl Pkce {
    pub fn new() -> Self {
        Self::from_verifier(base64url(&random::<32>()))
    }

    pub fn from_verifier(verifier: String) -> Self {
        let challenge = base64url(&Sha256::digest(verifier.as_bytes()));
        Self {
            verifier,
            challenge,
        }
    }
}

impl Default for Pkce {
    fn default() -> Self {
        Self::new()
    }
}

/// The address of the browser page that asks the user to allow Spider.
pub fn auth_url(
    ep: &Endpoints,
    client: &Client,
    redirect: &str,
    pkce: &Pkce,
    state: &str,
) -> String {
    let params = [
        ("client_id", client.id.as_str()),
        ("redirect_uri", redirect),
        ("response_type", "code"),
        ("scope", SCOPES),
        ("code_challenge", pkce.challenge.as_str()),
        ("code_challenge_method", "S256"),
        ("state", state),
        // A refresh token, and asked again so Google sends one each time.
        ("access_type", "offline"),
        ("prompt", "consent"),
    ];
    let query: Vec<String> = params
        .iter()
        .map(|(k, v)| format!("{k}={}", encode(v)))
        .collect();
    format!("{}?{}", ep.auth, query.join("&"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tokens {
    pub access: String,
    /// Sent on the first sign-in; refreshing keeps the old one.
    pub refresh: Option<String>,
    pub expires_in: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UserInfo {
    pub email: String,
    pub name: String,
    /// Picture URL.
    pub picture: String,
}

/// A sign-in waiting for the browser: open [`Login::url`], then call
/// [`Login::finish`] on a background thread.
pub struct Login {
    listener: TcpListener,
    pub url: String,
    redirect: String,
    state: String,
    pkce: Pkce,
    client: Client,
    endpoints: Endpoints,
}

impl Login {
    /// Opens a loopback port for the redirect.
    pub fn start(endpoints: Endpoints, client: Client) -> Result<Self, String> {
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let redirect = format!("http://127.0.0.1:{port}");
        let pkce = Pkce::new();
        let state = base64url(&random::<16>());
        let url = auth_url(&endpoints, &client, &redirect, &pkce, &state);
        Ok(Self {
            listener,
            url,
            redirect,
            state,
            pkce,
            client,
            endpoints,
        })
    }

    /// Waits for the browser to come back (until `cancel` or `timeout`),
    /// trades the code for tokens and reads the profile.
    pub fn finish(
        self,
        cancel: &AtomicBool,
        timeout: Duration,
    ) -> Result<(Tokens, UserInfo), String> {
        let code = wait_for_code(&self.listener, &self.state, cancel, timeout)?;
        let tokens = exchange(
            &self.endpoints,
            &self.client,
            &code,
            &self.pkce.verifier,
            &self.redirect,
        )?;
        let user = user_info(&self.endpoints, &tokens.access)?;
        Ok((tokens, user))
    }
}

/// Serves the redirect: checks `state` and returns the code.
pub fn wait_for_code(
    listener: &TcpListener,
    state: &str,
    cancel: &AtomicBool,
    timeout: Duration,
) -> Result<String, String> {
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let started = Instant::now();
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("sign-in cancelled".into());
        }
        if started.elapsed() > timeout {
            return Err("sign-in timed out: the browser did not come back".into());
        }
        match listener.accept() {
            Ok((stream, _)) => {
                if let Some(result) = answer(stream, state) {
                    return result;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => return Err(e.to_string()),
        }
    }
}

/// Reads one request; `None` for requests that are not the redirect
/// (e.g. the browser asking for `/favicon.ico`).
fn answer(mut stream: TcpStream, state: &str) -> Option<Result<String, String>> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut line = String::new();
    BufReader::new(stream.try_clone().ok()?)
        .read_line(&mut line)
        .ok()?;
    let target = line.split_whitespace().nth(1).unwrap_or("/");
    let query = target.split_once('?').map(|(_, q)| q);
    let Some(query) = query else {
        reply(&mut stream, 404, "Not found");
        return None;
    };
    let params: Vec<(String, String)> = query
        .split('&')
        .filter_map(|p| p.split_once('='))
        .map(|(k, v)| (decode(k), decode(v)))
        .collect();
    let get = |name: &str| {
        params
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.clone())
    };
    let result = if get("state").as_deref() != Some(state) {
        Err("sign-in refused: the answer did not match this request".to_owned())
    } else if let Some(e) = get("error") {
        Err(if e == "access_denied" {
            "sign-in cancelled in the browser".to_owned()
        } else {
            format!("sign-in failed: {e}")
        })
    } else {
        get("code").ok_or_else(|| "sign-in failed: no code in the answer".to_owned())
    };
    let page = match &result {
        Ok(_) => "Spider is signed in. You can close this tab.",
        Err(_) => "Spider could not sign in. Go back to Spider to see why.",
    };
    reply(&mut stream, 200, page);
    Some(result)
}

fn reply(stream: &mut TcpStream, status: u16, text: &str) {
    let body = format!(
        "<!doctype html><meta charset=utf-8><title>Spider</title>\
         <body style=\"font-family:sans-serif;margin:3em\"><p>{text}</p>"
    );
    let _ = write!(
        stream,
        "HTTP/1.1 {status} X\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}

fn tokens(reply: http::Reply) -> Result<Tokens, String> {
    tokens_from(&reply.checked()?.json()?)
}

fn tokens_from(body: &Value) -> Result<Tokens, String> {
    let access = body
        .get("access_token")
        .and_then(Value::as_str)
        .ok_or("Google sent no access token")?
        .to_owned();
    Ok(Tokens {
        access,
        refresh: body
            .get("refresh_token")
            .and_then(Value::as_str)
            .map(str::to_owned),
        expires_in: body.get("expires_in").and_then(Value::as_u64).unwrap_or(0),
    })
}

pub fn exchange(
    ep: &Endpoints,
    client: &Client,
    code: &str,
    verifier: &str,
    redirect: &str,
) -> Result<Tokens, String> {
    let body = http::form(
        &ep.token,
        &[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("code_verifier", verifier),
            ("redirect_uri", redirect),
            ("client_id", &client.id),
            ("client_secret", &client.secret),
        ],
    )?
    .checked()?
    .json()?;
    let t = tokens_from(&body)?;
    // Google says which scopes were granted; without Drive, sync cannot work.
    let granted = body.get("scope").and_then(Value::as_str);
    if granted.is_some_and(|g| !g.split(' ').any(|s| s == DRIVE_SCOPE)) {
        let _ = revoke(ep, &t.access);
        return Err(NO_DRIVE.to_owned());
    }
    Ok(t)
}

/// A fresh access token from the refresh token.
pub fn refresh(ep: &Endpoints, client: &Client, refresh_token: &str) -> Result<Tokens, String> {
    tokens(http::form(
        &ep.token,
        &[
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token),
            ("client_id", &client.id),
            ("client_secret", &client.secret),
        ],
    )?)
}

/// Ends Spider's access to the account (the refresh token and its access tokens).
pub fn revoke(ep: &Endpoints, token: &str) -> Result<(), String> {
    http::form(&ep.revoke, &[("token", token)])?
        .checked()
        .map(drop)
}

pub fn user_info(ep: &Endpoints, access: &str) -> Result<UserInfo, String> {
    let body = http::get(&ep.userinfo, access)?.checked()?.json()?;
    let text = |k: &str| {
        body.get(k)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    Ok(UserInfo {
        email: text("email"),
        name: text("name"),
        picture: text("picture"),
    })
}
