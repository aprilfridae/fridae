use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    fmt,
    fs::File,
    io::{BufReader, Read},
    path::Path,
    sync::LazyLock,
};

use regex::Regex;
use serde::de::{DeserializeSeed, Deserializer, Error, MapAccess, SeqAccess, Visitor};
use serde_json::{Value, json};

use super::{Found, Log, Thread, by_id, name_or, time_of};

const PICTURE_MOST: u64 = 20_000_000;

type Take<'a> = &'a mut dyn FnMut(Value) -> bool;

struct Each<'a>(Take<'a>);

impl<'de> DeserializeSeed<'de> for Each<'_> {
    type Value = ();
    fn deserialize<D: Deserializer<'de>>(self, d: D) -> Result<(), D::Error> { d.deserialize_any(self) }
}

impl<'de> Visitor<'de> for Each<'_> {
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { f.write_str("a list of conversations") }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        while let Some(v) = seq.next_element::<Value>()? {
            if !(self.0)(v) {
                return Err(A::Error::custom("stopped"));
            }
        }
        Ok(())
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        let mut one = serde_json::Map::new();
        while let Some(k) = map.next_key::<String>()? {
            if k == "conversations" {
                map.next_value_seed(Each(&mut *self.0))?;
            } else {
                one.insert(k, map.next_value()?);
            }
        }
        if one.contains_key("mapping") || one.contains_key("chat_messages") {
            (self.0)(Value::Object(one));
        }
        Ok(())
    }
}

fn conversations(reader: impl Read, take: Take<'_>) -> Result<(), String> {
    let mut d = serde_json::Deserializer::from_reader(BufReader::with_capacity(1 << 16, reader));
    Each(take).deserialize(&mut d).map_err(|e| format!("That file isn't a chat export Fridae can read: {e}"))
}

fn is_list(name: &str) -> bool {
    let base = name.rsplit('/').next().unwrap_or("").to_lowercase();
    base.starts_with("conversations") && base.ends_with(".json")
}

struct Pictures {
    zip: Option<zip::ZipArchive<File>>,
    names: Vec<String>,
}

impl Pictures {
    fn of(path: &Path) -> Pictures {
        let zip = File::open(path).ok().and_then(|f| zip::ZipArchive::new(f).ok());
        let names = zip.as_ref().map(|z| z.file_names().filter_map(Result::ok).map(|n| n.to_string()).collect()).unwrap_or_default();
        Pictures { zip, names }
    }

    fn save(&mut self, pointer: &str) -> Option<String> {
        let id = pointer.rsplit("//").next()?.split(['#', '?']).next().filter(|i| i.len() > 6)?;
        let name = self.names.iter().find(|n| n.contains(id))?.clone();
        let file = self.zip.as_mut()?.by_name(&name).ok()?;
        if file.size() > PICTURE_MOST {
            return None;
        }
        let mut bytes = Vec::new();
        file.take(PICTURE_MOST).read_to_end(&mut bytes).ok()?;
        crate::attach::save_chat_image(&bytes)
    }
}

/// Goes through the chats in an export, one in memory at a time, until `take` returns false. `take` gets what the chat
/// is, and a way to read what was said in it. That also saves its pictures, so it is only for a chat to keep.
pub fn each(path: &Path, take: &mut dyn FnMut(Found, &mut dyn FnMut() -> Vec<Value>) -> bool) -> Result<(), String> {
    let mut pictures = Pictures::of(path);
    let going = Cell::new(true);
    let mut one = |v: Value| {
        if let Some(t) = thread(&v, false, &mut pictures) {
            going.set(take(t.found, &mut || thread(&v, true, &mut pictures).map(|t| t.events).unwrap_or_default()));
        }
        going.get()
    };
    let file = File::open(path).map_err(|e| format!("Couldn't open that file: {e}"))?;
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("json")) {
        let read = conversations(file, &mut one);
        return if going.get() { read } else { Ok(()) };
    }
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("Couldn't open that zip: {e}"))?;
    let mut lists: Vec<String> = zip.file_names().filter_map(Result::ok).map(|n| n.to_string()).filter(|n| is_list(n)).collect();
    lists.sort();
    if lists.is_empty() {
        return Err("There are no conversations in that zip. Choose the export you got from ChatGPT or Claude.".into());
    }
    for name in lists {
        let read = conversations(zip.by_name(&name).map_err(|e| e.to_string())?, &mut one);
        if !going.get() {
            break;
        }
        read?;
    }
    Ok(())
}

pub fn list(path: &Path) -> Result<Vec<Found>, String> {
    let mut out = Vec::new();
    each(path, &mut |found, _| {
        out.push(found);
        true
    })?;
    if out.is_empty() {
        return Err("There are no chats in that file.".into());
    }
    Ok(by_id(out))
}

fn thread(v: &Value, whole: bool, pictures: &mut Pictures) -> Option<Thread> {
    if v["mapping"].is_object() {
        chatgpt(v, whole, pictures)
    } else if v["chat_messages"].is_array() {
        claude(v, whole)
    } else {
        None
    }
}

fn plain(text: &str) -> String {
    static MARKS: LazyLock<Regex> = LazyLock::new(|| Regex::new("\u{e200}[^\u{e201}]*\u{e201}|【\\d+[^】]*】").unwrap());
    MARKS.replace_all(text, "").trim().to_string()
}

fn way(mapping: &serde_json::Map<String, Value>, from: Option<&str>) -> Vec<String> {
    let newest = || mapping.iter().filter(|(_, n)| n["children"].as_array().is_none_or(Vec::is_empty)).max_by(|a, b| time_of(&a.1["message"]["create_time"]).unwrap_or(0.0).total_cmp(&time_of(&b.1["message"]["create_time"]).unwrap_or(0.0))).map(|(k, _)| k.clone());
    let mut at = from.filter(|f| mapping.contains_key(*f)).map(str::to_string).or_else(newest);
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    while let Some(id) = at {
        if !seen.insert(id.clone()) {
            break;
        }
        at = mapping.get(&id).and_then(|n| n["parent"].as_str()).map(str::to_string);
        out.push(id);
    }
    out.reverse();
    out
}

fn chatgpt(v: &Value, whole: bool, pictures: &mut Pictures) -> Option<Thread> {
    let mapping = v["mapping"].as_object()?;
    let id = v["conversation_id"].as_str().or(v["id"].as_str())?.to_string();
    let (mut log, mut first, mut call) = (Log::default(), String::new(), String::new());
    for node in way(mapping, v["current_node"].as_str()) {
        let m = &mapping[&node]["message"];
        if m.is_null() || m["metadata"]["is_visually_hidden_from_conversation"] == true {
            continue;
        }
        let content = &m["content"];
        let parts = content["parts"].as_array();
        let kind = content["content_type"].as_str().unwrap_or("");
        let text = match parts {
            Some(p) => p.iter().filter_map(|p| p.as_str().or(p["text"].as_str())).collect::<Vec<_>>().join("\n\n"),
            None => content["text"].as_str().unwrap_or("").to_string(),
        };
        let text = plain(&text);
        match m["author"]["role"].as_str() {
            Some("user") if matches!(kind, "text" | "multimodal_text") => {
                if first.is_empty() {
                    first = if text.is_empty() { "Picture".into() } else { text.clone() };
                }
                if !whole {
                    break;
                }
                let images: Vec<String> = parts.into_iter().flatten().filter_map(|p| p["asset_pointer"].as_str()).take(8).filter_map(|p| pictures.save(p)).collect();
                log.user(if text.is_empty() && images.is_empty() && kind == "multimodal_text" { "Picture" } else { &text }, images);
            }
            Some("assistant") if matches!(kind, "text" | "multimodal_text" | "code") => {
                let to = m["recipient"].as_str().unwrap_or("all");
                if to == "all" {
                    log.text(&if kind == "code" { format!("```\n{text}\n```") } else { text });
                } else {
                    call = node.clone();
                    let name = if to.starts_with("web") || to == "browser" { "WebSearch" } else { to };
                    log.tool(name, &json!({"command": text}), &call);
                }
            }
            Some("tool") if !call.is_empty() => log.tool_out(&call, &json!(text), false),
            _ => {}
        }
    }
    if first.is_empty() {
        return None;
    }
    let found = Found {
        name: name_or(v["title"].as_str().filter(|t| *t != "New chat"), &first),
        origin: "ChatGPT".into(),
        ai: "chatgpt".into(),
        project: None,
        updated: time_of(&v["update_time"]).or(time_of(&v["create_time"])).unwrap_or(0.0),
        session: None,
        id,
    };
    Some(Thread { found, events: log.finish() })
}

fn claude(v: &Value, whole: bool) -> Option<Thread> {
    let id = v["uuid"].as_str()?.to_string();
    let all = v["chat_messages"].as_array()?;
    let place: HashMap<&str, usize> = all.iter().enumerate().filter_map(|(i, m)| Some((m["uuid"].as_str()?, i))).collect();
    let mut on_way = HashSet::new();
    let mut at = all.len().checked_sub(1);
    while let Some(i) = at {
        if !on_way.insert(i) {
            break;
        }
        at = match all[i]["parent_message_uuid"].as_str() {
            Some(p) => place.get(p).copied(),
            None => i.checked_sub(1),
        };
    }
    let (mut log, mut first) = (Log::default(), String::new());
    for (_, m) in all.iter().enumerate().filter(|(i, _)| on_way.contains(i)) {
        let blocks = m["content"].as_array().filter(|c| !c.is_empty());
        let mut text = match blocks {
            Some(c) => c.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n\n"),
            None => m["text"].as_str().unwrap_or("").to_string(),
        };
        if m["sender"] == "human" {
            let files: Vec<&str> = m["attachments"].as_array().into_iter().chain(m["files"].as_array()).flatten().filter_map(|f| f["file_name"].as_str()).filter(|n| !n.is_empty()).collect();
            if !files.is_empty() {
                text = format!("{}\n\nAttached: {}", text.trim(), files.join(", "));
            }
            if first.is_empty() {
                first = text.trim().to_string();
            }
            if !whole && !first.is_empty() {
                break;
            }
            log.user(&text, Vec::new());
            continue;
        }
        let Some(blocks) = blocks else {
            log.text(&text);
            continue;
        };
        for b in blocks {
            let call = b["id"].as_str().or(b["tool_use_id"].as_str()).unwrap_or("");
            match b["type"].as_str() {
                Some("text") => log.text(b["text"].as_str().unwrap_or("")),
                Some("tool_use") => log.tool(b["name"].as_str().unwrap_or("tool"), &b["input"], call),
                Some("tool_result") => log.tool_out(b["tool_use_id"].as_str().unwrap_or(""), &b["content"], b["is_error"] == true),
                _ => {}
            }
        }
    }
    if first.is_empty() {
        return None;
    }
    let found = Found {
        name: name_or(v["name"].as_str(), &first),
        origin: "Claude".into(),
        ai: "claude".into(),
        project: None,
        updated: time_of(&v["updated_at"]).or(time_of(&v["created_at"])).unwrap_or(0.0),
        session: None,
        id,
    };
    Some(Thread { found, events: log.finish() })
}
