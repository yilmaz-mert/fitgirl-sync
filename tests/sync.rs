//! The whole way, over real HTTP, against a small fake of the site.

use std::collections::VecDeque;
use std::error::Error;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use fitgirl_sync::api::Api;
use fitgirl_sync::parse::PARSER_VERSION;
use fitgirl_sync::store::Store;
use fitgirl_sync::sync::{self, Progress, lock};
use serde_json::{Value, json};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;
type Hook = Box<dyn FnMut(&mut Vec<Value>) + Send>;

#[derive(Default)]
struct State {
    posts: Vec<Value>,
    /// Statuses to answer with before anything else; 200 lets a request through.
    statuses: VecDeque<u16>,
    /// Runs once, after the request with this number.
    after: Option<(usize, Hook)>,
    requests: Vec<Vec<(String, String)>>,
    plain_page: bool,
    /// Leaves the number of posts out of the answers.
    without_total: bool,
    /// Sent with every answer.
    extra_header: String,
}

struct Site {
    state: Arc<Mutex<State>>,
    url: String,
}

fn locked(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

fn text<'a>(post: &'a Value, key: &str) -> &'a str {
    post[key].as_str().unwrap_or_default()
}

impl Site {
    fn new(posts: Vec<Value>) -> Outcome<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let url = format!("http://{}", listener.local_addr()?);
        let state = Arc::new(Mutex::new(State { posts, ..State::default() }));
        let shared = Arc::clone(&state);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let _ = answer(stream, &shared);
            }
        });
        Ok(Self { state, url })
    }

    fn api(&self) -> Api {
        Api::with(&self.url, 2, Duration::ZERO, Duration::ZERO)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        locked(&self.state)
    }

    fn put(&self, new: Value) {
        let mut state = self.state();
        state.posts.retain(|post| post["id"] != new["id"]);
        state.posts.push(new);
    }
}

fn answer(mut stream: TcpStream, state: &Mutex<State>) -> std::io::Result<()> {
    let mut lines = BufReader::new(stream.try_clone()?).lines();
    let first = lines.next().transpose()?.unwrap_or_default();
    for line in lines {
        if line?.is_empty() {
            break;
        }
    }
    let query = first.split(' ').nth(1).and_then(|path| path.split_once('?')).map_or("", |(_, q)| q);
    let query: Vec<(String, String)> = query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .map(|(key, value)| (key.to_owned(), value.replace("%3A", ":").replace("%2C", ",")))
        .collect();
    let get = |key: &str| query.iter().find(|(k, _)| k == key).map_or("", |(_, value)| value.as_str());

    let mut state = locked(state);
    let status = state.statuses.pop_front().unwrap_or(200);
    let mut found: Vec<Value> =
        state.posts.iter().filter(|post| text(post, "modified") > get("modified_after")).cloned().collect();
    found.sort_by_key(|post| text(post, "modified").to_owned());
    let size: usize = get("per_page").parse().unwrap_or(1);
    let page: usize = get("page").parse().unwrap_or(1);
    let total_posts = found.len();
    let total = total_posts.div_ceil(size);
    let posts: Vec<Value> = found.into_iter().skip((page - 1) * size).take(size).collect();
    state.requests.push(query);
    let done = state.requests.len();
    if let Some((_, mut hook)) = state.after.take_if(|(number, _)| *number == done) {
        hook(&mut state.posts);
    }
    let total = if state.plain_page { String::new() } else { format!("X-WP-TotalPages: {total}\r\n") };
    let total_posts =
        if state.without_total { String::new() } else { format!("X-WP-Total: {total_posts}\r\n") };
    let header = format!("{total}{total_posts}{}", state.extra_header);
    drop(state);

    let body = Value::from(posts).to_string();
    write!(
        stream,
        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n{header}\r\n{body}",
        body.len()
    )
}

fn hash(number: u32) -> String {
    format!("{number:040x}")
}

fn post_with(id: u32, content: String, modified: &str) -> Value {
    json!({
        "id": id, "link": format!("https://site/{id}/"), "title": { "rendered": format!("Game {id}") },
        "content": { "rendered": content }, "date_gmt": "2026-01-01T00:00:00",
        "modified": modified, "modified_gmt": modified,
    })
}

fn post(id: u32, hash_number: u32, modified: &str) -> Value {
    let content =
        format!(r#"Repack Size: 1 GB<br><a href="magnet:?xt=urn:btih:{}">m</a>"#, hash(hash_number));
    post_with(id, content, modified)
}

fn day(day: u32) -> String {
    format!("2026-01-{day:02}T00:00:00")
}

/// Seven repacks, one a day.
fn seven() -> Vec<Value> {
    (1..=7).map(|n| post(n, n, &day(n))).collect()
}

fn sync(store: &mut Store, api: &Api, full: bool) -> fitgirl_sync::Result<usize> {
    sync::sync(store, api, full, &mut |_| {})
}

fn sync_as(store: &mut Store, api: &Api, full: bool, parser: u32) -> fitgirl_sync::Result<usize> {
    sync::sync_as(store, api, full, parser, &mut |_| {})
}

fn synced(site: &Site) -> Outcome<(Store, String)> {
    let mut store = Store::in_memory()?;
    sync(&mut store, &site.api(), false)?;
    let cursor = cursor(&store)?;
    Ok((store, cursor))
}

fn cursor(store: &Store) -> Outcome<String> {
    Ok(text(&store.status()?, "cursor").to_owned())
}

fn changes(store: &Store, since: &str) -> Outcome<Vec<Value>> {
    Ok(store.changes(since)?["items"].as_array().cloned().unwrap_or_default())
}

fn ids(store: &Store) -> Outcome<Vec<u64>> {
    let list = store.list()?;
    Ok(list["items"].as_array().into_iter().flatten().filter_map(|item| item["post_id"].as_u64()).collect())
}

fn code<T>(result: fitgirl_sync::Result<T>) -> &'static str {
    result.err().map_or("no error", |error| error.code())
}

#[test]
fn first_run_reads_everything_and_reports_no_changes() -> Outcome {
    let site = Site::new(seven())?;
    let (store, _) = synced(&site)?;
    assert_eq!(ids(&store)?, [1, 2, 3, 4, 5, 6, 7]);
    let status = store.status()?;
    assert_eq!(
        (&status["complete"], &status["changes"], &status["hashes"]),
        (&json!(true), &json!(0), &json!(7))
    );
    Ok(())
}

#[test]
fn nothing_new_is_one_request_and_no_change() -> Outcome {
    let site = Site::new(seven())?;
    let (mut store, cursor) = synced(&site)?;
    let api = site.api();
    sync(&mut store, &api, false)?;
    assert_eq!((api.requests(), changes(&store, &cursor)?.len()), (1, 0));
    Ok(())
}

#[test]
fn new_repack_and_replaced_hash() -> Outcome {
    let site = Site::new(seven())?;
    let (mut store, start) = synced(&site)?;
    site.put(post(3, 33, &day(10)));
    site.put(post(8, 8, &day(11)));
    sync(&mut store, &site.api(), false)?;
    let found = changes(&store, &start)?;
    assert_eq!(found.len(), 2);
    assert_eq!(
        (&found[0]["kind"], &found[0]["post_id"], &found[0]["reason"]),
        (&json!("updated"), &json!(3), &json!("site"))
    );
    assert_eq!(
        (&found[0]["hashes_added"], &found[0]["hashes_retired"]),
        (&json!([hash(33)]), &json!([hash(3)]))
    );
    assert_eq!((&found[1]["kind"], &found[1]["name"]), (&json!("new"), &json!("Game 8")));
    assert_eq!(found[1]["fields"]["repack_size"], json!({ "old": null, "new": "1 GB" }));

    let old = &store.list()?["items"][2]["hashes"][1];
    assert_eq!((&old["infohash"], &old["is_current"]), (&json!(hash(3)), &json!(false)));
    assert!(old["retired_at"].is_string());

    // The cursor moves on: the second change only, then none.
    let after_first = format!("{}:1", start.split(':').next().unwrap_or_default());
    assert_eq!(changes(&store, &after_first)?.len(), 1);
    assert_eq!(changes(&store, &cursor(&store)?)?.len(), 0);
    Ok(())
}

/// (post, hash, current, position, link)
fn magnets(store: &Store) -> Outcome<Vec<Value>> {
    let answer = store.magnets()?;
    let items = answer["items"].as_array().cloned().unwrap_or_default();
    let row = |m: &Value| json!([m["post_id"], m["infohash"], m["is_current"], m["position"], m["magnet"]]);
    Ok(items.iter().map(row).collect())
}

#[test]
fn magnets_follow_their_hashes() -> Outcome {
    let site = Site::new(seven())?;
    let (mut store, start) = synced(&site)?;
    let link = |n: u32, rest: &str| format!("magnet:?xt=urn:btih:{}{rest}", hash(n));
    let with = |n: u32, rest: &str| format!(r#"Repack Size: 1 GB<br><a href="{}">m</a>"#, link(n, rest));
    assert_eq!(store.magnets()?["complete"], json!(true));
    assert_eq!(magnets(&store)?[2], json!([3, hash(3), true, 0, link(3, "")]));

    // Other trackers replace the link; that alone is no change.
    site.put(post_with(3, with(3, "&#038;tr=x"), &day(10)));
    sync(&mut store, &site.api(), false)?;
    assert_eq!(magnets(&store)?[2], json!([3, hash(3), true, 0, link(3, "&tr=x")]));
    assert_eq!((magnets(&store)?.len(), changes(&store, &start)?.len()), (7, 0));

    // Another torrent: the old link stays, as not current.
    site.put(post_with(3, with(33, ""), &day(11)));
    sync(&mut store, &site.api(), false)?;
    assert_eq!(
        magnets(&store)?[2..4],
        [json!([3, hash(33), true, 0, link(33, "")]), json!([3, hash(3), false, null, link(3, "&tr=x")])]
    );

    // The post is no longer a repack: nothing of it is on a page any more.
    site.put(post_with(3, "<p>gone</p>".into(), &day(12)));
    sync(&mut store, &site.api(), false)?;
    assert_eq!(
        magnets(&store)?[2..4],
        [json!([3, hash(3), false, null, link(3, "&tr=x")]), json!([3, hash(33), false, null, link(33, "")])]
    );
    Ok(())
}

fn links(hashes: &[u32]) -> String {
    let links = hashes.iter().map(|&n| format!(r#"<a href="magnet:?xt=urn:btih:{}">m</a>"#, hash(n)));
    format!("Repack Size: 1 GB<br>{}", links.collect::<String>())
}

#[test]
fn magnets_come_in_the_order_of_the_page() -> Outcome {
    let site = Site::new(seven())?;
    let old_version = format!(r#"<div class="su-spoiler">{}</div>"#, links(&[20]));
    site.put(post_with(3, format!("{old_version}{}", links(&[90, 50, 70])), &day(3)));
    let (mut store, start) = synced(&site)?;
    let of_3 = |store: &Store| -> Outcome<Vec<Value>> {
        let rows = magnets(store)?.into_iter().filter(|row| row[0] == json!(3));
        Ok(rows.map(|row| json!([row[1], row[2], row[3]])).collect())
    };
    // Current ones first, although an older version stands above them.
    let expected = [(90, true, 1), (50, true, 2), (70, true, 3), (20, false, 0)];
    assert_eq!(of_3(&store)?, expected.map(|(n, current, place)| json!([hash(n), current, place])));

    // Another order on the page is another position, but no change; 90 has left.
    site.put(post_with(3, links(&[70, 50]), &day(10)));
    sync(&mut store, &site.api(), false)?;
    assert_eq!(
        of_3(&store)?,
        [
            json!([hash(70), true, 0]),
            json!([hash(50), true, 1]),
            json!([hash(20), false, null]),
            json!([hash(90), false, null])
        ]
    );
    site.put(post_with(3, links(&[50, 70]), &day(11)));
    sync(&mut store, &site.api(), false)?;
    assert_eq!(of_3(&store)?[..2], [json!([hash(50), true, 0]), json!([hash(70), true, 1])]);
    let found = changes(&store, &start)?;
    assert_eq!((found.len(), &found[0]["hashes_retired"]), (1, &json!([hash(90)])));
    Ok(())
}

#[test]
fn a_database_of_version_2_gets_its_positions_with_the_next_sync() -> Outcome {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("x.db");
    let site = Site::new(seven())?;
    site.put(post_with(3, links(&[90, 50]), &day(3)));
    sync_as(&mut Store::create(&path)?, &site.api(), false, 2)?;
    rusqlite::Connection::open(&path)?
        .execute_batch("ALTER TABLE magnets DROP COLUMN position; PRAGMA user_version = 2")?;

    let mut store = Store::open(&path)?;
    let start = cursor(&store)?;
    let answer = store.magnets()?;
    assert_eq!((&answer["schema_version"], &answer["complete"]), (&json!(1), &json!(false)));
    let before = magnets(&store)?;
    assert_eq!((before.len(), before.iter().all(|row| row[3].is_null())), (8, true));

    sync(&mut store, &site.api(), false)?;
    assert_eq!(store.magnets()?["complete"], json!(true));
    let after = magnets(&store)?;
    assert_eq!((after.len(), after.iter().any(|row| row[3].is_null())), (8, false));
    assert_eq!((&after[2][1], &after[3][1]), (&json!(hash(90)), &json!(hash(50))));
    assert_eq!((cursor(&store)?, changes(&store, &start)?.len()), (start, 0));
    Ok(())
}

fn progress(store: &mut Store, site: &Site, parser: u32) -> Outcome<Vec<(usize, Option<u32>, i64)>> {
    let mut found = Vec::new();
    sync::sync_as(store, &site.api(), false, parser, &mut |p: Progress| {
        found.push((p.posts, p.total, p.games))
    })?;
    Ok(found)
}

#[test]
fn progress_after_every_page() -> Outcome {
    let site = Site::new(seven())?;
    let mut store = Store::in_memory()?;
    // Pages overlap by a post, which counts once: the end is the total.
    let whole = |games: [i64; 6]| [2, 3, 4, 5, 6, 7].map(|n| (n, Some(7), games[n - 2]));
    assert_eq!(progress(&mut store, &site, PARSER_VERSION)?, whole([2, 3, 4, 5, 6, 7]));
    // One walk for the last day, then one for the whole archive: each counts for itself.
    // The games are in the database already.
    let both = [&[(1, Some(1), 7)][..], &whole([7; 6])].concat();
    assert_eq!(progress(&mut store, &site, PARSER_VERSION + 1)?, both);

    site.state().without_total = true;
    assert_eq!(progress(&mut store, &site, PARSER_VERSION + 1)?, [(1, None, 7)]);

    let line = Progress { posts: 3520, total: Some(8354), games: 3160 }.to_json()?;
    assert_eq!(line, r#"{"progress":{"posts":3520,"total":8354,"games":3160}}"#);
    let line = Progress { posts: 1, total: None, games: 0 }.to_json()?;
    assert_eq!(line, r#"{"progress":{"posts":1,"total":null,"games":0}}"#);
    Ok(())
}

#[test]
fn games_go_on_after_an_interruption_and_leave_out_what_is_no_repack() -> Outcome {
    let mut posts = seven();
    posts[1] = post_with(2, "<p>Updates Digest</p>".into(), &day(2));
    let site = Site::new(posts)?;
    site.state().statuses = [200, 200, 200, 403].into();
    let mut store = Store::in_memory()?;
    let mut found = Vec::new();
    let cut = sync::sync(&mut store, &site.api(), false, &mut |p| found.push((p.posts, p.games)));
    assert_eq!((code(cut), found), ("blocked", vec![(2, 1), (3, 2), (4, 3)]));
    // The rest: posts start again, games do not.
    let rest = progress(&mut store, &site, PARSER_VERSION)?;
    assert_eq!(rest, [(2, Some(4), 4), (3, Some(4), 5), (4, Some(4), 6)]);

    site.put(post_with(3, "<p>gone</p>".into(), &day(10)));
    let last = progress(&mut store, &site, PARSER_VERSION)?;
    assert_eq!(last.last().map(|p| p.2), Some(5));
    Ok(())
}

#[test]
fn a_database_of_0_3_gets_the_installed_size_with_the_next_sync() -> Outcome {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("x.db");
    let site = Site::new(seven())?;
    let content = format!("{}<ul><li>HDD space after installation: up to 6 GB</ul>", links(&[3]));
    site.put(post_with(3, content, &day(3)));
    sync_as(&mut Store::create(&path)?, &site.api(), false, 3)?;
    rusqlite::Connection::open(&path)?.execute_batch(
        "UPDATE repacks SET data = json_remove(data, '$.installed_size', '$.installed_size_mb')",
    )?;

    let mut store = Store::open(&path)?;
    let start = cursor(&store)?;
    let list = store.list()?;
    assert_eq!(list["schema_version"], json!(1));
    for field in ["installed_size", "installed_size_mb"] {
        assert_eq!(list["items"][2].get(field), Some(&Value::Null), "{field} is there before the sync");
    }
    // Gone from the site altogether, so never read again.
    site.state().posts.retain(|post| post["id"] != json!(1));

    sync(&mut store, &site.api(), false)?;
    let list = store.list()?;
    let sizes = |n: usize| (&list["items"][n]["installed_size"], &list["items"][n]["installed_size_mb"]);
    assert_eq!(sizes(2), (&json!("up to 6 GB"), &json!(6144.0)));
    assert_eq!(sizes(0), (&Value::Null, &Value::Null));
    assert_eq!(list["items"][0].get("installed_size"), Some(&Value::Null));

    // Only the post with the line has changed, and not on the site.
    let found = changes(&store, &start)?;
    assert_eq!(found.len(), 1);
    assert_eq!(
        (&found[0]["post_id"], &found[0]["kind"], &found[0]["reason"]),
        (&json!(3), &json!("updated"), &json!("parser"))
    );
    assert_eq!(
        found[0]["fields"],
        json!({
            "installed_size": { "old": null, "new": "up to 6 GB" },
            "installed_size_mb": { "old": null, "new": 6144.0 },
        })
    );
    sync(&mut store, &site.api(), false)?;
    assert_eq!(changes(&store, &start)?.len(), 1, "read again only once");
    Ok(())
}

#[test]
fn a_page_that_is_not_stored_is_no_progress() -> Outcome {
    let site = Site::new(seven())?;
    site.state().statuses = [200, 200, 403].into();
    let mut found = Vec::new();
    let result = sync::sync(&mut Store::in_memory()?, &site.api(), false, &mut |p| found.push(p.posts));
    assert_eq!((code(result), found), ("blocked", vec![2, 3]));
    Ok(())
}

#[test]
fn a_database_of_version_1_gets_its_magnets_with_the_next_sync() -> Outcome {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("x.db");
    let site = Site::new(seven())?;
    sync_as(&mut Store::create(&path)?, &site.api(), false, 1)?;
    rusqlite::Connection::open(&path)?.execute_batch("DROP TABLE magnets; PRAGMA user_version = 1")?;

    let mut store = Store::open(&path)?;
    let start = cursor(&store)?;
    let answer = store.magnets()?;
    assert_eq!((&answer["complete"], &answer["items"]), (&json!(false), &json!([])));
    sync(&mut store, &site.api(), false)?;
    assert_eq!((magnets(&store)?.len(), &store.magnets()?["complete"]), (7, &json!(true)));
    assert_eq!(changes(&store, &start)?.len(), 0);
    Ok(())
}

#[test]
fn an_edit_of_nothing_stored_is_no_change() -> Outcome {
    let site = Site::new(seven())?;
    let (mut store, start) = synced(&site)?;
    let mut edited = post(3, 3, &day(10));
    edited["content"]["rendered"] =
        format!("{}<p>typo fixed</p>", text(&edited["content"], "rendered")).into();
    site.put(edited);
    sync(&mut store, &site.api(), false)?;
    assert_eq!(changes(&store, &start)?.len(), 0);
    assert_eq!(store.list()?["items"][2]["modified_at"], json!("2026-01-10T00:00:00Z"));
    Ok(())
}

#[test]
fn removed_and_back_again() -> Outcome {
    let site = Site::new(seven())?;
    let (mut store, start) = synced(&site)?;
    site.put(post_with(3, "<p>gone</p>".into(), &day(10)));
    sync(&mut store, &site.api(), false)?;
    sync(&mut store, &site.api(), false)?;
    site.put(post(3, 3, &day(11)));
    sync(&mut store, &site.api(), false)?;
    let found = changes(&store, &start)?;
    assert_eq!(found.len(), 2);
    assert_eq!((&found[0]["kind"], &found[0]["hashes_retired"]), (&json!("removed"), &json!([hash(3)])));
    assert_eq!((&found[1]["kind"], &found[1]["hashes_added"]), (&json!("updated"), &json!([hash(3)])));
    assert_eq!(found[1]["fields"]["removed"], json!({ "old": true, "new": false }));
    Ok(())
}

#[test]
fn an_interrupted_first_run_continues() -> Outcome {
    let site = Site::new(seven())?;
    site.state().statuses = [200, 200, 403].into();
    let mut store = Store::in_memory()?;
    assert_eq!(code(sync(&mut store, &site.api(), false)), "blocked");
    assert_eq!(store.status()?["complete"], json!(false));
    assert!(!ids(&store)?.is_empty());

    site.state().requests.clear();
    sync(&mut store, &site.api(), false)?;
    assert!(
        site.state().requests[0].iter().any(|(key, _)| key == "modified_after"),
        "started from the beginning"
    );
    let status = store.status()?;
    assert_eq!((ids(&store)?.len(), &status["complete"], &status["changes"]), (7, &json!(true), &json!(0)));
    Ok(())
}

#[test]
fn edits_and_deletions_during_a_walk_skip_nothing() -> Outcome {
    let site = Site::new(seven())?;
    site.state().after = Some((
        2,
        Box::new(|posts| {
            posts.retain(|post| post["id"] != json!(1)); // already read: shifts every page
            posts.retain(|post| post["id"] != json!(6));
            posts.push(post(6, 66, &day(20)));
        }),
    ));
    let (store, _) = synced(&site)?;
    assert_eq!(ids(&store)?, [1, 2, 3, 4, 5, 6, 7]);
    assert_eq!(store.list()?["items"][5]["hashes"][0]["infohash"], json!(hash(66)));
    Ok(())
}

#[test]
fn more_posts_in_one_second_than_fit_on_a_page() -> Outcome {
    let mut posts = seven();
    posts.extend((10..=16).map(|n| post(n, n, &day(4))));
    let (store, _) = synced(&Site::new(posts)?)?;
    assert_eq!(ids(&store)?.len(), 14);
    Ok(())
}

#[test]
fn short_failures_are_retried_and_long_ones_reported() -> Outcome {
    let site = Site::new(seven())?;
    site.state().statuses = [503, 429].into();
    let (mut store, start) = synced(&site)?;
    assert_eq!(ids(&store)?.len(), 7);
    site.state().statuses = [503; 5].into();
    assert_eq!(code(sync(&mut store, &site.api(), false)), "unreachable");
    site.put(post(8, 8, &day(9)));
    sync(&mut store, &site.api(), false)?;
    assert_eq!(changes(&store, &start)?.len(), 1);
    Ok(())
}

#[test]
fn a_page_that_is_not_from_the_api_is_refused() -> Outcome {
    let site = Site::new(seven())?;
    site.state().plain_page = true;
    assert_eq!(code(sync(&mut Store::in_memory()?, &site.api(), false)), "unexpected_answer");
    Ok(())
}

#[test]
fn a_new_site_format_changes_nothing() -> Outcome {
    let site = Site::new(seven())?;
    let (mut store, start) = synced(&site)?;
    let before = store.list()?;
    for n in 1..=7 {
        site.put(post_with(n, "Repack Size: 1 GB<br>[button]".into(), &day(10 + n)));
    }
    let api = Api::with(&site.url, 100, Duration::ZERO, Duration::ZERO);
    assert_eq!(code(sync(&mut store, &api, false)), "format_changed");
    assert_eq!(store.list()?, before);
    assert_eq!(changes(&store, &start)?.len(), 0);
    Ok(())
}

#[test]
fn a_site_without_repacks_is_not_a_finished_first_run() -> Outcome {
    let site = Site::new((1..=5).map(|n| post_with(n, "<p>?</p>".into(), &day(n))).collect())?;
    let mut store = Store::in_memory()?;
    assert_eq!(code(sync(&mut store, &site.api(), false)), "format_changed");
    assert_eq!(store.status()?["complete"], json!(false));
    site.state().posts = seven();
    sync(&mut store, &site.api(), false)?;
    assert_eq!(ids(&store)?.len(), 7);
    Ok(())
}

#[test]
fn a_new_parser_reads_everything_again_and_says_why() -> Outcome {
    let site = Site::new(seven())?;
    let (mut store, start) = synced(&site)?;
    // The same post, read differently: its time of change stays.
    site.put(post(2, 22, &day(2)));
    sync(&mut store, &site.api(), false)?;
    assert_eq!(changes(&store, &start)?.len(), 0);

    site.state().requests.clear();
    site.state().statuses = [200, 200, 403].into(); // the recent walk, then the full one is cut off
    assert_eq!(code(sync_as(&mut store, &site.api(), false, PARSER_VERSION + 1)), "blocked");
    sync_as(&mut store, &site.api(), false, PARSER_VERSION + 1)?;
    let found = changes(&store, &start)?;
    assert_eq!(found.len(), 1);
    assert_eq!((&found[0]["post_id"], &found[0]["reason"]), (&json!(2), &json!("parser")));

    let api = site.api();
    sync_as(&mut store, &api, false, PARSER_VERSION + 1)?;
    assert_eq!(api.requests(), 1);
    Ok(())
}

#[test]
fn full_reads_everything_again() -> Outcome {
    let site = Site::new(seven())?;
    let (mut store, _) = synced(&site)?;
    assert!(sync(&mut store, &site.api(), true)? >= 7);
    assert_eq!(store.status()?["changes"], json!(0));
    Ok(())
}

#[test]
fn cursors_of_another_database_are_refused() -> Outcome {
    let site = Site::new(seven())?;
    let (store, start) = synced(&site)?;
    let (_, other) = synced(&site)?;
    let id = start.split(':').next().unwrap_or_default();
    for wrong in [other.as_str(), &format!("{id}:1"), &format!("{id}:-1"), "", "x", id] {
        assert_eq!(code(store.changes(wrong)), "unknown_cursor", "{wrong:?}");
    }
    Ok(())
}

#[test]
fn a_second_sync_is_kept_out() -> Outcome {
    let folder = tempfile::tempdir()?;
    let db = folder.path().join("new folder").join("x.db");
    let first = lock(&db)?;
    assert_eq!(code(lock(&db)), "busy");
    drop(first);
    assert_eq!(code(lock(&db)), "no error");
    assert_eq!(code(Store::open(&db)), "no_data");
    Ok(())
}

#[test]
fn repacks_without_any_hash_are_not_a_finished_first_run() -> Outcome {
    let posts = (1..=7).map(|n| post_with(n, "Repack Size: 1 GB<br>[button]".into(), &day(n))).collect();
    let mut store = Store::in_memory()?;
    assert_eq!(code(sync(&mut store, &Site::new(posts)?.api(), false)), "format_changed");
    assert_eq!(store.status()?["complete"], json!(false));
    Ok(())
}

#[test]
fn a_failed_run_does_not_shorten_the_look_back() -> Outcome {
    let site = Site::new(seven())?;
    let (mut store, start) = synced(&site)?;
    // The site's clock went back: modified after the last sync, but with an earlier time.
    site.put(post(8, 8, "2026-01-06T23:30:00"));
    site.state().statuses = [403].into();
    assert_eq!(code(sync(&mut store, &site.api(), false)), "blocked");
    sync(&mut store, &site.api(), false)?;
    assert_eq!(changes(&store, &start)?.len(), 1);
    Ok(())
}

#[test]
fn old_posts_that_only_a_new_parser_understands_are_not_news_of_the_site() -> Outcome {
    let mut posts = seven();
    posts.push(post_with(8, "<p>?</p>".into(), &day(1)));
    let site = Site::new(posts)?;
    let (mut store, start) = synced(&site)?;
    // An edit that parser 1 misreads as the end of a repack.
    site.put(post_with(3, "<p>?</p>".into(), &day(9)));
    sync(&mut store, &site.api(), false)?;
    // Parser 2 understands both; the site has not touched them again.
    site.put(post(8, 8, &day(1)));
    site.put(post(3, 3, &day(9)));
    sync_as(&mut store, &site.api(), false, PARSER_VERSION + 1)?;
    let found: Vec<_> = changes(&store, &start)?
        .iter()
        .map(|c| (c["post_id"].as_u64(), text(c, "kind").to_owned(), text(c, "reason").to_owned()))
        .collect();
    let expected = [(3, "removed", "site"), (3, "updated", "parser"), (8, "new", "parser")];
    assert_eq!(found, expected.map(|(id, kind, reason)| (Some(id), kind.to_owned(), reason.to_owned())));
    Ok(())
}

#[test]
fn the_same_parser_never_blames_itself() -> Outcome {
    let site = Site::new(seven())?;
    let (mut store, start) = synced(&site)?;
    site.put(post(7, 77, &day(7))); // other content, same time
    sync(&mut store, &site.api(), false)?;
    assert_eq!(changes(&store, &start)?[0]["reason"], json!("site"));
    Ok(())
}

#[test]
fn empty_lists_are_not_among_the_fields_of_a_new_repack() -> Outcome {
    let site = Site::new(seven())?;
    let (mut store, start) = synced(&site)?;
    site.put(post(8, 8, &day(9)));
    sync(&mut store, &site.api(), false)?;
    let fields = &changes(&store, &start)?[0]["fields"];
    assert!(
        fields.get("name").is_some() && fields.get("genres").is_none() && fields.get("version").is_none()
    );
    Ok(())
}

#[test]
fn the_wait_the_site_asks_for_is_respected() -> Outcome {
    let site = Site::new(seven())?;
    site.state().statuses = [429].into();
    site.state().extra_header = "Retry-After: 3600\r\n".into();
    let api = site.api();
    assert_eq!(code(api.posts(None, 1)), "unreachable");
    assert_eq!(api.requests(), 1);

    site.state().statuses = [429].into();
    site.state().extra_header = "Retry-After: 0\r\n".into();
    let api = Api::with(&site.url, 2, Duration::from_millis(200), Duration::ZERO);
    let begin = std::time::Instant::now();
    api.posts(None, 1)?;
    assert!(begin.elapsed() >= Duration::from_millis(200));
    Ok(())
}

#[test]
fn an_endless_redirect_is_not_repeated() -> Outcome {
    let site = Site::new(seven())?;
    site.state().statuses = [302; 40].into();
    site.state().extra_header = format!("Location: {}/posts\r\n", site.url);
    assert_eq!(code(site.api().posts(None, 1)), "unexpected_answer");
    assert!(site.state().requests.len() <= 4);
    Ok(())
}

#[test]
fn a_post_of_another_shape_is_a_new_format() -> Outcome {
    let site = Site::new(seven())?;
    let mut odd = post(2, 2, &day(2));
    odd["title"] = Value::Null;
    site.put(odd);
    assert_eq!(code(site.api().posts(None, 1)), "format_changed");
    Ok(())
}
