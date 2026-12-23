//! The models a command-line tool says it offers, asked for in the background and kept until it says otherwise.

use crate::live::backoff_secs;
use crate::prelude::*;

pub(crate) const REFRESH_TTL_SECS: u64 = 5 * 60;
pub(crate) const BINARY_CHECK_SECS: u64 = 30;

/// `(id, name)`, best first.
pub(crate) type Models = Vec<(String, String)>;
/// The reasoning efforts of each model that lists them.
pub(crate) type Efforts = BTreeMap<String, Vec<String>>;
/// Where a program really is, and when that file changed.
type Program = (PathBuf, Option<SystemTime>);

struct Listed {
    models: Models,
    efforts: Efforts,
    asked: Option<Instant>,
    program_checked: Option<Instant>,
    failures: u32,
    program: Option<Program>,
}

pub(crate) struct Catalog {
    find: fn() -> Option<PathBuf>,
    loading: AtomicBool,
    listed: Mutex<Listed>,
}

fn fingerprint(exe: Option<PathBuf>) -> Option<Program> {
    let exe = exe?;
    let real = fs::canonicalize(&exe).unwrap_or(exe);
    let mtime = fs::metadata(&real).ok().and_then(|m| m.modified().ok());
    Some((real, mtime))
}

pub(crate) fn refresh_due(empty: bool, elapsed_secs: Option<u64>, failures: u32, binary_changed: bool) -> bool {
    let Some(elapsed) = elapsed_secs else { return true };
    if empty {
        elapsed >= backoff_secs(failures)
    } else {
        elapsed >= REFRESH_TTL_SECS || (binary_changed && elapsed >= BINARY_CHECK_SECS)
    }
}

impl Catalog {
    /// `find` says where the tool's program is.
    pub(crate) const fn new(find: fn() -> Option<PathBuf>) -> Self {
        let listed = Listed { models: Vec::new(), efforts: BTreeMap::new(), asked: None, program_checked: None, failures: 0, program: None };
        Self { find, loading: AtomicBool::new(false), listed: Mutex::new(listed) }
    }

    pub(crate) fn with<R>(&self, look: impl FnOnce(&Models, &Efforts) -> R) -> R {
        let l = lock(&self.listed);
        look(&l.models, &l.efforts)
    }

    pub(crate) fn models(&self) -> Models { self.with(|models, _| models.clone()) }

    #[cfg(test)]
    pub(crate) fn set_models(&self, models: Models) { lock(&self.listed).models = models; }

    /// Whether the caller is now the one to `ask`: false while someone else is doing so.
    pub(crate) fn begin(&self) -> bool {
        if self.loading.replace(true) { return false; }
        let mut l = lock(&self.listed);
        l.asked = Some(Instant::now());
        l.program_checked = l.asked;
        true
    }

    /// Asks the program for its list. No answer leaves the list as it was, and the next try waits longer.
    pub(crate) fn ask(&self, how: impl FnOnce(PathBuf) -> (Models, Efforts)) {
        let exe = (self.find)();
        let program = fingerprint(exe.clone());
        let (models, efforts) = exe.map(how).unwrap_or_default();
        let mut l = lock(&self.listed);
        l.asked = Some(Instant::now());
        l.program_checked = l.asked;
        if models.is_empty() {
            l.failures = l.failures.saturating_add(1);
        } else {
            *l = Listed { models, efforts, failures: 0, program, ..*l };
        }
        self.loading.set(false);
    }

    /// Time to try again for a list that is still empty.
    pub(crate) fn missing(&self) -> bool {
        let l = lock(&self.listed);
        l.models.is_empty() && refresh_due(true, l.asked.map(|t| t.elapsed().as_secs()), l.failures, false)
    }

    /// Time to ask again: with a growing pause while the list is empty, every 5 minutes once there is one, and within
    /// about 30 seconds of the program being replaced on disk.
    pub(crate) fn due(&self) -> bool {
        let (empty, elapsed, failures, look, before) = {
            let mut l = lock(&self.listed);
            let empty = l.models.is_empty();
            let elapsed = l.asked.map(|t| t.elapsed().as_secs());
            let look = !empty
                && elapsed.is_some_and(|e| (BINARY_CHECK_SECS..REFRESH_TTL_SECS).contains(&e))
                && l.program_checked.is_none_or(|t| t.elapsed().as_secs() >= BINARY_CHECK_SECS);
            if look { l.program_checked = Some(Instant::now()); }
            (empty, elapsed, l.failures, look, if look { l.program.clone() } else { None })
        };
        refresh_due(empty, elapsed, failures, look && fingerprint((self.find)()) != before)
    }
}
