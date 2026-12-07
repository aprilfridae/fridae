//! Files the user pastes, drops or picks, and pictures shown in the chat.

use std::{
    collections::HashMap, fs, io::{Cursor, Read},
    sync::{LazyLock, Mutex, atomic::{AtomicUsize, Ordering}},
};

use base64::Engine;
use regex::Regex;
use serde_json::{Value, json};

use crate::paths;

const MAX_BYTES: usize = 30_000_000;
const IMAGE_EXT: [&str; 9] = [".png", ".jpg", ".jpeg", ".webp", ".bmp", ".gif", ".tga", ".tif", ".tiff"];
const OFFICE_EXT: [&str; 5] = [".docx", ".pptx", ".xlsx", ".odt", ".rtf"];
const UNPACKED_MAX: u64 = 200_000_000;
const TOO_BIG_UNPACKED: &str = "it unpacks to far more than a document holds";
const MOST_PICTURES: usize = 8;

/// Saved attachment metadata passed to the agent.
#[derive(Clone)]
pub struct Info { pub name: String, pub kind: String, pub label: String, pub read: String, pub note: String }

static ATT: Mutex<Option<HashMap<String, Info>>> = Mutex::new(None);
static COUNT: AtomicUsize = AtomicUsize::new(0);
static IMG_COUNT: AtomicUsize = AtomicUsize::new(0);

fn remember(info: &Info) { ATT.lock().unwrap().get_or_insert_with(HashMap::new).insert(info.name.clone(), info.clone()); }

/// Details of a saved attachment, if the file is still a regular file inside `work/attachments`.
pub fn info(name: &str) -> Option<Info> {
    let mut parts = std::path::Path::new(name).components();
    if !matches!((parts.next(), parts.next()), (Some(std::path::Component::Normal(_)), None)) || name.contains(['/', '\\']) {
        return None;
    }
    let path = paths::work("attachments").join(name);
    if !fs::symlink_metadata(&path).is_ok_and(|m| m.is_file()) { return None; }
    if let Some(i) = ATT.lock().unwrap().as_ref().and_then(|m| m.get(name).cloned()) { return Some(i); }
    let kind = if name.to_lowercase().ends_with(".png") { "image" } else { "doc" };
    Some(Info { name: name.into(), kind: kind.into(), label: name.into(), read: path.display().to_string(), note: "file".into() })
}

/// Decode a base64 string or `data:` URL into non-empty bytes.
pub fn decode(data: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::STANDARD.decode(data.rsplit(',').next().unwrap_or("").trim()).ok().filter(|b| !b.is_empty())
}

fn write_chat_png(img: &image::DynamicImage, rgba: bool) -> Option<String> {
    let dir = paths::work("chat-images");
    fs::create_dir_all(&dir).ok()?;
    let name = format!("{}-{:03}.png", paths::stamp(), IMG_COUNT.fetch_add(1, Ordering::SeqCst) + 1);
    let path = dir.join(&name);
    if rgba { img.to_rgba8().save(path).ok()? } else { img.save(path).ok()? };
    Some(format!("/img/{name}"))
}

/// Write an image to `work/chat-images` and return its `/img/...` URL.
pub fn save_chat_image(bytes: &[u8]) -> Option<String> { write_chat_png(&image::load_from_memory(bytes).ok()?, false) }
pub fn save_chat_image_b64(data: &str) -> Option<String> { save_chat_image(&decode(data)?) }

/// Copy local markdown images referenced in `text` (up to `MOST_PICTURES`) into `chat-images`.
pub fn pictures_in(text: &str, workspace: Option<&std::path::Path>) -> serde_json::Map<String, Value> {
    static PIC_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"!\[(?:\\.|[^\]\\])*\]\((?:<([^>\n]+)>|([^)\s]+))\)").unwrap());
    let mut out = serde_json::Map::new();
    if !text.contains("![") { return out; }
    for c in PIC_RE.captures_iter(text) {
        if out.len() >= MOST_PICTURES { break; }
        let Some(raw) = c.get(1).or_else(|| c.get(2)).map(|m| m.as_str().trim()) else { continue };
        if out.contains_key(raw) { continue; }
        if let Some(url) = local_picture(raw).and_then(|p| copy_picture(&p, workspace)) {
            out.insert(raw.to_string(), json!(url));
        }
    }
    out
}

fn local_picture(raw: &str) -> Option<String> {
    let mut u = raw;
    if let Some(rest) = u.strip_prefix("file://").or_else(|| u.strip_prefix("FILE://")) {
        u = rest.strip_prefix("localhost").unwrap_or(rest);
        if !u.starts_with('/') { return None; }
    }
    let mut path = percent_decoded(u.split(['?', '#']).next().unwrap_or(""));
    if path.len() > 3 && path.starts_with('/') && path.as_bytes()[1].is_ascii_alphabetic() && &path[2..3] == ":" {
        path.remove(0);
    }
    let lower = path.to_lowercase();
    (IMAGE_EXT.iter().any(|e| lower.ends_with(e)) && paths::on_local_disk(&path)).then_some(path)
}

fn percent_decoded(s: &str) -> String {
    let (b, mut out, mut i) = (s.as_bytes(), Vec::with_capacity(s.len()), 0);
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        if b[i] == b'%' && i + 2 < b.len() && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
            out.push((h * 16 + l) as u8);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn allowed_picture_path(path: &str, workspace: Option<&std::path::Path>) -> Option<std::path::PathBuf> {
    let canon = fs::canonicalize(path).ok()?;
    for secret in paths::app_secrets() {
        if canon.starts_with(&secret) || fs::canonicalize(&secret).is_ok_and(|sc| canon.starts_with(&sc)) { return None; }
    }
    let allowed = workspace.into_iter().map(std::path::Path::to_path_buf)
        .chain(std::iter::once(paths::PATHS.work.clone()))
        .chain(["attachments", "chat-images", "shots", "renders", "tool-output"].into_iter().map(paths::work))
        .filter_map(|p| fs::canonicalize(p).ok())
        .any(|r| canon.starts_with(r));
    allowed.then_some(canon)
}

fn copy_picture(path: &str, workspace: Option<&std::path::Path>) -> Option<String> {
    let canon = allowed_picture_path(path, workspace)?;
    fs::metadata(&canon).ok().filter(|m| m.is_file() && m.len() as usize <= MAX_BYTES)?;
    let mut img = image::load_from_memory(&fs::read(&canon).ok()?).ok()?;
    if img.width().max(img.height()) > 2400 { img = img.thumbnail(2400, 2400); }
    write_chat_png(&img, true)
}

/// Store a pasted, dropped or picked base64 attachment. Returns `{"name", "kind", "label"}`.
pub fn save_attachment(data: &str, filename: Option<&str>) -> Option<Value> { save_raw(decode(data)?, filename) }

/// Attach a local file path dropped on the window.
#[cfg_attr(windows, allow(dead_code))]
pub fn attach_path(path: &std::path::Path) -> Value {
    let label = paths::base_name(&path.display().to_string());
    let refuse = |why: &str| json!({"ok": false, "label": label, "error": why});
    if fs::metadata(path).map(|m| m.len()).unwrap_or(0) as usize > MAX_BYTES {
        return refuse(&format!("{label} is over 30 MB."));
    }
    match fs::read(path).ok().and_then(|raw| save_raw(raw, Some(&label))) {
        Some(mut got) => { got["ok"] = json!(true); got }
        None => refuse(&format!("Could not attach {label}.")),
    }
}

fn save_raw(raw: Vec<u8>, filename: Option<&str>) -> Option<Value> {
    let raw = Some(raw).filter(|r| !r.is_empty() && r.len() <= MAX_BYTES)?;
    let dir = paths::work("attachments");
    fs::create_dir_all(&dir).ok()?;
    let stamp = format!("{}-{:02}", paths::stamp(), COUNT.fetch_add(1, Ordering::SeqCst) + 1);
    let filename = filename.map(|f| paths::base_name(f).trim().to_string()).filter(|f| !f.is_empty());
    let label = filename.clone().unwrap_or_else(|| "pasted image".to_string());
    let ext = label.rfind('.').map(|i| label[i..].to_lowercase()).unwrap_or_default();

    if filename.is_none() || IMAGE_EXT.contains(&ext.as_str()) {
        if let Ok(mut img) = image::load_from_memory(&raw) {
            if img.width().max(img.height()) > 2400 { img = img.thumbnail(2400, 2400); }
            let name = format!("{stamp}.png");
            let path = dir.join(&name);
            if img.to_rgba8().save(&path).is_ok() {
                remember(&Info { name: name.clone(), kind: "image".into(), label: label.clone(), read: path.display().to_string(), note: "image".into() });
                return Some(json!({"name": name, "kind": "image", "label": label}));
            }
        }
        if filename.is_none() { return None; }
    }

    static SAFE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^A-Za-z0-9._ -]+").unwrap());
    let safe = SAFE_RE.replace_all(&label, "_");
    let safe: String = safe.chars().rev().take(80).collect::<Vec<_>>().into_iter().rev().collect();
    let name = format!("{stamp}-{}", if safe.is_empty() { "file" } else { &safe });
    let path = dir.join(&name);
    fs::write(&path, &raw).ok()?;
    let shown = path.display().to_string();
    let mut info = Info { name: name.clone(), kind: "doc".into(), label: label.clone(), read: shown.clone(), note: "document".into() };
    if OFFICE_EXT.contains(&ext.as_str()) {
        match extract_office_text(&raw, &ext) {
            Ok(text) if fs::write(format!("{shown}.txt"), &text).is_ok() => {
                info.read = format!("{shown}.txt");
                info.note = format!("text extracted from {label}; the original file is at {shown}");
            }
            _ => info.note = format!("{label} could not be converted to text; it cannot be read directly"),
        }
    } else if ext == ".pdf" {
        info.note = format!("PDF document {label}");
    } else {
        let sample = &raw[..raw.len().min(4096)];
        let looks_text = !sample.contains(&0) || sample.starts_with(&[0xff, 0xfe]) || sample.starts_with(&[0xfe, 0xff]);
        info.note = if looks_text { format!("document {label}") } else { format!("binary file {label}: it cannot be read as text, so say so if its contents matter") };
    }
    remember(&info);
    Some(json!({"name": name, "kind": "doc", "label": label}))
}

static UNESCAPE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"&(#x[0-9a-fA-F]+|#[0-9]+|amp|lt|gt|quot|apos);").unwrap());
static LAST_NUM_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d+").unwrap());
static DOCX_PARA_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"</(?:w:p)>").unwrap());
static DOCX_TEXT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<(?:w:t)(?:\s[^>]*)?>([^<]*)").unwrap());
static ODT_PARA_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"</(?:text:p|text:h)>").unwrap());
static ODT_TEXT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<(?:text:p|text:h|text:span)(?:\s[^>]*)?>([^<]*)").unwrap());
static PPTX_PARA_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"</(?:a:p)>").unwrap());
static PPTX_TEXT_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<(?:a:t)(?:\s[^>]*)?>([^<]*)").unwrap());
static RTF_PARD_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\pard?\b").unwrap());
static RTF_HEX_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\'[0-9a-f]{2}").unwrap());
static RTF_CTRL_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\[a-zA-Z]+-?\d* ?").unwrap());
static SLIDE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^ppt/slides/slide\d+\.xml$").unwrap());
static XLSX_T_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<t[^>]*>([^<]*)</t>").unwrap());
static XLSX_SI_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<si>(.*?)</si>").unwrap());
static XLSX_SHEET_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^xl/worksheets/sheet\d+\.xml$").unwrap());
static XLSX_ROW_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<row[^>]*>(.*?)</row>").unwrap());
static XLSX_CELL_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<c([^>]*)>(.*?)</c>").unwrap());
static XLSX_V_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<v>([^<]*)</v>").unwrap());

fn unescape(s: &str) -> String {
    UNESCAPE_RE.replace_all(s, |c: &regex::Captures| {
        let e = &c[1];
        let ch = match e {
            "amp" => Some('&'), "lt" => Some('<'), "gt" => Some('>'), "quot" => Some('"'), "apos" => Some('\''),
            _ if e.starts_with("#x") => u32::from_str_radix(&e[2..], 16).ok().and_then(char::from_u32),
            _ => e[1..].parse::<u32>().ok().and_then(char::from_u32),
        };
        ch.map(String::from).unwrap_or_else(|| c[0].to_string())
    }).to_string()
}

fn xml_text_re(xml: &str, para: &Regex, text: &Regex) -> String {
    let lines: Vec<String> = para.split(xml).map(|p| text.captures_iter(p).map(|c| c[1].to_string()).collect()).collect();
    unescape(&lines.join("\n"))
}

fn last_number(s: &str) -> u32 { LAST_NUM_RE.find_iter(s).last().and_then(|m| m.as_str().parse().ok()).unwrap_or(0) }

fn extract_office_text(raw: &[u8], ext: &str) -> Result<String, String> {
    if ext == ".rtf" {
        let text: String = raw.iter().map(|&b| b as char).collect();
        let text = RTF_PARD_RE.replace_all(&text, "\n");
        let text = RTF_HEX_RE.replace_all(&text, "");
        let text = RTF_CTRL_RE.replace_all(&text, "");
        return Ok(text.replace(['{', '}'], "").trim().to_string());
    }
    let mut zip = zip::ZipArchive::new(Cursor::new(raw)).map_err(|e| e.to_string())?;
    let names: Vec<String> = zip.file_names().filter_map(|n| n.ok().map(|c| c.to_string())).collect();
    let mut left = UNPACKED_MAX;
    let mut part = |name: &str| -> Result<String, String> {
        let mut bytes = Vec::new();
        zip.by_name(name).map_err(|e| e.to_string())?.take(left + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        left = left.checked_sub(bytes.len() as u64).ok_or(TOO_BIG_UNPACKED)?;
        Ok(String::from_utf8_lossy(&bytes).to_string())
    };
    match ext {
        ".docx" => Ok(xml_text_re(&part("word/document.xml")?, &DOCX_PARA_RE, &DOCX_TEXT_RE)),
        ".odt" => Ok(xml_text_re(&part("content.xml")?, &ODT_PARA_RE, &ODT_TEXT_RE)),
        ".pptx" => {
            let mut slides: Vec<&String> = names.iter().filter(|n| SLIDE_RE.is_match(n)).collect();
            slides.sort_by_key(|n| last_number(n));
            let mut parts = Vec::new();
            for (k, n) in slides.iter().enumerate() {
                parts.push(format!("--- Slide {} ---\n{}", k + 1, xml_text_re(&part(n)?, &PPTX_PARA_RE, &PPTX_TEXT_RE)));
            }
            Ok(parts.join("\n\n"))
        }
        ".xlsx" => {
            let shared: Vec<String> = if names.iter().any(|n| n == "xl/sharedStrings.xml") {
                XLSX_SI_RE.captures_iter(&part("xl/sharedStrings.xml")?)
                    .map(|si| unescape(&XLSX_T_RE.captures_iter(&si[1]).map(|c| c[1].to_string()).collect::<String>()))
                    .collect()
            } else { Vec::new() };
            let mut sheets: Vec<&String> = names.iter().filter(|n| XLSX_SHEET_RE.is_match(n)).collect();
            sheets.sort();
            let (mut parts, mut out_left) = (Vec::new(), UNPACKED_MAX);
            for (k, n) in sheets.iter().enumerate() {
                let xml = part(n)?;
                let mut rows = Vec::new();
                for row in XLSX_ROW_RE.captures_iter(&xml).take(2000) {
                    let mut cells = Vec::new();
                    for c in XLSX_CELL_RE.captures_iter(&row[1]) {
                        let (attrs, inner) = (&c[1], &c[2]);
                        let mut val = XLSX_V_RE.captures(inner).or_else(|| XLSX_T_RE.captures(inner)).map(|m| m[1].to_string()).unwrap_or_default();
                        if attrs.contains("t=\"s\"") && let Some(s) = val.parse::<usize>().ok().and_then(|i| shared.get(i)) {
                            val = s.clone();
                        }
                        let val = unescape(&val);
                        out_left = out_left.checked_sub(val.len() as u64 + 1).ok_or(TOO_BIG_UNPACKED)?;
                        cells.push(val);
                    }
                    rows.push(cells.join("\t"));
                }
                parts.push(format!("--- Sheet {} ---\n{}", k + 1, rows.join("\n")));
            }
            Ok(parts.join("\n\n"))
        }
        _ => Ok(String::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// A .docx whose one part unpacks to `size` bytes of the same letter.
    fn docx(size: usize) -> Vec<u8> {
        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let deflate = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        z.start_file("word/document.xml", deflate).unwrap();
        z.write_all(b"<w:p><w:t>").unwrap();
        let chunk = vec![b'a'; 1 << 20];
        let mut left = size;
        while left > 0 {
            let n = left.min(chunk.len());
            z.write_all(&chunk[..n]).unwrap();
            left -= n;
        }
        z.write_all(b"</w:t></w:p>").unwrap();
        z.finish().unwrap().into_inner()
    }

    #[test]
    fn a_sheet_that_repeats_one_long_string_is_not_read_past_the_limit() {
        let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let deflate = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        z.start_file("xl/sharedStrings.xml", deflate).unwrap();
        // one shared string of 1 MB, named by 2000 rows of 120 cells: 240 GB if every copy were made
        z.write_all(format!("<sst><si><t>{}</t></si></sst>", "b".repeat(1 << 20)).as_bytes()).unwrap();
        z.start_file("xl/worksheets/sheet1.xml", deflate).unwrap();
        let row = format!("<row>{}</row>", "<c t=\"s\"><v>0</v></c>".repeat(120));
        z.write_all(format!("<worksheet><sheetData>{}</sheetData></worksheet>", row.repeat(2000)).as_bytes()).unwrap();
        let xlsx = z.finish().unwrap().into_inner();
        assert!(xlsx.len() < 1_000_000, "small packed");
        assert_eq!(extract_office_text(&xlsx, ".xlsx").unwrap_err(), TOO_BIG_UNPACKED);
    }

    #[test]
    fn an_office_file_that_unpacks_to_too_much_is_not_read() {
        assert_eq!(extract_office_text(&docx(10), ".docx").unwrap().trim(), "aaaaaaaaaa");
        let bomb = docx(UNPACKED_MAX as usize + 1);
        assert!(bomb.len() < 1_000_000, "small packed");
        assert_eq!(extract_office_text(&bomb, ".docx").unwrap_err(), TOO_BIG_UNPACKED);
    }

    #[test]
    fn an_attachment_is_only_ever_a_file_in_the_attachments_folder() {
        for bad in ["../config.json", "a/b.txt", "..", ".", "/etc/hosts", "", "x\\y.txt"] {
            assert!(info(bad).is_none(), "{bad}");
        }
    }

    /// A small real picture in a folder of its own (with a space in its name), for `pictures_in`.
    fn a_picture(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("fridae-pics {}", paths::random_hex(4)));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        image::RgbaImage::from_pixel(3, 2, image::Rgba([200, 40, 40, 255])).save(&path).unwrap();
        path
    }

    #[test]
    fn pictures_an_ai_shows_are_copied_where_the_page_can_show_them() {
        let pic = a_picture("shot.png");
        let p = pic.display().to_string().replace('\\', "/");
        let spaced = format!("<{p}>");
        let as_file = format!("file://{}{}", if p.starts_with('/') { "" } else { "/" }, p.replace(' ', "%20"));
        let text = format!("Here it is:\n\n![The menu]({spaced})\n\nAgain: ![again]({as_file}) and ![same]({spaced}).");
        let got = pictures_in(&text, pic.parent());
        assert_eq!(got.len(), 2, "{got:?}");
        for key in [p.as_str(), as_file.as_str()] {
            let url = got[key].as_str().unwrap();
            let name = url.strip_prefix("/img/").unwrap();
            let kept = image::open(paths::work("chat-images").join(name)).unwrap();
            assert_eq!((kept.width(), kept.height()), (3, 2));
        }
        // Outside workspace (None) and outside PATHS.work must be rejected
        assert!(pictures_in(&text, None).is_empty());
    }

    #[test]
    fn only_pictures_on_this_computer_are_shown() {
        let pic = a_picture("notes.png");
        let p = pic.display().to_string().replace('\\', "/");
        let not_a_picture = pic.with_extension("txt");
        fs::write(&not_a_picture, b"hi").unwrap();
        let fake = pic.with_file_name("fake.png");
        fs::write(&fake, b"not a png").unwrap();
        let text = format!(
            "[a link, not a picture](<{p}>) ![web](https://example.com/a.png) ![share](//host/share/a.png) \
             ![remote](file://host/share/a.png) ![text](<{}>) ![missing](<{}>) ![broken](<{}>) ![relative](shots/a.png)",
            not_a_picture.display(),
            pic.with_file_name("gone.png").display(),
            fake.display()
        );
        assert!(pictures_in(&text, pic.parent()).is_empty(), "{:?}", pictures_in(&text, pic.parent()));
        assert!(pictures_in("no pictures here", pic.parent()).is_empty());
    }

    #[test]
    fn a_picture_path_is_read_as_a_link_writes_it() {
        assert_eq!(percent_decoded("/a/My%20Shots/x%2Fy.png%"), "/a/My Shots/x/y.png%");
        assert_eq!(percent_decoded("%zz%4"), "%zz%4");
        #[cfg(unix)]
        {
            assert_eq!(local_picture("file:///Users/a/My%20Shots/x.PNG#L3").as_deref(), Some("/Users/a/My Shots/x.PNG"));
            assert_eq!(local_picture("file://localhost/tmp/x.jpg").as_deref(), Some("/tmp/x.jpg"));
            assert_eq!(local_picture("/tmp/x.svg"), None);
        }
    }
}
