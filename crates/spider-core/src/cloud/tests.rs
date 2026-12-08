use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use serde_json::json;

use super::crypto::{self, Kdf};
use super::oauth::{self, Client, Endpoints, Pkce};
use super::payload::{self, Document, Secrets, Section};
use crate::forge::mock;

fn cheap_kdf() -> Kdf {
    Kdf::with_cost(1024, 1)
}

#[test]
fn pkce_challenge_is_the_rfc_example() {
    // RFC 7636, appendix B.
    // Split so the secrets scanner does not take it for a key.
    let verifier = ["dBjftJeZ4CVP", "-mB92K27uhbU", "JU1p1r_wW1gF", "WFOEjXk"].concat();
    let challenge = ["E9Melhoa2Ow", "vFrEMTJguCH", "aoeK1t8URWb", "uGJSstw-cM"].concat();
    let p = Pkce::from_verifier(verifier);
    assert_eq!(p.challenge, challenge);
    let a = Pkce::new();
    assert!(a.verifier.len() >= 43);
    assert_ne!(a.verifier, Pkce::new().verifier);
}

#[test]
fn auth_url_asks_for_drive_app_folder_with_pkce() {
    let client = Client {
        id: "id.apps".into(),
        secret: "s".into(),
    };
    let p = Pkce::from_verifier("v".into());
    let url = oauth::auth_url(
        &Endpoints::default(),
        &client,
        "http://127.0.0.1:5000",
        &p,
        "st",
    );
    assert!(url.starts_with("https://accounts.google.com/o/oauth2/v2/auth?"));
    assert!(url.contains("client_id=id.apps"));
    assert!(url.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A5000"));
    assert!(url.contains("code_challenge_method=S256"));
    assert!(url.contains(&format!("code_challenge={}", p.challenge)));
    assert!(url.contains("state=st"));
    assert!(url.contains("drive.appdata"));
    assert!(url.contains("access_type=offline"));
    assert!(!url.contains("client_secret"));
}

fn browser(port: u16, target: &str) -> String {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(s, "GET {target} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
    let mut out = String::new();
    let _ = s.read_to_string(&mut out);
    out
}

fn redirect(target: &'static str, state: &str) -> Result<String, String> {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let t = std::thread::spawn(move || {
        browser(port, "/favicon.ico");
        browser(port, target)
    });
    let r = oauth::wait_for_code(
        &listener,
        state,
        &AtomicBool::new(false),
        Duration::from_secs(10),
    );
    let page = t.join().unwrap();
    assert!(page.contains("Spider"), "{page}");
    r
}

#[test]
fn redirect_gives_the_code_only_for_our_state() {
    assert_eq!(
        redirect("/?state=abc&code=4%2F0Ab&scope=x", "abc").unwrap(),
        "4/0Ab"
    );
    assert!(
        redirect("/?state=other&code=1", "abc")
            .unwrap_err()
            .contains("did not match")
    );
    assert!(
        redirect("/?state=abc&error=access_denied", "abc")
            .unwrap_err()
            .contains("cancelled")
    );
}

#[test]
fn waiting_stops_when_cancelled() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let r = oauth::wait_for_code(
        &listener,
        "s",
        &AtomicBool::new(true),
        Duration::from_secs(10),
    );
    assert!(r.unwrap_err().contains("cancelled"));
}

#[test]
fn seals_and_opens_with_the_password_key_only() {
    let kdf = cheap_kdf();
    let key = kdf.derive("correct horse").unwrap();
    assert_eq!(key, kdf.derive("correct horse").unwrap());
    let sealed = crypto::seal(&key, b"token-123");
    assert!(!sealed.data.contains("token"));
    assert_eq!(crypto::open(&key, &sealed).unwrap(), b"token-123");
    let wrong = kdf.derive("wrong").unwrap();
    assert!(crypto::open(&wrong, &sealed).is_err());
    // Another salt gives another key.
    assert_ne!(key, cheap_kdf().derive("correct horse").unwrap());

    let mut map = payload::SecretMap::new();
    map.insert("/ai/openai_key".into(), "sk-1".into());
    let s = Secrets::seal(&map, &key, &kdf, 5);
    assert_eq!(s.open(&key).unwrap(), map);
    assert!(s.open(&wrong).is_err());
}

#[test]
fn secrets_leave_the_data_and_come_back() {
    let mut v = json!({
        "accounts": [
            {"host": "github.com", "token": "ghp_x", "user": "me"},
            {"host": "gitlab.com", "token": ""}
        ],
        "ai": {"openai_key": "sk-1", "anthropic_api_key": "sk-ant", "openai_url": "u"},
        "profiles": [{"ssh_key": "/home/me/.ssh/id", "signing_key": "ABC"}],
        "custom": {"password_hint": 3}
    });
    let original = v.clone();
    let mut map = payload::SecretMap::new();
    payload::split_secrets(&mut v, "/s", &mut map);
    assert_eq!(map.len(), 3, "{map:?}");
    assert_eq!(map["/s/accounts/0/token"], "ghp_x");
    assert_eq!(map["/s/ai/openai_key"], "sk-1");
    assert_eq!(v["accounts"][0]["token"], "");
    assert_eq!(v["profiles"][0]["ssh_key"], "/home/me/.ssh/id");
    assert!(!v.to_string().contains("sk-"));
    payload::fill_secrets(&mut v, "/s", &map);
    assert_eq!(v, original);
    assert_eq!(
        payload::secret_sections(&map)
            .into_iter()
            .collect::<Vec<_>>(),
        ["s"]
    );
}

fn section(updated: u64, data: serde_json::Value) -> Section {
    Section { updated, data }
}

#[test]
fn merge_keeps_the_newer_copy_of_each_section() {
    let mut local = BTreeMap::new();
    local.insert("a".to_owned(), section(100, json!(1)));
    local.insert("b".to_owned(), section(300, json!("mine")));
    local.insert("c".to_owned(), section(50, json!("same")));
    let mut remote = Document {
        version: 7,
        ..Default::default()
    };
    remote.sections.insert("a".into(), section(200, json!(2)));
    remote
        .sections
        .insert("b".into(), section(250, json!("theirs")));
    remote
        .sections
        .insert("c".into(), section(50, json!("same")));
    remote
        .sections
        .insert("off-here".into(), section(10, json!("kept")));

    let m = payload::merge(&local, None, Some(&remote), "laptop", 999);
    assert_eq!(m.take.keys().collect::<Vec<_>>(), ["a"]);
    assert_eq!(m.take["a"].data, json!(2));
    assert!(m.upload);
    assert_eq!(m.doc.sections["b"].data, json!("mine"));
    assert_eq!(m.doc.sections["a"].data, json!(2));
    assert_eq!(m.doc.sections["off-here"].data, json!("kept"));
    assert_eq!((m.doc.version, m.doc.device.as_str()), (8, "laptop"));

    // Nothing newer here: nothing to upload.
    let mut older = local.clone();
    older.insert("b".into(), section(250, json!("theirs")));
    older.remove("a");
    let m = payload::merge(&older, None, Some(&remote), "laptop", 999);
    assert!(!m.upload);
    assert_eq!(m.doc.version, 7);

    // A new computer (times 0) takes the synced copy even when it is as old.
    let mut fresh = BTreeMap::new();
    fresh.insert("c".to_owned(), section(0, json!("defaults")));
    let mut synced = Document::default();
    synced
        .sections
        .insert("c".into(), section(0, json!("set up")));
    let m = payload::merge(&fresh, None, Some(&synced), "new", 999);
    assert_eq!(m.take["c"].data, json!("set up"));
    assert!(!m.upload);

    // No synced file yet: everything goes up.
    let m = payload::merge(&local, None, None, "laptop", 999);
    assert!(m.upload && m.take.is_empty());
    assert_eq!(m.doc.version, 1);
}

#[test]
fn merge_of_secrets_follows_their_time() {
    let kdf = cheap_kdf();
    let key = kdf.derive("p").unwrap();
    let map = payload::SecretMap::new();
    let old = Secrets::seal(&map, &key, &kdf, 1);
    let new = Secrets::seal(&map, &key, &kdf, 2);
    let remote = Document {
        secrets: Some(new.clone()),
        ..Default::default()
    };
    let m = payload::merge(&BTreeMap::new(), Some(&old), Some(&remote), "d", 3);
    assert_eq!(m.take_secrets, Some(new.clone()));
    let m = payload::merge(&BTreeMap::new(), None, Some(&remote), "d", 3);
    assert_eq!(m.take_secrets, Some(new.clone()));
    let remote_old = Document {
        secrets: Some(old),
        ..Default::default()
    };
    let m = payload::merge(&BTreeMap::new(), Some(&new), Some(&remote_old), "d", 3);
    assert!(m.upload && m.take_secrets.is_none());
    assert_eq!(m.doc.secrets, Some(new));
}

#[test]
fn newer_formats_are_not_touched() {
    let text = json!({"format": payload::FORMAT + 1, "version": 3}).to_string();
    assert!(Document::parse(&text).unwrap_err().contains("newer Spider"));
    assert!(Document::parse("{nope").is_err());
}

fn service(server: &mock::Mock) -> super::Service {
    super::Service {
        endpoints: Endpoints {
            auth: format!("{}/auth", server.base),
            token: format!("{}/token", server.base),
            revoke: format!("{}/revoke", server.base),
            userinfo: format!("{}/userinfo", server.base),
        },
        client: Client {
            id: "cid".into(),
            secret: "csecret".into(),
        },
        drive: Some((
            format!("{}/drive/v3", server.base),
            format!("{}/upload/drive/v3", server.base),
        )),
    }
}

fn request(server: &mock::Mock, file_id: &str, local: BTreeMap<String, Section>) -> super::Request {
    super::Request {
        service: service(server),
        refresh_token: "rt-1".into(),
        device: "desk".into(),
        file_id: file_id.into(),
        local,
        local_secrets: None,
        now: 1000,
    }
}

const TOKEN: &str = r#"{"access_token":"at-1","expires_in":3599}"#;

#[test]
fn first_sync_creates_the_file_in_the_app_folder() {
    let server = mock::serve(|method, path| match (method, path) {
        ("POST", "/token") => (200, vec![], TOKEN.into()),
        ("GET", p) if p.starts_with("/drive/v3/files?") => (200, vec![], r#"{"files":[]}"#.into()),
        ("POST", p) if p.starts_with("/upload/drive/v3/files?uploadType=multipart") => {
            (200, vec![], r#"{"id":"file-9"}"#.into())
        }
        _ => (500, vec![], "{}".into()),
    });
    let mut local = BTreeMap::new();
    local.insert("shortcuts".to_owned(), section(10, json!({"x": 1})));
    let out = super::sync(request(&server, "", local)).unwrap();
    assert!(out.uploaded);
    assert_eq!(out.file_id, "file-9");

    let all = server.all();
    let token = &all[0];
    assert!(token.body.contains("grant_type=refresh_token"));
    assert!(token.body.contains("refresh_token=rt-1"));
    assert!(token.body.contains("client_id=cid"));
    let find = &all[1];
    assert_eq!(find.header("authorization"), Some("Bearer at-1"));
    assert!(find.path.contains("spaces=appDataFolder"));
    assert!(find.path.contains("spider-settings.json"));
    let create = &all[2];
    assert!(
        create
            .header("content-type")
            .unwrap()
            .starts_with("multipart/related; boundary=")
    );
    assert!(create.body.contains(r#""parents":["appDataFolder"]"#));
    assert!(create.body.contains("\"shortcuts\""));
}

#[test]
fn sync_takes_newer_sections_and_uploads_its_own() {
    let mut remote = Document {
        version: 4,
        ..Default::default()
    };
    remote
        .sections
        .insert("a".into(), section(500, json!("from laptop")));
    let doc = serde_json::to_string(&remote).unwrap();
    let server = mock::serve(move |method, path| match (method, path) {
        ("POST", "/token") => (200, vec![], TOKEN.into()),
        ("GET", "/drive/v3/files/f1?alt=media") => (200, vec![], doc.clone()),
        ("PATCH", p) if p.starts_with("/upload/drive/v3/files/f1?uploadType=media") => {
            (200, vec![], r#"{"id":"f1"}"#.into())
        }
        _ => (500, vec![], "{}".into()),
    });
    let mut local = BTreeMap::new();
    local.insert("a".to_owned(), section(100, json!("old here")));
    local.insert("b".to_owned(), section(600, json!("new here")));
    let out = super::sync(request(&server, "f1", local)).unwrap();
    assert_eq!(out.merged.take["a"].data, json!("from laptop"));
    assert!(out.uploaded);
    let patch = server.last();
    assert_eq!(patch.method, "PATCH");
    let sent = Document::parse(&patch.body).unwrap();
    assert_eq!(sent.version, 5);
    assert_eq!(sent.sections["b"].data, json!("new here"));
    assert_eq!(sent.sections["a"].data, json!("from laptop"));
}

#[test]
fn an_expired_sign_in_is_reported() {
    let server = mock::serve(|_, _| {
        (
            400,
            vec![],
            r#"{"error":"invalid_grant","error_description":"Token has been expired or revoked."}"#
                .into(),
        )
    });
    let err = super::sync(request(&server, "", BTreeMap::new())).unwrap_err();
    assert!(err.contains("sign in again"), "{err}");
    assert!(err.contains("expired or revoked"), "{err}");
}

#[test]
fn exchange_and_profile() {
    let server = mock::serve(|method, path| match (method, path) {
        ("POST", "/token") => (
            200,
            vec![],
            r#"{"access_token":"at","refresh_token":"rt","expires_in":3599}"#.into(),
        ),
        ("GET", "/userinfo") => (
            200,
            vec![],
            r#"{"email":"ana@example.com","name":"Ana","picture":"https://p/a.png"}"#.into(),
        ),
        ("POST", "/revoke") => (200, vec![], "{}".into()),
        _ => (500, vec![], "{}".into()),
    });
    let svc = service(&server);
    let t = oauth::exchange(
        &svc.endpoints,
        &svc.client,
        "code-1",
        "ver",
        "http://127.0.0.1:1",
    )
    .unwrap();
    assert_eq!(t.refresh.as_deref(), Some("rt"));
    let sent = server.last().body;
    assert!(sent.contains("grant_type=authorization_code"));
    assert!(sent.contains("code_verifier=ver"));
    assert!(sent.contains("code=code-1"));
    let u = oauth::user_info(&svc.endpoints, "at").unwrap();
    assert_eq!(
        (u.email.as_str(), u.name.as_str()),
        ("ana@example.com", "Ana")
    );
    oauth::revoke(&svc.endpoints, "rt").unwrap();
    assert!(server.last().body.contains("token=rt"));
}

#[test]
fn fingerprint_ignores_key_order() {
    let a: serde_json::Value = serde_json::from_str(r#"{"b":1,"a":{"y":[1,2],"x":null}}"#).unwrap();
    let b: serde_json::Value = serde_json::from_str(r#"{"a":{"x":null,"y":[1,2]},"b":1}"#).unwrap();
    assert_eq!(super::fingerprint(&a), super::fingerprint(&b));
    assert_ne!(super::fingerprint(&a), super::fingerprint(&json!({"b": 2})));
}

#[test]
fn remotes_are_recognised_in_any_form() {
    for url in [
        "https://github.com/Ana/Spider.git",
        "git@github.com:Ana/Spider.git",
        "ssh://git@github.com:22/Ana/Spider",
        "https://user@GitHub.com/Ana/Spider/",
    ] {
        assert_eq!(
            super::normalize_remote(url),
            "github.com/Ana/Spider",
            "{url}"
        );
    }
}

#[test]
fn sign_in_without_drive_access_is_refused_and_revoked() {
    let server = mock::serve(|method, path| match (method, path) {
        ("POST", "/token") => (
            200,
            vec![],
            r#"{"access_token":"at","refresh_token":"rt","expires_in":3599,
                "scope":"openid https://www.googleapis.com/auth/userinfo.email"}"#
                .into(),
        ),
        ("POST", "/revoke") => (200, vec![], "{}".into()),
        _ => (500, vec![], "{}".into()),
    });
    let svc = service(&server);
    let err =
        oauth::exchange(&svc.endpoints, &svc.client, "c", "v", "http://127.0.0.1:1").unwrap_err();
    assert_eq!(err, oauth::NO_DRIVE);
    assert!(
        server.last().body.contains("token=at"),
        "the token is revoked"
    );
}
