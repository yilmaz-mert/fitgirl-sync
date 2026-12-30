# Calling fitgirl-sync from another program

How to run `fitgirl-sync.exe` and read its answers. Rely only on what is written here. Do not open the database yourself: its schema can change without notice.

`schema_version` (now `1`) goes up only with a change that breaks an older reader. Do not process a number you do not know, and ignore fields you do not know.

## Flow

1. Run `sync`. The first time it reads the whole archive, which can take minutes.
2. Run `list`. If `complete` is `true`, store the records and the `cursor` on your side.
3. From then on, regularly run `sync` and then `changes --since <your cursor>`. Process the changes, then store the new `cursor`.
4. If `changes` fails with `unknown_cursor`, the database was deleted or replaced: go back to step 2.

While `complete` is `false`, the first run has not finished. Do not take such a list for the whole, and do not store its `cursor`.

## Commands

`--db <file>` is always required. `sync` creates the folder if needed, and a `<file>.lock` beside the database. Suggested place in a Tauri app: `<app_local_data_dir>/fitgirl/fitgirl.db`.

| Command | Fields added to the answer |
|---|---|
| `sync --db <file> [--full]` | `posts_read`, `requests`, `new_changes` |
| `changes --db <file> --since <cursor>` | `items`: the changes, oldest first |
| `list --db <file>` | `items`: every record |
| `magnets --db <file>` | `items`: every magnet link |
| `status --db <file>` | `last_sync_at`, `unfinished_walk`, `repacks`, `removed_repacks`, `hashes`, `current_hashes`, `changes` |

`--full` reads the archive from the start. It is rarely needed: a new version of the program that reads posts differently does so by itself.

Every successful answer is a single JSON document on stdout (UTF-8) with `schema_version`, `cursor` and `complete`. Times are UTC.

### A record of `list`

```json
{
  "post_id": 12345,
  "title": "Game – v1.2 + 2 DLCs", "name": "Game", "version": "v1.2 + 2 DLCs", "repack_no": "7435",
  "url": "https://…", "published_at": "2026-12-29T06:40:23Z", "modified_at": "2026-12-29T06:40:23Z",
  "genres": ["RPG", "3D"], "companies": "…", "languages": "RUS/ENG/MULTI10",
  "original_size": "5.9 GB", "original_size_mb": 6041.6,
  "repack_size": "from 3.5 GB", "repack_size_mb": 3584.0,
  "installed_size": "up to 6 GB (9 GB during installation)", "installed_size_mb": 6144.0,
  "cover_url": "https://…", "screenshots": ["https://…"],
  "removed_at": null,
  "hashes": [
    { "infohash": "<40 lower-case hex digits>", "is_current": true, "first_seen": "2026-12-30T00:00:00Z", "retired_at": null }
  ]
}
```

- `version`, `repack_no`, `companies`, `languages`, the sizes and `cover_url` can be `null`. `hashes` can be empty.
- `*_size` is the text on the site. `original_size_mb` and `repack_size_mb` are the smallest value in it, so a lower bound for "from 3.5 GB".
- `installed_size` and `installed_size_mb` (since 0.4.0) are the "HDD space after installation" of the post. Here the number is the **largest** value, because that is the room to keep free: 6144 for "up to 6 GB". What is in brackets does not count, such as the room that is needed only during the installation. Both are `null` if the post has no such line or no number in it. This is not `original_size`: the two can differ several times over.
- The numbers correct typing errors of the site, the texts do not. A number with two points ("27.9.2 GB") gives `null`. A repack that would be more than 100 times larger than the original has the next smaller unit ("664 GB" of 1.3 GB is 664 MB).
- `version` is the newest of what the heading, the title and the name of the current torrent say, if they write it in the same way.
- `is_current: false` means an older version, or a hash that has left the site. Hashes are never deleted from the records, because an old torrent can stay in circulation.
- The same hash can be in two records.
- If `removed_at` is set, the post is still there but is no longer a repack.
- Only `magnets` gives out magnet links. Everywhere else torrents are identified by infohash. To match a magnet of your own, turn its `xt=urn:btih:` value into lower-case hex (it can also be 32 characters of base32).

### A record of `magnets`

```json
{ "post_id": 12345, "name": "Game", "infohash": "<40 lower-case hex digits>", "is_current": true, "position": 0, "magnet": "magnet:?xt=urn:btih:…&dn=…&tr=…" }
```

- `magnet` is the link as it is on the site, with its name (`dn`) and trackers (`tr`) still percent-encoded.
- `infohash` and `is_current` are those of `list`. Links of hashes that are no longer current are kept.
- The same hash can have several links, for example of two mirrors.
- `position` (since 0.3.0) is the place of the link in the HTML of the post, from 0. A link that is there twice has its first place. It is `null` for a link that is no longer on the page.
- Within a post, the current links come first, and those in the order of the page. The site puts the game itself first, so with several current torrents the first record of the post is the game. Do not look for `position` `0`: an older version, or a link without a usable hash (which is not listed), can stand above it.
- New trackers for the same hash replace the link. Neither that nor a new `position` makes a record in `changes`.
- After an update of the program that reads posts differently, `complete` is `false` here until the next `sync` has read the archive again. Until then links are missing (update from 0.1.0) or `position` is `null` (from 0.2.0).

### A record of `changes`

```json
{
  "seq": 12, "kind": "updated", "reason": "site", "at": "2026-12-30T00:00:00Z",
  "post_id": 12345, "name": "Game", "url": "https://…",
  "fields": { "version": { "old": "v1.1", "new": "v1.2" } },
  "hashes_added": ["…"], "hashes_retired": ["…"]
}
```

| Field | Meaning |
|---|---|
| `kind` | `new`: a repack seen for the first time. `updated`: a stored field or hash has changed. `removed`: the post is no longer a repack |
| `reason` | `site`: the site changed it. `parser`: the site did not, but a new version of the program reads it differently. Skip `parser` when you announce new games |
| `fields` | The changed fields with their old and new values; for `new` every field that is not empty. A repack that comes back also has `removed`. Never `modified_at` |
| `hashes_added` | Hashes seen in this post for the first time (including older versions on the page), or current again |
| `hashes_retired` | Hashes that are no longer current. They stay in the records |

If the site touches a post without changing anything that is stored, there is no record.

After an update of the program, the next `sync` can write many records with `reason` `parser` at once: about 7100 for 0.4.0, one for every repack that got its `installed_size`. Until that `sync` is done, `list` has `null` there.

### Progress of `sync`

After every stored page, `sync` writes a line of JSON to stderr (since 0.3.0):

```json
{"progress":{"posts":3520,"total":8354,"games":3160}}
```

- `posts` are the different posts read so far, `total` those the site announced at the start, or `null` if it did not. If the site changes meanwhile, `posts` can end a little below or above `total`.
- `games` (since 0.4.0) is the number of repacks that are in the database now, without the removed ones. It does not start again: a `sync` that continues an interrupted one goes on from there, and after an update of the program it is complete from the start.
- After an update of the program, a `sync` can read twice: first what is new, then the whole archive. `posts` then starts again, with another `total`. A `sync` that continues an interrupted one counts only what was left.
- Between them are lines for people. Skip every line that is not JSON with `progress`.
- When `sync` fails, the last line is still the error.

## Errors

stdout stays empty, and the last line of stderr is `{"error":{"code":"…","message":"…"}}`. The lines before it report progress.

| Exit code | `code` | What to do |
|---|---|---|
| 1 | `unreachable`, `blocked`, `unexpected_answer` | Go on with the data you have, try again hours later |
| 1 | `format_changed` | The site has changed and a new version of the program is needed. Go on with the data you have |
| 1 | `no_data` | Run `sync` first |
| 1 | `newer_database`, `database`, `file`, `internal` | Log the message |
| 2 | `usage`, `unknown_cursor` | For `unknown_cursor`, step 2 of the flow |
| 3 | `busy` | Another `sync` is running |

The process can be killed at any time. Every page is written as a whole, and the next `sync` continues from there.

## From Tauri

The shell plugin is not needed. Run it inside `tauri::async_runtime::spawn_blocking`, so that the interface does not wait:

```rust
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// stdout, or the `code` of the error ("busy", "unknown_cursor", …).
fn fitgirl(program: &Path, args: &[&str], db: &Path) -> std::io::Result<Result<Vec<u8>, String>> {
    let out = Command::new(program)
        .args(args)
        .arg("--db")
        .arg(db)
        .stdin(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .output()?; // reads both outputs; a full pipe that nobody reads would stop the process
    if out.status.success() {
        return Ok(Ok(out.stdout));
    }
    let log = String::from_utf8_lossy(&out.stderr);
    let error: serde_json::Value =
        log.lines().last().and_then(|line| serde_json::from_str(line).ok()).unwrap_or_default();
    Ok(Err(error["error"]["code"].as_str().unwrap_or("crashed").to_owned()))
}
```

- A missing program, or one that Windows refuses to start, is a normal case: go on with the last data.
- Pick a random time of day for the daily `sync`, so that many users do not reach the site at once.
- If your app updates itself, stop a running `sync` first. Otherwise the program file can be locked.

## Releases

Every release holds the program, `SHA256SUMS.txt`, the licences of what is inside it (pass them on with the program), and `fitgirl-sync.json` with its signature `fitgirl-sync.json.sig`. Those of the newest release are always at

```text
https://github.com/yilmaz-mert/fitgirl-sync/releases/latest/download/fitgirl-sync.json
https://github.com/yilmaz-mert/fitgirl-sync/releases/latest/download/fitgirl-sync.json.sig
```

```json
{
  "contract": 1,
  "version": "0.1.0",
  "program": {
    "name": "fitgirl-sync.exe",
    "url": "https://github.com/yilmaz-mert/fitgirl-sync/releases/download/v0.1.0/fitgirl-sync-x86_64-pc-windows-msvc.exe",
    "sha256": "<64 lower-case hex digits>",
    "size": 6828032
  },
  "licences": [
    { "name": "THIRD-PARTY-LICENSES.txt", "url": "…", "sha256": "…", "size": 1 },
    { "name": "RUST-STANDARD-LIBRARY-LICENSES.html", "url": "…", "sha256": "…", "size": 1 }
  ]
}
```

`contract` is `1` now and goes up only with a change of this document that breaks a program written for the number before. Before you run a downloaded program:

1. Check the signature with [release.pub](../release.pub), built into your app and not downloaded. Both are in the form Tauri uses: the text of [minisign](https://jedisct1.github.io/minisign/), in base64 once more. The signature is prehashed (`ED`), and its trusted comment names the file and the version.
2. Check the size and the checksum of each file.
3. Do not go back to a lower version: an older release has a valid signature too.

## Removing it

Delete the program, the folder of the database and the code that calls it. It writes nothing anywhere else.
