//! Serving a large file (a rendered promo, static UI asset, or attachment) with streaming I/O,
//! RFC-correct byte ranges, `If-Range`, `ETag`, `Last-Modified`, and `HEAD` support. The file is streamed, never read whole.

use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use tiny_http::{Header, Response, StatusCode};

pub type Streamed = Response<Box<dyn Read + Send>>;

/// Format a `SystemTime` as an HTTP-date (`IMF-fixdate`, RFC 9110 §5.6.7) with zero external crates.
pub fn http_date(t: SystemTime) -> String {
    let secs = t.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (h, m, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    // Howard Hinnant's civil_from_days (days since 1970-01-01)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if mo <= 2 { y + 1 } else { y };
    let wday = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][days.rem_euclid(7) as usize];
    let mon = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][(mo - 1) as usize];
    format!("{wday}, {d:02} {mon} {y:04} {h:02}:{m:02}:{s:02} GMT")
}

/// Strong ETag derived from mtime nanos + byte length.
pub fn file_etag(meta: &std::fs::Metadata) -> String {
    let nanos = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_nanos()).unwrap_or(0);
    format!("\"{nanos:x}-{:x}\"", meta.len())
}

/// RFC 9110 byte-range parser distinguishing malformed/multipart headers (`None` -> serve full 200) from
/// syntactically valid but unsatisfiable ranges (`Some(Err(()))` -> 416).
pub fn byte_range(header: &str, len: u64) -> Option<Result<(u64, u64), ()>> {
    let trimmed = header.trim();
    if trimmed.is_empty() {
        return None;
    }
    let spec = trimmed.strip_prefix("bytes=")?.trim();
    if spec.contains(',') {
        return None; // multipart ranges: ignore and serve full 200 per RFC 9110
    }
    let (a, b) = spec.split_once('-')?;
    let (a, b) = (a.trim(), b.trim());
    if a.is_empty() {
        let n: u64 = b.parse().ok()?;
        if n == 0 || len == 0 {
            return Some(Err(()));
        }
        return Some(Ok((len.saturating_sub(n), len - 1)));
    }
    let start: u64 = a.parse().ok()?;
    let end_opt: Option<u64> = if b.is_empty() { None } else { Some(b.parse().ok()?) };
    if len == 0 || start >= len {
        return Some(Err(()));
    }
    let end = end_opt.map(|e| e.min(len - 1)).unwrap_or(len - 1);
    if start > end {
        return Some(Err(()));
    }
    Some(Ok((start, end)))
}

/// The first and last byte (inclusive) a `Range` header asks for, in a file of `len` bytes.
/// None when it cannot be met or is not one plain byte range (the caller answers 416).
#[cfg(test)]
pub fn parse_range(header: &str, len: u64) -> Option<(u64, u64)> {
    match byte_range(header, len) {
        Some(Ok(r)) => Some(r),
        _ => None,
    }
}

fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name.as_bytes(), value.as_bytes()).unwrap()
}

fn answer(code: u16, headers: Vec<Header>, body: Box<dyn Read + Send>, len: u64) -> Streamed {
    Response::new(StatusCode(code), headers, body, Some(len as usize), None)
}

fn empty(code: u16, mut headers: Vec<Header>) -> Streamed {
    headers.push(header("Content-Type", "text/plain"));
    answer(code, headers, Box::new(std::io::empty()), 0)
}

pub fn missing() -> Streamed {
    empty(404, vec![])
}

/// The file at `path` as `ctype`: whole (200) with no `range`, else the asked-for part (206), or 416.
#[cfg(test)]
pub fn serve(path: &Path, ctype: &str, range: &str) -> Streamed {
    serve_with(path, ctype, range, "", false)
}

/// Full-featured streaming file responder with `If-Range`, `ETag`, `Last-Modified`, `nosniff`, and `HEAD`.
pub fn serve_with(path: &Path, ctype: &str, range: &str, if_range: &str, head_only: bool) -> Streamed {
    let Ok(mut file) = File::open(path) else { return missing() };
    let Ok(meta) = file.metadata() else { return missing() };
    if !meta.is_file() {
        return missing();
    }
    let len = meta.len();
    let etag = file_etag(&meta);
    let last_mod = meta.modified().ok().map(http_date);
    let mut headers = vec![
        header("Content-Type", ctype),
        header("Accept-Ranges", "bytes"),
        header("Cache-Control", "no-store"),
        header("X-Content-Type-Options", "nosniff"),
        header("ETag", &etag),
    ];
    if let Some(ref lm) = last_mod {
        headers.push(header("Last-Modified", lm));
    }
    let if_range_ok = {
        let ir = if_range.trim();
        ir.is_empty() || ir == etag || last_mod.as_deref() == Some(ir)
    };
    let parsed = if if_range_ok { byte_range(range, len) } else { None };
    match parsed {
        None => {
            if head_only {
                answer(200, headers, Box::new(std::io::empty()), len)
            } else {
                answer(200, headers, Box::new(file), len)
            }
        }
        Some(Err(())) => empty(416, vec![header("Content-Range", &format!("bytes */{len}"))]),
        Some(Ok((start, end))) => {
            let n = end - start + 1;
            headers.push(header("Content-Range", &format!("bytes {start}-{end}/{len}")));
            if head_only {
                return answer(206, headers, Box::new(std::io::empty()), n);
            }
            if file.seek(SeekFrom::Start(start)).is_err() {
                return empty(500, vec![]);
            }
            answer(206, headers, Box::new(file.take(n)), n)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges() {
        assert_eq!(parse_range("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(parse_range("bytes=900-", 1000), Some((900, 999)));
        assert_eq!(parse_range("bytes=2000-", 1000), None);
        assert_eq!(parse_range("bytes=-100", 1000), Some((900, 999)));
        assert_eq!(parse_range("bytes=990-5000", 1000), Some((990, 999)));
        assert_eq!(parse_range("bytes=5-2", 1000), None);
        assert_eq!(parse_range("bytes=0-1,5-9", 1000), None);
        assert_eq!(parse_range("items=0-1", 1000), None);
        assert_eq!(parse_range("bytes=0-", 0), None);
    }

    fn get(path: &Path, range: &str) -> (u16, Vec<(String, String)>, Vec<u8>) {
        let r = serve(path, "video/mp4", range);
        let code = r.status_code().0;
        let heads = r.headers().iter().map(|h| (h.field.to_string(), h.value.to_string())).collect();
        let mut body = Vec::new();
        r.into_reader().read_to_end(&mut body).unwrap();
        (code, heads, body)
    }

    fn has(heads: &[(String, String)], k: &str, v: &str) -> bool {
        heads.iter().any(|(a, b)| a.eq_ignore_ascii_case(k) && b == v)
    }

    #[test]
    fn serves_whole_part_and_refuses() {
        let dir = crate::paths::test_dir("media");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("clip 1.mp4");
        let data: Vec<u8> = (0..1000u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(&path, &data).unwrap();

        let (code, heads, body) = get(&path, "");
        assert_eq!((code, body.len()), (200, 1000));
        assert!(has(&heads, "Accept-Ranges", "bytes") && has(&heads, "Content-Type", "video/mp4"));

        let (code, heads, body) = get(&path, "bytes=900-");
        assert_eq!(code, 206);
        assert_eq!(body, data[900..]);
        assert!(has(&heads, "Content-Range", "bytes 900-999/1000") && has(&heads, "Accept-Ranges", "bytes"));

        let (code, _, body) = get(&path, "bytes=10-19");
        assert_eq!((code, body), (206, data[10..20].to_vec()));

        let (code, heads, body) = get(&path, "bytes=2000-");
        assert_eq!((code, body.len()), (416, 0));
        assert!(has(&heads, "Content-Range", "bytes */1000"));

        assert_eq!(get(&dir.join("missing.mp4"), "").0, 404);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
