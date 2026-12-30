//! SQLite storage. Only this program opens the file; others read the JSON.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, OpenFlags, OptionalExtension, Transaction, params};
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::parse::{Magnet, PARSER_VERSION, Repack};
use crate::{Error, Result};

const USER_VERSION: i64 = 3;
const SCHEMA: &str = "
CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;

-- Every post, repack or not: tells an edit of the site from a new reading of ours.
CREATE TABLE posts (
    post_id     INTEGER PRIMARY KEY,
    modified_at TEXT NOT NULL,           -- UTC
    parser      INTEGER NOT NULL         -- parse::PARSER_VERSION that read it last
);

CREATE TABLE repacks (
    post_id    INTEGER PRIMARY KEY,
    data       TEXT NOT NULL,            -- JSON of parse::Repack
    removed_at TEXT                      -- UTC; the post is no longer a repack
);

-- Rows are never deleted: a hash that disappears from the site is still in
-- circulation. The same hash can be in two posts.
CREATE TABLE hashes (
    post_id    INTEGER NOT NULL,
    infohash   TEXT NOT NULL,            -- lower-case hex
    is_current INTEGER NOT NULL,         -- 0: older version, or gone from the page
    first_seen TEXT NOT NULL,            -- UTC
    retired_at TEXT,                     -- UTC; when it was found to be no longer current
    PRIMARY KEY (post_id, infohash)
) WITHOUT ROWID;

CREATE TABLE changes (
    seq  INTEGER PRIMARY KEY AUTOINCREMENT,
    data TEXT NOT NULL                   -- JSON of Change
);
";
/// Added in version 2. The links of a hash that has left the site stay, like the hash.
const SCHEMA_MAGNETS: &str = "
CREATE TABLE magnets (
    post_id  INTEGER NOT NULL,
    infohash TEXT NOT NULL,              -- as in hashes
    uri      TEXT NOT NULL,
    PRIMARY KEY (post_id, infohash, uri)
) WITHOUT ROWID;
";
/// Added in version 3: parse::Magnet::position, NULL for a link that is not on the page.
const SCHEMA_POSITION: &str = "ALTER TABLE magnets ADD COLUMN position INTEGER;";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    New,
    Updated,
    Removed,
}

#[derive(Debug, Serialize)]
struct Change<'a> {
    kind: Kind,
    /// `parser`: the site did not change the post, this program reads it differently.
    reason: &'static str,
    at: &'a str,
    post_id: i64,
    name: &'a Value,
    url: &'a Value,
    /// Field → `{old, new}`.
    fields: Map<String, Value>,
    hashes_added: Vec<&'a str>,
    hashes_retired: Vec<&'a str>,
}

pub struct Store {
    db: Connection,
}

impl Store {
    /// For `sync`: creates the file and its folder if needed.
    pub fn create(path: &Path) -> Result<Self> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        Self::prepare(Connection::open(path)?)
    }

    /// For the commands that only read. Writable all the same: after a killed sync
    /// SQLite has to roll back its unfinished page first.
    pub fn open(path: &Path) -> Result<Self> {
        if !path.is_file() {
            return Err(Error::NoData);
        }
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        Self::prepare(db)
    }

    pub fn in_memory() -> Result<Self> {
        Self::prepare(Connection::open_in_memory()?)
    }

    fn prepare(mut db: Connection) -> Result<Self> {
        db.busy_timeout(Duration::from_secs(30))?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let version = tx.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))?;
        if !(0..=USER_VERSION).contains(&version) {
            return Err(Error::NewerDatabase);
        }
        if version < 1 {
            tx.execute_batch(SCHEMA)?;
            tx.execute("INSERT INTO meta VALUES ('db_id', lower(hex(randomblob(8))))", [])?;
        }
        if version < 2 {
            tx.execute_batch(SCHEMA_MAGNETS)?;
        }
        if version < 3 {
            tx.execute_batch(SCHEMA_POSITION)?;
            tx.pragma_update(None, "user_version", USER_VERSION)?;
        }
        tx.commit()?;
        Ok(Self { db })
    }

    pub fn begin(&mut self) -> Result<Batch<'_>> {
        let tx = self.db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let now = tx.query_row("SELECT strftime('%Y-%m-%dT%H:%M:%SZ', 'now')", [], |r| r.get(0))?;
        Ok(Batch { tx, now })
    }

    pub fn meta(&self, key: &str) -> Result<Option<String>> {
        meta(&self.db, key)
    }

    /// A local time of the site, moved by e.g. `-1 day`. `None` if it is not a time.
    pub fn shift_time(&self, time: &str, by: &str) -> Result<Option<String>> {
        let sql = "SELECT strftime('%Y-%m-%dT%H:%M:%S', ?1, ?2)";
        Ok(self.db.query_row(sql, [time, by], |row| row.get(0))?)
    }

    /// Repacks that are on the site.
    pub fn games(&self) -> Result<i64> {
        self.count("SELECT count(*) FROM repacks WHERE removed_at IS NULL")
    }

    /// Repacks, and how many of them have an infohash.
    pub fn repack_counts(&self) -> Result<(i64, i64)> {
        let with_hash = "SELECT count(*) FROM repacks WHERE removed_at IS NULL
                         AND post_id IN (SELECT post_id FROM hashes)";
        Ok((self.games()?, self.count(with_hash)?))
    }

    pub fn change_count(&self) -> Result<i64> {
        self.count("SELECT coalesce(max(seq), 0) FROM changes")
    }

    fn count(&self, sql: &str) -> Result<i64> {
        Ok(self.db.query_row(sql, [], |row| row.get(0))?)
    }

    /// `schema_version`, `cursor` and `complete`, which every answer starts with.
    pub fn answer(&self) -> Result<Map<String, Value>> {
        let mut answer = Map::new();
        answer.insert("schema_version".into(), crate::SCHEMA_VERSION.into());
        let db_id = self.meta("db_id")?.unwrap_or_default();
        answer.insert("cursor".into(), format!("{db_id}:{}", self.change_count()?).into());
        answer.insert("complete".into(), self.meta("complete")?.is_some().into());
        Ok(answer)
    }

    pub fn status(&self) -> Result<Value> {
        let _one_state = self.db.unchecked_transaction()?;
        let mut answer = self.answer()?;
        answer.insert("last_sync_at".into(), json!(self.meta("last_sync_at")?));
        answer.insert("unfinished_walk".into(), json!(self.meta("walk")?.is_some()));
        for (key, sql) in [
            ("repacks", "SELECT count(*) FROM repacks WHERE removed_at IS NULL"),
            ("removed_repacks", "SELECT count(*) FROM repacks WHERE removed_at IS NOT NULL"),
            ("hashes", "SELECT count(DISTINCT infohash) FROM hashes"),
            ("current_hashes", "SELECT count(DISTINCT infohash) FROM hashes WHERE is_current"),
            ("changes", "SELECT count(*) FROM changes"),
        ] {
            answer.insert(key.into(), self.count(sql)?.into());
        }
        Ok(answer.into())
    }

    pub fn list(&self) -> Result<Value> {
        let _one_state = self.db.unchecked_transaction()?; // the cursor belongs to these items
        let mut hashes: BTreeMap<i64, Vec<Value>> = BTreeMap::new();
        let mut query = self.db.prepare(
            "SELECT post_id, infohash, is_current, first_seen, retired_at FROM hashes
             ORDER BY post_id, is_current DESC, infohash",
        )?;
        let mut rows = query.query([])?;
        while let Some(row) = rows.next()? {
            hashes.entry(row.get(0)?).or_default().push(json!({
                "infohash": row.get::<_, String>(1)?,
                "is_current": row.get::<_, bool>(2)?,
                "first_seen": row.get::<_, String>(3)?,
                "retired_at": row.get::<_, Option<String>>(4)?,
            }));
        }

        let mut items = Vec::new();
        let mut query = self.db.prepare("SELECT post_id, data, removed_at FROM repacks ORDER BY post_id")?;
        let mut rows = query.query([])?;
        while let Some(row) = rows.next()? {
            let mut item: Map<String, Value> =
                serde_json::from_str(row.get_ref(1)?.as_str().map_err(rusqlite::Error::from)?)?;
            // A post that left the site is not read again: its record lacks what came later.
            for later in ["installed_size", "installed_size_mb"] {
                item.entry(later).or_insert(Value::Null);
            }
            item.insert("removed_at".into(), json!(row.get::<_, Option<String>>(2)?));
            item.insert("hashes".into(), hashes.remove(&row.get(0)?).unwrap_or_default().into());
            items.push(Value::Object(item));
        }
        let mut answer = self.answer()?;
        answer.insert("items".into(), items.into());
        Ok(answer.into())
    }

    pub fn magnets(&self) -> Result<Value> {
        let _one_state = self.db.unchecked_transaction()?;
        let mut items = Vec::new();
        let mut query = self.db.prepare(
            "SELECT post_id, data ->> 'name', infohash, is_current, position, uri
             FROM magnets JOIN hashes USING (post_id, infohash) JOIN repacks USING (post_id)
             ORDER BY post_id, is_current DESC, position IS NULL, position, infohash, uri",
        )?;
        let mut rows = query.query([])?;
        while let Some(row) = rows.next()? {
            items.push(json!({
                "post_id": row.get::<_, i64>(0)?,
                "name": row.get::<_, String>(1)?,
                "infohash": row.get::<_, String>(2)?,
                "is_current": row.get::<_, bool>(3)?,
                "position": row.get::<_, Option<u32>>(4)?,
                "magnet": row.get::<_, String>(5)?,
            }));
        }
        let mut answer = self.answer()?;
        // A database of an older version lacks links or positions until the archive is read again.
        if self.meta("parser")?.as_deref() != Some(&PARSER_VERSION.to_string()) {
            answer.insert("complete".into(), false.into());
        }
        answer.insert("items".into(), items.into());
        Ok(answer.into())
    }

    pub fn changes(&self, since: &str) -> Result<Value> {
        let _one_state = self.db.unchecked_transaction()?;
        let (db_id, seq) = since.split_once(':').ok_or(Error::UnknownCursor)?;
        let seq: i64 = seq.parse().map_err(|_| Error::UnknownCursor)?;
        if self.meta("db_id")?.as_deref() != Some(db_id) || !(0..=self.change_count()?).contains(&seq) {
            return Err(Error::UnknownCursor);
        }
        let mut items = Vec::new();
        let mut query = self.db.prepare("SELECT seq, data FROM changes WHERE seq > ?1 ORDER BY seq")?;
        let mut rows = query.query([seq])?;
        while let Some(row) = rows.next()? {
            let mut item: Map<String, Value> = serde_json::from_str(&row.get::<_, String>(1)?)?;
            item.insert("seq".into(), row.get::<_, i64>(0)?.into());
            items.push(Value::Object(item));
        }
        let mut answer = self.answer()?;
        answer.insert("items".into(), items.into());
        Ok(answer.into())
    }
}

fn meta(db: &Connection, key: &str) -> Result<Option<String>> {
    let sql = "SELECT value FROM meta WHERE key = ?1";
    Ok(db.query_row(sql, [key], |row| row.get(0)).optional()?)
}

/// One transaction: a page of posts and the cursor behind it. Dropped without
/// [`Batch::commit`], nothing of it stays.
pub struct Batch<'a> {
    tx: Transaction<'a>,
    now: String,
}

impl Batch<'_> {
    pub fn set_meta(&self, key: &str, value: Option<&str>) -> Result<()> {
        match value {
            Some(value) => self.tx.execute("INSERT OR REPLACE INTO meta VALUES (?1, ?2)", [key, value])?,
            None => self.tx.execute("DELETE FROM meta WHERE key = ?1", [key])?,
        };
        Ok(())
    }

    pub fn now(&self) -> &str {
        &self.now
    }

    pub fn has_current_hash(&self, post_id: i64) -> Result<bool> {
        let sql = "SELECT EXISTS (SELECT 1 FROM hashes WHERE post_id = ?1 AND is_current)";
        Ok(self.tx.query_row(sql, [post_id], |row| row.get(0))?)
    }

    /// Stores what a post says now. If that differs from before and `log_changes`
    /// is on, one row goes into the change log.
    pub fn save(
        &self,
        post_id: i64,
        modified_at: &str,
        parser: u32,
        repack: Option<&Repack>,
        log_changes: bool,
    ) -> Result<()> {
        let read_before: Option<(String, u32)> = self
            .tx
            .query_row("SELECT modified_at, parser FROM posts WHERE post_id = ?1", [post_id], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .optional()?;
        self.tx.execute(
            "INSERT OR REPLACE INTO posts VALUES (?1, ?2, ?3)",
            params![post_id, modified_at, parser],
        )?;
        let new_reading = read_before.is_some_and(|(time, by)| time == modified_at && by != parser);

        let old: Option<(String, bool)> = self
            .tx
            .query_row(
                "SELECT data, removed_at IS NOT NULL FROM repacks WHERE post_id = ?1",
                [post_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let old: Option<(Map<String, Value>, bool)> = match old {
            Some((data, removed)) => Some((serde_json::from_str(&data)?, removed)),
            None => None,
        };
        let kind = match (&old, repack) {
            (None, None) | (Some((_, true)), None) => return Ok(()),
            (None, Some(_)) => Kind::New,
            (Some((_, false)), None) => Kind::Removed,
            (Some(_), Some(_)) => Kind::Updated,
        };
        let (mut data, was_removed) = old.unwrap_or_default();
        let mut fields = Map::new();
        if let Some(repack) = repack {
            let Value::Object(new) = serde_json::to_value(repack)? else {
                return Err(Error::Internal("a repack is not an object".into()));
            };
            for (key, new) in &new {
                let old = data.get(key).unwrap_or(&Value::Null);
                // The site touches posts without changing anything that is stored.
                let empty = new.as_array().is_some_and(Vec::is_empty) && old.is_null();
                if old != new && !empty && key != "modified_at" && key != "post_id" {
                    fields.insert(key.clone(), json!({ "old": old, "new": new }));
                }
            }
            if was_removed {
                fields.insert("removed".into(), json!({ "old": true, "new": false }));
            }
            self.tx.execute(
                "INSERT INTO repacks VALUES (?1, ?2, NULL)
                 ON CONFLICT (post_id) DO UPDATE SET data = excluded.data, removed_at = NULL",
                params![post_id, serde_json::to_string(&new)?],
            )?;
            data = new;
        } else {
            self.tx.execute(
                "UPDATE repacks SET removed_at = ?2 WHERE post_id = ?1",
                params![post_id, self.now],
            )?;
        }

        let nothing = BTreeMap::new();
        let known = self.known_hashes(post_id)?;
        let found = repack.map_or(&nothing, |repack| &repack.hashes);
        let (added, retired) = self.save_hashes(post_id, &known, found)?;
        self.save_magnets(post_id, repack.map_or(&[], |repack| &repack.magnets))?;

        if log_changes
            && (kind != Kind::Updated || !fields.is_empty() || !added.is_empty() || !retired.is_empty())
        {
            let change = Change {
                kind,
                reason: if new_reading { "parser" } else { "site" },
                at: &self.now,
                post_id,
                name: data.get("name").unwrap_or(&Value::Null),
                url: data.get("url").unwrap_or(&Value::Null),
                fields,
                hashes_added: added,
                hashes_retired: retired,
            };
            self.tx.execute("INSERT INTO changes (data) VALUES (?1)", [serde_json::to_string(&change)?])?;
        }
        Ok(())
    }

    fn known_hashes(&self, post_id: i64) -> Result<BTreeMap<String, bool>> {
        let mut query =
            self.tx.prepare_cached("SELECT infohash, is_current FROM hashes WHERE post_id = ?1")?;
        let rows = query.query_map([post_id], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Returns (new here or current again, no longer current).
    fn save_hashes<'h>(
        &self,
        post_id: i64,
        known: &'h BTreeMap<String, bool>,
        found: &'h BTreeMap<String, bool>,
    ) -> Result<(Vec<&'h str>, Vec<&'h str>)> {
        let (mut added, mut retired) = (Vec::new(), Vec::new());
        for (hash, &current) in found {
            match known.get(hash) {
                None => {
                    self.tx.execute(
                        "INSERT INTO hashes VALUES (?1, ?2, ?3, ?4, NULL)",
                        params![post_id, hash, current, self.now],
                    )?;
                    added.push(hash.as_str());
                }
                Some(false) if current => {
                    self.tx.execute(
                        "UPDATE hashes SET is_current = 1, retired_at = NULL WHERE post_id = ?1 AND infohash = ?2",
                        params![post_id, hash],
                    )?;
                    added.push(hash.as_str());
                }
                Some(_) => {}
            }
        }
        for (hash, _) in known.iter().filter(|&(hash, &was)| was && found.get(hash) != Some(&true)) {
            self.tx.execute(
                "UPDATE hashes SET is_current = 0, retired_at = ?3 WHERE post_id = ?1 AND infohash = ?2",
                params![post_id, hash, self.now],
            )?;
            retired.push(hash.as_str());
        }
        Ok((added, retired))
    }

    /// Replaces the links of the hashes that are on the page. The others stay, without a position.
    fn save_magnets(&self, post_id: i64, found: &[Magnet]) -> Result<()> {
        let mut delete =
            self.tx.prepare_cached("DELETE FROM magnets WHERE post_id = ?1 AND infohash = ?2")?;
        let mut insert = self.tx.prepare_cached(
            "INSERT INTO magnets (post_id, infohash, uri, position) VALUES (?1, ?2, ?3, ?4)",
        )?;
        for magnet in found {
            delete.execute(params![post_id, magnet.infohash])?;
        }
        self.tx
            .prepare_cached("UPDATE magnets SET position = NULL WHERE post_id = ?1")?
            .execute([post_id])?;
        for magnet in found {
            insert.execute(params![post_id, magnet.infohash, magnet.uri, magnet.position])?;
        }
        Ok(())
    }

    pub fn commit(self) -> Result<()> {
        Ok(self.tx.commit()?)
    }
}
