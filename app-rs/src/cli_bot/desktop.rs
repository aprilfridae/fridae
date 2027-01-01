//! Disposable Linux desktops. A handle owns one container, never a host display.
//! Only typed actions reach the driver. Screens and typed text stay out of job logs.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};

const IMAGE: &str = "fridae-private-desktop:1";
const UNAVAILABLE: &str = "A private desktop needs the local Linux server and its Fridae desktop image. No client screen was accessed.";
const STALE: &str = "Observe the desktop again before acting.";
const UNCERTAIN: &str =
    "The desktop action may have happened. Inspect the desktop before continuing.";
const RUN: &[&str] = &[
    "run",
    "--detach",
    "--pull=never",
    "--rm",
    "--init",
    "--network=none",
    "--ipc=private",
    "--read-only",
    "--user=10001:10001",
    "--cap-drop=ALL",
    "--security-opt=no-new-privileges",
    "--pids-limit=192",
    "--memory=768m",
    "--cpus=1",
    "--log-driver=none",
    "--tmpfs=/tmp:rw,nosuid,nodev,noexec,size=96m,mode=1777",
    "--tmpfs=/home/bot:rw,nosuid,nodev,noexec,size=128m,uid=10001,gid=10001,mode=0700",
    "--workdir=/home/bot",
    IMAGE,
];

// Never use a CLI discovered in a project, a remote context, or caller credentials.
fn docker() -> Command {
    let mut cmd = Command::new("/usr/bin/docker");
    cmd.env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", "/nonexistent")
        .args(["--host", "unix:///var/run/docker.sock"]);
    cmd
}

fn run(cmd: Command, input: Option<String>, timeout: u64) -> Result<String> {
    let Some((out, _, true)) =
        crate::signin::run_fed(cmd, secs(timeout), input, "bot-desktop", &|| false)
    else {
        bail!("{UNAVAILABLE}");
    };
    Ok(out)
}

#[derive(Default)]
struct Control {
    view: Option<String>,
    paused: bool,
}

impl Control {
    fn observe(&mut self) -> Result<String> {
        if self.paused {
            bail!("Desktop input is paused.");
        }
        let id = paths::random_hex(2);
        self.view = Some(id.clone());
        Ok(id)
    }
    fn consume(&mut self, view: &str) -> Result {
        if self.paused || self.view.as_deref() != Some(view) {
            bail!("{STALE}");
        }
        self.view = None;
        Ok(())
    }
    fn pause(&mut self, paused: bool) {
        self.view = None;
        self.paused = paused;
    }
}

pub(crate) enum Action<'a> {
    Editor,
    Terminal,
    Click(u32, u32),
    Type(&'a str),
    Key(&'a str),
}

pub(crate) struct Frame {
    pub id: String,
    pub png: Vec<u8>,
}

// Never serialize or clone this handle. Dropping it ends the desktop.
pub(crate) struct Desktop {
    id: String,
    control: Control,
}

impl Desktop {
    pub(crate) fn open() -> Result<Self> {
        if !super::server() {
            bail!("{UNAVAILABLE}");
        }
        Self::launch()
    }

    #[cfg(test)]
    pub(crate) fn launch_for_test() -> Result<Self> { Self::launch() }

    fn launch() -> Result<Self> {
        let mut cmd = docker();
        cmd.args(RUN);
        let reply = run(cmd, None, 30)?;
        let id = reply.trim();
        if id.len() != 64 || !id.bytes().all(|c| c.is_ascii_hexdigit()) {
            bail!("{UNAVAILABLE}");
        }
        let desktop = Self {
            id: id.into(),
            control: Control::default(),
        };
        // Wait for the window manager too. A running container alone isn't a usable desktop.
        desktop.exec(&["sh", "-ec", "until xprop -root _NET_SUPPORTING_WM_CHECK | grep -q 'window id'; do sleep 0.1; done"], None, false)?;
        Ok(desktop)
    }

    fn exec(&self, args: &[&str], input: Option<String>, detached: bool) -> Result<String> {
        let mut cmd = docker();
        cmd.arg("exec");
        if input.is_some() {
            cmd.arg("-i");
        }
        if detached {
            cmd.arg("-d");
        }
        cmd.arg(&self.id);
        if !detached {
            cmd.args(["timeout", "12"]);
        }
        cmd.args(args);
        run(cmd, input, 15)
    }

    pub(crate) fn observe(&mut self) -> Result<Frame> {
        if self.control.paused {
            bail!("Desktop input is paused.");
        }
        self.control.view = None;
        let data = self.exec(&["sh", "-ec", "scrot - | base64 -w0"], None, false)?;
        let png = STANDARD.decode(data.trim()).map_err(|_| UNAVAILABLE)?;
        if !png.starts_with(b"\x89PNG\r\n\x1a\n") || !png.ends_with(b"IEND\xaeB\x60\x82") {
            bail!("{UNAVAILABLE}");
        }
        Ok(Frame {
            id: self.control.observe()?,
            png,
        })
    }

    pub(crate) fn pause(&mut self, paused: bool) {
        self.control.pause(paused);
    }

    pub(crate) fn act(&mut self, view: &str, action: Action<'_>) -> Result {
        self.control.consume(view)?;
        // Never put typed data in a process argument. No caller-supplied shell syntax.
        let sent = match action {
            Action::Editor => self.exec(&["mousepad", "--disable-server"], None, true),
            Action::Terminal => self.exec(&["xterm"], None, true),
            Action::Click(x, y) if x < 1280 && y < 800 => self.exec(
                &[
                    "xdotool",
                    "mousemove",
                    &x.to_string(),
                    &y.to_string(),
                    "click",
                    "1",
                ],
                None,
                false,
            ),
            Action::Type(s) if !s.is_empty() && s.len() <= 4096 && !s.contains('\0') => self.exec(
                &[
                    "xdotool",
                    "type",
                    "--clearmodifiers",
                    "--delay",
                    "1",
                    "--file",
                    "-",
                ],
                Some(s.into()),
                false,
            ),
            Action::Key(k) if valid_key(k) => {
                self.exec(&["xdotool", "key", "--clearmodifiers", k], None, false)
            }
            _ => bail!("Invalid desktop action."),
        };
        sent.map(|_| ()).map_err(|_| UNCERTAIN.to_owned())
    }
}

fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 64
        && key.split('+').all(|part| {
            !part.is_empty() && part.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        })
}

impl Drop for Desktop {
    fn drop(&mut self) {
        let mut cmd = docker();
        cmd.args(["rm", "--force", &self.id]);
        let _ = run(cmd, None, 10);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_input_needs_a_fresh_view_even_after_an_uncertain_action() {
        let mut control = Control::default();
        assert!(control.consume("").is_err());
        let old = control.observe().unwrap();
        let current = control.observe().unwrap();
        assert!(control.consume(&old).is_err());
        control.consume(&current).unwrap();
        assert!(
            control.consume(&current).is_err(),
            "lost responses cannot replay a click"
        );
        let saved = control.observe().unwrap();
        control.pause(true);
        assert!(control.consume(&saved).is_err());
        assert!(control.observe().is_err());
        control.pause(false);
        assert!(control.consume(&saved).is_err());
        let fresh = control.observe().unwrap();
        control.consume(&fresh).unwrap();
    }

    #[test]
    fn desktop_never_uses_the_client_or_a_remote_context() {
        assert!(Desktop::open().is_err(), "a desktop app is not the server");
        assert_eq!(
            docker().get_args().collect::<Vec<_>>(),
            ["--host", "unix:///var/run/docker.sock"]
        );
        for arg in [
            "--pull=never",
            "--network=none",
            "--read-only",
            "--cap-drop=ALL",
            "--log-driver=none",
        ] {
            assert!(RUN.contains(&arg));
        }
        assert!(!RUN.iter().any(|s| s.starts_with("--mount")
            || s.starts_with("-v")
            || s.contains("host")
            || s.contains("DISPLAY")));
        assert!(valid_key("ctrl+shift+s"));
        for k in ["", "-h", "alt++f", "a click 1", "x;echo", "ctrl+\n"] {
            assert!(!valid_key(k));
        }
    }

    #[test]
    #[ignore = "requires the local private desktop image and Docker on Linux"]
    fn desktop_two_private_editors_have_separate_screens_and_homes() {
        let mut a = Desktop::launch().unwrap();
        let mut b = Desktop::launch().unwrap();
        let id = a.id.clone();
        assert_ne!(id, b.id);
        for d in [&a, &b] {
            let info = d.exec(&["sh", "-ec", "test ! -e /var/run/docker.sock; test ! -e /home/bot/test.txt; id -u; echo \"$DISPLAY\"; ls /sys/class/net"], None, false).unwrap();
            assert_eq!(info, "10001\n:91\nlo\n");
        }
        let before = b.observe().unwrap();
        let old = a.observe().unwrap();
        assert!(b.act(&old.id, Action::Key("Return")).is_err());
        a.exec(&["touch", "/home/bot/test.txt"], None, false)
            .unwrap();
        a.exec(
            &["mousepad", "--disable-server", "/home/bot/test.txt"],
            None,
            true,
        )
        .unwrap();
        a.exec(
            &[
                "xdotool",
                "search",
                "--sync",
                "--onlyvisible",
                "--name",
                "test.txt",
                "windowactivate",
                "--sync",
            ],
            None,
            false,
        )
        .unwrap();
        sleep(millis(450));
        let shot = a.observe().unwrap();
        let text = "Private desktop verification";
        a.act(&shot.id, Action::Type(text)).unwrap();
        assert!(a.act(&shot.id, Action::Type(text)).is_err());
        let ready = a.observe().unwrap();
        a.act(&ready.id, Action::Key("ctrl+s")).unwrap();
        a.exec(
            &[
                "sh",
                "-ec",
                "until test -s /home/bot/test.txt; do sleep 0.1; done",
            ],
            None,
            false,
        )
        .unwrap();
        assert_eq!(
            a.exec(&["cat", "/home/bot/test.txt"], None, false)
                .unwrap()
                .trim(),
            text
        );
        b.exec(&["test", "!", "-e", "/home/bot/test.txt"], None, false)
            .unwrap();
        let saved = a.observe().unwrap();
        assert_ne!(saved.png, before.png);
        let untouched = b.observe().unwrap();
        assert!(
            image::load_from_memory(&before.png)
                .unwrap()
                .to_rgb8()
                .as_raw()
                == image::load_from_memory(&untouched.png)
                    .unwrap()
                    .to_rgb8()
                    .as_raw(),
            "the other screen changed"
        );
        let image = image::load_from_memory(&saved.png).unwrap();
        assert_eq!((image.width(), image.height()), (1280, 800));
        if let Some(path) = env::var_os("FRIDAE_TEST_DESKTOP_PNG") {
            fs::write(path, &saved.png).unwrap();
        }
        a.pause(true);
        assert!(a.act(&saved.id, Action::Click(100, 100)).is_err());
        a.pause(false);
        assert!(a.act(&saved.id, Action::Click(100, 100)).is_err());
        let fresh = a.observe().unwrap();
        a.act(&fresh.id, Action::Click(100, 100)).unwrap();
        drop(a);
        let mut cmd = docker();
        cmd.args(["container", "inspect", &id]);
        assert!(run(cmd, None, 5).is_err());
        b.act(&untouched.id, Action::Editor).unwrap();
        b.exec(
            &[
                "xdotool",
                "search",
                "--sync",
                "--onlyvisible",
                "--class",
                "mousepad",
            ],
            None,
            false,
        )
        .unwrap();
        // Simulate a driver dying after observation, before the response to input.
        let last = b.observe().unwrap();
        let mut kill = docker();
        kill.args(["rm", "--force", &b.id]);
        run(kill, None, 15).unwrap();
        assert_eq!(b.act(&last.id, Action::Click(1, 1)).unwrap_err(), UNCERTAIN);
        assert_eq!(b.act(&last.id, Action::Click(1, 1)).unwrap_err(), STALE);
        assert!(b.observe().is_err());
    }
}
