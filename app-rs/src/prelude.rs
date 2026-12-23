//! The names and small helpers nearly every file uses: `use crate::prelude::*;`

pub(crate) use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    env,
    ffi::{OsStr, OsString},
    fs,
    io::{self, Read, Write},
    mem,
    path::{Path, PathBuf},
    process::{self, Child, Command, Stdio},
    sync::{
        Arc, Condvar, LazyLock, Mutex, MutexGuard, OnceLock, RwLock,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        mpsc,
    },
    thread::{self, sleep},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use std::{
    borrow::{Borrow, Cow},
    fmt::Display,
    iter,
    ops::Deref,
    sync::{RwLockReadGuard, RwLockWriteGuard, atomic},
};

use regex::Regex;
pub(crate) use serde_json::{Map, Value, json};

pub(crate) use crate::{
    accounts, agents,
    paths::{self, PATHS, Start},
    projects,
    remote_common as rc,
    store_util::{clamp_chars, err_json},
};

/// What most functions here answer: an error is a sentence for whoever reads it.
pub(crate) type Result<T = (), E = String> = std::result::Result<T, E>;

/// The fields of a JSON object.
pub(crate) type Object = Map<String, Value>;

/// Leaves the function with an error in words, written like `format!`.
macro_rules! bail {
    ($($words:tt)*) => { return Err(format!($($words)*).into()) };
}
pub(crate) use bail;

/// What the mutex holds, also when a thread panicked while it had it.
pub(crate) fn lock<T: ?Sized>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }
pub(crate) fn read_lock<T: ?Sized>(l: &RwLock<T>) -> RwLockReadGuard<'_, T> { l.read().unwrap_or_else(|e| e.into_inner()) }
pub(crate) fn write_lock<T: ?Sized>(l: &RwLock<T>) -> RwLockWriteGuard<'_, T> { l.write().unwrap_or_else(|e| e.into_inner()) }

/// Waiting for a condition variable, also after a thread panicked with the mutex.
pub(crate) trait WaitFor {
    fn wait_on<'a, T>(&self, held: MutexGuard<'a, T>) -> MutexGuard<'a, T>;
    fn wait_for<'a, T>(&self, held: MutexGuard<'a, T>, at_most: Duration) -> MutexGuard<'a, T>;
}

impl WaitFor for Condvar {
    fn wait_on<'a, T>(&self, held: MutexGuard<'a, T>) -> MutexGuard<'a, T> { self.wait(held).unwrap_or_else(|e| e.into_inner()) }
    fn wait_for<'a, T>(&self, held: MutexGuard<'a, T>, at_most: Duration) -> MutexGuard<'a, T> {
        self.wait_timeout(held, at_most).unwrap_or_else(|e| e.into_inner()).0
    }
}

/// Atomics with the words of `Cell`, always in the strictest order.
pub(crate) trait Shared {
    type Of;
    fn get(&self) -> Self::Of;
    fn set(&self, to: Self::Of);
    fn replace(&self, by: Self::Of) -> Self::Of;
}

macro_rules! shared {
    ($($atomic:ident $of:ty;)+) => { $(impl Shared for atomic::$atomic {
        type Of = $of;
        fn get(&self) -> $of { self.load(Ordering::SeqCst) }
        fn set(&self, to: $of) { self.store(to, Ordering::SeqCst); }
        fn replace(&self, by: $of) -> $of { self.swap(by, Ordering::SeqCst) }
    })+ };
}
shared!(AtomicBool bool; AtomicU8 u8; AtomicU32 u32; AtomicU64 u64; AtomicUsize usize; AtomicI32 i32; AtomicI64 i64;);

pub(crate) const fn secs(n: u64) -> Duration { Duration::from_secs(n) }
pub(crate) const fn millis(n: u64) -> Duration { Duration::from_millis(n) }

/// A regular expression that is compiled the first time it is used.
pub(crate) struct Pattern(&'static str, OnceLock<Regex>);

impl Pattern {
    pub(crate) const fn new(source: &'static str) -> Self { Self(source, OnceLock::new()) }
}

impl Deref for Pattern {
    type Target = Regex;
    fn deref(&self) -> &Regex { self.1.get_or_init(|| Regex::new(self.0).unwrap()) }
}

pub(crate) fn parse_json(text: &str) -> Option<Value> { serde_json::from_str(text).ok() }

/// The JSON in a file, or nothing when it is missing or is no JSON.
pub(crate) fn read_json(path: impl AsRef<Path>) -> Option<Value> { parse_json(&fs::read_to_string(path).ok()?) }

/// An error in words, for the many calls whose own errors are only ever shown.
pub(crate) trait InWords<T> {
    fn str_err(self) -> Result<T>;
    /// The error after what was being done: "Could not write the file: No space left on device".
    fn context(self, doing: &str) -> Result<T>;
}

impl<T, E: Display> InWords<T> for Result<T, E> {
    fn str_err(self) -> Result<T> { self.map_err(|e| e.to_string()) }
    fn context(self, doing: &str) -> Result<T> { self.map_err(|e| format!("{doing}: {e}")) }
}

/// Fields of a JSON object that may be missing or of another type.
pub(crate) trait Fields {
    fn field(&self, key: &str) -> Option<&Value>;
    fn str(&self, key: &str) -> Option<&str> { self.field(key).and_then(Value::as_str) }
    /// The text, or "".
    fn text(&self, key: &str) -> &str { self.str(key).unwrap_or("") }
    /// The trimmed text, if there is any.
    fn filled(&self, key: &str) -> Option<&str> { self.str(key).trimmed() }
    fn owned(&self, key: &str) -> Option<String> { self.str(key).owned() }
    fn flag(&self, key: &str) -> bool { self.field(key).and_then(Value::as_bool).unwrap_or(false) }
    fn uint(&self, key: &str) -> u64 { self.field(key).and_then(Value::as_u64).unwrap_or(0) }
    fn float(&self, key: &str) -> f64 { self.field(key).and_then(Value::as_f64).unwrap_or(0.0) }
    /// The list's items, or none.
    fn items(&self, key: &str) -> std::slice::Iter<'_, Value> { self.field(key).and_then(Value::as_array).map_or(&[][..], Vec::as_slice).iter() }
}

impl Fields for Value {
    fn field(&self, key: &str) -> Option<&Value> { self.get(key) }
}

impl Fields for Object {
    fn field(&self, key: &str) -> Option<&Value> { self.get(key) }
}

pub(crate) trait SetField {
    fn set(&mut self, key: &str, value: Value);
}

impl SetField for Object {
    fn set(&mut self, key: &str, value: Value) { self.insert(key.into(), value); }
}

pub(crate) trait HasAny {
    fn has_any(&self) -> bool;
}

macro_rules! has_any {
    ($([$($p:ident),*] $t:ty;)+) => { $(impl<$($p),*> HasAny for $t { fn has_any(&self) -> bool { !self.is_empty() } })+ };
}
has_any!([] str; [] String; [] Cow<'_, str>; [] OsString; [T] [T]; [T] Vec<T>; [] Object; [K, V, S] HashMap<K, V, S>; [K, V] BTreeMap<K, V>; [T, S] HashSet<T, S>;);

impl<T: HasAny + ?Sized> HasAny for &T {
    fn has_any(&self) -> bool { (**self).has_any() }
}

/// `nonempty` drops what holds nothing, `nonblank` also text that is only white space.
pub(crate) trait DropEmpty<T> {
    fn nonempty(self) -> Self where T: HasAny;
    fn nonblank(self) -> Self where T: AsRef<str>;
}

impl<T> DropEmpty<T> for Option<T> {
    fn nonempty(self) -> Self where T: HasAny { self.filter(HasAny::has_any) }
    fn nonblank(self) -> Self where T: AsRef<str> { self.filter(|x| !x.as_ref().trim().is_empty()) }
}

type Keep<I> = iter::Filter<I, fn(&<I as Iterator>::Item) -> bool>;

pub(crate) trait DropEmptyItems: Iterator + Sized {
    fn nonempty(self) -> Keep<Self> where Self::Item: HasAny { self.filter(HasAny::has_any) }
    fn nonblank(self) -> Keep<Self> where Self::Item: AsRef<str> { self.filter(|x| !x.as_ref().trim().is_empty()) }
}

impl<I: Iterator> DropEmptyItems for I {}

pub(crate) trait SomeText {
    fn owned(self) -> Option<String>;
    /// Without the white space around it, if anything is left.
    fn trimmed(self) -> Self;
}

impl SomeText for Option<&str> {
    fn owned(self) -> Option<String> { self.map(str::to_string) }
    fn trimmed(self) -> Self { self.map(str::trim).nonempty() }
}

/// The same for a list of texts.
pub(crate) trait Texts<'a>: Iterator<Item = &'a str> + Sized {
    fn owned(self) -> iter::Map<Self, fn(&'a str) -> String> { self.map(str::to_string) }
    fn trimmed(self) -> Keep<iter::Map<Self, fn(&'a str) -> &'a str>> { self.map(str::trim as fn(&'a str) -> &'a str).nonempty() }
}

impl<'a, I: Iterator<Item = &'a str>> Texts<'a> for I {}

pub(crate) trait Joined: Iterator + Sized {
    fn joined(self, between: &str) -> String where Self::Item: Borrow<str> { self.collect::<Vec<_>>().join(between) }
}

impl<I: Iterator> Joined for I {}

/// Whether a text is made of nothing but these (an empty one is).
pub(crate) trait MadeOf {
    fn is_digits(&self) -> bool;
    fn is_hex(&self) -> bool;
    /// ASCII letters, digits and the signs in `also`.
    fn is_plain(&self, also: &str) -> bool;
}

impl MadeOf for str {
    fn is_digits(&self) -> bool { self.bytes().all(|b| b.is_ascii_digit()) }
    fn is_hex(&self) -> bool { self.bytes().all(|b| b.is_ascii_hexdigit()) }
    fn is_plain(&self, also: &str) -> bool { self.bytes().all(|b| b.is_ascii_alphanumeric() || also.as_bytes().contains(&b)) }
}

/// A path or a file name as text.
pub(crate) trait PathText {
    fn shown(&self) -> String;
}

impl PathText for Path {
    fn shown(&self) -> String { self.to_string_lossy().into_owned() }
}

impl PathText for OsStr {
    fn shown(&self) -> String { self.to_string_lossy().into_owned() }
}

/// The last part of a path, or its ending, when it is Unicode.
pub(crate) trait PathParts {
    fn name_text(&self) -> Option<&str>;
    fn ending(&self) -> Option<&str>;
}

impl PathParts for Path {
    fn name_text(&self) -> Option<&str> { self.file_name()?.to_str() }
    fn ending(&self) -> Option<&str> { self.extension()?.to_str() }
}

/// What a program is given to read and where what it says goes.
pub(crate) trait Pipes {
    /// Nothing to read; this program reads what it says.
    fn captured(&mut self) -> &mut Self;
    /// Nothing to read, and nobody listens.
    fn silent(&mut self) -> &mut Self;
}

impl Pipes for Command {
    fn captured(&mut self) -> &mut Self { self.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()) }
    fn silent(&mut self) -> &mut Self { self.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()) }
}
