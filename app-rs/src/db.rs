//! Shared embedded SQLite helpers (WAL mode, busy timeout, private permissions, FTS5 quoting).
//!
//! Uses `rusqlite` with `bundled` SQLite so desktop and headless builds across macOS, Windows, and
//! Linux need no system `libsqlite3` headers and always ship with FTS5 enabled.

use std::{fs, path::Path, time::Duration};

use rusqlite::Connection;

/// Opens (or creates) a SQLite database at `path` with WAL journaling, `NORMAL` sync, foreign keys,
/// and a 5-second busy timeout. When `private` is true, enforces `0700` on the parent directory and
/// `0600` on the database file on Unix.
pub fn open_db(path: &Path, private: bool) -> Result<Connection, String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("could not create db dir {}: {e}", parent.display()))?;
        #[cfg(unix)]
        if private {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
        }
    }
    let conn = Connection::open(path).map_err(|e| format!("could not open sqlite db {}: {e}", path.display()))?;
    configure_connection(&conn)?;
    #[cfg(unix)]
    if private {
        set_private_db_perms(path);
    }
    Ok(conn)
}

/// Applies standard Fridae pragmas to an open SQLite connection.
pub fn configure_connection(conn: &Connection) -> Result<(), String> {
    conn.busy_timeout(Duration::from_millis(5_000))
        .map_err(|e| format!("sqlite busy_timeout failed: {e}"))?;
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;
         PRAGMA temp_store = MEMORY;
         PRAGMA cache_size = -32000;
         PRAGMA mmap_size = 268435456;",
    )
    .map_err(|e| format!("sqlite pragmas failed: {e}"))
}

#[cfg(unix)]
pub fn set_private_db_perms(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let mode = fs::Permissions::from_mode(0o600);
    let _ = fs::set_permissions(path, mode.clone());
    for suffix in ["-wal", "-shm"] {
        let mut s = path.as_os_str().to_os_string();
        s.push(suffix);
        let sidecar = std::path::PathBuf::from(s);
        if sidecar.exists() {
            let _ = fs::set_permissions(&sidecar, mode.clone());
        }
    }
}

/// Quotes an arbitrary text string as a single safe FTS5 string literal.
pub fn fts5_quote(term: &str) -> String {
    let escaped = term.replace('"', "\"\"");
    format!("\"{escaped}\"")
}

/// Builds a safe FTS5 `OR` query from already-tokenized terms, ignoring empty strings.
#[allow(dead_code)]
pub fn fts5_or_query<'a>(terms: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let parts: Vec<String> = terms
        .into_iter()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(fts5_quote)
        .collect();
    if parts.is_empty() { None } else { Some(parts.join(" OR ")) }
}

/// Builds a safe FTS5 `AND` query from already-tokenized terms/phrases, ignoring empty strings.
#[allow(dead_code)]
pub fn fts5_and_query<'a>(terms: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let parts: Vec<String> = terms
        .into_iter()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(fts5_quote)
        .collect();
    if parts.is_empty() { None } else { Some(parts.join(" AND ")) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths;

    #[test]
    fn open_db_enables_wal_fts5_and_private_permissions() {
        let dir = paths::test_dir("db-core");
        let _ = fs::remove_dir_all(&dir);
        let db_path = dir.join("test.db");
        let conn = open_db(&db_path, true).expect("open_db should succeed");

        let mode: String = conn.pragma_query_value(None, "journal_mode", |r| r.get(0)).unwrap();
        assert_eq!(mode.to_ascii_lowercase(), "wal");

        let opts: Vec<String> = {
            let mut stmt = conn.prepare("PRAGMA compile_options").unwrap();
            stmt.query_map([], |r| r.get(0)).unwrap().filter_map(Result::ok).collect()
        };
        assert!(opts.iter().any(|o| o == "ENABLE_FTS5"), "bundled sqlite must include FTS5");

        conn.execute_batch(
            "CREATE VIRTUAL TABLE t_fts USING fts5(body, tokenize = 'unicode61');
             INSERT INTO t_fts(body) VALUES ('hello embedded sqlite world');",
        )
        .unwrap();
        let hits: i64 = conn
            .query_row("SELECT count(*) FROM t_fts WHERE t_fts MATCH ?1", [fts5_and_query(["sqlite", "world"]).unwrap()], |r| r.get(0))
            .unwrap();
        assert_eq!(hits, 1);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let file_mode = fs::metadata(&db_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(file_mode, 0o600);
        }

        drop(conn);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn fts5_quoting_escapes_special_syntax() {
        assert_eq!(fts5_quote(r#"foo"bar"#), r#""foo""bar""#);
        assert_eq!(fts5_and_query(["NOT", "a:b", ""]).as_deref(), Some(r#""NOT" AND "a:b""#));
        assert_eq!(fts5_or_query(["shop", "ui"]).as_deref(), Some(r#""shop" OR "ui""#));
        assert_eq!(fts5_or_query(std::iter::empty::<&str>()), None);
    }
}
