//! Walks the site from the oldest change to the newest.
//!
//! First run, resumed run and daily run are the same walk with another start: always
//! "what was modified after the last post I have", so a post that is edited or deleted
//! meanwhile cannot make it skip another one. State in `meta`:
//! - `cursor`: `modified` of the last stored post, in the site's local time as it came.
//! - `walk`: `full` or `recent` while a walk is unfinished; `walk_parser` its parser.
//! - `complete`: a full walk has reached the end once. Changes are logged from then on.
//! - `parser`: the parser that has read every post.

use std::collections::HashSet;
use std::fs::{File, OpenOptions, TryLockError};
use std::path::Path;

use serde::Serialize;

use crate::api::{Api, Page};
use crate::parse::{PARSER_VERSION, Parser, Repack};
use crate::store::Store;
use crate::{Error, Result, log};

/// How far a daily run looks back: covers a clock change of the site.
const OVERLAP: &str = "-1 day";
/// `modified_after` is strict, and several posts can share a second.
const SAME_SECOND: &str = "-1 second";
/// Of the known repacks on a page, so many have to lose all hashes at once (and be
/// more than half) before it is taken for a new format rather than for edits.
const SUSPICIOUS: usize = 5;

/// How far a walk is, after a page is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Progress {
    /// Different posts read in this walk. Pages overlap, so this is less than all posts read.
    pub posts: usize,
    /// Posts ahead of the walk when it began, if the site said so.
    pub total: Option<u32>,
    /// Repacks in the database, from this walk or an earlier one, without the removed ones.
    pub games: i64,
}

impl Progress {
    /// The line on stderr.
    pub fn to_json(self) -> Result<String> {
        #[derive(Serialize)]
        struct Line {
            progress: Progress,
        }
        Ok(serde_json::to_string(&Line { progress: self })?)
    }
}

/// Keeps a second sync out. The system lets go of it if the process dies.
pub fn lock(db: &Path) -> Result<File> {
    let mut path = db.as_os_str().to_owned();
    path.push(".lock");
    if let Some(folder) = db.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let file = OpenOptions::new().create(true).truncate(false).write(true).open(path)?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(Error::Busy),
        Err(TryLockError::Error(error)) => Err(error.into()),
    }
}

/// Brings the store up to date. Returns the number of posts read.
pub fn sync(
    store: &mut Store,
    api: &Api,
    full: bool,
    on_progress: &mut dyn FnMut(Progress),
) -> Result<usize> {
    sync_as(store, api, full, PARSER_VERSION, on_progress)
}

/// As [`sync`], for a given parser version.
pub fn sync_as(
    store: &mut Store,
    api: &Api,
    full: bool,
    parser_version: u32,
    on_progress: &mut dyn FnMut(Progress),
) -> Result<usize> {
    let parser = Parser::new()?;
    let version = parser_version.to_string();
    let walk = store.meta("walk")?;
    let mut count = 0;

    let full_walk_open = walk.as_deref() == Some("full");
    if store.meta("complete")?.is_some() && !full && !full_walk_open {
        let start = match store.meta("cursor")? {
            Some(cursor) if walk.is_none() => store.shift_time(&cursor, OVERLAP)?,
            Some(cursor) => store.shift_time(&cursor, SAME_SECOND)?,
            None => None,
        };
        count += walk_from(store, api, &parser, parser_version, "recent", start, on_progress)?;
        if store.meta("parser")?.as_deref() == Some(&version) {
            return Ok(count);
        }
        log("this version reads posts differently: reading the whole archive again");
    }

    let mut start = None;
    if full_walk_open && store.meta("walk_parser")?.as_deref() == Some(&version) {
        if let Some(cursor) = store.meta("cursor")? {
            log(&format!("continuing after {cursor}"));
            start = store.shift_time(&cursor, SAME_SECOND)?;
        }
    } else {
        let batch = store.begin()?;
        batch.set_meta("walk", Some("full"))?;
        batch.set_meta("walk_parser", Some(&version))?;
        batch.set_meta("cursor", None)?;
        batch.commit()?;
    }
    count += walk_from(store, api, &parser, parser_version, "full", start, on_progress)?;
    Ok(count)
}

fn walk_from(
    store: &mut Store,
    api: &Api,
    parser: &Parser,
    version: u32,
    walk: &str,
    start: Option<String>,
    on_progress: &mut dyn FnMut(Progress),
) -> Result<usize> {
    let log_changes = store.meta("complete")?.is_some();
    let mut after = start;
    let mut number = 1;
    let mut count = 0;
    let mut seen = HashSet::new();
    let mut total = None;
    loop {
        let page = api.posts(after.as_deref(), number)?;
        check_order(&page, after.as_deref())?;
        count += page.posts.len();
        seen.extend(page.posts.iter().map(|post| post.id));
        let total = *total.get_or_insert(page.total_posts);
        let last = page.posts.last().map(|post| post.modified.clone());
        let next = match &last {
            Some(last) => Some(
                store
                    .shift_time(last, SAME_SECOND)?
                    .ok_or_else(|| Error::UnexpectedAnswer(format!("{last:?} is not a time")))?,
            ),
            None => None,
        };
        save_page(store, parser, version, walk, &page, log_changes)?;
        if let Some(last) = &last {
            log(&format!("{} posts, up to {last}", seen.len()));
        }
        on_progress(Progress { posts: seen.len(), total, games: store.games()? });
        if number >= page.total_pages {
            break;
        }
        if next.is_none() || next == after {
            number += 1; // a whole page of posts from the same second
        } else {
            after = next;
            number = 1;
        }
    }
    finish(store)?;
    Ok(count)
}

/// If the site ignored the order or the start, the walk would skip posts or never end.
fn check_order(page: &Page, after: Option<&str>) -> Result<()> {
    let times = || page.posts.iter().map(|post| post.modified.as_str());
    let starts_later = times().next().is_none_or(|first| after.is_none_or(|after| first > after));
    if starts_later && times().is_sorted() {
        Ok(())
    } else {
        Err(Error::UnexpectedAnswer("posts are not in the requested order".into()))
    }
}

fn save_page(
    store: &mut Store,
    parser: &Parser,
    version: u32,
    walk: &str,
    page: &Page,
    log_changes: bool,
) -> Result<()> {
    let parsed: Vec<Option<Repack>> = page.posts.iter().map(|post| parser.parse(post)).collect();
    let batch = store.begin()?;
    let (mut known, mut lost) = (0, 0);
    for (post, repack) in page.posts.iter().zip(&parsed) {
        if batch.has_current_hash(post.id)? {
            known += 1;
            lost += usize::from(repack.as_ref().is_none_or(|repack| repack.hashes.is_empty()));
        }
    }
    if known >= SUSPICIOUS && lost * 2 > known {
        return Err(Error::FormatChanged(format!("{lost} of {known} known repacks have no hash any more")));
    }
    for (post, repack) in page.posts.iter().zip(&parsed) {
        let modified_at = format!("{}Z", post.modified_gmt);
        batch.save(post.id, &modified_at, version, repack.as_ref(), log_changes)?;
    }
    if let Some(last) = page.posts.last() {
        batch.set_meta("cursor", Some(&last.modified))?;
        // Not earlier: until a page is stored, the next run has to look back as far as this one.
        batch.set_meta("walk", Some(walk))?;
    }
    batch.commit()
}

fn finish(store: &mut Store) -> Result<()> {
    let (repacks, with_hash) = store.repack_counts()?;
    let full = store.meta("walk")?.as_deref() == Some("full");
    let version = store.meta("walk_parser")?;
    let batch = store.begin()?;
    batch.set_meta("walk", None)?;
    // On a new database there are no known hashes to miss, so look at the whole: 98 % have one.
    if with_hash * 2 <= repacks {
        batch.set_meta("cursor", None)?;
        batch.commit()?;
        return Err(Error::FormatChanged(format!("only {with_hash} of {repacks} repacks have an infohash")));
    }
    if full {
        batch.set_meta("complete", Some("1"))?;
        batch.set_meta("parser", version.as_deref())?;
    }
    let now = batch.now().to_owned();
    batch.set_meta("last_sync_at", Some(&now))?;
    batch.commit()
}
