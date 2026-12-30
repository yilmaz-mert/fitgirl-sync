//! A post's HTML → [`Repack`]. No I/O.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ops::Range;

use regex::Regex;
use scraper::{ElementRef, Html, Selector};
use serde::Serialize;

use crate::api::Post;
use crate::{Error, Result, log};

/// Raise it when the same post can give another result: the next sync then reads
/// the whole archive again and reports the differences.
pub const PARSER_VERSION: u32 = 4;

const NOT_SCREENSHOTS: [&str; 3] = ["torrent-stats.info", "s.w.org", "/smilies/"];
const EDGES: [char; 4] = [' ', '–', '-', ','];
/// Notes that stand where the version belongs.
const NOT_VERSIONS: [&str; 3] = ["cracked", "cracked!", "denuvo removed"];
/// A repack is smaller than the game. This many times larger, its unit is a typing error.
const IMPOSSIBLE_RATIO: f64 = 100.0;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Repack {
    pub post_id: i64,
    pub title: String,
    pub name: String,
    pub version: Option<String>,
    pub repack_no: Option<String>,
    pub url: String,
    pub published_at: String,
    pub modified_at: String,
    pub genres: Vec<String>,
    pub companies: Option<String>,
    pub languages: Option<String>,
    pub original_size: Option<String>,
    pub original_size_mb: Option<f64>,
    pub repack_size: Option<String>,
    pub repack_size_mb: Option<f64>,
    pub installed_size: Option<String>,
    /// The largest value, unlike the other sizes: the room the game can need.
    pub installed_size_mb: Option<f64>,
    pub cover_url: Option<String>,
    pub screenshots: Vec<String>,
    /// Lower-case infohash → whether it is on offer now (not an older version).
    #[serde(skip)]
    pub hashes: BTreeMap<String, bool>,
    /// In the order of the page.
    #[serde(skip)]
    pub magnets: Vec<Magnet>,
}

/// One hash of a magnet link. Mirrors can share a hash and differ in the rest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Magnet {
    pub infohash: String,
    pub uri: String,
    /// Place of the link among the different magnet links in the HTML, from 0. Links
    /// without a usable hash count too: what follows them is not the first.
    pub position: u32,
}

pub struct Parser {
    tag: Regex,
    magnet: Regex,
    heading: Regex,
    span_tag: Regex,
    badge: Regex,
    struck_out: Regex,
    number: Regex,
    updated: Regex,
    grey_span: Regex,
    in_brackets: Regex,
    title_version: Regex,
    version_number: Regex,
    size: Regex,
    two_points: Regex,
    brackets: Regex,
    companies_typo: Regex,
    genres: Regex,
    companies: Regex,
    languages: Regex,
    original_size: Regex,
    repack_size: Regex,
    installed_size: Regex,
    img: Selector,
    link: Selector,
}

/// The value of a "Label: value" line. Some old posts lack markup between lines.
fn labelled(label: &str) -> Result<Regex> {
    regex(&format!(r"(?i)\b(?:{label})\s*:(.*?)(?:<br|</p|<p\b|<h3|<ul|\n|$)"))
}

fn regex(pattern: &str) -> Result<Regex> {
    Regex::new(pattern).map_err(|error| Error::Internal(error.to_string()))
}

fn selector(css: &str) -> Result<Selector> {
    Selector::parse(css).map_err(|error| Error::Internal(error.to_string()))
}

fn non_empty(text: String) -> Option<String> {
    (!text.is_empty()).then_some(text)
}

impl Parser {
    pub fn new() -> Result<Self> {
        Ok(Self {
            tag: regex(r"<[^>]*>")?,
            magnet: regex(r#"href="(magnet:[^"]+)""#)?,
            heading: regex(r"(?s)<h3[^>]*>(.*?)</h3>")?,
            span_tag: regex(r"<(/)?span\b[^>]*>")?,
            badge: regex(r"^\s*<span[^>]*\bbackground")?,
            struck_out: regex(r"(?s)<del\b[^>]*>.*?</del>")?,
            number: regex(r"^#\s*(\d+)")?,
            updated: regex(r"(?i)\bupdated\b")?,
            // Usual heading: <strong>Name <span style="color: #808080;">v1.2 + DLC</span></strong>
            grey_span: regex(r"<span[^>]*#808080[^>]*>")?,
            in_brackets: regex(r"^\(([^()]*)\)$")?,
            // After a plain space, "Build 3" is part of a name: "Demolish & Build 3".
            title_version: regex(
                r"(?i)\s*(?:[–,(]\s*((?:v\s?\.?\d|build\s*\d|update\s*\d).*)|\s((?:v\s?\.?\d|build\s*\d{2}|update\s*\d).*))$",
            )?,
            version_number: regex(r"(?i)\b(?:v\s?\.?(\d+(?:\.\d+)*)|build(?:id)?\s*(\d+))")?,
            // The second M is a Cyrillic one, seen on the site.
            size: regex(r"(?i)([0-9]+(?:[.,][0-9]+)?)\s*([KMGTМ]B)?")?,
            two_points: regex(r"[0-9]+(?:[.,][0-9]+){2}")?,
            brackets: regex(r"\([^()]*\)")?,
            // Seen on the site: "Company <strong>", "Companiy:", Cyrillic letters in
            // the label, and "<strongName></strong>".
            companies_typo: regex(r"\bCompan\w*\s*:?\s*<strong>?(.*?)>?</strong>")?,
            genres: labelled("Genres/Tags")?,
            companies: labelled("Company|Companies")?,
            languages: labelled("Languages?")?,
            original_size: labelled("Original Size")?,
            repack_size: labelled("Repack Size")?,
            // Seen without the colon, and with a condition in brackets before it.
            installed_size: regex(
                r"(?i)\bHDD space after installation\s*(?:\([^()<]*\))?\s*:?(.*?)(?:<br|</li|</p|<p\b|<h3|<ul|\n|$)",
            )?,
            img: selector("img")?,
            link: selector(r#"a[href^="magnet:"]"#)?,
        })
    }

    /// `None` for posts that are not repacks (update digests, site news, …).
    pub fn parse(&self, post: &Post) -> Option<Repack> {
        let html = &post.content.rendered;
        let tree = Html::parse_document(html);
        let (hashes, magnets) = self.hashes(post.id, html, &tree);
        let repack_size = self.value(&self.repack_size, html);
        if hashes.is_empty() && repack_size.is_none() {
            return None;
        }

        let title = self.plain_text(&post.title.rendered);
        let heading = self.heading.captures(html).map_or("", |c| c.get(1).map_or("", |m| m.as_str()));
        let repack_no = self.repack_no(heading);
        let heading = if repack_no.is_some() { heading } else { "" };
        let (name, version) = self.name_and_version(&title, heading);
        let torrent = magnets.iter().find(|magnet| hashes.get(&magnet.infohash) == Some(&true));
        let torrent = torrent.map_or_else(String::new, |magnet| display_name(&magnet.uri));
        let version = version.map(|version| self.newest_version(version, &name, &title, &torrent));
        let original_size = self.value(&self.original_size, html);
        let original_size_mb = original_size.as_deref().and_then(|size| self.size_mb(size, f64::min));
        let repack_size_mb = repack_size.as_deref().and_then(|size| self.size_mb(size, f64::min));
        let repack_size_mb = match (repack_size_mb, original_size_mb) {
            (Some(repack), Some(original)) if repack > original * IMPOSSIBLE_RATIO => {
                rounded(repack / 1024.0)
            }
            (repack, _) => repack,
        };
        let installed_size =
            self.value(&self.installed_size, html).filter(|size| size.contains(|c: char| c.is_ascii_digit()));

        let mut cover_url = None;
        let mut images = Vec::new();
        let mut cover_seen = false;
        for image in tree.select(&self.img) {
            let src = image.value().attr("src");
            if !cover_seen && image.value().classes().any(|class| class == "alignleft") {
                cover_seen = true;
                cover_url = src.map(str::to_owned);
            }
            images.extend(src.filter(|src| !src.is_empty()));
        }
        let mut screenshots: Vec<String> = Vec::new();
        for src in images {
            if Some(src) != cover_url.as_deref()
                && !NOT_SCREENSHOTS.iter().any(|part| src.contains(part))
                && !screenshots.iter().any(|known| known == src)
            {
                screenshots.push(src.to_owned());
            }
        }

        Some(Repack {
            post_id: post.id,
            title,
            name,
            version,
            repack_no,
            url: post.link.clone(),
            published_at: format!("{}Z", post.date_gmt),
            modified_at: format!("{}Z", post.modified_gmt),
            genres: self.value(&self.genres, html).map_or_else(Vec::new, |genres| {
                genres.split(',').map(str::trim).filter(|g| !g.is_empty()).map(str::to_owned).collect()
            }),
            companies: self.value(&self.companies, html).or_else(|| self.value(&self.companies_typo, html)),
            languages: self.value(&self.languages, html),
            original_size_mb,
            original_size,
            repack_size_mb,
            repack_size,
            installed_size_mb: installed_size.as_deref().and_then(|size| self.installed_size_mb(size)),
            installed_size,
            cover_url,
            screenshots,
            hashes,
            magnets,
        })
    }

    fn plain_text(&self, fragment: &str) -> String {
        let text = self.tag.replace_all(fragment, "");
        let text = html_escape::decode_html_entities(&text);
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// Group 1 of the first match, as text.
    fn value(&self, pattern: &Regex, html: &str) -> Option<String> {
        non_empty(self.plain_text(pattern.captures(html)?.get(1)?.as_str()))
    }

    /// The content of the span that `html` begins with, and what follows it. Spans nest:
    /// a number such as "#4644" can have a colour for every digit.
    fn leading_span<'h>(&self, html: &'h str) -> Option<(&'h str, &'h str)> {
        let html = html.trim_start();
        if !html.starts_with("<span") {
            return None;
        }
        let mut depth = 0_u32;
        let mut content = 0;
        for tag in self.span_tag.captures_iter(html) {
            let whole = tag.get(0)?;
            if whole.as_str().ends_with("/>") {
                continue; // an image: 17404
            }
            if tag.get(1).is_none() {
                if depth == 0 {
                    content = whole.end();
                }
                depth += 1;
            } else {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some((&html[content..whole.start()], &html[whole.end()..]));
                }
            }
        }
        None
    }

    /// Usually digits, sometimes a joke such as "MXLII" or "INTERNAL".
    fn repack_no(&self, heading: &str) -> Option<String> {
        let span = self.leading_span(heading).map(|(content, _)| content);
        let text = self.plain_text(span.unwrap_or(heading));
        if let Some(digits) = self.number.captures(&text).and_then(|c| c.get(1)) {
            return Some(digits.as_str().to_owned());
        }
        span?;
        non_empty(self.updated.replace_all(&text, "").trim_matches([' ', '#']).to_owned())
    }

    fn name_and_version(&self, title: &str, heading: &str) -> (String, Option<String>) {
        let after_number = self.leading_span(heading).map_or(heading, |(_, rest)| rest);
        let heading = self.struck_out.replace_all(after_number, "");
        let mut heading = heading.as_ref();
        // A badge between the number and the name, such as HYPERVISOR.
        if self.badge.is_match(heading)
            && let Some((_, rest)) = self.leading_span(heading)
        {
            heading = rest;
        }
        if let Some(grey) = self.grey_span.find(heading)
            && let Some((version, rest)) = self.leading_span(&heading[grey.start()..])
        {
            let version = self.plain_text(version);
            if !version.is_empty() {
                let name = self.plain_text(&format!("{}{rest}", &heading[..grey.start()]));
                let name = non_empty(name.trim_matches(EDGES).to_owned());
                let version = self.in_brackets.replace(version.trim_matches(EDGES), "$1");
                // What followed the "+" was struck out.
                let version = version.strip_suffix(" +").unwrap_or(&version);
                return self.mended(name.unwrap_or_else(|| title.to_owned()), version);
            }
        }
        if let Some(found) = self.title_version.captures(title)
            && let (Some(whole), Some(version)) = (found.get(0), found.get(1).or_else(|| found.get(2)))
        {
            let mut version = version.as_str();
            if version.matches(')').count() > version.matches('(').count() {
                version = version.strip_suffix(')').unwrap_or(version); // "Name (v1.0)"
            }
            return (title[..whole.start()].to_owned(), Some(version.to_owned()));
        }
        (title.to_owned(), None)
    }

    /// What a heading got wrong about where the name ends.
    fn mended(&self, mut name: String, version: &str) -> (String, Option<String>) {
        if name.ends_with(']') && !name.contains('[') {
            name.pop(); // "Marvel: Ultimate Alliance Bundle]"
        }
        let mut version = version;
        if name.ends_with(':') {
            // "Syberia 3:" + "Digital Deluxe Edition v3.0" is a name cut in two, but
            // "TramSim Duology:" + "Vienna v1.8 + Munich v1.1" are the versions of two games.
            let mut numbers = self.version_number.find_iter(version);
            let first = numbers.next().map_or(version.len(), |number| number.start());
            if numbers.next().is_some() || version.starts_with('+') {
                name.pop();
            } else {
                name = format!("{name} {}", &version[..first]);
                name.truncate(name.trim_end_matches(EDGES).trim_end_matches(':').len());
                version = &version[first..];
            }
        }
        let is_version = !version.is_empty() && !NOT_VERSIONS.contains(&version.to_lowercase().as_str());
        (name, is_version.then(|| version.to_owned()))
    }

    /// The heading can be behind the title, and both behind the name of the torrent.
    fn newest_version(&self, version: String, name: &str, title: &str, torrent: &str) -> String {
        let in_title = title.strip_prefix(name).unwrap_or_default().trim_matches(EDGES);
        let version = match self.newer_number(&version, in_title) {
            Some(_) => self.in_brackets.replace(in_title, "$1").into_owned(),
            None => version,
        };
        // "Name (v1.2 + DLC, MULTi5) [FitGirl Repack]": only the number, the rest is written otherwise.
        let in_torrent = torrent.split_once('(').map_or("", |(_, rest)| rest);
        match self.newer_number(&version, in_torrent) {
            Some((old, new)) => format!("{}{new}{}", &version[..old.start], &version[old.end..]),
            None => version,
        }
    }

    /// (where the number is in `version`, the higher one in `other`). Compares the first number only with
    /// the first of the same kind and with as many parts: "v.20" is a slip for v2.0, not a newer one.
    fn newer_number<'o>(&self, version: &str, other: &'o str) -> Option<(Range<usize>, &'o str)> {
        let old = self.version_number.captures(version)?;
        let kind = if old.get(1).is_some() { 1 } else { 2 };
        let old = old.get(kind)?;
        let new = self.version_number.captures_iter(other).find_map(|c| c.get(kind))?.as_str();
        let parts =
            |number: &str| -> Option<Vec<u64>> { number.split('.').map(|n| n.parse().ok()).collect() };
        let (old_parts, new_parts) = (parts(old.as_str())?, parts(new)?);
        (old_parts.len() == new_parts.len() && new_parts > old_parts).then(|| (old.range(), new))
    }

    /// Without what is in brackets: the room that is needed only during the installation.
    fn installed_size_mb(&self, text: &str) -> Option<f64> {
        let mut size = self.brackets.replace_all(text, " ").into_owned();
        // "4.2 (13.6 GB during installation)"
        if self.size.captures_iter(&size).all(|found| found.get(2).is_none())
            && let Some(unit) = self.size.captures_iter(text).find_map(|found| found.get(2))
        {
            size = format!("{} {}", size.trim_end(), unit.as_str());
        }
        self.size_mb(&size, f64::max)
    }

    /// "from 4.3 GB" → 4403.2. With several sizes, `choose` picks one of two.
    fn size_mb(&self, text: &str, choose: fn(f64, f64) -> f64) -> Option<f64> {
        if self.two_points.is_match(text) {
            return None; // "27.9.2 GB"
        }
        let found: Vec<_> = self.size.captures_iter(text).collect();
        let mut unit = None;
        let mut chosen: Option<f64> = None;
        // Right to left, so "27.3/28.1 GB" applies the trailing unit to both numbers.
        for size in found.iter().rev() {
            if let Some(own) = size.get(2) {
                unit = match own.as_str().to_ascii_uppercase().as_str() {
                    "KB" => Some(1.0 / 1024.0),
                    "MB" | "МB" => Some(1.0),
                    "GB" => Some(1024.0),
                    _ => Some(1024.0 * 1024.0),
                };
            }
            if let (Some(unit), Ok(number)) = (unit, size[1].replace(',', ".").parse::<f64>()) {
                let mb = number * unit;
                chosen = Some(chosen.map_or(mb, |known| choose(known, mb)));
            }
        }
        rounded(chosen?)
    }

    fn hashes(&self, post_id: i64, html: &str, tree: &Html) -> (BTreeMap<String, bool>, Vec<Magnet>) {
        // Older versions of a game sit in a collapsed spoiler with their own hash.
        let on_offer: HashSet<String> = tree
            .select(&self.link)
            .filter(|link| !inside_spoiler(link))
            .flat_map(|link| infohashes(link.value().attr("href").unwrap_or_default()))
            .collect();
        // Searched in the source rather than the tree, because some withdrawn magnets
        // are only commented out. Never in the text: a post may warn of a torrent of
        // somebody else.
        let mut hashes = BTreeMap::new();
        let mut magnets = Vec::new();
        let mut links = HashSet::new();
        let mut next_position = 0;
        for found in self.magnet.captures_iter(html) {
            let uri = html_escape::decode_html_entities(&found[1]).into_owned();
            if !links.insert(uri.clone()) {
                continue;
            }
            let position = next_position;
            next_position += 1;
            let found: BTreeSet<String> = infohashes(&uri).into_iter().collect();
            if found.is_empty() {
                log(&format!("post {post_id}: a magnet without a usable v1 infohash"));
            }
            magnets.extend(found.iter().map(|hash| Magnet {
                infohash: hash.clone(),
                uri: uri.clone(),
                position,
            }));
            hashes.extend(found.into_iter().map(|hash| {
                let current = on_offer.contains(&hash);
                (hash, current)
            }));
        }
        (hashes, magnets)
    }
}

fn rounded(mb: f64) -> Option<f64> {
    format!("{mb:.2}").parse().ok()
}

/// The name of the torrent in a magnet link.
fn display_name(magnet: &str) -> String {
    let query = magnet.split_once('?').map_or("", |(_, query)| query);
    let name = query.split('&').find_map(|part| part.strip_prefix("dn=")).unwrap_or_default();
    percent_encoding::percent_decode_str(&name.replace('+', " ")).decode_utf8_lossy().into_owned()
}

/// The v1 infohashes of a magnet link, as 40 lower-case hex digits each.
fn infohashes(magnet: &str) -> Vec<String> {
    let query = magnet.split_once('?').map_or("", |(_, query)| query);
    query
        .split('&')
        .filter_map(|part| part.strip_prefix("xt="))
        .filter_map(|urn| to_hex(urn.replace("%3A", ":").replace("%3a", ":").strip_prefix("urn:btih:")?))
        .collect()
}

/// From hex or, as older magnets have it, from base32.
fn to_hex(hash: &str) -> Option<String> {
    if hash.len() == 40 && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Some(hash.to_ascii_lowercase());
    }
    if hash.len() != 32 {
        return None;
    }
    // Four characters of 5 bits are five hex digits.
    let digits = hash.bytes().map(|b| match b.to_ascii_uppercase() {
        b @ b'A'..=b'Z' => Some(u32::from(b - b'A')),
        b @ b'2'..=b'7' => Some(u32::from(b - b'2') + 26),
        _ => None,
    });
    let digits = digits.collect::<Option<Vec<u32>>>()?;
    Some(digits.chunks(4).map(|four| format!("{:05x}", four.iter().fold(0, |n, d| n << 5 | d))).collect())
}

fn inside_spoiler(link: &ElementRef) -> bool {
    link.ancestors()
        .filter_map(ElementRef::wrap)
        .any(|parent| parent.value().classes().any(|c| c == "su-spoiler" || c == "spoiler-wrap"))
}
