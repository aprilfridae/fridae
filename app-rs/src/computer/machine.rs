//! The machine under a Bot's computer: one container and one volume, kept between turns and restarts.
//!
//! The volume is the computer's home, with the browser's profile in it, so a site stays signed in. The container has no
//! host folder, no published port and no way to the other Bots' machines. Everything reaches it through `docker exec`.
use crate::prelude::*;
use sha2::{Digest, Sha256};

/// What the image is made of. Its name carries a hash of these, so a new version of fridae builds its own.
const FILES: [(&str, &str); 3] = [
    ("Dockerfile", include_str!("image/Dockerfile")),
    ("policy.json", include_str!("image/policy.json")),
    ("start", include_str!("image/start")),
];
/// Docker's own list with what a browser's sandbox needs on top (Playwright's, Apache-2.0).
const SECCOMP: &str = include_str!("image/seccomp.json");
const NETWORK: &str = "fridae-computers";
const DOCKER: &str = "/usr/bin/docker";

const NO_DOCKER: &str = "This server can't run a Bot's computer yet: fridae needs Docker there, and its user needs to be in the \"docker\" group.";
const MAKING: &str = "The computer is being set up for the first time on this server, which takes a few minutes. Try again shortly.";

/// Where the image is made, and all the home Docker's own tools get.
fn workshop() -> PathBuf { paths::private_dir().join("computer-image") }

/// Never a CLI found in a project, a remote context, or the caller's credentials.
fn docker() -> Command {
    let mut cmd = Command::new(DOCKER);
    cmd.env_clear().env("PATH", "/usr/bin:/bin").env("HOME", workshop().join("home")).args(["--host", "unix:///var/run/docker.sock"]);
    cmd
}

fn run(args: &[&str], input: Option<String>, limit: Duration) -> Result<String> {
    let mut cmd = docker();
    cmd.args(args);
    match crate::signin::run_fed(cmd, limit, input, "bot-computer", &|| false) {
        Some((out, _, true)) => Ok(out),
        Some((_, err, false)) => Err(clamp_chars(err.trim(), 300)),
        None => Err("Docker didn't answer in time.".into()),
    }
}

fn hash(parts: &[&str]) -> String { paths::hex(&Sha256::digest(parts.join("\0").as_bytes()))[..12].to_string() }

fn image() -> String {
    static TAG: LazyLock<String> = LazyLock::new(|| format!("fridae-computer:{}", hash(&FILES.map(|f| f.1))));
    TAG.clone()
}

// --------------------------------------------------------------------------------------------------------- the image

enum Build { Running, Failed(String, Instant) }
static BUILD: Mutex<Option<Build>> = Mutex::new(None);
const RETRY: Duration = secs(120);

/// A folder of this run's own with the files Docker reads.
fn lay_out() -> Result<PathBuf> {
    // (its own folder for each version: Docker is sent all that is in it)
    let dir = workshop().join(image().rsplit(':').next().unwrap_or("files"));
    let made = fs::create_dir_all(&dir).and_then(|()| fs::create_dir_all(workshop().join("home"))).and_then(|()| {
        FILES.iter().chain(&[("seccomp.json", SECCOMP)]).try_for_each(|(name, text)| {
            let at = dir.join(name);
            if fs::read_to_string(&at).is_ok_and(|had| had == *text) { Ok(()) } else { fs::write(at, text) }
        })
    });
    made.map_err(|e| format!("The computer's files could not be written: {e}"))?;
    Ok(dir)
}

fn build() -> Result {
    let dir = lay_out()?;
    run(&["build", "--quiet", "--tag", &image(), &dir.shown()], None, secs(1800))
        .map_err(|e| format!("The computer could not be set up: {e}"))?;
    // those of earlier versions go. (Not by force: one that a machine still stands on stays until that machine is made anew)
    let had = run(&["images", "fridae-computer", "--format", "{{.Repository}}:{{.Tag}}"], None, secs(20)).unwrap_or_default();
    for old in had.lines().map(str::trim).filter(|t| *t != image() && !t.contains('<')) { let _ = run(&["image", "rm", old], None, secs(30)); }
    Ok(())
}

/// The image is here, or is being made. Somebody cleaning up Docker's unused images takes it away, and then it is made anew.
pub(super) fn prepare() -> Result {
    if !Path::new("/var/run/docker.sock").exists() || !Path::new(DOCKER).exists() { bail!("{NO_DOCKER}"); }
    let mut state = lock(&BUILD);
    match &*state {
        Some(Build::Running) => bail!("{MAKING}"),
        Some(Build::Failed(why, at)) if at.elapsed() < RETRY => bail!("{why}"),
        _ => {}
    }
    if run(&["image", "inspect", "--format", "{{.Id}}", &image()], None, secs(20)).is_ok() {
        *state = None;
        return Ok(());
    }
    if let Err(e) = run(&["version", "--format", "{{.Server.Version}}"], None, secs(20)) {
        eprintln!("[computer] docker: {e}");
        bail!("{NO_DOCKER}");
    }
    *state = Some(Build::Running);
    drop(state);
    thread::spawn(|| {
        let end = build();
        if let Err(e) = &end { eprintln!("[computer] {e}"); }
        *lock(&BUILD) = end.err().map(|e| Build::Failed(e, Instant::now()));
    });
    bail!("{MAKING}")
}

pub(super) fn preparing() -> bool { matches!(&*lock(&BUILD), Some(Build::Running)) }

// ------------------------------------------------------------------------------------------------------- the machine

/// The arguments that make a machine. (A function, so a test can hold it to what must never be in it.)
fn recipe(name: &str, seccomp: &str) -> Vec<String> {
    let mut all: Vec<String> = [
        "run", "--detach", "--pull=never", "--init", "--stop-timeout=15", "--read-only", "--user=10001:10001",
        "--cap-drop=ALL", "--security-opt=no-new-privileges", "--ipc=private", "--shm-size=512m", "--ulimit=core=0", "--pids-limit=768",
        "--memory=2g", "--memory-swap=2g", "--cpus=2", "--log-driver=none", "--hostname=computer",
        "--tmpfs=/tmp:rw,nosuid,nodev,size=256m,mode=1777",
    ].map(String::from).into();
    all.extend([
        format!("--network={NETWORK}"),
        format!("--security-opt=seccomp={seccomp}"),
        format!("--name={name}"),
        format!("--label=fridae.computer={}", image()),
        format!("--label=fridae.home={}", home()),
        format!("--volume={name}:/home/bot"),
        image(),
    ]);
    all
}

/// This installation, as its machines are marked.
fn home() -> String { hash(&[&paths::private_dir().shown()]) }
/// The machines of this installation that are on.
pub(super) fn all_on() -> Vec<Machine> {
    let said = run(&["ps", "--filter", &format!("label=fridae.home={}", home()), "--format", "{{.Names}}"], None, secs(20)).unwrap_or_default();
    said.lines().map(|n| Machine { name: n.trim().into() }).filter(|m| m.name.starts_with("fridae-computer-")).collect()
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Machine { pub name: String }

impl Machine {
    /// One for each Bot of each installation: a test server beside the real one has machines of its own.
    pub(super) fn of(key: &str) -> Machine { Machine { name: format!("fridae-computer-{}", hash(&[&paths::private_dir().shown(), key])) } }

    fn state(&self) -> Option<(bool, bool)> {
        let said = run(&["container", "inspect", "--format", "{{.State.Running}} {{index .Config.Labels \"fridae.computer\"}}", &self.name], None, secs(20)).ok()?;
        let (running, made_of) = said.trim().split_once(' ')?;
        Some((running == "true", made_of == image()))
    }

    pub(super) fn running(&self) -> bool { self.state().is_some_and(|(on, _)| on) }

    /// Turned on, whatever state it was in. Its home is untouched by all of this.
    pub(super) fn turn_on(&self) -> Result {
        let state = self.state();
        if state == Some((true, true)) { return Ok(()); }
        // (one that is on keeps working while its successor is being made)
        prepare()?;
        if state == Some((false, true)) && run(&["start", &self.name], None, secs(40)).is_ok() { return Ok(()); }
        if state.is_some() { let _ = run(&["stop", &self.name], None, secs(30)); }
        let _ = run(&["rm", "--force", &self.name], None, secs(30));
        if run(&["network", "inspect", "--format", "{{.Id}}", NETWORK], None, secs(20)).is_err() {
            // the Bots' machines reach the internet, and not one another
            let _ = run(&["network", "create", "--opt", "com.docker.network.bridge.enable_icc=false", NETWORK], None, secs(30));
        }
        let args = recipe(&self.name, &lay_out()?.join("seccomp.json").shown());
        run(&args.iter().map(String::as_str).collect::<Vec<_>>(), None, secs(60)).map(|_| ())
            .map_err(|e| format!("The computer did not start: {e}"))
    }

    pub(super) fn turn_off(&self) { let _ = run(&["stop", &self.name], None, secs(30)); }

    /// The machine and its home, for good.
    pub(super) fn erase(&self) -> Result {
        let _ = run(&["rm", "--force", &self.name], None, secs(30));
        run(&["volume", "rm", "--force", &self.name], None, secs(30)).map(|_| ()).map_err(|e| format!("The computer couldn't be erased: {e}"))
    }

    /// A program in it, to its end. What is typed never becomes an argument: it goes in as `input`.
    pub(super) fn exec(&self, args: &[&str], input: Option<String>, limit: Duration) -> Result<String> {
        let mut all = vec!["exec"];
        if input.is_some() { all.push("--interactive"); }
        all.push(&self.name);
        all.extend(args);
        run(&all, input, limit)
    }

    /// An app that stays open.
    pub(super) fn launch(&self, args: &[&str]) -> Result {
        run(&[&["exec", "--detach", &self.name], args].concat(), None, secs(20)).map(|_| ())
    }

    /// A program whose ends stay in our hands. Killing it closes both.
    pub(super) fn pipe(&self, args: &[&str]) -> Result<Child> {
        let mut cmd = docker();
        cmd.args(["exec", "--interactive", &self.name]).args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        paths::quiet(&mut cmd);
        paths::own_group(&mut cmd);
        cmd.start().map_err(|e| format!("The computer can't be reached: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_machine_has_no_host_folder_no_port_and_no_rights() {
        let all = recipe("fridae-computer-abc", "/x/seccomp.json");
        for must in ["--read-only", "--cap-drop=ALL", "--security-opt=no-new-privileges", "--user=10001:10001", "--pull=never",
            "--log-driver=none", "--network=fridae-computers", "--security-opt=seccomp=/x/seccomp.json", "--volume=fridae-computer-abc:/home/bot"] {
            assert!(all.iter().any(|a| a == must), "{must}");
        }
        assert_eq!(all.iter().filter(|a| a.starts_with("--volume") || a.starts_with("-v")).count(), 1);
        for never in ["--publish", "-p", "--privileged", "--cap-add", "--mount", "--device", "docker.sock", "=host", "unconfined", "--rm"] {
            assert!(!all.iter().any(|a| a == never || (never.len() > 3 && a.contains(never))), "{never}");
        }
        assert_eq!(all.last(), Some(&image()));
    }

    #[test]
    fn each_bot_has_its_own_and_always_the_same() {
        assert_eq!(Machine::of("bot/a"), Machine::of("bot/a"));
        assert_ne!(Machine::of("bot/a"), Machine::of("bot/b"));
        assert!(Machine::of("bot/../x y;z").name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'));
    }

    #[test]
    fn docker_is_the_local_one_and_the_browser_keeps_its_sandbox() {
        assert_eq!(docker().get_args().collect::<Vec<_>>(), ["--host", "unix:///var/run/docker.sock"]);
        let start = FILES[2].1;
        assert!(!start.contains("--no-sandbox") && !start.contains("allow-origins") && !start.contains("0.0.0.0"));
        let rules: Value = serde_json::from_str(SECCOMP).unwrap();
        assert_eq!(rules["defaultAction"], "SCMP_ACT_ERRNO");
    }
}
