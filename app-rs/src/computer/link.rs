//! The line to a machine's browser: Chrome's DevTools protocol, over a WebSocket, over the ends of one `docker exec`.
//! The browser listens inside its machine only. No port is opened on the server, so no other program there can drive it.
use super::machine::Machine;
use crate::prelude::*;

/// The largest message taken: a page's outline is far below, and a picture of it too.
const MESSAGE_MOST: usize = 32 * 1024 * 1024;

type Waiting = Mutex<HashMap<u64, mpsc::Sender<Result<Value>>>>;

pub(super) struct Link {
    child: Mutex<Child>,
    to: Mutex<Box<dyn Write + Send>>,
    next: AtomicU64,
    waiting: Arc<Waiting>,
    over: Arc<AtomicBool>,
    /// what names this run of the browser
    pub run: String,
}

impl Drop for Link {
    fn drop(&mut self) { self.over.set(true); let mut c = lock(&self.child); let _ = c.kill(); let _ = c.wait(); }
}

/// One frame of ours. A client's frames are masked.
fn frame(op: u8, body: &[u8], mask: [u8; 4]) -> Vec<u8> {
    let mut out = vec![0x80 | op];
    match body.len() {
        n if n < 126 => out.push(0x80 | n as u8),
        n if n <= 0xffff => { out.push(0x80 | 126); out.extend((n as u16).to_be_bytes()); }
        n => { out.push(0x80 | 127); out.extend((n as u64).to_be_bytes()); }
    }
    out.extend(mask);
    out.extend(body.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
    out
}

/// One frame of the browser's: whether it ends its message, what it is, what is in it.
fn read_frame(from: &mut impl Read) -> io::Result<(bool, u8, Vec<u8>)> {
    let mut two = [0u8; 2];
    from.read_exact(&mut two)?;
    let len = match two[1] & 0x7f {
        126 => { let mut b = [0u8; 2]; from.read_exact(&mut b)?; u16::from_be_bytes(b) as u64 }
        127 => { let mut b = [0u8; 8]; from.read_exact(&mut b)?; u64::from_be_bytes(b) }
        n => n as u64,
    };
    if len > MESSAGE_MOST as u64 || two[1] & 0x80 != 0 { return Err(io::ErrorKind::InvalidData.into()); }
    let mut body = vec![0u8; len as usize];
    from.read_exact(&mut body)?;
    Ok((two[0] & 0x80 != 0, two[0] & 0x0f, body))
}

fn head(from: &mut impl io::BufRead) -> Result<Vec<String>> {
    let mut all = Vec::new();
    loop {
        let mut line = String::new();
        let n = io::BufRead::read_line(&mut from.take(8192), &mut line).map_err(|e| e.to_string())?;
        if n == 0 || all.len() > 60 { bail!("The browser hung up."); }
        if line.trim().is_empty() { return Ok(all); }
        all.push(line.trim().to_string());
    }
}

/// Where the browser takes its orders: a port it picks and a path nobody can guess, which it writes down at each start.
fn door(m: &Machine) -> Result<(u16, String)> {
    let said = m.exec(&["cat", "/home/bot/.browser/DevToolsActivePort"], None, secs(10)).map_err(|_| "The browser is not ready.")?;
    let mut said = said.lines();
    let port = said.next().and_then(|p| p.trim().parse().ok()).ok_or("The browser is not ready.")?;
    let path = said.next().unwrap_or("").trim().to_string();
    if !path.starts_with("/devtools/browser/") || !path.bytes().all(|b| b.is_ascii_alphanumeric() || b"/-".contains(&b)) { bail!("The browser is not ready."); }
    Ok((port, path))
}

impl Link {
    /// `heard`: what the browser says of its own accord (method, session, params). It must not ask anything back and wait.
    pub(super) fn open(m: &Machine, heard: impl Fn(&Arc<Link>, &str, &str, &Value) + Send + 'static) -> Result<Arc<Link>> {
        let (port, path) = door(m)?;
        let mut child = m.pipe(&["socat", "-", &format!("TCP:127.0.0.1:{port},nodelay")])?;
        let (mut to, from) = (child.stdin.take().ok_or("no pipe")?, child.stdout.take().ok_or("no pipe")?);
        let mut from = io::BufReader::with_capacity(64 * 1024, from);
        let key = { use base64::Engine; let mut b = [0u8; 16]; getrandom::fill(&mut b).map_err(|e| e.to_string())?; base64::engine::general_purpose::STANDARD.encode(b) };
        // (no Origin header: the browser takes orders from no web page)
        write!(to, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n").and_then(|()| to.flush()).map_err(|e| e.to_string())?;
        let said = head(&mut from)?;
        if !said.first().is_some_and(|l| l.contains(" 101 ")) { let _ = child.kill(); let _ = child.wait(); bail!("The browser refused the line."); }
        let link = Arc::new(Link { child: Mutex::new(child), to: Mutex::new(Box::new(to)), next: AtomicU64::new(1), waiting: Default::default(), over: Default::default(), run: path });
        let (weak, waiting, over) = (Arc::downgrade(&link), link.waiting.clone(), link.over.clone());
        thread::spawn(move || {
            let mut whole: Vec<u8> = Vec::new();
            while let Ok((last, op, body)) = read_frame(&mut from) {
                match op {
                    0 | 1 | 2 => {
                        if whole.len() + body.len() > MESSAGE_MOST { break; }
                        whole.extend(body);
                        if !last { continue; }
                        let Ok(v) = serde_json::from_slice::<Value>(&mem::take(&mut whole)) else { continue };
                        if let Some(id) = v["id"].as_u64() {
                            let answer = if v["error"].is_object() { Err(v["error"].text("message").to_string()) } else { Ok(v["result"].clone()) };
                            if let Some(tx) = lock(&waiting).remove(&id) { let _ = tx.send(answer); }
                        } else if let Some(link) = weak.upgrade() {
                            heard(&link, v.text("method"), v.text("sessionId"), &v["params"]);
                        }
                    }
                    8 => break,
                    9 => { let Some(link) = weak.upgrade() else { break }; link.write(10, &body); }
                    _ => {}
                }
            }
            over.set(true);
            lock(&waiting).clear();
        });
        Ok(link)
    }

    pub(super) fn alive(&self) -> bool { !self.over.get() }

    fn write(&self, op: u8, body: &[u8]) {
        let mut mask = [0u8; 4];
        let _ = getrandom::fill(&mut mask);
        let bytes = frame(op, body, mask);
        let mut to = lock(&self.to);
        if to.write_all(&bytes).and_then(|()| to.flush()).is_err() { self.over.set(true); }
    }

    fn post(&self, session: &str, method: &str, params: Value, tx: Option<mpsc::Sender<Result<Value>>>) -> u64 {
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        if let Some(tx) = tx { lock(&self.waiting).insert(id, tx); }
        let mut msg = json!({"id": id, "method": method, "params": params});
        if !session.is_empty() { msg["sessionId"] = json!(session); }
        self.write(1, msg.to_string().as_bytes());
        id
    }

    /// Said without waiting for the answer: what the listener may do.
    pub(super) fn tell(&self, session: &str, method: &str, params: Value) { self.post(session, method, params, None); }

    pub(super) fn ask(&self, session: &str, method: &str, params: Value, limit: Duration) -> Result<Value> {
        if !self.alive() { bail!("The browser closed."); }
        let (tx, rx) = mpsc::channel();
        let id = self.post(session, method, params, Some(tx));
        rx.recv_timeout(limit).unwrap_or_else(|e| {
            lock(&self.waiting).remove(&id);
            Err(if e == mpsc::RecvTimeoutError::Timeout { "The page didn't answer in time.".into() } else { "The browser closed.".into() })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_frames_are_masked_and_the_browsers_are_read_whole() {
        for n in [0usize, 5, 125, 126, 65535, 65536] {
            let body = vec![b'a'; n];
            let mut sent = frame(1, &body, [1, 2, 3, 4]);
            assert_eq!(sent[0], 0x81);
            assert_eq!(sent[1] & 0x80, 0x80, "masked");
            // as a server would send the same: unmasked
            let at = sent.len() - n - 4;
            assert!(sent[at + 4..].iter().enumerate().all(|(i, b)| b ^ [1u8, 2, 3, 4][i % 4] == b'a'));
            sent.drain(at..at + 4);
            sent[1] &= 0x7f;
            sent.truncate(at);
            sent.extend(&body);
            assert_eq!(read_frame(&mut &sent[..]).unwrap(), (true, 1, body));
        }
        // one that says it is larger than anything a page sends is not waited for, and half a frame is an end
        assert!(read_frame(&mut &[0x81u8, 127, 0, 0, 1, 0, 0, 0, 0, 0][..]).is_err());
        assert!(read_frame(&mut &[0x81u8, 5, b'a'][..]).is_err());
    }
}
