//! The small SQLite file that holds the password, signed-in devices and saved commands.

use std::path::Path;
use std::sync::Mutex;

use rusqlite::{params, Connection, OptionalExtension};

pub struct Store {
    conn: Mutex<Connection>,
}

pub struct DeviceRow {
    pub id: i64,
    pub label: String,
    pub created: i64,
    pub seen: i64,
}

pub type Result<T> = rusqlite::Result<T>;

impl Store {
    pub fn open(dir: &Path) -> Result<Store> {
        let conn = Connection::open(dir.join("labdeck.db"))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS devices (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 token_hash TEXT NOT NULL UNIQUE,
                 label TEXT NOT NULL,
                 created INTEGER NOT NULL,
                 seen INTEGER NOT NULL,
                 ttl INTEGER NOT NULL
             );
             CREATE TABLE IF NOT EXISTS commands (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 text TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS sent (
                 tool TEXT NOT NULL,
                 path TEXT NOT NULL,
                 id TEXT NOT NULL,
                 PRIMARY KEY (tool, path)
             );",
        )?;
        Ok(Store { conn: Mutex::new(conn) })
    }

    fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn meta(&self, key: &str) -> Result<Option<String>> {
        self.conn().query_row("SELECT value FROM meta WHERE key = ?1", [key], |row| row.get(0)).optional()
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.conn().execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = ?2",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn delete_meta(&self, key: &str) -> Result<()> {
        self.conn().execute("DELETE FROM meta WHERE key = ?1", [key])?;
        Ok(())
    }

    pub fn add_device(&self, token_hash: &str, label: &str, now: i64, ttl: i64) -> Result<i64> {
        let conn = self.conn();
        conn.execute("DELETE FROM devices WHERE seen + ttl <= ?1", [now])?;
        conn.execute(
            "INSERT INTO devices (token_hash, label, created, seen, ttl) VALUES (?1, ?2, ?3, ?3, ?4)",
            params![token_hash, label, now, ttl],
        )?;
        Ok(conn.last_insert_rowid())
    }

    /// The device that holds this token, if its session has not run out.
    pub fn device_by_token(&self, token_hash: &str, now: i64) -> Result<Option<DeviceRow>> {
        self.conn()
            .query_row(
                "SELECT id, label, created, seen FROM devices WHERE token_hash = ?1 AND seen + ttl > ?2",
                params![token_hash, now],
                |row| Ok(DeviceRow { id: row.get(0)?, label: row.get(1)?, created: row.get(2)?, seen: row.get(3)? }),
            )
            .optional()
    }

    /// When the device was last seen, if its session has not run out.
    pub fn device_seen(&self, id: i64, now: i64) -> Result<Option<i64>> {
        self.conn()
            .query_row("SELECT seen FROM devices WHERE id = ?1 AND seen + ttl > ?2", params![id, now], |row| row.get(0))
            .optional()
    }

    /// What only this device's sign-in knows, for making things that end with it.
    pub fn device_secret(&self, id: i64) -> Result<Option<String>> {
        self.conn().query_row("SELECT token_hash FROM devices WHERE id = ?1", params![id], |row| row.get(0)).optional()
    }

    pub fn touch_device(&self, id: i64, now: i64) -> Result<()> {
        self.conn().execute("UPDATE devices SET seen = ?2 WHERE id = ?1", params![id, now])?;
        Ok(())
    }

    pub fn devices(&self, now: i64) -> Result<Vec<DeviceRow>> {
        let conn = self.conn();
        let mut statement =
            conn.prepare("SELECT id, label, created, seen FROM devices WHERE seen + ttl > ?1 ORDER BY seen DESC, id DESC")?;
        let rows = statement.query_map([now], |row| {
            Ok(DeviceRow { id: row.get(0)?, label: row.get(1)?, created: row.get(2)?, seen: row.get(3)? })
        })?;
        rows.collect()
    }

    pub fn delete_device(&self, id: i64) -> Result<bool> {
        Ok(self.conn().execute("DELETE FROM devices WHERE id = ?1", [id])? > 0)
    }

    pub fn delete_devices_except(&self, keep: Option<i64>) -> Result<()> {
        self.conn().execute("DELETE FROM devices WHERE id IS NOT ?1", [keep])?;
        Ok(())
    }

    /// Saved terminal commands, oldest first.
    pub fn commands(&self) -> Result<Vec<(i64, String)>> {
        let conn = self.conn();
        let mut statement = conn.prepare("SELECT id, text FROM commands ORDER BY id")?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect()
    }

    pub fn add_command(&self, text: &str) -> Result<i64> {
        let conn = self.conn();
        conn.execute("INSERT INTO commands (text) VALUES (?1)", [text])?;
        Ok(conn.last_insert_rowid())
    }

    pub fn delete_command(&self, id: i64) -> Result<bool> {
        Ok(self.conn().execute("DELETE FROM commands WHERE id = ?1", [id])? > 0)
    }

    /// Remembers that the file at `path` is the tool's item `id`.
    pub fn link(&self, tool: &str, id: &str, path: &str) -> Result<()> {
        let conn = self.conn();
        // An item of the tool belongs to one file: the place it was sent from last.
        conn.execute("DELETE FROM sent WHERE tool = ?1 AND id = ?2 AND path <> ?3", params![tool, id, path])?;
        conn.execute(
            "INSERT INTO sent (tool, path, id) VALUES (?1, ?2, ?3) ON CONFLICT(tool, path) DO UPDATE SET id = ?3",
            params![tool, path, id],
        )?;
        Ok(())
    }

    /// The tool's id for the file at `path`, if it was handed over.
    pub fn linked(&self, tool: &str, path: &str) -> Result<Option<String>> {
        self.conn().query_row("SELECT id FROM sent WHERE tool = ?1 AND path = ?2", params![tool, path], |row| row.get(0)).optional()
    }

    /// The file that the tool's item `id` was sent from.
    pub fn linked_path(&self, tool: &str, id: &str) -> Result<Option<String>> {
        self.conn().query_row("SELECT path FROM sent WHERE tool = ?1 AND id = ?2", params![tool, id], |row| row.get(0)).optional()
    }

    /// Every file handed to the tool, with its id there.
    pub fn links(&self, tool: &str) -> Result<Vec<(String, String)>> {
        let conn = self.conn();
        let mut statement = conn.prepare("SELECT path, id FROM sent WHERE tool = ?1")?;
        let rows = statement.query_map([tool], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect()
    }
}
