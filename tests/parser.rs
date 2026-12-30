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
fn installed_size() -> Outcome {
    // The lines of 38715, 1334, 5481, 1371, 27982, 20085, 29128 (Cyrillic M), 18308, 31583 and 28374.
    for (line, text, mb) in [
        (": up to 6 GB", "up to 6 GB", 6144.0),
        (": 5 GB (~6 GB during installation)", "5 GB (~6 GB during installation)", 5120.0),
        (": up to 48.8 GB", "up to 48.8 GB", 49971.2),
        (": 8~9 GB (~10 GB during installation)", "8~9 GB (~10 GB during installation)", 9216.0),
        (
            ": 1 GB + 779 MB on a system drive (usually C:)",
            "1 GB + 779 MB on a system drive (usually C:)",
            1024.0,
        ),
        (
            ": up up to 39 GB (up to 53.1 GB during installation)",
            "up up to 39 GB (up to 53.1 GB during installation)",
            39936.0,
        ),
        (": 707 МB", "707 МB", 707.0),
        (" 8 GB", "8 GB", 8192.0),
        (": 4.2 (13.6 GB during installation)", "4.2 (13.6 GB during installation)", 4300.8),
        (" (without HD Textures Pack): 24.1 GB", "24.1 GB", 24678.4),
    ] {
        for end in ["\n", "</li>"] {
            let html = format!(
                "Original Size: <strong>1.8 GB</strong><br />\n<ul><li>HDD space after installation{line}{end}</ul>"
            );
            let r = repack(&format!("{html}Repack Size: 1 GB"), "X")?;
            assert_eq!((r.installed_size.as_deref(), r.installed_size_mb), (Some(text), Some(mb)), "{line}");
            assert_eq!(r.original_size_mb, Some(1843.2));
        }
    }
    // 42108 has a unit without a number, most old posts have no such line.
    for line in ["<li>HDD space after installation:  GB\n", "<li>Installation takes 5 minutes\n"] {
        let r = repack(&format!("Repack Size: 1 GB<br>{line}"), "X")?;
        assert_eq!((r.installed_size, r.installed_size_mb), (None, None), "{line}");
    }
    // 5481: an older version further down. A number with two points stays as text.
    let line = "<li>HDD space after installation: ";
    let r = repack(&format!("Repack Size: 1 GB<br>{line}up to 48.8 GB\n{line}up to 50 GB</li>"), "X")?;
    assert_eq!(r.installed_size_mb, Some(49971.2));
    let r = repack(&format!("Repack Size: 1 GB<br>{line}27.9.2 GB\n"), "X")?;
    assert_eq!((r.installed_size.as_deref(), r.installed_size_mb), (Some("27.9.2 GB"), None));
    Ok(())
}

#[test]
fn sizes_with_typing_errors() -> Outcome {
    let sizes = |original: &str, repacked: &str| {
        let html = format!(
            "Original Size: <strong>{original}</strong><br />\nRepack Size: <strong>{repacked}</strong></p>"
        );
        repack(&html, "X")
    };
    let r = sizes("27.9.2 GB", "18.4/18.9 GB")?; // 33891
    assert_eq!((r.original_size.as_deref(), r.original_size_mb), (Some("27.9.2 GB"), None));
    assert_eq!(r.repack_size_mb, Some(18841.6));
    let r = sizes("1.3 GB", "664 GB")?; // 79082
    assert_eq!((r.repack_size.as_deref(), r.repack_size_mb), (Some("664 GB"), Some(664.0)));
    let r = sizes("1.5 GB", "5.7 GB")?; // 45132: odd, but not impossible
    assert_eq!(r.repack_size_mb, Some(5836.8));
    Ok(())
}

/// Headings as they are on the site, with the colours cut down where they do not matter.
#[test]
fn names_from_odd_headings() -> Outcome {
    const GREY: &str = r#"<span style="color: #808080;">"#;
    let green = |number: &str| format!(r#"<span style="color: #339966;">{number}</span>"#);
    let flipped = r#"<span style=" display: inline-block; transform: scale(-1, 1);">21</span>"#;
    let digit = |digit: &str| format!(r#"<span style="color: #f73720">{digit}</span>"#);
    let badge = r#"<span style="color: white; background-color:red; border-radius: 3px">&nbsp;HYPERVISOR&nbsp;</span>"#;
    let picture = r#"<span style="background:url(https://site/7777.png) center no-repeat; height:24px" />"#;
    for (heading, name, version, number) in [
        // 20563, 31804, 36832, 45608, 22247, 49121, 74962
        (
            format!(
                "{} <strong>Rustler {GREY}v1.03.24 + 2 DLCs</span></strong>",
                green(&format!("#<span>21</span>{flipped} Updated"))
            ),
            "Rustler",
            Some("v1.03.24 + 2 DLCs"),
            "2121",
        ),
        (
            format!(
                "{} <strong>Half-Life: Alyx {GREY}v1.5.4 + DLC + HLA-NoVR-Launcher v4.2.4</span></strong>",
                green("#<span style=color:black>33</span>6<span style=color:black>3</span> Updated")
            ),
            "Half-Life: Alyx",
            Some("v1.5.4 + DLC + HLA-NoVR-Launcher v4.2.4"),
            "3363",
        ),
        (
            format!(
                "{} <strong>The Exit 8 {GREY}+ Windows 7 Fix</span></strong>",
                green("#39 <span style=\"color: black\">&nbsp;8&nbsp;→&nbsp;</span> 6")
            ),
            "The Exit 8",
            Some("+ Windows 7 Fix"),
            "39",
        ),
        (
            format!(
                "{} <strong>Fallout: London {GREY}v2.31 Revision 2 + Recommended Mods &#038; Tools</span></strong>",
                green(&format!("#{}{}{}{}", digit("4"), digit("6"), digit("4"), digit("4")))
            ),
            "Fallout: London",
            Some("v2.31 Revision 2 + Recommended Mods & Tools"),
            "4644",
        ),
        (
            format!(
                "{} <strong>Police Stories: Supporter Bundle {GREY}v1.4.3 + DLC + Bonus Content</span></strong>",
                green(&format!("Code {}{}", digit("23"), digit("13")))
            ),
            "Police Stories: Supporter Bundle",
            Some("v1.4.3 + DLC + Bonus Content"),
            "Code 2313",
        ),
        (
            format!(
                "{} <strong>The Axis Unseen {GREY}v1.01</span></strong>",
                green("#49<span style=\"color: #eeeeee;\">|</span>49")
            ),
            "The Axis Unseen",
            Some("v1.01"),
            "49",
        ),
        (
            format!(
                "{} {badge} <strong>WWE 2K2{} {GREY}v1.0{} + {} DLCs [Monkey Repack]</span></strong>",
                green(&format!("#{}3{}", digit("66"), digit("6"))),
                digit("6"),
                digit("6"),
                digit("6")
            ),
            "WWE 2K26",
            Some("v1.06 + 6 DLCs [Monkey Repack]"),
            "6636",
        ),
        // 21435, 45178, 43307, 17404, 11432: the version outside, struck out words, a picture, a grey name
        (
            format!(
                "{} <strong>Succubus With Guns</strong> {GREY}Build 13403147 + 2 DLCs</span>",
                green(&format!("#22{} Updated", digit("13")))
            ),
            "Succubus With Guns",
            Some("Build 13403147 + 2 DLCs"),
            "2213",
        ),
        (
            format!(
                "{} <strong>Apollo Justice: Ace Attorney Trilogy {GREY}Build 13820637 (Denuvoless)</span></strong>",
                green("<del>#4612</del> <span style=\"color: red\">Objection!</span> #4613 ")
            ),
            "Apollo Justice: Ace Attorney Trilogy",
            Some("Build 13820637 (Denuvoless)"),
            "4612",
        ),
        (
            format!(
                "{} <strong><del>Elder</del>El Dorado: The Golden City Builder {GREY}v332.1048973</span></strong>",
                green("#4528")
            ),
            "El Dorado: The Golden City Builder",
            Some("v332.1048973"),
            "4528",
        ),
        (
            format!(
                "{} <strong>Pascal&#8217;s Wager: Definitive Edition {GREY}v1.1.1 (1000)</span></strong>",
                green(&format!("#1{picture}"))
            ),
            "Pascal’s Wager: Definitive Edition",
            Some("v1.1.1 (1000)"),
            "1",
        ),
        (
            format!(
                "{} <span style=\"color: gray;\">Halo: The Master Chief Collection </span><strong> {GREY}v1.3528.0.0/Build 19905945</span></strong>",
                green("#1291 Updated")
            ),
            "Halo: The Master Chief Collection",
            Some("v1.3528.0.0/Build 19905945"),
            "1291",
        ),
        // 1850, 3685, 3983, 6573, 23940, 87: cut names
        (
            format!(
                "{} <strong>In Fear I Trust: {GREY}Episodes 1-4 Collection Pack</span></strong>",
                green("#506")
            ),
            "In Fear I Trust: Episodes 1-4 Collection Pack",
            None,
            "506",
        ),
        (
            format!(
                "{} <strong>Syberia 3: {GREY}Digital Deluxe Edition v3.0 + DLC</span></strong>",
                green("#631 Updated")
            ),
            "Syberia 3: Digital Deluxe Edition",
            Some("v3.0 + DLC"),
            "631",
        ),
        (
            format!(
                "{} <strong>Quantum Break: {GREY}Steam Edition v1.0.126.0307</span></strong>",
                green("#394 Updated")
            ),
            "Quantum Break: Steam Edition",
            Some("v1.0.126.0307"),
            "394",
        ),
        (
            format!(
                "{} <strong>Tales from the Borderlands: {GREY}Episodes 1-5</span></strong>",
                green("#223 Updated")
            ),
            "Tales from the Borderlands: Episodes 1-5",
            None,
            "223",
        ),
        (
            format!(
                "{} <strong>TramSim Duology: {GREY}Vienna v1.8.0.0 + Munich v1.1.1.0</span></strong>",
                green("#2486")
            ),
            "TramSim Duology",
            Some("Vienna v1.8.0.0 + Munich v1.1.1.0"),
            "2486",
        ),
        (
            format!(
                "{} <strong>Marvel: Ultimate Alliance Bundle] {GREY}1 + 2</span></strong>",
                green("#453")
            ),
            "Marvel: Ultimate Alliance Bundle",
            Some("1 + 2"),
            "453",
        ),
        // 629, 8490, 21357, 1831, 9780: what stands where the version belongs
        (
            format!(
                "{} <strong>Batman: Arkham Knight {GREY} CRACKED!</span></strong>",
                green("#204 Updated")
            ),
            "Batman: Arkham Knight",
            None,
            "204",
        ),
        (
            format!("{} <strong>Mega Man 11</strong> {GREY}(Denuvo Removed)</span>", green("#1016 Updated")),
            "Mega Man 11",
            None,
            "1016",
        ),
        (
            format!(
                "{GREY}#2206</span> <strong>Haunt Chaser {GREY}v1.4.0 (Explore Mode Update)</span></strong>"
            ),
            "Haunt Chaser",
            Some("v1.4.0 (Explore Mode Update)"),
            "2206",
        ),
        (
            format!(
                "{} <strong>NBA 2K17 {GREY}+ Update 1 + <del datetime=\"2016-10-05\">Working Online</del></span></strong>",
                green("#503")
            ),
            "NBA 2K17",
            Some("+ Update 1"),
            "503",
        ),
        (
            format!(
                "{} <strong>Atelier Lulua ~The Scion of Arland~ {GREY}+ 5 DLCs</span></strong>",
                green("#1115")
            ),
            "Atelier Lulua ~The Scion of Arland~",
            Some("+ 5 DLCs"),
            "1115",
        ),
    ] {
        let r = repack(&format!("<h3>{heading}</h3>Repack Size: 1 GB"), "the title is not needed")?;
        assert_eq!(
            (r.name.as_str(), r.version.as_deref(), r.repack_no.as_deref()),
            (name, version, Some(number)),
            "{heading}"
        );
    }
    // Without a grey part the name is the title: 1724, 480, 6310, 15262, 47637
    for name in [
        "Event[0]",
        "GUILTY GEAR Xrd -SIGN-",
        "Tokyo Xanadu eX+",
        "Disgaea 4 Complete+",
        "Demolish & Build 3",
    ] {
        let r =
            repack(&format!("<h3>{} <strong>{name}</strong></h3>Repack Size: 1 GB", green("#494")), name)?;
        assert_eq!((r.name.as_str(), r.version), (name, None));
    }
    // Broken markup is no reason to stop.
    for heading in ["<span/></span>", "<span>#1", "</span><span"] {
        assert_eq!(repack(&format!("<h3>{heading}</h3>Repack Size: 1 GB"), "X")?.name, "X", "{heading}");
    }
    Ok(())
}

#[test]
fn the_newest_of_heading_title_and_torrent() -> Outcome {
    for (name, heading, title, torrent, expected) in [
        // 7719, 37980: the heading is behind
        (
            "Warhammer 40,000: Gladius – Complete Edition",
            "v1.17.0 + 20 DLCs/Bonuses",
            "v1.18.0 + 21 DLCs/Bonuses",
            "%28v1.18.0+%2B+21+DLCs%2FBonuses%2C+MULTi6%29+%5BFitGirl+Repack%5D",
            "v1.18.0 + 21 DLCs/Bonuses",
        ),
        ("Heroes of Eternal Quest", "v1.0.16a", "v1.1.2", "%28v1.1.2%2C+MULTi8%29", "v1.1.2"),
        // 34702, 54671: only the torrent is new
        (
            "Offroad Truck Simulator: Heavy Duty Challenge",
            "v23.9.1314.0",
            "v23.9.1314.0",
            "%28v23.12.1510.0%2C+MULTi17%29",
            "v23.12.1510.0",
        ),
        ("Avium", "Build 17756139", "Build 17756139", "%28Build+17778607%2C+MULTi11%29", "Build 17778607"),
        // 16892, 21323: slips of the pen. 36882: an older torrent. 4599: a V in the name
        ("Orange Cast", "v2.0", "v.20", "%28v2.0%2C+MULTi2%29", "v2.0"),
        (
            "Alan Wake",
            "v1.07.33.72514 + 2 DLCs",
            "v1.07.33.72514 + 2 DLCs",
            "%28v1.07.3372514+%2B+2+DLCs%29",
            "v1.07.33.72514 + 2 DLCs",
        ),
        (
            "Apocalypse Party",
            "Build 16145511 + DLC",
            "Build 16145511 + DLC",
            "%28Build+12857557+%2B+DLC%29",
            "Build 16145511 + DLC",
        ),
        ("Sniper Elite V2", "v1.13 + 5 DLCs", "v1.13 + 5 DLCs", "", "v1.13 + 5 DLCs"),
        ("Game", "v1.2 + 2 DLCs", "v1.2 + 2 DLCs", "%28v1.2+%2B+2+DLCs%29", "v1.2 + 2 DLCs"),
        // Made up: the number stands in the text before.
        ("Game", "Part 2 v2 + 2 DLCs", "Part 2 v2 + 2 DLCs", "%28v3+%2B+2+DLCs%29", "Part 2 v3 + 2 DLCs"),
        ("Game", "+ 5 DLCs", "+ 5 DLCs", "%28v1.2+%2B+5+DLCs%29", "+ 5 DLCs"),
    ] {
        let dn = name.replace(' ', "+");
        let html = format!(
            r##"<h3><span style="color: #339966;">#937 Updated</span> <strong>{name} <span style="color: #808080;">{heading}</span></strong></h3>
<a href="magnet:?xt=urn:btih:{NEW}&#038;dn={dn}+{torrent}&#038;tr=udp">m</a>
<a href="magnet:?xt=urn:btih:{OLD}&#038;dn=Junkster+%28v99.9.9999.9%2C+Build+99999999%29">m</a>"##
        );
        let r = repack(&html, &format!("{name} &#8211; {title}"))?;
        assert_eq!((r.name.as_str(), r.version.as_deref()), (name, Some(expected)));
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
