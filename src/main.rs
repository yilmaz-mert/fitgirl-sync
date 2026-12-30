//! The command line. One JSON document on stdout, everything else on stderr.

use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use fitgirl_sync::api::Api;
use fitgirl_sync::store::Store;
use fitgirl_sync::{Error, Result, sync};
use serde_json::{Value, json};

const HELP: &str = "\
Finds and lists what changed on fitgirl-repacks.site.

fitgirl-sync sync    --db <file> [--full]          read new and edited posts (first run: everything)
fitgirl-sync changes --db <file> --since <cursor>  what has changed since then
fitgirl-sync list    --db <file>                   every repack with its infohashes
fitgirl-sync magnets --db <file>                   every magnet link with its repack
fitgirl-sync status  --db <file>                   counts and the time of the last sync
fitgirl-sync --version | --help

Answers with JSON on stdout; sync reports its progress on stderr. Exit codes: 0 done,
1 failed, 2 wrong usage or unknown cursor, 3 another sync is running. See docs/contract.md.
";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let line = json!({ "error": { "code": error.code(), "message": error.to_string() } });
            fitgirl_sync::log(&line.to_string());
            ExitCode::from(error.exit_code())
        }
    }
}

fn run() -> Result<()> {
    use lexopt::prelude::{Long, Short, Value as Word};
    let usage = |error: lexopt::Error| Error::Usage(error.to_string());
    let mut args = lexopt::Parser::from_env();
    let (mut command, mut db, mut since, mut full) = (None, None::<PathBuf>, None, false);
    while let Some(arg) = args.next().map_err(usage)? {
        match arg {
            Long("db") => db = Some(args.value().map_err(usage)?.into()),
            Long("since") => since = Some(args.value().map_err(usage)?.to_string_lossy().into_owned()),
            Long("full") => full = true,
            Long("help") | Short('h') => return print(HELP),
            Long("version") | Short('V') => return print(concat!(env!("CARGO_PKG_VERSION"), "\n")),
            Word(word) if command.is_none() => command = Some(word.to_string_lossy().into_owned()),
            other => return Err(usage(other.unexpected())),
        }
    }
    let command = command.ok_or_else(|| Error::Usage("no command; see --help".into()))?;
    let wrong = |text: &str| Err(Error::Usage(text.into()));
    if !["sync", "changes", "list", "magnets", "status"].contains(&command.as_str()) {
        return wrong("unknown command; see --help");
    }
    if full && command != "sync" {
        return wrong("--full belongs to sync");
    }
    if since.is_some() != (command == "changes") {
        return wrong("changes needs --since <cursor>, the other commands do not take it");
    }
    let Some(db) = db.filter(|db| !db.as_os_str().is_empty()) else {
        return wrong("--db <file> is missing");
    };

    let answer = match (command.as_str(), since) {
        ("sync", _) => {
            let _lock = sync::lock(&db)?;
            let mut store = Store::create(&db)?;
            let api = Api::new();
            let before = store.change_count()?;
            let posts = sync::sync(&mut store, &api, full, &mut |progress| {
                if let Ok(line) = progress.to_json() {
                    fitgirl_sync::log(&line);
                }
            })?;
            let mut answer = store.answer()?;
            answer.insert("posts_read".into(), posts.into());
            answer.insert("requests".into(), api.requests().into());
            answer.insert("new_changes".into(), (store.change_count()? - before).into());
            Value::Object(answer)
        }
        ("changes", Some(since)) => Store::open(&db)?.changes(&since)?,
        ("list", _) => Store::open(&db)?.list()?,
        ("magnets", _) => Store::open(&db)?.magnets()?,
        _ => Store::open(&db)?.status()?,
    };
    let mut out = BufWriter::new(std::io::stdout().lock());
    serde_json::to_writer(&mut out, &answer)?;
    out.write_all(b"\n")?;
    Ok(out.flush()?)
}

fn print(text: &str) -> Result<()> {
    Ok(std::io::stdout().write_all(text.as_bytes())?)
}
