//! The small helpers nearly every file uses: `use crate::prelude::*;`

use std::{
    borrow::Cow,
    collections::{BTreeMap, HashMap, HashSet},
    ffi::{OsStr, OsString},
    fmt::Display,
    fs,
    iter::Filter,
    ops::Deref,
    path::Path,
    sync::{Mutex, MutexGuard, OnceLock},
};

use regex::Regex;
use serde_json::{Map, Value};

pub(crate) use crate::store_util::err_json;

/// Leaves the function with an error in words, written like `format!`.
macro_rules! bail {
    ($($words:tt)*) => { return Err(format!($($words)*).into()) };
}
pub(crate) use bail;

/// What the mutex holds, also when a thread panicked while it had it.
pub(crate) fn lock<T: ?Sized>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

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
    fn str_err(self) -> Result<T, String>;
    /// The error after what was being done: "Could not write the file: No space left on device".
    fn context(self, doing: &str) -> Result<T, String>;
}

impl<T, E: Display> InWords<T> for Result<T, E> {
    fn str_err(self) -> Result<T, String> { self.map_err(|e| e.to_string()) }
    fn context(self, doing: &str) -> Result<T, String> { self.map_err(|e| format!("{doing}: {e}")) }
}

/// Fields of a JSON object that may be missing or of another type.
pub(crate) trait Fields {
    fn field(&self, key: &str) -> Option<&Value>;
    fn str(&self, key: &str) -> Option<&str> { self.field(key).and_then(Value::as_str) }
    /// The text, or "".
    fn text(&self, key: &str) -> &str { self.str(key).unwrap_or("") }
    /// The trimmed text, if there is any.
    fn filled(&self, key: &str) -> Option<&str> { self.str(key).map(str::trim).nonempty() }
    fn owned(&self, key: &str) -> Option<String> { self.str(key).map(str::to_string) }
    fn flag(&self, key: &str) -> bool { self.field(key).and_then(Value::as_bool).unwrap_or(false) }
    fn uint(&self, key: &str) -> u64 { self.field(key).and_then(Value::as_u64).unwrap_or(0) }
    fn float(&self, key: &str) -> f64 { self.field(key).and_then(Value::as_f64).unwrap_or(0.0) }
    /// The list's items, or none.
    fn items(&self, key: &str) -> std::slice::Iter<'_, Value> { self.field(key).and_then(Value::as_array).map_or(&[][..], Vec::as_slice).iter() }
}

impl Fields for Value {
    fn field(&self, key: &str) -> Option<&Value> { self.get(key) }
}

impl Fields for Map<String, Value> {
    fn field(&self, key: &str) -> Option<&Value> { self.get(key) }
}

pub(crate) trait SetField {
    fn set(&mut self, key: &str, value: Value);
}

impl SetField for Map<String, Value> {
    fn set(&mut self, key: &str, value: Value) { self.insert(key.into(), value); }
}

pub(crate) trait HasAny {
    fn has_any(&self) -> bool;
}

macro_rules! has_any {
    ($([$($p:ident),*] $t:ty;)+) => { $(impl<$($p),*> HasAny for $t { fn has_any(&self) -> bool { !self.is_empty() } })+ };
}
has_any!([] str; [] String; [] Cow<'_, str>; [] OsString; [T] [T]; [T] Vec<T>; [] Map<String, Value>; [K, V, S] HashMap<K, V, S>; [K, V] BTreeMap<K, V>; [T, S] HashSet<T, S>;);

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

type Keep<I> = Filter<I, fn(&<I as Iterator>::Item) -> bool>;

pub(crate) trait DropEmptyItems: Iterator + Sized {
    fn nonempty(self) -> Keep<Self> where Self::Item: HasAny { self.filter(HasAny::has_any) }
    fn nonblank(self) -> Keep<Self> where Self::Item: AsRef<str> { self.filter(|x| !x.as_ref().trim().is_empty()) }
}

impl<I: Iterator> DropEmptyItems for I {}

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
