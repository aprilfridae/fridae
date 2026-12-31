//! The code a site sends by mail while a Bot signs in: read from the user's mailbox and typed into that site's page. The Bot is
//! told that a code went in, never what the mail or the code says.
//!
//! A code only goes to the site that sent it. The mail has to come from the site's own address, or name the site in full:
//! otherwise a page a Bot was lured to could ask for the code of another one.
use crate::prelude::*;
use regex::Regex;
use serde::{Deserialize, Serialize};

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Mailbox { pub address: String, pub password: String, /** `host` or `host:port`; "" for the usual one of the address */ pub host: String }

const BAD_LOGIN: &str = "The mailbox didn't accept that address and password. Gmail, iCloud, Yahoo and Fastmail want an app password, made in the account's security settings.";
/// How much of one mail is read: a code stands at its top.
const MAIL_MOST: usize = 200_000;

impl Mailbox {
    fn place(&self) -> (String, u16) {
        if !self.host.is_empty() {
            let (host, port) = self.host.rsplit_once(':').map_or((self.host.as_str(), None), |(h, p)| (h, p.parse().ok()));
            return (host.to_string(), port.unwrap_or(993));
        }
        let domain = self.address.rsplit('@').next().unwrap_or("").to_ascii_lowercase();
        let host = match domain.as_str() {
            "gmail.com" | "googlemail.com" => "imap.gmail.com".into(),
            "icloud.com" | "me.com" | "mac.com" => "imap.mail.me.com".into(),
            "outlook.com" | "hotmail.com" | "live.com" => "outlook.office365.com".into(),
            d if d.starts_with("yahoo.") => "imap.mail.yahoo.com".into(),
            "fastmail.com" | "fastmail.fm" => "imap.fastmail.com".into(),
            "gmx.de" | "gmx.net" => "imap.gmx.net".into(),
            d => format!("imap.{d}"),
        };
        (host, 993)
    }
    pub(super) fn check(&self) -> Result { Imap::open(self).map(|_| ()) }
}

trait Line: Read + Write + Send {}
impl<T: Read + Write + Send> Line for T {}

/// The little of IMAP that reading an inbox takes. It never changes anything there: the box is opened to look at.
struct Imap { line: io::BufReader<Box<dyn Line>>, n: u32 }
impl Imap {
    fn open(m: &Mailbox) -> Result<Imap> {
        const AWAY: &str = "The mailbox can't be reached. Check its server name.";
        let (host, port) = m.place();
        let to = std::net::ToSocketAddrs::to_socket_addrs(&(host.as_str(), port)).ok().and_then(|mut a| a.next()).ok_or(AWAY)?;
        let tcp = std::net::TcpStream::connect_timeout(&to, secs(12)).map_err(|_| AWAY)?;
        let _ = (tcp.set_read_timeout(Some(secs(20))), tcp.set_write_timeout(Some(secs(20))));
        // (a bridge on the user's own network, on a port of its own, speaks without TLS)
        let own = matches!(to.ip(), std::net::IpAddr::V4(ip) if ip.is_loopback() || ip.is_private());
        let line: Box<dyn Line> = if own && port != 993 { Box::new(tcp) } else {
            Box::new(native_tls::TlsConnector::new().map_err(|_| AWAY)?.connect(&host, tcp).map_err(|_| "The mailbox's server has no valid certificate, so nothing was sent to it.")?)
        };
        let mut me = Imap { line: io::BufReader::new(line), n: 0 };
        me.row()?;
        let quoted = |s: &str| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""));
        if [&m.address, &m.password].iter().any(|s| s.chars().any(char::is_control)) { bail!("{BAD_LOGIN}"); }
        // (Google shows an app password in groups of four)
        let password = if host == "imap.gmail.com" { m.password.split_whitespace().collect::<String>() } else { m.password.clone() };
        me.say(&format!("LOGIN {} {}", quoted(&m.address), quoted(&password))).map_err(|_| BAD_LOGIN)?;
        me.say("EXAMINE INBOX")?;
        Ok(me)
    }
    fn row(&mut self) -> Result<Vec<u8>> {
        let mut row = Vec::new();
        let n = io::BufRead::read_until(&mut (&mut self.line).take(64 * 1024), b'\n', &mut row).map_err(|_| "The mailbox stopped answering.")?;
        if n == 0 { bail!("The mailbox hung up."); }
        Ok(row)
    }
    /// One command, and all that comes back for it.
    fn say(&mut self, what: &str) -> Result<Vec<u8>> {
        self.n += 1;
        let tag = format!("f{}", self.n);
        let to = self.line.get_mut();
        write!(to, "{tag} {what}\r\n").and_then(|()| to.flush()).map_err(|_| "The mailbox hung up.")?;
        let mut all = Vec::new();
        loop {
            let row = self.row()?;
            if row.starts_with(format!("{tag} ").as_bytes()) { return if row[tag.len() + 1..].to_ascii_uppercase().starts_with(b"OK") { Ok(all) } else { Err("The mailbox said no.".into()) }; }
            // (a row that ends in {n} goes on with n bytes as they are)
            let more = String::from_utf8_lossy(&row).trim_end().strip_suffix('}').and_then(|r| r.rsplit_once('{')).and_then(|(_, n)| n.trim_end_matches('+').parse::<usize>().ok());
            all.extend(row);
            if let Some(n) = more {
                if n > MAIL_MOST * 2 || all.len() > MAIL_MOST * 4 { bail!("That mail is too large."); }
                let from = all.len();
                all.resize(from + n, 0);
                self.line.read_exact(&mut all[from..]).map_err(|_| "The mailbox stopped answering.")?;
            }
            if all.len() > MAIL_MOST * 4 { bail!("That mail is too large."); }
        }
    }
    /// The newest mails' numbers, the newest first. (By number and not by day: a day is another one elsewhere.)
    fn newest(&mut self, from: u32) -> Result<Vec<u32>> {
        let said = self.say(&format!("UID SEARCH UID {}:*", from.max(1)))?;
        let mut all: Vec<u32> = String::from_utf8_lossy(&said).lines().filter_map(|l| l.trim().strip_prefix("* SEARCH")).flat_map(|l| l.split_whitespace().filter_map(|n| n.parse().ok()).collect::<Vec<_>>()).filter(|n| *n >= from).collect();
        all.sort_unstable_by(|a, b| b.cmp(a));
        Ok(all)
    }
    /// When a mail came in, and what it says.
    fn mail(&mut self, n: u32) -> Result<(i64, Vec<u8>)> {
        let said = self.say(&format!("UID FETCH {n} (INTERNALDATE BODY.PEEK[]<0.{MAIL_MOST}>)"))?;
        let at = said.windows(2).position(|w| w == b"\r\n").ok_or("The mail couldn't be read.")?;
        let head = String::from_utf8_lossy(&said[..at]).into_owned();
        let len = head.trim_end().strip_suffix('}').and_then(|h| h.rsplit_once('{')).and_then(|(_, n)| n.parse::<usize>().ok()).ok_or("The mail couldn't be read.")?;
        let body = said.get(at + 2..at + 2 + len).ok_or("The mail couldn't be read.")?.to_vec();
        let rest = String::from_utf8_lossy(&said[at + 2 + len..]).into_owned();
        let when = [head, rest].iter().find_map(|s| s.split_once("INTERNALDATE \"").and_then(|(_, d)| moment(d.split('"').next()?))).ok_or("The mail couldn't be read.")?;
        Ok((when, body))
    }
}

/// "31-Dec-2026 00:21:11 +0100", in seconds.
fn moment(s: &str) -> Option<i64> {
    let mut parts = s.split_whitespace();
    let (day, time, zone) = (parts.next()?, parts.next()?, parts.next()?);
    let mut day = day.split('-');
    let (d, month, y): (i64, &str, i64) = (day.next()?.parse().ok()?, day.next()?, day.next()?.parse().ok()?);
    let m = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"].iter().position(|x| month.eq_ignore_ascii_case(x))? as i64 + 1;
    let t: Vec<i64> = time.split(':').map_while(|n| n.parse().ok()).collect();
    let [h, min, sec] = t[..] else { return None };
    let (sign, zone) = (if zone.starts_with('-') { -1 } else { 1 }, zone.trim_start_matches(['+', '-']).parse::<i64>().ok()?);
    // (days since 1970, by the calendar that starts its year in March)
    let (yy, mm) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let days = 365 * yy + yy.div_euclid(4) - yy.div_euclid(100) + yy.div_euclid(400) + (153 * mm + 2) / 5 + d - 1 - 719_468;
    Some(days * 86_400 + h * 3600 + min * 60 + sec - sign * (zone / 100 * 3600 + zone % 100 * 60))
}

// --------------------------------------------------------------------------------------------------- what a mail says

fn rejoin(raw: &[u8]) -> Vec<u8> { raw.iter().copied().filter(|b| !b.is_ascii_whitespace()).collect() }
fn base64_of(raw: &[u8]) -> Vec<u8> { use base64::Engine; let b = rejoin(raw); let whole = b.len() / 4 * 4; base64::engine::general_purpose::STANDARD.decode(&b[..whole]).unwrap_or_default() }
fn quoted_printable(raw: &[u8], space: bool) -> Vec<u8> {
    let (mut out, mut i) = (Vec::with_capacity(raw.len()), 0);
    while i < raw.len() {
        match raw[i] {
            b'=' if raw.get(i + 1) == Some(&b'\n') => i += 2,
            b'=' if raw.get(i + 1..i + 3) == Some(b"\r\n") => i += 3,
            b'=' => match raw.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok()) { Some(b) => { out.push(b); i += 3; } None => { out.push(b'='); i += 1; } },
            b'_' if space => { out.push(b' '); i += 1; }
            b => { out.push(b); i += 1; }
        }
    }
    out
}
/// Words in the letters a mail came in. A code is in digits and plain letters, which all of these share.
fn words(raw: &[u8]) -> String { String::from_utf8(raw.to_vec()).unwrap_or_else(|_| raw.iter().map(|b| *b as char).collect()) }

/// `=?utf-8?B?…?=` in a heading.
fn plain_head(s: &str) -> String {
    static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"=\?[^?\s]+\?([bBqQ])\?([^?]*)\?=(\s+=\?)?").unwrap());
    let mut out = s.to_string();
    while let Some(c) = WORD.captures(&out) {
        let (all, kind, raw) = (c.get(0).unwrap(), &c[1], c[2].as_bytes());
        let is = words(&if kind.eq_ignore_ascii_case("b") { base64_of(raw) } else { quoted_printable(raw, true) }).replace("=?", "= ?");
        let next = if c.get(3).is_some() { "=?" } else { "" };
        out = format!("{}{is}{next}{}", &out[..all.start()], &out[all.end()..]);
    }
    out
}

struct Part { heads: Vec<(String, String)>, body: Vec<u8> }
impl Part {
    fn of(raw: &[u8]) -> Part {
        let (at, skip) = raw.windows(4).position(|w| w == b"\r\n\r\n").map(|p| (p, 4)).or_else(|| raw.windows(2).position(|w| w == b"\n\n").map(|p| (p, 2))).unwrap_or((raw.len(), 0));
        let mut heads: Vec<(String, String)> = Vec::new();
        for l in words(&raw[..at]).lines() {
            if l.starts_with([' ', '\t']) { if let Some(h) = heads.last_mut() { h.1.push(' '); h.1.push_str(l.trim()); } }
            else if let Some((k, v)) = l.split_once(':') { heads.push((k.trim().to_ascii_lowercase(), v.trim().to_string())); }
        }
        Part { heads, body: raw[(at + skip).min(raw.len())..].to_vec() }
    }
    fn head(&self, name: &str) -> &str { self.heads.iter().find(|h| h.0 == name).map_or("", |h| &h.1) }
    /// Its words, plain ones before those of a web page.
    fn text(&self, deep: usize) -> (String, String) {
        let kind = self.head("content-type").to_ascii_lowercase();
        if kind.starts_with("multipart/") && deep < 5 {
            let cased = self.head("content-type");
            let Some(mark) = kind.find("boundary=").map(|i| cased[i + 9..].trim_start_matches('"')).and_then(|m| m.split(['"', ';']).next()).map(|m| format!("--{}", m.trim())) else { return Default::default() };
            let (mut plain, mut page, mut part): (String, String, Option<Vec<u8>>) = Default::default();
            let mut take = |p: Option<Vec<u8>>| if let Some(p) = p { let (a, b) = Part::of(&p).text(deep + 1); plain += &a; page += &b; };
            for l in self.body.split_inclusive(|b| *b == b'\n') {
                if l.starts_with(mark.as_bytes()) { take(part.take()); if l[mark.len()..].starts_with(b"--") { break; } part = Some(Vec::new()); }
                else if let Some(p) = &mut part { p.extend(l); }
            }
            // (cut off in the middle)
            take(part.take());
            return (plain, page);
        }
        if !(kind.is_empty() || kind.starts_with("text/")) || self.head("content-disposition").to_ascii_lowercase().starts_with("attachment") { return Default::default(); }
        let raw = match self.head("content-transfer-encoding").to_ascii_lowercase().as_str() { "base64" => base64_of(&self.body), "quoted-printable" => quoted_printable(&self.body, false), _ => self.body.clone() };
        let text = words(&raw) + "\n";
        if kind.starts_with("text/html") { (String::new(), unpage(&text)) } else { (text, String::new()) }
    }
}

/// A web page's words, a line for each block.
fn unpage(html: &str) -> String {
    static GONE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<(?:style|script|head|title)\b.*?</(?:style|script|head|title)>|<!--.*?-->").unwrap());
    static BLOCK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)</?(?:p|div|td|tr|table|h[1-6]|li|br)\b[^>]*>").unwrap());
    static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<[^>]*>").unwrap());
    let s = GONE.replace_all(html, " ");
    let s = BLOCK.replace_all(&s, "\n");
    TAG.replace_all(&s, "").replace("&nbsp;", " ").replace("&#160;", " ").replace("&amp;", "&").replace("&zwnj;", "").replace(['\u{200c}', '\u{a0}'], " ")
}

/// What a mail is about: from whom, and all its words with the subject first.
struct Mail { from: String, text: String }
fn read_mail(raw: &[u8]) -> Mail {
    let p = Part::of(raw);
    let from = plain_head(p.head("from"));
    let from = from.rsplit_once('<').map_or(from.as_str(), |(_, a)| a.split('>').next().unwrap_or("")).rsplit('@').next().unwrap_or("").trim().to_ascii_lowercase();
    let (plain, page) = p.text(0);
    Mail { from, text: format!("{}\n{}", plain_head(p.head("subject")), if plain.trim().is_empty() { page } else { plain }) }
}

/// The name a site is bought under: `accounts.example.co.uk` is `example.co.uk`'s.
fn bought(host: &str) -> String {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.parse::<std::net::Ipv4Addr>().is_ok() { return host; }
    let parts: Vec<&str> = host.split('.').collect();
    let n = parts.len();
    let two = n > 2 && parts[n - 1].len() == 2 && (parts[n - 2].len() <= 3 || matches!(parts[n - 2], "gouv" | "govt"));
    parts[n.saturating_sub(if two { 3 } else { 2 })..].join(".")
}
/// Sites that send their mail from another name of theirs.
const ALSO: [(&str, &str); 7] = [("live.com", "microsoft.com"), ("microsoftonline.com", "microsoft.com"), ("office.com", "microsoft.com"), ("icloud.com", "apple.com"), ("facebook.com", "facebookmail.com"), ("youtube.com", "google.com"), ("twitter.com", "x.com")];

fn sent_by(m: &Mail, host: &str) -> bool {
    let site = bought(host);
    if site.is_empty() { return false; }
    let from = bought(&m.from);
    if from == site || ALSO.contains(&(site.as_str(), from.as_str())) { return true; }
    // named in full in what it says, as services that send for many sites do
    Regex::new(&format!(r"(?i)(?:^|[^\w-]){}(?:$|[^\w-])", regex::escape(&site))).is_ok_and(|r| r.is_match(&m.text))
}

/// The code in a mail: the one that stands nearest to a word for it, before one that only looks like it.
fn code_in(text: &str) -> Option<String> {
    static CODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Z0-9]{3,5}-[A-Z0-9]{3,5}\b|\b\d{3} \d{3}\b|\b\d{4,8}\b|\b[A-Z0-9]{6,8}\b").unwrap());
    static NAMED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:pass)?codes?\b|\bcódigo\b|\bcodice\b|\bkod\b|\bverif\w+|\bone.?time\b|\bOTP\b|\bPIN\b|bestätigung\w*|код|验证码|驗證碼|認証|コード|인증").unwrap());
    let names: Vec<(usize, usize)> = NAMED.find_iter(text).map(|m| (m.start(), m.end())).collect();
    if names.is_empty() { return None; }
    let mut best: Option<(i64, String)> = None;
    for m in CODE.find_iter(text) {
        let is = m.as_str();
        let (before, after) = (text[..m.start()].chars().next_back(), text[m.end()..].chars().next());
        if before.is_some_and(|c| c.is_alphanumeric() || "#$€£./-_=&%@+".contains(c)) || after.is_some_and(|c| c.is_alphanumeric() || "/-_=&%@".contains(c)) { continue; }
        // (a sum, a time)
        if after == Some('.') && text[m.end() + 1..].starts_with(|c: char| c.is_ascii_digit()) || after == Some(':') && text[m.end() + 1..].starts_with(|c: char| c.is_ascii_digit()) { continue; }
        let digits = is.chars().filter(char::is_ascii_digit).count();
        if digits == 0 { continue; }
        let away = names.iter().map(|(a, b)| if *a >= m.end() { a - m.end() } else { m.start().saturating_sub(*b) }).min().unwrap_or(usize::MAX);
        let row = text[..m.start()].rfind('\n').map_or(0, |i| i + 1)..text[m.end()..].find('\n').map_or(text.len(), |i| m.end() + i);
        let alone = text[row].trim().trim_end_matches('.') == is;
        if away > 160 && !alone { continue; }
        let year = digits == 4 && is.len() == 4 && (is.starts_with("19") || is.starts_with("20"));
        let score = 200 - away.min(160) as i64 + if alone { 120 } else { 0 } + if digits == 6 { 40 } else { 0 } - if year && !alone { 300 } else { 0 } - if digits != is.chars().filter(char::is_ascii_alphanumeric).count() { 30 } else { 0 };
        if score > 0 && best.as_ref().is_none_or(|b| score > b.0) { best = Some((score, is.to_string())); }
    }
    best.map(|(_, c)| if c.contains(' ') { c.replace(' ', "") } else { c })
}

/// Waits for the code that `host` sends, in a mail that came in after `since`. None: none came in time.
pub(super) fn wait_for_code(m: &Mailbox, host: &str, since: i64, most: Duration, stop: &dyn Fn() -> bool) -> Result<Option<String>> {
    let end = Instant::now() + most;
    let mut imap = Imap::open(m)?;
    let newest = imap.newest(1)?;
    // (some mails may have come in while the page was sent)
    let mut from = newest.get(14).or(newest.last()).copied().unwrap_or(1);
    let mut seen: HashSet<u32> = HashSet::new();
    loop {
        for n in imap.newest(from)?.into_iter().take(15) {
            if !seen.insert(n) { continue; }
            let (when, raw) = imap.mail(n)?;
            // (a minute for clocks that differ)
            if when < since - 60 { from = from.max(n + 1); continue; }
            let mail = read_mail(&raw);
            if sent_by(&mail, host) && let Some(code) = code_in(&mail.text) { return Ok(Some(code)); }
        }
        if Instant::now() >= end || stop() { return Ok(None); }
        sleep(millis(if cfg!(test) { 50 } else { 2500 }));
        imap.say("NOOP")?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_code_is_found_and_no_other_number() {
        for (text, is) in [
            ("Your sign-in code\nHi Sam,\nYour verification code is 482913. It expires in 10 minutes.\n(c) 2026 Example, 90210 Beverly Hills", "482913"),
            ("Sign in to Notes\n\n  731 204\n\nEnter this code within 15 minutes. Order 1234567 is on its way.", "731204"),
            ("[GitHub] Please verify your device\nVerification code: 03817562", "03817562"),
            ("Notion login code\nturn-off-2026\nCopy this code:\nK7XQ-9M2P\n", "K7XQ-9M2P"),
            ("Dein Code\nBestätigungscode: 5521", "5521"),
            ("登录\n您的验证码是 660912,请勿泄露。", "660912"),
            ("Your login code: A1B2C3", "A1B2C3"),
        ] { assert_eq!(code_in(text).as_deref(), Some(is), "{text}"); }
        for none in ["Your order 482913 has shipped", "Your code is waiting in the app. (c) 2026", "Use promo code SUMMER for $482913.50 off", "Verify your address: https://example.com/verify/482913"] { assert_eq!(code_in(none), None, "{none}"); }
    }

    #[test]
    fn a_code_goes_only_to_the_site_that_sent_it() {
        let mail = |from: &str, text: &str| Mail { from: from.into(), text: text.into() };
        assert!(sent_by(&mail("mail.notion.so", "x"), "www.notion.so") && sent_by(&mail("accountprotection.microsoft.com", "x"), "login.live.com"));
        assert!(sent_by(&mail("sendgrid.net", "Sign in to tidewater.example with this code"), "app.tidewater.example"));
        for (from, text, host) in [("github.com", "Your GitHub code", "github.evil.com"), ("github.com", "Your code for github.com", "evilgithub.com"), ("github.com", "Your account code", "account.xyz"), ("google.com", "code for notgithub.com.evil.net", "github.com")] {
            assert!(!sent_by(&mail(from, text), host), "{host}");
        }
        assert_eq!((bought("a.b.example.co.uk").as_str(), bought("login.example.com").as_str(), bought("10.0.0.5").as_str()), ("example.co.uk", "example.com", "10.0.0.5"));
    }

    #[test]
    fn a_mail_is_read_however_it_was_packed() {
        use base64::Engine;
        let page = base64::engine::general_purpose::STANDARD.encode("<style>.x{width:600000px}</style><p>Your code</p><table><tr><td><b>4</b>82913</td></tr></table>");
        let raw = format!("From: =?utf-8?Q?Tide=C2=A0Water?= <no-reply@mail.tidewater.example>\r\nSubject: =?UTF-8?B?{}?=\r\nContent-Type: multipart/alternative;\r\n boundary=\"b1\"\r\n\r\n--b1\r\nContent-Type: text/html; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\n{page}\r\n--b1--\r\n", base64::engine::general_purpose::STANDARD.encode("Sign in"));
        let m = read_mail(raw.as_bytes());
        assert_eq!((m.from.as_str(), code_in(&m.text).as_deref()), ("mail.tidewater.example", Some("482913")));
        assert!(m.text.starts_with("Sign in\n"));
        let m = read_mail(b"From: a@b.example\nSubject: Code\nContent-Transfer-Encoding: quoted-printable\n\nYour code is 48=\n2913 =E2=9C=93");
        assert_eq!(code_in(&m.text).as_deref(), Some("482913"));
        for junk in [&b""[..], b"Content-Type: multipart/mixed; boundary=", b"Content-Type: multipart/mixed; boundary=x\r\n\r\n--x", b"Subject: =?utf-8?B?=?="] { let _ = read_mail(junk); }
        assert_eq!(moment("31-Dec-2026 01:21:11 +0100"), Some(1_798_676_471));
        assert_eq!((moment(" 1-Mar-2024 00:00:00 +0000"), moment("nonsense")), (Some(1_709_251_200), None));
    }

    /// A mailbox with one old code in it, where a new one comes in after the third look.
    #[test]
    fn it_waits_for_the_mail_that_comes_after_the_page_was_sent() {
        let door = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = door.local_addr().unwrap().port();
        let said = Arc::new(Mutex::new(Vec::<String>::new()));
        let heard = said.clone();
        thread::spawn(move || {
            let (mut to, _) = door.accept().unwrap();
            let mut from = io::BufReader::new(to.try_clone().unwrap());
            to.write_all(b"* OK hello\r\n").unwrap();
            let (mut looks, mut row) = (0, String::new());
            while io::BufRead::read_line(&mut from, &mut row).is_ok_and(|n| n > 0) {
                let l = mem::take(&mut row);
                let (tag, what) = l.trim_end().split_once(' ').unwrap();
                lock(&heard).push(what.to_string());
                let mut out = String::new();
                if what.starts_with("UID SEARCH") { looks += 1; out = format!("* SEARCH 7{}\r\n", if looks > 3 { " 9 8" } else { "" }); }
                if let Some(n) = what.strip_prefix("UID FETCH ").and_then(|w| w.split(' ').next()) {
                    let (day, code, from) = match n { "7" => ("01-Jan-2020", "111111", "tidewater.example"), "8" => ("31-Dec-2098", "222222", "tidewater.example"), _ => ("31-Dec-2098", "333333", "other.example") };
                    let mail = format!("From: <x@{from}>\r\nSubject: Your code\r\n\r\nYour code is {code}\r\n");
                    out = format!("* 1 FETCH (UID {n} INTERNALDATE \"{day} 10:00:00 +0000\" BODY[]<0> {{{}}}\r\n{mail})\r\n", mail.len());
                }
                to.write_all(format!("{out}{tag} OK done\r\n").as_bytes()).unwrap();
            }
        });
        let m = Mailbox { address: "me@tidewater.example".into(), password: "p\"w\\d".into(), host: format!("127.0.0.1:{port}") };
        let got = wait_for_code(&m, "app.tidewater.example", 1_700_000_000, secs(5), &|| false).unwrap();
        assert_eq!(got.as_deref(), Some("222222"));
        let said = lock(&said);
        assert_eq!(said[0], "LOGIN \"me@tidewater.example\" \"p\\\"w\\\\d\"");
        assert!(said.iter().all(|s| ["LOGIN ", "EXAMINE ", "UID SEARCH ", "UID FETCH ", "NOOP"].iter().any(|ok| s.starts_with(ok))) && said.iter().filter(|s| s.contains("BODY")).all(|s| s.contains("PEEK")), "nothing there is changed: {said:?}");
    }
}
