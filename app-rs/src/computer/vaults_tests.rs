use super::*;
use crate::computer::server_for_test;

/// What stands in for a password manager's own program.
pub(in crate::computer) static FAKE: Mutex<Option<PathBuf>> = Mutex::new(None);

#[cfg(unix)]
fn pretend(script: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let dir = paths::test_dir("vaults");
    fs::create_dir_all(&dir).unwrap();
    let at = dir.join("tool");
    fs::write(&at, format!("#!/bin/sh\necho \"$@\" >> '{}'\n{script}", dir.join("said").display())).unwrap();
    fs::set_permissions(&at, fs::Permissions::from_mode(0o700)).unwrap();
    *lock(&FAKE) = Some(at);
    dir
}

/// Both in one: what is linked is one state.
#[cfg(unix)]
#[test]
fn a_password_manager_gives_names_first_and_a_password_only_when_it_is_typed() {
    server_for_test(true);
    let dir = pretend(r#"
case "$1 $2" in
"item list") [ "$OP_SERVICE_ACCOUNT_TOKEN" = ops_good ] || { echo "[ERROR] 2026 Signin credentials are not compatible" >&2; exit 1; }
  echo '[{"id":"i1","title":"Notes","vault":{"id":"v1"},"category":"LOGIN","additional_information":"me@notes.test","urls":[{"primary":true,"href":"https://app.notes.test/login"},{"href":"notes.test"}]},{"id":"i2","title":"No site","vault":{"id":"v1"}}]';;
"item get") echo '{"fields":[{"id":"username","purpose":"USERNAME","value":"me@notes.test"},{"id":"password","purpose":"PASSWORD","value":"op-secret-1"},{"id":"TOTP_1","type":"OTP","value":"otpauth://totp/x?secret=GEZDGNBVGY3TQOJQ"}]}';;
"status ") echo '{"serverUrl":null,"status":"unauthenticated"}';;
"config server") echo ok;;
"login --apikey") [ "$BW_CLIENTSECRET" = good ] || { echo "client_id or client_secret is incorrect. Try again." >&2; exit 1; };;
"unlock --passwordenv") [ "$FRIDAE_BW" = "my master" ] || { echo "Invalid master password." >&2; exit 1; }; echo session-key;;
"sync ") ;;
"list items") [ "$BW_SESSION" = session-key ] || exit 1
  echo '[{"id":"b1","type":1,"name":"Bank","login":{"username":"me","password":"never-kept","uris":[{"match":null,"uri":"https://bank.test"},{"match":5,"uri":"https://never.test"}]}},{"id":"b2","type":2,"name":"A note"}]';;
"get item") echo '{"login":{"password":"bw-secret-2","totp":null}}';;
*) exit 3;;
esac
"#);
    let link = |v: Value| api_post(&v);
    assert!(link(json!({"action": "link", "kind": "onepassword", "token": "eyJ-not-one"})).text("error").contains("ops_"));
    let no = link(json!({"action": "link", "kind": "onepassword", "token": "ops_bad"}));
    assert!(no.text("error").contains("didn't accept that token") && keys().onepassword.is_empty(), "{no}");
    let got = link(json!({"action": "link", "kind": "onepassword", "token": "ops_good"}));
    assert_eq!((got["onepassword"]["linked"].clone(), got["onepassword"]["logins"].clone()), (json!(true), json!(1)), "{got}");

    let bw = |secret: &str, password: &str| link(json!({"action": "link", "kind": "bitwarden", "client_id": "user.1", "client_secret": secret, "password": password}));
    assert!(bw("bad", "my master").text("error").contains("API key"));
    assert!(bw("good", "wrong").text("error").contains("master password") && keys().bitwarden.is_none());
    let got = bw("good", "my master");
    assert_eq!(got["bitwarden"]["logins"], 1, "{got}");
    for secret in ["ops_good", "my master", "session-key", "never-kept", "\"good\""] { assert!(!got.to_string().contains(secret), "{secret}"); }

    let all = logins();
    let (notes, bank) = (all.iter().find(|l| l.title == "Notes").unwrap(), all.iter().find(|l| l.title == "Bank").unwrap());
    assert_eq!((notes.pages.len(), notes.username.as_str(), bank.pages.clone()), (2, "me@notes.test", vec!["https://bank.test".to_string()]));
    assert!(!format!("{all:?}").contains("never-kept"));
    assert_eq!(notes.page_for("https://app.notes.test/x").unwrap(), "https://app.notes.test/login");
    let (password, totp) = notes.secrets().unwrap();
    assert!(password == "op-secret-1" && super::super::totp::code(&totp, 0).is_some());
    assert_eq!(bank.secrets().unwrap(), ("bw-secret-2".into(), String::new()));
    // nothing secret stood where another program on the server could read it
    let said = fs::read_to_string(dir.join("said")).unwrap();
    for secret in ["ops_good", "my master", "session-key", "secret-1"] { assert!(!said.contains(secret), "{secret}"); }
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(file().metadata().unwrap().permissions().mode() & 0o077, 0);

    for kind in ["onepassword", "bitwarden"] { assert_eq!(link(json!({"action": "unlink", "kind": kind}))[kind]["linked"], false); }
    assert!(logins().is_empty() && !fs::read_to_string(file()).unwrap().contains("ops_good"));
    *lock(&FAKE) = None;
    let _ = fs::remove_file(file());
    server_for_test(false);
}

#[test]
fn each_program_comes_from_its_maker_and_is_known_by_its_hash() {
    for kind in [OnePassword, Bitwarden] {
        if let Some((_, from, sha, _)) = source(kind) {
            assert!(from.starts_with("https://cache.agilebits.com/") || from.starts_with("https://github.com/bitwarden/clients/releases/"));
            assert!(sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit()));
        }
    }
}
