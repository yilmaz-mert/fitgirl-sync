//! What a calling program sees: exit codes, stdout, stderr. No network.

use std::error::Error;
use std::process::{Command, Output};

use fitgirl_sync::store::Store;
use fitgirl_sync::sync::lock;
use serde_json::{Value, json};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

fn run(args: &[&str]) -> Outcome<Output> {
    Ok(Command::new(env!("CARGO_BIN_EXE_fitgirl-sync")).args(args).output()?)
}

/// Exit code and error code; a failure must leave stdout empty.
fn failure(args: &[&str]) -> Outcome<(Option<i32>, String)> {
    let out = run(args)?;
    assert!(out.stdout.is_empty(), "{args:?}");
    let log = String::from_utf8(out.stderr)?;
    let last: Value = serde_json::from_str(log.lines().last().unwrap_or_default())?;
    Ok((out.status.code(), last["error"]["code"].as_str().unwrap_or_default().to_owned()))
}

#[test]
fn wrong_usage() -> Outcome {
    for args in [
        &[][..],
        &["sync"],
        &["dance", "--db", "x"],
        &["changes", "--db", "x"],
        &["list", "--db", "x", "--since", "a:1"],
        &["list", "--db", "x", "--full"],
        &["list", "--db"],
        &["sync", "--db", ""],
        &["list", "--db", "x", "--colour"],
    ] {
        assert_eq!(failure(args)?, (Some(2), "usage".into()), "{args:?}");
    }
    Ok(())
}

#[test]
fn answers_and_failures() -> Outcome {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("ö ü.db");
    let db = path.to_str().ok_or("path")?;
    for command in ["list", "magnets", "status"] {
        assert_eq!(failure(&[command, "--db", db])?, (Some(1), "no_data".into()));
    }
    assert!(!path.exists(), "reading must not create a database");

    drop(Store::create(&path)?);
    let out = run(&["list", "--db", db])?;
    assert_eq!(out.status.code(), Some(0));
    let list: Value = serde_json::from_slice(&out.stdout)?;
    assert_eq!(
        (&list["schema_version"], &list["complete"], &list["items"]),
        (&json!(1), &json!(false), &json!([]))
    );
    assert_eq!(run(&["magnets", "--db", db])?.status.code(), Some(0));
    assert_eq!(failure(&["changes", "--db", db, "--since", "other:0"])?, (Some(2), "unknown_cursor".into()));

    let _lock = lock(&path)?;
    assert_eq!(failure(&["sync", "--db", db])?, (Some(3), "busy".into()));
    Ok(())
}

#[test]
fn version_and_help() -> Outcome {
    assert_eq!(String::from_utf8(run(&["--version"])?.stdout)?.trim(), env!("CARGO_PKG_VERSION"));
    assert!(String::from_utf8(run(&["--help"])?.stdout)?.contains("changes --db"));
    Ok(())
}
