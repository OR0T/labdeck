//! The small SQLite file that holds the password, signed-in devices and saved commands.

use std::path::Path;
use std::sync::Mutex;

use rusqlite::{params, Connection, OptionalExtension};

use crate::workspaces::shell::quote;

pub struct Store {
    conn: Mutex<Connection>,
}

pub struct DeviceRow {
    pub id: i64,
    pub label: String,
    pub created: i64,
    pub seen: i64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct ProgramFavourite {
    pub id: i64,
    pub name: String,
    /// What is put into a workspace's terminal.
    pub line: String,
}

pub type Result<T> = rusqlite::Result<T>;

/// What the hash of a device that has a key starts with.
pub const KEYED: &str = "keyed:";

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
             );
             CREATE TABLE IF NOT EXISTS program_favourites (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 name TEXT NOT NULL,
                 command TEXT NOT NULL,
                 args_json TEXT NOT NULL,
                 cwd TEXT NOT NULL,
                 position INTEGER NOT NULL,
                 line TEXT
             );",
        )?;
        // Favourites of before workspaces are a command, its arguments and a folder.
        if conn.prepare("SELECT line FROM program_favourites").is_err() {
            conn.execute("ALTER TABLE program_favourites ADD COLUMN line TEXT", [])?;
        }
        // A device signed in without a key (before devices had keys, or by an earlier server
        // that still ran) is found by its cookie alone, which every port of localhost is sent:
        // it signs in once more. The password stays.
        conn.execute(&format!("DELETE FROM devices WHERE token_hash NOT LIKE '{KEYED}%'"), [])?;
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

    pub fn rename_device(&self, id: i64, label: &str) -> Result<bool> {
        Ok(self.conn().execute("UPDATE devices SET label = ?2 WHERE id = ?1", params![id, label])? > 0)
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

    /// Every file handed to the tool, with its id there.
    pub fn links(&self, tool: &str) -> Result<Vec<(String, String)>> {
        let conn = self.conn();
        let mut statement = conn.prepare("SELECT path, id FROM sent WHERE tool = ?1")?;
        let rows = statement.query_map([tool], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect()
    }

    /// Saved X11 program favourites, in owner-defined order.
    pub fn program_favourites(&self) -> Result<Vec<ProgramFavourite>> {
        let conn = self.conn();
        let mut statement = conn.prepare(
            "SELECT id, name, line, command, args_json, cwd FROM program_favourites ORDER BY position ASC, id ASC",
        )?;
        let rows = statement.query_map([], |row| {
            let line = match row.get(2)? {
                Some(line) => line,
                None => {
                    let args: Vec<String> = serde_json::from_str(&row.get::<_, String>(4)?).unwrap_or_default();
                    let (command, folder): (String, String) = (row.get(3)?, row.get(5)?);
                    let words: Vec<String> = std::iter::once(&command).chain(&args).map(|word| quote(word)).collect();
                    format!("cd {} && {}", quote(&folder), words.join(" "))
                }
            };
            Ok(ProgramFavourite { id: row.get(0)?, name: row.get(1)?, line })
        })?;
        rows.collect()
    }

    pub fn add_program_favourite(&self, name: &str, line: &str) -> Result<ProgramFavourite> {
        let conn = self.conn();
        conn.execute(
            "INSERT INTO program_favourites (name, line, command, args_json, cwd, position)
             VALUES (?1, ?2, '', '[]', '', (SELECT COALESCE(MAX(position), -1) + 1 FROM program_favourites))",
            params![name, line],
        )?;
        Ok(ProgramFavourite { id: conn.last_insert_rowid(), name: name.to_string(), line: line.to_string() })
    }

    pub fn update_program_favourite(&self, id: i64, name: &str, line: &str) -> Result<bool> {
        Ok(self.conn().execute("UPDATE program_favourites SET name = ?2, line = ?3 WHERE id = ?1", params![id, name, line])? > 0)
    }

    pub fn delete_program_favourite(&self, id: i64) -> Result<bool> {
        Ok(self.conn().execute("DELETE FROM program_favourites WHERE id = ?1", [id])? > 0)
    }

    pub fn reorder_program_favourites(&self, ids: &[i64]) -> Result<()> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        for (pos, id) in ids.iter().enumerate() {
            tx.execute("UPDATE program_favourites SET position = ?1 WHERE id = ?2", params![pos as i64, id])?;
        }
        tx.commit()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_favourite_of_before_workspaces_becomes_a_line_for_the_terminal() {
        let dir = tempfile::tempdir().unwrap();
        let before = Connection::open(dir.path().join("labdeck.db")).unwrap();
        before
            .execute_batch(
                r#"CREATE TABLE program_favourites (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, command TEXT NOT NULL,
                     args_json TEXT NOT NULL, cwd TEXT NOT NULL, position INTEGER NOT NULL);
                   INSERT INTO program_favourites (name, command, args_json, cwd, position)
                     VALUES ('Layout', 'klayout', '["-e","it''s mine.gds","$(id)"]', '/home/me/내 칩', 0);"#,
            )
            .unwrap();
        drop(before);
        let store = Store::open(dir.path()).unwrap();
        let line = r"cd '/home/me/내 칩' && klayout -e 'it'\''s mine.gds' '$(id)'";
        assert_eq!(store.program_favourites().unwrap(), [ProgramFavourite { id: 1, name: "Layout".into(), line: line.into() }]);
        store.update_program_favourite(1, "Layout", "klayout &").unwrap();
        store.add_program_favourite("Clock", "xclock").unwrap();
        // Opened again, the lines are as they were written.
        let lines: Vec<String> = Store::open(dir.path()).unwrap().program_favourites().unwrap().into_iter().map(|row| row.line).collect();
        assert_eq!(lines, ["klayout &", "xclock"]);
    }
}
