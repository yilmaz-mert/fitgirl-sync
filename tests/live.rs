//! One small request to the real site: cargo test --test live -- --ignored

use std::error::Error;
use std::time::Duration;

use fitgirl_sync::api::{API_URL, Api};

#[test]
#[ignore = "needs the network"]
fn the_site_answers() -> Result<(), Box<dyn Error>> {
    let api = Api::with(API_URL, 3, Duration::from_secs(2), Duration::ZERO);
    let page = api.posts(Some("2026-12-01T00:00:00"), 1)?;
    println!(
        "{} pages; {:?}",
        page.total_pages,
        page.posts.iter().map(|p| (p.id, &p.modified)).collect::<Vec<_>>()
    );
    assert_eq!(page.posts.len(), 3);
    assert!(page.posts.iter().all(|p| p.modified.as_str() > "2026-12-01T00:00:00"));
    Ok(())
}
