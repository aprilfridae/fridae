//! A computer's screen as the user sees it, and the mouse and keyboard that both the user and the Bot have there.
//!
//! The picture comes from one program that is only there while somebody looks, and only says something when the screen
//! changed. What is pressed and typed goes down one pipe, word by word made here: nothing a caller sent is passed on.
use super::machine::Machine;
use crate::prelude::*;

pub(super) const WIDTH: i64 = 1280;
pub(super) const HEIGHT: i64 = 800;
/// Nobody asked for a picture for this long: nobody looks.
const LOOKED: Duration = secs(15);
/// A small picture is as good as new for this long.
const STILL: Duration = millis(1500);
const FRAME_MOST: usize = 4 * 1024 * 1024;

#[derive(Default)]
struct Picture { n: u64, jpeg: Arc<Vec<u8>>, on: bool, asked: Option<Instant>, /** a small one, for a list of computers */ small: Option<(Instant, Arc<Vec<u8>>)> }

pub(super) struct Screen { machine: Machine, picture: Arc<(Mutex<Picture>, Condvar)>, hands: Mutex<Option<Child>> }

/// Cuts whole pictures off the front of what came in. (Inside a JPEG an FF is always followed by a 0 or a restart mark.)
fn cut_pictures(buf: &mut Vec<u8>) -> Option<Vec<u8>> {
    let mut last = None;
    while let Some(end) = buf.windows(2).position(|w| w == [0xff, 0xd9]) {
        let rest = buf.split_off(end + 2);
        let one = mem::replace(buf, rest);
        if one.starts_with(&[0xff, 0xd8]) { last = Some(one); }
    }
    last
}

/// What a page calls a key, as X does. None for what is no key.
fn keysym(key: &str) -> Option<String> {
    let mut c = key.chars();
    if let (Some(one), None) = (c.next(), c.next()) { return (!one.is_control()).then(|| format!("U{:04x}", one as u32)); }
    let name = match key.to_ascii_lowercase().as_str() {
        "enter" | "return" => "Return", "escape" | "esc" => "Escape", "backspace" => "BackSpace", "tab" => "Tab", "space" => "space",
        "delete" | "del" => "Delete", "insert" => "Insert", "home" => "Home", "end" => "End", "pageup" | "prior" => "Prior", "pagedown" | "next" => "Next",
        "arrowup" | "up" => "Up", "arrowdown" | "down" => "Down", "arrowleft" | "left" => "Left", "arrowright" | "right" => "Right",
        "ctrl" | "control" => "ctrl", "alt" => "alt", "shift" => "shift", "meta" | "super" | "cmd" => "super",
        k if k.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()).is_some_and(|n| (1..=12).contains(&n)) => return Some(key.to_ascii_uppercase()),
        _ => return None,
    };
    Some(name.into())
}
fn chord(keys: &str) -> Option<String> {
    if keys == "+" { return keysym("+"); }
    let all: Option<Vec<String>> = keys.split('+').map(keysym).collect();
    all.filter(|a| (1..=4).contains(&a.len())).map(|a| a.join("+"))
}

/// One thing done with the mouse or the keyboard, as lines for the program that does it.
pub(super) enum Do<'a> { Move(i64, i64), Down(u8), Up(u8), /** button, times */ Press(u8, u8), Key(&'a str), Text(&'a str) }
impl Do<'_> {
    fn lines(&self) -> Result<String> {
        const NO_KEY: &str = "That is not a key. Use one like Enter, Tab, ArrowDown or ctrl+a.";
        Ok(match self {
            Do::Move(x, y) => format!("mousemove {} {}\n", x.clamp(&0, &(WIDTH - 1)), y.clamp(&0, &(HEIGHT - 1))),
            Do::Down(b @ 1..=3) => format!("mousedown {b}\n"),
            Do::Up(b @ 1..=3) => format!("mouseup {b}\n"),
            Do::Press(b @ 1..=7, n @ 1..=20) => format!("click --repeat {n} --delay 40 {b}\n"),
            Do::Key(k) => format!("key --clearmodifiers {}\n", chord(k).ok_or(NO_KEY)?),
            Do::Text(t) => t.chars().filter_map(|c| match c { '\n' | '\r' => Some("Return".into()), '\t' => Some("Tab".into()), c => keysym(&c.to_string()) }).map(|k| format!("key --clearmodifiers {k}\n")).collect(),
            _ => bail!("That is not something a mouse can do."),
        })
    }
}

impl Screen {
    pub(super) fn of(machine: &Machine) -> Screen { Screen { machine: machine.clone(), picture: Default::default(), hands: Mutex::new(None) } }

    /// The newest picture after number `after`, waited for up to `wait`. None: nothing changed.
    pub(super) fn picture(&self, after: u64, wait: Duration) -> Option<(u64, Arc<Vec<u8>>)> {
        let (state, news) = &*self.picture;
        let end = Instant::now() + wait;
        let mut p = lock(state);
        p.asked = Some(Instant::now());
        if !p.on { p.on = true; self.film(); }
        loop {
            // (a number from before the program started again is no newer than any)
            if p.n != 0 && p.n != after { return Some((p.n, p.jpeg.clone())); }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() { return None; }
            p = news.wait_for(p, left);
        }
    }
    pub(super) fn watched(&self) -> bool { lock(&self.picture.0).asked.is_some_and(|t| t.elapsed() < LOOKED) }

    fn film(&self) {
        let (machine, picture) = (self.machine.clone(), self.picture.clone());
        thread::spawn(move || {
            let size = format!("{WIDTH}x{HEIGHT}");
            let child = machine.pipe(&["ffmpeg", "-loglevel", "error", "-nostdin", "-f", "x11grab", "-framerate", "12", "-video_size", &size, "-draw_mouse", "1", "-i", ":91",
                "-vf", "mpdecimate=max=0:hi=64:lo=32:frac=0", "-fps_mode", "passthrough", "-threads", "1", "-c:v", "mjpeg", "-q:v", "5", "-flush_packets", "1", "-f", "mjpeg", "-"]);
            if let Ok(mut child) = child {
                let out = child.stdout.take();
                let child = Arc::new(Mutex::new(child));
                // (a still screen says nothing, so the reader alone would never notice that nobody looks)
                let (c, p) = (child.clone(), picture.clone());
                let watch = thread::spawn(move || {
                    while lock(&p.0).asked.is_some_and(|t| t.elapsed() < LOOKED) {
                        if !matches!(lock(&c).try_wait(), Ok(None)) { break; }
                        sleep(secs(1));
                    }
                    let _ = lock(&c).kill();
                });
                if let Some(mut out) = out {
                    let (mut buf, mut chunk) = (Vec::new(), vec![0u8; 64 * 1024]);
                    while let Ok(n @ 1..) = out.read(&mut chunk) {
                        buf.extend_from_slice(&chunk[..n]);
                        if let Some(one) = cut_pictures(&mut buf) {
                            let mut p = lock(&picture.0);
                            (p.n, p.jpeg) = (p.n + 1, Arc::new(one));
                            picture.1.notify_all();
                        }
                        if buf.len() > FRAME_MOST { buf.clear(); }
                    }
                }
                let _ = watch.join();
                let _ = lock(&child).wait();
            } else { sleep(secs(1)); }
            // (the program in the machine ends when it next writes to the closed pipe)
            let _ = machine.exec(&["pkill", "-x", "ffmpeg"], None, secs(10));
            lock(&picture.0).on = false;
        });
    }

    /// One picture, made now, for the Bot.
    pub(super) fn shot(&self) -> Result<Vec<u8>> { self.snap(&["-q:v", "3"]) }

    /// How it looks about now, small. Asking for one does not count as watching: a computer nobody uses still turns off.
    pub(super) fn glance(&self) -> Result<Arc<Vec<u8>>> {
        {
            let p = lock(&self.picture.0);
            if p.on && p.n != 0 { return Ok(p.jpeg.clone()); }
            if let Some((at, jpeg)) = &p.small && at.elapsed() < STILL { return Ok(jpeg.clone()); }
        }
        let jpeg = Arc::new(self.snap(&["-vf", "scale=560:-2", "-q:v", "5"])?);
        lock(&self.picture.0).small = Some((Instant::now(), jpeg.clone()));
        Ok(jpeg)
    }

    fn snap(&self, how: &[&str]) -> Result<Vec<u8>> {
        use base64::Engine;
        let how = format!("ffmpeg -loglevel error -nostdin -f x11grab -draw_mouse 1 -video_size {WIDTH}x{HEIGHT} -i :91 -frames:v 1 -c:v mjpeg {} -f image2pipe - | base64 -w0", how.join(" "));
        let data = self.machine.exec(&["sh", "-c", &how], None, secs(15))?;
        base64::engine::general_purpose::STANDARD.decode(data.trim()).ok().filter(|j| j.starts_with(&[0xff, 0xd8]) && j.len() > 200).ok_or_else(|| "The screen couldn't be photographed.".into())
    }

    /// Does these things, in order. A lost reply never repeats one: the pipe is written once.
    pub(super) fn act(&self, all: &[Do]) -> Result {
        let lines = all.iter().map(Do::lines).collect::<Result<Vec<_>>>()?.concat();
        let mut hands = lock(&self.hands);
        if !hands.as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(None))) { *hands = Some(self.machine.pipe(&["xdotool", "-"])?); }
        let sent = hands.as_mut().and_then(|c| c.stdin.as_mut()).ok_or("The computer's mouse isn't there.").map_err(String::from)
            .and_then(|p| p.write_all(lines.as_bytes()).and_then(|()| p.flush()).map_err(|_| "The computer's mouse stopped. Look at the screen before you go on.".into()));
        if sent.is_err() && let Some(mut c) = hands.take() { let _ = c.kill(); let _ = c.wait(); }
        sent
    }

    pub(super) fn let_go(&self) {
        lock(&self.picture.0).asked = None;
        if let Some(mut c) = lock(&self.hands).take() { let _ = c.kill(); let _ = c.wait(); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_cut_where_they_end_and_the_newest_counts() {
        let one = |b: u8| [&[0xff, 0xd8, b][..], &[0xff, 0x00, 7], &[0xff, 0xd9]].concat();
        let mut buf = [one(1), one(2), vec![0xff, 0xd8, 3]].concat();
        assert_eq!(cut_pictures(&mut buf), Some(one(2)));
        assert_eq!(buf, [0xff, 0xd8, 3]);
        assert_eq!(cut_pictures(&mut buf), None);
        buf.extend([0xff, 0xd9]);
        assert_eq!(cut_pictures(&mut buf), Some(vec![0xff, 0xd8, 3, 0xff, 0xd9]));
    }

    #[test]
    fn nothing_a_caller_sent_reaches_the_mouse_program_as_it_is() {
        assert_eq!(Do::Text("a; $(x)\n").lines().unwrap(), "key --clearmodifiers U0061\nkey --clearmodifiers U003b\nkey --clearmodifiers U0020\nkey --clearmodifiers U0024\nkey --clearmodifiers U0028\nkey --clearmodifiers U0078\nkey --clearmodifiers U0029\nkey --clearmodifiers Return\n");
        assert_eq!(Do::Key("ctrl+l").lines().unwrap(), "key --clearmodifiers ctrl+U006c\n");
        assert_eq!(Do::Move(-5, 9000).lines().unwrap(), "mousemove 0 799\n");
        for bad in ["", "ctrl+", "exec rm", "a\nexec", "F13", "Return\nexec x"] { assert!(Do::Key(bad).lines().is_err(), "{bad:?}"); }
        assert!(Do::Down(9).lines().is_err() && Do::Press(1, 0).lines().is_err());
    }
}
