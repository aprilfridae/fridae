//! Per-request usage in the manager's existing private state. Totals grow from turn
//! events, never by summing chat histories (a chat can change hands).
use super::*;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Total {
    turns: u64,
    reported: f64,
    estimated: f64,
    unknown: u64,
}
impl Total {
    fn turn(line: &Value) -> Self {
        let mut t = Self {
            turns: 1,
            ..Default::default()
        };
        match line["cost"].as_f64().filter(|v| v.is_finite() && *v >= 0.) {
            Some(v) if line["cost_estimated"] == true => t.estimated = v,
            Some(v) => t.reported = v,
            None => t.unknown = 1,
        }
        t
    }
    fn add(&mut self, t: &Self) {
        self.turns += t.turns;
        self.reported += t.reported;
        self.estimated += t.estimated;
        self.unknown += t.unknown;
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Bill {
    pub request: String,
    total: Total,
    attempts: Vec<Total>,
    pub starts: u64,
}
impl Bill {
    pub fn begin(&mut self) {
        self.starts += 1;
        if self.attempts.len() >= 20 {
            self.attempts.remove(0);
        }
        self.attempts.push(Total::default());
    }
    pub fn charge(&mut self, t: &Total) {
        if self.attempts.is_empty() {
            self.begin();
        }
        self.attempts.last_mut().unwrap().add(t);
        self.total.add(t);
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    usd: f64,
    attempts: u64,
    minutes: u64,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Request {
    id: String,
    pub(super) at: f64,
    total: Total,
    starts: u64,
    routine: String,
    run: String,
}
impl Limits {
    fn check(&self, r: &Request) -> Option<String> {
        let reason = if self.attempts > 0 && r.starts >= self.attempts {
            "worker attempt"
        } else if self.usd > 0. && r.total.reported + r.total.estimated >= self.usd {
            "API value"
        } else if self.minutes > 0 && paths::now_secs() - r.at >= self.minutes as f64 * 60. {
            "elapsed time"
        } else {
            return None;
        };
        Some(format!(
            "Request {reason} limit reached. Raise or clear the limit in Bot settings to start more work."
        ))
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Ledger {
    pub limits: Limits,
    pub current: String,
    pub requests: Vec<Request>,
}
impl Ledger {
    fn active(&mut self) -> String {
        if self.current.is_empty() {
            self.open("", "");
        }
        self.current.clone()
    }
    pub fn open(&mut self, run: &str, routine: &str) {
        self.current = paths::random_hex(8);
        self.requests.push(Request {
            id: self.current.clone(),
            at: paths::now_secs(),
            run: run.into(),
            routine: clamp_chars(routine, 80),
            ..Default::default()
        });
    }
    fn get(&mut self, id: &str) -> Option<&mut Request> {
        self.requests.iter_mut().find(|r| r.id == id)
    }
    pub fn hold(&self, job: &Job) -> Option<String> {
        let key = if job.bill.request.is_empty() {
            &self.current
        } else {
            &job.bill.request
        };
        self.requests
            .iter()
            .find(|r| &r.id == key)
            .and_then(|r| self.limits.check(r))
    }
    pub fn begin(&mut self, job: &mut Job) {
        if job.bill.request.is_empty() {
            job.bill.request = self.active();
        }
        job.bill.begin();
        if let Some(r) = self.get(&job.bill.request) {
            r.starts += 1;
        }
    }
    pub fn register(&mut self, job: &mut Job) {
        job.bill.request = self.active();
        if !job.own.is_empty() {
            self.begin(job);
            self.charge(job, &Total::turn(&Value::Null));
        }
    }
    fn charge(&mut self, job: &mut Job, t: &Total) {
        if job.bill.request.is_empty() {
            self.register(job);
        }
        if job.bill.starts == 0 {
            self.begin(job);
        }
        job.bill.charge(t);
        if let Some(r) = self.get(&job.bill.request) {
            r.total.add(t);
        }
    }
    pub fn trim(&mut self, jobs: &[Job]) {
        while self.requests.len() > MOST_JOBS {
            let Some(i) = self
                .requests
                .iter()
                .position(|r| r.id != self.current && !jobs.iter().any(|j| j.bill.request == r.id))
            else {
                break;
            };
            self.requests.remove(i);
        }
    }
}

/// Totals from paired computers are cumulative. Apply the difference once under the
/// same lock as the worker's report counter, even when several reports were missed.
pub(super) fn remote(ledger: &mut Ledger, job: &mut Job, snapshot: &Value) {
    let Ok(b) = serde_json::from_value::<Bill>(snapshot.clone()) else {
        return;
    };
    let old = &job.bill.total;
    let new = &b.total;
    if new.turns < old.turns
        || new.unknown < old.unknown
        || new.estimated < old.estimated
        || new.reported < old.reported
    {
        return;
    }
    if let Some(r) = ledger.get(&job.bill.request) {
        r.total.add(&Total {
            turns: new.turns - old.turns,
            reported: new.reported - old.reported,
            estimated: new.estimated - old.estimated,
            unknown: new.unknown - old.unknown,
        });
        r.starts += b.starts.saturating_sub(job.bill.starts);
    }
    job.bill.total = b.total;
    job.bill.attempts = b.attempts;
    job.bill.starts = b.starts.max(job.bill.starts);
}

pub(crate) fn routine(lead: &str, chat: &str, name: &str) {
    if let Some(m) = of_chat(lead) {
        change(&m.seat(), |m| {
            m.costs.open(if chat == lead { "" } else { chat }, name)
        });
    }
}

pub(crate) fn record(chat: &str, line: &Value) {
    if chat.is_empty() {
        return;
    }
    let mut who = chat.to_string();
    let t = Total::turn(line);
    // Helper and critic turns follow their owner. Never use project name or time proximity.
    for _ in 0..12 {
        if lent::charge(&who, &t) {
            return;
        }
        let seat = read(|all| {
            all.iter()
                .find(|m| {
                    !m.off
                        && (m.chat == who
                            || m.jobs.iter().any(|j| j.chat == who)
                            || m.costs.requests.iter().any(|r| r.run == who))
                })
                .map(Manager::seat)
        });
        if let Some(seat) = seat {
            change(&seat, |m| {
                if let Some(j) = m.jobs.iter_mut().find(|j| j.chat == who) {
                    m.costs.charge(j, &t);
                } else if m.chat == who {
                    let active = m.costs.active();
                    if let Some(r) = m.costs.get(&active) {
                        r.total.add(&t);
                    }
                } else if let Some(r) = m.costs.requests.iter_mut().find(|r| r.run == who) {
                    r.total.add(&t);
                }
            });
            return;
        }
        let Some(parent) = agents::get(&who)
            .and_then(|a| a.parent())
            .filter(|p| !p.is_empty() && p != &who)
        else {
            break;
        };
        who = parent;
    }
}

pub(super) fn set(project: &str, value: &Value) -> Result {
    let l: Limits = serde_json::from_value(value.clone())
        .map_err(|_| "Use positive numbers or leave limits blank.")?;
    if l.usd < 0. || !l.usd.is_finite() {
        bail!("API value must be positive.");
    }
    change(project, |m| m.costs.limits = l).ok_or("Bot unavailable.")?;
    pump(project);
    Ok(())
}

pub(super) fn next(m: &mut Manager) -> Option<usize> {
    for i in 0..m.jobs.len() {
        let j = &m.jobs[i];
        if j.state != WAITING || j.asleep() || !m.ready(j) || m.working(j.machine()) >= m.at_once()
        {
            continue;
        }
        if j.bill.starts == 0
            && let Some(why) = m.costs.hold(j)
        {
            m.jobs[i].note = why;
            continue;
        }
        let j = &mut m.jobs[i];
        j.note.clear();
        // Retrying a lost paired dispatch is still one worker.
        if j.bill.starts == 0 {
            m.costs.begin(j);
        }
        return Some(i);
    }
    None
}

/// Paired workers can observe a CI failure while their lead is unreachable.
/// Carry the request's remaining allowance with the dispatch, plus local usage.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Allowance {
    limits: Limits,
    issued: Request,
}
impl Allowance {
    pub fn for_job(seat: &str, j: &Job) -> Option<Self> {
        let m = of_project(seat)?;
        let issued = m
            .costs
            .requests
            .into_iter()
            .find(|r| r.id == j.bill.request)?;
        Some(Self {
            limits: m.costs.limits,
            issued,
        })
    }
    pub fn hold(&self, bill: &Bill) -> Option<String> {
        let mut used = self.issued.clone();
        used.total.add(&bill.total);
        used.starts += bill.starts.saturating_sub(1);
        self.limits.check(&used)
    }
}

/// A lead can resume an existing worker through chat_send as well as manager_send.
pub(crate) fn check_send(lead: &str, worker: &str) -> Result {
    if let Some(m) = of_chat(lead)
        && let Some(j) = m
            .jobs
            .iter()
            .find(|j| j.chat == worker && j.state != WORKING)
        && let Some(reason) = m.costs.hold(j)
    {
        return Err(reason);
    }
    Ok(())
}
