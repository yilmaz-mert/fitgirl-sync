# fitgirl-sync

A small, fast change tracker for [fitgirl-repacks.site](https://fitgirl-repacks.site). It keeps the
details of the repacks in a local database and lists what is new or updated as JSON, on the command
line or for another program.

- **Fast:** after the first run an update is usually a single request.
- **Light:** one `.exe` that does its work and exits. Nothing stays in the background.
- **Robust:** an interrupted run continues where it stopped.
- **Precise:** every change comes with the old and the new value of each field.

It does not download games or torrents. It is not affiliated with FitGirl.

## Usage

Get the program from the [releases](https://github.com/yilmaz-mert/fitgirl-sync/releases) or
[build it](#build).

```
fitgirl-sync sync    --db fitgirl.db                    # read the site; the first time all of it
fitgirl-sync list    --db fitgirl.db                    # every repack, and the current cursor
fitgirl-sync changes --db fitgirl.db --since <cursor>   # what has changed since then
fitgirl-sync magnets --db fitgirl.db                    # every magnet link, with its repack and place on the page
fitgirl-sync status  --db fitgirl.db                    # counts and the time of the last sync
```

The first run takes about 85 requests and a few minutes. `sync` reports its progress on stderr, for people
and as JSON.

## What it knows

Name, version, repack number, genres, companies, languages, original, repack and installed size, dates,
links to the cover, the screenshots and the post, the infohashes and the magnet links.

A change looks like this:

```json
{
  "seq": 12, "kind": "updated", "reason": "site", "at": "2026-12-30T00:00:00Z",
  "post_id": 12345, "name": "Game", "url": "https://…",
  "fields": { "version": { "old": "v1.1", "new": "v1.2" } },
  "hashes_added": ["…"], "hashes_retired": ["…"]
}
```

What is new in each version is in [CHANGELOG.md](CHANGELOG.md). All fields, the error codes and an example of calling it from another program are in
[docs/contract.md](docs/contract.md).

## Build

On Windows, with [Rust](https://rustup.rs) and the C++ tools of Visual Studio, in PowerShell:

```
./scripts/cargo.ps1 build --release    # target\release\fitgirl-sync.exe
./scripts/cargo.ps1 test
```

If the site changes its format, fix [src/parse.rs](src/parse.rs) and raise `PARSER_VERSION`. The new
version then reads the whole archive again by itself.

## Limits

- The data comes from the public WordPress API of the site. While it cannot be reached, the last
  records stay as they are.
- Posts that are deleted from the site altogether are not reported.
- If the database is deleted, what had already left the site does not come back.

## License

[MIT](LICENSE)
