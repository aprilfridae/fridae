//! The way an answer comes back by itself, so that connecting a Grok Bot takes no web address of the user's, no account and
//! no connector. While work is out with it, cloudflared (Cloudflare's own program, fetched once) keeps a random
//! `https://….trycloudflare.com` address open that leads to the bots' door here, and each message carries an address of its
//! own to answer to, which works once (`door::back`). Nothing is open when nothing is out.

use crate::prelude::*;
use sha2::Digest;
use std::io::BufRead;
use super::door;

struct Road { child: Child, url: String, used: Instant }
static ROAD: Mutex<Option<Road>> = Mutex::new(None);
/// How long it stays open once nothing is out any more: the next question often comes soon.
const REST: Duration = secs(10 * 60);
const OPENS: Duration = secs(40);

/// The address, opened when it is not. The first time takes some seconds.
pub(super) fn address() -> Result<String> {
    if cfg!(test) { return Ok("https://way-back.trycloudflare.com".into()); }
    let mut road = lock(&ROAD);
    if let Some(r) = road.as_mut() {
        if matches!(r.child.try_wait(), Ok(None)) { r.used = Instant::now(); return Ok(r.url.clone()); }
        *road = None;
    }
    door::start();
    let home = paths::private_dir().join("bots-road");
    let _ = fs::create_dir_all(&home);
    let mut cmd = Command::new(program()?);
    // (a home of its own: with settings of the user's own tunnels in reach it opens none of this kind)
    cmd.args(["tunnel", "--no-autoupdate", "--url", &format!("http://127.0.0.1:{}", door::port())]).current_dir(&home).env("HOME", &home).env("USERPROFILE", &home).env_remove("TUNNEL_TOKEN");
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    paths::quiet(&mut cmd);
    let mut child = cmd.start().map_err(|e| format!("The way back for the Bot's answer could not be opened: {e}"))?;
    crate::procs::record("cloudflared", child.id());
    let (tx, rx) = mpsc::channel();
    let err = child.stderr.take();
    // (it is read to its end, or the program would stop on a full pipe)
    thread::spawn(move || for line in err.into_iter().flat_map(|e| io::BufReader::new(e).lines()).map_while(|l| l.ok()) { let _ = tx.send(line); });
    let (end, mut url) = (Instant::now() + OPENS, None);
    while let Some(left) = end.checked_duration_since(Instant::now()).filter(|_| !agents::shutting()) {
        let line = match rx.recv_timeout(left.min(millis(500))) { Ok(l) => l, Err(mpsc::RecvTimeoutError::Timeout) => continue, Err(_) => break };
        if url.is_none() { url = address_in(&line); }
        if url.is_some() && line.contains("Registered tunnel connection") { break; }
    }
    let Some(url) = url else {
        let _ = child.kill(); let _ = child.wait();
        bail!("The way back for the Bot's answer could not be opened. Check this computer's internet connection and try again.");
    };
    wait_until_known(&url);
    if agents::shutting() { let _ = child.kill(); let _ = child.wait(); bail!("Fridae is closing."); }
    *road = Some(Road { child, url: url.clone(), used: Instant::now() });
    Ok(url)
}

/// Opened before it is needed: the user is writing to a Bot.
pub fn ahead() { if super::needs_road() { thread::spawn(|| { let _ = address(); }); } }

/// Closed once nothing is out. (`out`: whether something is.)
pub(super) fn look(out: bool) {
    let mut road = lock(&ROAD);
    let Some(r) = road.as_mut() else { return };
    if out { r.used = Instant::now(); } else if r.used.elapsed() > REST { close_it(road.take()); }
}
/// (Never waited for: while it is being opened, `address` itself sees that the app closes.)
pub fn close() { if let Ok(mut r) = ROAD.try_lock() { close_it(r.take()); } }
fn close_it(r: Option<Road>) { if let Some(mut r) = r { let _ = r.child.kill(); let _ = r.child.wait(); crate::procs::forget(r.child.id()); } }

/// A new name takes a moment to be known, and who asks for it too early is told for a minute that there is none: so it is
/// given out once a public name server has it. (Asked over HTTPS, or this computer's own would remember the "no".)
fn wait_until_known(url: &str) {
    let host = url.trim_start_matches("https://");
    let web = crate::remote_common::http_client(5).build().new_agent();
    for _ in 0..10 {
        for _ in 0..8 { if agents::shutting() { return; } sleep(millis(250)); }
        let said = web.get(format!("https://cloudflare-dns.com/dns-query?name={host}&type=A")).header("Accept", "application/dns-json").call().ok().and_then(|r| serde_json::from_reader::<_, Value>(r.into_body().into_reader()).ok());
        if said.is_some_and(|v| v.items("Answer").next().is_some()) { return; }
    }
}

fn address_in(line: &str) -> Option<String> {
    let rest = &line[line.find("https://")?..];
    let url = rest.split(|c: char| c.is_whitespace() || c == '|').next()?.trim_end_matches('/');
    (url.ends_with(".trycloudflare.com") && !url.contains("//api.")).then(|| url.to_string())
}

/// The program: the user's own, or one fetched from Cloudflare's releases and checked against their checksum.
fn program() -> Result<PathBuf> {
    if let Some(p) = paths::which("cloudflared") { return Ok(p); }
    let own = paths::private_dir().join("tools").join(if cfg!(windows) { "cloudflared.exe" } else { "cloudflared" });
    if own.is_file() { return Ok(own); }
    let name = asset().ok_or("Grok Bot cannot answer this computer by itself yet: there is no cloudflared for it.")?;
    let web = crate::remote_common::http_client(300).build().new_agent();
    let got = |url: &str| web.get(url).header("User-Agent", "fridae").call().map_err(|e| format!("cloudflared could not be fetched: {e}"));
    let release: Value = serde_json::from_reader(got("https://api.github.com/repos/cloudflare/cloudflared/releases/latest")?.into_body().into_reader()).str_err()?;
    let file = release.items("assets").find(|a| a["name"] == name).ok_or("cloudflared's newest release has no file for this computer.")?;
    let want = file.text("digest").strip_prefix("sha256:").filter(|d| d.len() == 64).ok_or("cloudflared's release names no checksum, so it was not fetched.")?.to_string();
    let mut bytes = Vec::new();
    got(file.text("browser_download_url"))?.into_body().into_reader().take(120 << 20).read_to_end(&mut bytes).str_err()?;
    if paths::hex(&sha2::Sha256::digest(&bytes)) != want { bail!("cloudflared did not arrive whole. Try again."); }
    if name.ends_with(".tgz") {
        let mut out = Vec::new();
        tar_first(flate2::read::GzDecoder::new(&bytes[..]))?.read_to_end(&mut out).str_err()?;
        bytes = out;
    }
    let _ = fs::create_dir_all(own.parent().unwrap_or(&own));
    let part = own.with_extension("part");
    fs::write(&part, &bytes).str_err()?;
    #[cfg(unix)]
    paths::set_mode(&part, 0o700);
    fs::rename(&part, &own).str_err()?;
    Ok(own)
}
/// The one file in Cloudflare's archive for the Mac: a tar's first header says how long it is.
fn tar_first(mut r: impl Read) -> Result<impl Read> {
    let mut head = [0u8; 512];
    r.read_exact(&mut head).str_err()?;
    let size = str::from_utf8(&head[124..136]).ok().and_then(|s| u64::from_str_radix(s.trim_matches(['\0', ' ']), 8).ok()).filter(|_| head.starts_with(b"cloudflared")).ok_or("cloudflared's archive looks different from what was expected.")?;
    Ok(r.take(size))
}
fn asset() -> Option<&'static str> {
    Some(match (env::consts::OS, env::consts::ARCH) {
        ("linux", "x86_64") => "cloudflared-linux-amd64", ("linux", "aarch64") => "cloudflared-linux-arm64",
        ("macos", "aarch64") => "cloudflared-darwin-arm64.tgz", ("macos", "x86_64") => "cloudflared-darwin-amd64.tgz",
        ("windows", _) => "cloudflared-windows-amd64.exe",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_address_is_read_from_what_it_says() {
        assert_eq!(address_in("2026-12-27T04:00:00Z INF |  https://two-words-here.trycloudflare.com                 |").as_deref(), Some("https://two-words-here.trycloudflare.com"));
        for no in ["INF Requesting new quick Tunnel on trycloudflare.com...", "ERR https://api.trycloudflare.com/tunnel failed", "see https://developers.cloudflare.com/x"] { assert_eq!(address_in(no), None, "{no}"); }
        assert!(asset().is_some());
    }
}
