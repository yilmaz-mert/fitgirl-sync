//! Oddities seen on the site, cut down to what matters. The number is the post's.

use std::error::Error;

use fitgirl_sync::api::{Post, Rendered};
use fitgirl_sync::parse::{Magnet, Parser, Repack};

type Outcome = Result<(), Box<dyn Error>>;

const NEW: &str = "53F79A13066D4DE308EAE6C44F6E28D9691D2544";
const OLD: &str = "69C8FB08CC5F49544D6305E71C3BFC8475F381C7";
const HIDDEN: &str = "30DB713CA09F27340BF1B77D851376A5A03A5A09";

fn html() -> String {
    format!(
        r##"<h3><span style="color: #339966;">#6615 Updated </span> <strong>Cash &#038; King <span style="color: #808080;">v1.2 + 2 DLCs</span></strong></h3>
<p><a href="https://en.riotpixels.com/games/x/"><img class="alignleft" src="https://img.example/cover.jpg" /></a><br />
Genres/Tags: <a href="/tag/rpg/">RPG</a>, <a href="/tag/3d/">3D</a><br />
Company: <strong>Pearl Abyss</strong><br />
Languages: <strong>RUS/ENG</strong><br />
Original Size: <strong>119.7 GB</strong><br />
Repack Size: <strong>from 81.1 GB</strong> [Selective Download]
<p></p>
<ul><li>[<a href="magnet:?xt=urn:btih:{NEW}&#038;dn=Cash+King&#038;tr=udp%3A%2F%2Ft.org%3A80">magnet</a>]
<img src="https://torrent-stats.info/a/b.png"></li>
<li>[<a href="magnet:?xt=urn:btih:{}&#038;dn=mirror">magnet</a>]</li></ul>
<!-- <a href="magnet:?xt=urn:btih:{HIDDEN}">magnet</a> -->
<h3>Screenshots</h3><img src="https://img.example/s1.jpg"><img src="https://img.example/s2.jpg"><img src="https://img.example/s1.jpg">
<div class="su-spoiler su-spoiler-closed"><div>[<a href="magnet:?xt=urn:btih:{OLD}">magnet</a>]</div></div>"##,
        NEW.to_lowercase()
    )
}

fn parse(html: &str, title: &str) -> Result<Option<Repack>, Box<dyn Error>> {
    Ok(Parser::new()?.parse(&Post {
        id: 1,
        link: "https://site/x/".into(),
        date_gmt: "2026-01-02T03:04:05".into(),
        modified_gmt: "2026-01-03T03:04:05".into(),
        modified: "2026-01-03T06:04:05".into(),
        title: Rendered { rendered: title.into() },
        content: Rendered { rendered: html.into() },
    }))
}

fn repack(html: &str, title: &str) -> Result<Repack, Box<dyn Error>> {
    parse(html, title)?.ok_or_else(|| "not a repack".into())
}

const TITLE: &str = "Cash &#038; King &#8211; v1.2 + 2 DLCs";

#[test]
fn metadata() -> Outcome {
    let r = repack(&html(), TITLE)?;
    assert_eq!((r.title.as_str(), r.name.as_str()), ("Cash & King – v1.2 + 2 DLCs", "Cash & King"));
    assert_eq!(r.repack_no.as_deref(), Some("6615"));
    assert_eq!(r.version.as_deref(), Some("v1.2 + 2 DLCs"));
    assert_eq!(r.genres, ["RPG", "3D"]);
    assert_eq!((r.companies.as_deref(), r.languages.as_deref()), (Some("Pearl Abyss"), Some("RUS/ENG")));
    assert_eq!((r.original_size.as_deref(), r.original_size_mb), (Some("119.7 GB"), Some(122_572.8)));
    assert_eq!(r.repack_size.as_deref(), Some("from 81.1 GB [Selective Download]"));
    assert_eq!(
        (r.published_at.as_str(), r.modified_at.as_str()),
        ("2026-01-02T03:04:05Z", "2026-01-03T03:04:05Z")
    );
    assert_eq!(r.cover_url.as_deref(), Some("https://img.example/cover.jpg"));
    assert_eq!(r.screenshots, ["https://img.example/s1.jpg", "https://img.example/s2.jpg"]);
    Ok(())
}

#[test]
fn old_and_commented_out_hashes_are_kept_as_not_current() -> Outcome {
    let hashes = repack(&html(), TITLE)?.hashes; // comments: 15014, 21588
    let expected = [(NEW, true), (HIDDEN, false), (OLD, false)].map(|(h, c)| (h.to_lowercase(), c));
    assert_eq!(hashes, expected.into());
    Ok(())
}

#[test]
fn magnets_are_whole_links_and_not_part_of_the_record() -> Outcome {
    let r = repack(&html(), TITLE)?;
    let (new, old, hidden) = (NEW.to_lowercase(), OLD.to_lowercase(), HIDDEN.to_lowercase());
    let expected = [
        (new.clone(), format!("magnet:?xt=urn:btih:{NEW}&dn=Cash+King&tr=udp%3A%2F%2Ft.org%3A80"), 0),
        (new.clone(), format!("magnet:?xt=urn:btih:{new}&dn=mirror"), 1),
        (hidden, format!("magnet:?xt=urn:btih:{HIDDEN}"), 2),
        (old, format!("magnet:?xt=urn:btih:{OLD}"), 3),
    ];
    assert_eq!(r.magnets, expected.map(|(infohash, uri, position)| Magnet { infohash, uri, position }));
    assert!(!serde_json::to_string(&r)?.contains("magnet"));
    Ok(())
}

#[test]
fn a_position_is_the_first_place_of_a_link() -> Outcome {
    let link = |magnet: &str| format!(r#"<a href="magnet:?{magnet}">m</a>"#);
    let (a, b) = (link(&format!("xt=urn:btih:{NEW}")), link(&format!("xt=urn:btih:{OLD}")));
    let (one, other) = (NEW.to_lowercase(), OLD.to_lowercase());
    let unusable = link("xt=urn:btih:123");
    // The same hash twice in one link is one magnet, two hashes share the place of their link.
    let twice = link(&format!("xt=urn:btih:{NEW}&#038;xt=urn:btih:{NEW}"));
    let both = link(&format!("xt=urn:btih:{OLD}&#038;xt=urn:btih:{NEW}"));
    for (html, expected) in [
        (format!("{b}{a}"), vec![(&other, 0), (&one, 1)]), // not in the order of the hashes
        (format!("{a}{b}{a}"), vec![(&one, 0), (&other, 1)]),
        (format!("{a}{a}{b}"), vec![(&one, 0), (&other, 1)]),
        (format!("{unusable}{b}"), vec![(&other, 1)]),
        (format!("{twice}{b}"), vec![(&one, 0), (&other, 1)]),
        (format!("{both}{a}"), vec![(&one, 0), (&other, 0), (&one, 1)]),
    ] {
        let magnets = repack(&html, "X")?.magnets;
        let found: Vec<_> = magnets.iter().map(|m| (&m.infohash, m.position)).collect();
        assert_eq!(found, expected, "{html}");
    }
    Ok(())
}

#[test]
fn a_malformed_hash_is_left_out() -> Outcome {
    let html = html().replace(OLD, &OLD[..38]); // 4189
    assert_eq!(repack(&html, TITLE)?.hashes.len(), 2);
    Ok(())
}

#[test]
fn posts_that_are_not_repacks() -> Outcome {
    assert_eq!(parse("<p>Updates Digest</p>", "Updates Digest")?, None);
    // 71537 warns of a torrent of somebody else, as text.
    assert_eq!(parse(&format!("<p>Never open magnet:?xt=urn:btih:{NEW}</p>"), "Beware")?, None);
    Ok(())
}

#[test]
fn company_label_typos() -> Outcome {
    // The second one has a Cyrillic letter: 3134.
    for line in
        ["Company <strong>Foo</strong>", "Companн: <strong>Foo</strong>", "Company: <strongFoo></strong>"]
    {
        let html = html().replace("Company: <strong>Pearl Abyss</strong>", line);
        assert_eq!(repack(&html, TITLE)?.companies.as_deref(), Some("Foo"), "{line}");
    }
    Ok(())
}

#[test]
fn every_end_of_a_labelled_line() -> Outcome {
    for end in ["<br />", "</p>", "<p>", "<h3>", "<ul>", "\n", ""] {
        let r = repack(&format!("Repack Size: <b>2 GB</b>{end}"), "X")?;
        assert_eq!(r.repack_size.as_deref(), Some("2 GB"), "{end:?}");
    }
    Ok(())
}

#[test]
fn version_from_the_title() -> Outcome {
    let html = html().replace(r#" <span style="color: #808080;">v1.2 + 2 DLCs</span>"#, "");
    for (title, name, version) in [
        ("Dangerous Golf v1.02", "Dangerous Golf", Some("v1.02")),
        ("Dead State (v1.0.0.134)", "Dead State", Some("v1.0.0.134")),
        ("Flashback 2 – Build 143", "Flashback 2", Some("Build 143")),
        ("Gears – v1.0 (Update 1)", "Gears", Some("v1.0 (Update 1)")),
        ("FIFA 17", "FIFA 17", None),
    ] {
        let r = repack(&html, title)?;
        assert_eq!((r.name.as_str(), r.version.as_deref()), (name, version));
    }
    Ok(())
}

#[test]
fn sizes() -> Outcome {
    for (text, mb) in [
        ("69 MB", Some(69.0)),
        ("from 4.5 GB [Selective Download]", Some(4608.0)),
        ("2,5 GB", Some(2560.0)),
        ("3/3.6 GB", Some(3072.0)),
        ("900 MB / 1.2 GB", Some(900.0)),
        ("GB", None),
    ] {
        assert_eq!(repack(&format!("Repack Size: {text}<br>"), "X")?.repack_size_mb, mb, "{text}");
    }
    Ok(())
}

#[test]
fn other_ways_to_write_a_hash() -> Outcome {
    let base32 = "KP3ZUEYGNVG6GCHK43CE63RI3FUR2JKE"; // NEW
    for magnet in [
        format!("xt=urn:btih:{base32}&#038;dn=x"),
        format!("xt=urn:btih:{}", base32.to_lowercase()),
        format!("dn=x&#038;xt=urn%3Abtih%3A{NEW}"),
    ] {
        let r = repack(&format!(r#"<a href="magnet:?{magnet}">m</a>"#), "X")?;
        assert_eq!(r.hashes, [(NEW.to_lowercase(), true)].into(), "{magnet}");
    }
    let two = format!(r#"<a href="magnet:?xt=urn:btih:{NEW}&#038;xt=urn:btih:{OLD}">m</a>"#);
    assert_eq!(repack(&two, "X")?.hashes.len(), 2);
    let v2_only = format!(r#"<a href="magnet:?xt=urn:btmh:1220{NEW}">m</a>"#);
    assert_eq!(parse(&v2_only, "X")?, None);
    Ok(())
}
