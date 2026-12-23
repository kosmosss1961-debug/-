use rusqlite::{params, Connection, OptionalExtension};
use std::path::{Path, PathBuf};

use crate::settings::Settings;

#[derive(Debug, Clone)]
pub struct Bookmark {
    pub id: i64,
    pub url: String,
    pub title: String,
}

#[derive(Debug, Clone)]
pub struct HistoryEntry {
    pub id: i64,
    pub url: String,
    pub title: String,
    pub visited_at: String,
}

#[derive(Debug, Clone)]
pub struct DownloadEntry {
    pub id: i64,
    pub url: String,
    pub path: String,
    pub status: String,
    pub started_at: String,
}

#[derive(Debug, Clone)]
pub struct FilterList {
    pub id: i64,
    pub name: String,
    pub url: String,
    pub enabled: bool,
    pub content: String,
    pub updated_at: String,
}

#[derive(Debug)]
pub struct Store {
    conn: Connection,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self, rusqlite::Error> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).ok();
        }
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        let store = Self { conn };
        store.migrate()?;
        Ok(store)
    }

    pub fn open_in_memory() -> Result<Self, rusqlite::Error> {
        let conn = Connection::open_in_memory()?;
        let store = Self { conn };
        store.migrate()?;
        Ok(store)
    }

    fn migrate(&self) -> Result<(), rusqlite::Error> {
        let version: i64 = self.conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version < 1 {
            self.conn.execute_batch(
                r#"
                CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
                CREATE TABLE IF NOT EXISTS bookmarks (id INTEGER PRIMARY KEY AUTOINCREMENT, url TEXT NOT NULL UNIQUE, title TEXT NOT NULL DEFAULT '', created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP);
                CREATE TABLE IF NOT EXISTS history (id INTEGER PRIMARY KEY AUTOINCREMENT, url TEXT NOT NULL, title TEXT NOT NULL DEFAULT '', visited_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP);
                CREATE TABLE IF NOT EXISTS downloads (id INTEGER PRIMARY KEY AUTOINCREMENT, url TEXT NOT NULL, path TEXT NOT NULL DEFAULT '', status TEXT NOT NULL DEFAULT 'started', started_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP);
                CREATE TABLE IF NOT EXISTS site_settings (host TEXT PRIMARY KEY, dark_mode TEXT, adblock_enabled INTEGER, zoom REAL);
                CREATE TABLE IF NOT EXISTS filter_lists (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, url TEXT NOT NULL UNIQUE, enabled INTEGER NOT NULL DEFAULT 1, content TEXT NOT NULL DEFAULT '', updated_at TEXT NOT NULL DEFAULT '');
                CREATE TABLE IF NOT EXISTS blocked_counts (host TEXT PRIMARY KEY, count INTEGER NOT NULL DEFAULT 0);
                CREATE INDEX IF NOT EXISTS idx_history_url ON history(url);
                CREATE INDEX IF NOT EXISTS idx_history_time ON history(visited_at);
                "#,
            )?;
            self.conn.pragma_update(None, "user_version", 1)?;
        }
        Ok(())
    }

    pub fn load_settings(&self) -> Result<Settings, rusqlite::Error> {
        let json: Option<String> = self
            .conn
            .query_row("SELECT value FROM settings WHERE key='app'", [], |row| row.get(0))
            .optional()?;
        match json {
            Some(text) => Ok(Settings::from_json(&text).unwrap_or_default()),
            None => Ok(Settings::default()),
        }
    }

    pub fn save_settings(&self, settings: &Settings) -> Result<(), rusqlite::Error> {
        let json = settings.to_json().unwrap_or_else(|_| "{}".to_string());
        self.conn.execute(
            "INSERT INTO settings(key,value) VALUES('app',?1) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![json],
        )?;
        Ok(())
    }

    pub fn add_bookmark(&self, url: &str, title: &str) -> Result<(), rusqlite::Error> {
        self.conn.execute(
            "INSERT INTO bookmarks(url,title) VALUES(?1,?2) ON CONFLICT(url) DO UPDATE SET title=excluded.title",
            params![url, title],
        )?;
        Ok(())
    }

    pub fn list_bookmarks(&self) -> Result<Vec<Bookmark>, rusqlite::Error> {
        let mut stmt = self.conn.prepare("SELECT id,url,title FROM bookmarks ORDER BY title,url")?;
        let rows = stmt.query_map([], |row| {
            Ok(Bookmark {
                id: row.get(0)?,
                url: row.get(1)?,
                title: row.get(2)?,
            })
        })?;
        rows.collect()
    }

    pub fn add_history(&self, url: &str, title: &str) -> Result<(), rusqlite::Error> {
        if url.starts_with("about:") || url.starts_with("data:") {
            return Ok(());
        }
        self.conn.execute("INSERT INTO history(url,title) VALUES(?1,?2)", params![url, title])?;
        self.conn.execute("DELETE FROM history WHERE id NOT IN (SELECT id FROM history ORDER BY visited_at DESC, id DESC LIMIT 5000)", [])?;
        Ok(())
    }

    pub fn delete_bookmark(&self, id: i64) -> Result<(), rusqlite::Error> {
        self.conn.execute("DELETE FROM bookmarks WHERE id=?1", params![id])?;
        Ok(())
    }

    pub fn list_history(&self, limit: i64) -> Result<Vec<HistoryEntry>, rusqlite::Error> {
        let mut stmt = self.conn.prepare("SELECT id,url,title,visited_at FROM history ORDER BY visited_at DESC, id DESC LIMIT ?1")?;
        let rows = stmt.query_map(params![limit], |row| {
            Ok(HistoryEntry {
                id: row.get(0)?,
                url: row.get(1)?,
                title: row.get(2)?,
                visited_at: row.get(3)?,
            })
        })?;
        rows.collect()
    }

    pub fn add_download(&self, url: &str, path: &str, status: &str) -> Result<i64, rusqlite::Error> {
        self.conn.execute("INSERT INTO downloads(url,path,status) VALUES(?1,?2,?3)", params![url, path, status])?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn update_download(&self, id: i64, path: &str, status: &str) -> Result<(), rusqlite::Error> {
        self.conn.execute("UPDATE downloads SET path=?1,status=?2 WHERE id=?3", params![path, status, id])?;
        Ok(())
    }

    pub fn list_downloads(&self) -> Result<Vec<DownloadEntry>, rusqlite::Error> {
        let mut stmt = self.conn.prepare("SELECT id,url,path,status,started_at FROM downloads ORDER BY started_at DESC, id DESC LIMIT 200")?;
        let rows = stmt.query_map([], |row| {
            Ok(DownloadEntry {
                id: row.get(0)?,
                url: row.get(1)?,
                path: row.get(2)?,
                status: row.get(3)?,
                started_at: row.get(4)?,
            })
        })?;
        rows.collect()
    }

    pub fn set_site_setting(&self, host: &str, dark_mode: Option<&str>, adblock_enabled: Option<bool>, zoom: Option<f64>) -> Result<(), rusqlite::Error> {
        self.conn.execute(
            "INSERT INTO site_settings(host,dark_mode,adblock_enabled,zoom) VALUES(?1,?2,?3,?4) ON CONFLICT(host) DO UPDATE SET dark_mode=COALESCE(excluded.dark_mode,site_settings.dark_mode), adblock_enabled=COALESCE(excluded.adblock_enabled,site_settings.adblock_enabled), zoom=COALESCE(excluded.zoom,site_settings.zoom)",
            params![host, dark_mode, adblock_enabled.map(|v| v as i64), zoom],
        )?;
        Ok(())
    }

    pub fn site_zoom(&self, host: &str) -> Result<Option<f64>, rusqlite::Error> {
        let zoom: Option<Option<f64>> = self.conn.query_row("SELECT zoom FROM site_settings WHERE host=?1", params![host], |row| row.get(0)).optional()?;
        Ok(zoom.flatten())
    }

    pub fn site_adblock_enabled(&self, host: &str) -> Result<Option<bool>, rusqlite::Error> {
        let enabled: Option<Option<i64>> = self.conn.query_row("SELECT adblock_enabled FROM site_settings WHERE host=?1", params![host], |row| row.get(0)).optional()?;
        Ok(enabled.flatten().map(|v| v != 0))
    }

    pub fn site_dark_mode(&self, host: &str) -> Result<Option<String>, rusqlite::Error> {
        let mode: Option<Option<String>> = self.conn.query_row("SELECT dark_mode FROM site_settings WHERE host=?1", params![host], |row| row.get(0)).optional()?;
        Ok(mode.flatten())
    }

    pub fn upsert_filter_list(&self, name: &str, url: &str, enabled: bool, content: &str) -> Result<(), rusqlite::Error> {
        self.conn.execute(
            "INSERT INTO filter_lists(name,url,enabled,content,updated_at) VALUES(?1,?2,?3,?4,CURRENT_TIMESTAMP) ON CONFLICT(url) DO UPDATE SET name=excluded.name, enabled=excluded.enabled, content=excluded.content, updated_at=CURRENT_TIMESTAMP",
            params![name, url, enabled as i64, content],
        )?;
        Ok(())
    }

    /// Атомарно обновляет содержимое списка по id (одна транзакция SQLite).
    pub fn upsert_filter_content(&self, id: i64, content: &str) -> Result<(), rusqlite::Error> {
        self.conn.execute(
            "UPDATE filter_lists SET content=?1, updated_at=CURRENT_TIMESTAMP WHERE id=?2",
            params![content, id],
        )?;
        Ok(())
    }

    pub fn list_filter_lists(&self) -> Result<Vec<FilterList>, rusqlite::Error> {
        let mut stmt = self.conn.prepare("SELECT id,name,url,enabled,content,updated_at FROM filter_lists ORDER BY name")?;
        let rows = stmt.query_map([], |row| {
            Ok(FilterList {
                id: row.get(0)?,
                name: row.get(1)?,
                url: row.get(2)?,
                enabled: row.get::<_, i64>(3)? != 0,
                content: row.get(4)?,
                updated_at: row.get(5)?,
            })
        })?;
        rows.collect()
    }

    pub fn set_filter_enabled(&self, id: i64, enabled: bool) -> Result<(), rusqlite::Error> {
        self.conn.execute(
            "UPDATE filter_lists SET enabled=?1 WHERE id=?2",
            params![enabled as i64, id],
        )?;
        Ok(())
    }

    pub fn delete_filter_list(&self, id: i64) -> Result<(), rusqlite::Error> {
        self.conn.execute("DELETE FROM filter_lists WHERE id=?1", params![id])?;
        Ok(())
    }

    /// Простое хранилище флагов (таблица settings с не-JSON значениями).
    pub fn meta_get(&self, key: &str) -> Result<Option<String>, rusqlite::Error> {
        let v: Option<String> = self
            .conn
            .query_row("SELECT value FROM settings WHERE key=?1", params![key], |row| row.get(0))
            .optional()?;
        Ok(v)
    }

    pub fn meta_set(&self, key: &str, value: &str) -> Result<(), rusqlite::Error> {
        self.conn.execute(
            "INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn increment_blocked(&self, host: &str) -> Result<(), rusqlite::Error> {
        self.conn.execute("INSERT INTO blocked_counts(host,count) VALUES(?1,1) ON CONFLICT(host) DO UPDATE SET count=count+1", params![host])?;
        Ok(())
    }

    /// Накопленный счётчик заблокированных запросов за переход (пакетная запись).
    pub fn add_blocked(&self, host: &str, n: i64) -> Result<(), rusqlite::Error> {
        if n <= 0 {
            return Ok(());
        }
        self.conn.execute(
            "INSERT INTO blocked_counts(host,count) VALUES(?1,?2) ON CONFLICT(host) DO UPDATE SET count=count+?2",
            params![host, n],
        )?;
        Ok(())
    }

    pub fn clear_history(&self) -> Result<(), rusqlite::Error> {
        self.conn.execute("DELETE FROM history", [])?;
        Ok(())
    }

    pub fn blocked_count(&self, host: &str) -> Result<i64, rusqlite::Error> {
        let count: Option<i64> = self.conn.query_row("SELECT count FROM blocked_counts WHERE host=?1", params![host], |row| row.get(0)).optional()?;
        Ok(count.unwrap_or(0))
    }
}

pub fn default_data_dir() -> PathBuf {
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        PathBuf::from(local).join("Strizh")
    } else if let Ok(home) = std::env::var("USERPROFILE") {
        PathBuf::from(home).join("AppData").join("Local").join("Strizh")
    } else {
        PathBuf::from(".").join("Strizh")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_save_and_load() {
        let store = Store::open_in_memory().unwrap();
        let mut s = Settings::default();
        s.home_page = "https://example.com".to_string();
        store.save_settings(&s).unwrap();
        let loaded = store.load_settings().unwrap();
        assert_eq!(loaded.home_page, "https://example.com");
    }

    #[test]
    fn bookmarks_and_history_are_stored() {
        let store = Store::open_in_memory().unwrap();
        store.add_bookmark("https://example.com", "Пример").unwrap();
        store.add_history("https://example.com", "Пример").unwrap();
        assert_eq!(store.list_bookmarks().unwrap().len(), 1);
        assert_eq!(store.list_history(10).unwrap().len(), 1);
    }

    #[test]
    fn site_settings_roundtrip() {
        let store = Store::open_in_memory().unwrap();
        store.set_site_setting("example.com", Some("always"), Some(false), Some(1.5)).unwrap();
        assert_eq!(store.site_dark_mode("example.com").unwrap().as_deref(), Some("always"));
        assert_eq!(store.site_adblock_enabled("example.com").unwrap(), Some(false));
        assert_eq!(store.site_zoom("example.com").unwrap(), Some(1.5));
    }
}
