//! A post's HTML → [`Repack`]. No I/O.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use regex::Regex;
use scraper::{ElementRef, Html, Selector};
use serde::Serialize;

use crate::api::Post;
use crate::{Error, Result, log};

/// Raise it when the same post can give another result: the next sync then reads
/// the whole archive again and reports the differences.
pub const PARSER_VERSION: u32 = 3;

const NOT_SCREENSHOTS: [&str; 3] = ["torrent-stats.info", "s.w.org", "/smilies/"];
const EDGES: [char; 4] = [' ', '–', '-', ','];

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
    first_span: Regex,
    number: Regex,
    updated: Regex,
    grey_span: Regex,
    in_brackets: Regex,
    title_version: Regex,
    size: Regex,
    companies_typo: Regex,
    genres: Regex,
    companies: Regex,
    languages: Regex,
    original_size: Regex,
    repack_size: Regex,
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
            first_span: regex(r"(?s)^\s*<span[^>]*>(.*?)</span>")?,
            number: regex(r"^#\s*(\d+)")?,
            updated: regex(r"(?i)\bupdated\b")?,
            // Usual heading: <strong>Name <span style="color: #808080;">v1.2 + DLC</span></strong>
            grey_span: regex(r"(?s)<span[^>]*#808080[^>]*>(.*?)</span>")?,
            in_brackets: regex(r"^\(([^()]*)\)$")?,
            title_version: regex(r"(?i)\s*(?:[–,(]\s*|\s)((?:v\s?\.?\d|build\s*\d|update\s*\d).*)$")?,
            size: regex(r"(?i)([0-9]+(?:[.,][0-9]+)?)\s*([KMGT]B)?")?,
            // Seen on the site: "Company <strong>", "Companiy:", Cyrillic letters in
            // the label, and "<strongName></strong>".
            companies_typo: regex(r"\bCompan\w*\s*:?\s*<strong>?(.*?)>?</strong>")?,
            genres: labelled("Genres/Tags")?,
            companies: labelled("Company|Companies")?,
            languages: labelled("Languages?")?,
            original_size: labelled("Original Size")?,
            repack_size: labelled("Repack Size")?,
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
        let original_size = self.value(&self.original_size, html);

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
            original_size_mb: original_size.as_deref().and_then(|size| self.size_mb(size)),
            original_size,
            repack_size_mb: repack_size.as_deref().and_then(|size| self.size_mb(size)),
            repack_size,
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

    /// Usually digits, sometimes a joke such as "MXLII" or "INTERNAL".
    fn repack_no(&self, heading: &str) -> Option<String> {
        let span = self.first_span.captures(heading).and_then(|c| c.get(1));
        let text = self.plain_text(span.map_or(heading, |span| span.as_str()));
        if let Some(digits) = self.number.captures(&text).and_then(|c| c.get(1)) {
            return Some(digits.as_str().to_owned());
        }
        span?;
        non_empty(self.updated.replace_all(&text, "").trim_matches([' ', '#']).to_owned())
    }

    fn name_and_version(&self, title: &str, heading: &str) -> (String, Option<String>) {
        if let Some(grey) = self.grey_span.captures(heading) {
            let version = self.plain_text(grey.get(1).map_or("", |m| m.as_str()));
            if !version.is_empty() {
                let rest = heading.replace(grey.get(0).map_or("", |m| m.as_str()), "");
                let name = self.plain_text(&self.first_span.replace(&rest, ""));
                let name = non_empty(name.trim_matches(EDGES).to_owned());
                let version = self.in_brackets.replace(version.trim_matches(EDGES), "$1").into_owned();
                return (name.unwrap_or_else(|| title.to_owned()), Some(version));
            }
        }
        if let Some(found) = self.title_version.captures(title)
            && let (Some(whole), Some(version)) = (found.get(0), found.get(1))
        {
            let mut version = version.as_str();
            if version.matches(')').count() > version.matches('(').count() {
                version = version.strip_suffix(')').unwrap_or(version); // "Name (v1.0)"
            }
            return (title[..whole.start()].to_owned(), Some(version.to_owned()));
        }
        (title.to_owned(), None)
    }

    /// "from 4.3 GB" → 4403.2. With several sizes, the smallest one is used.
    fn size_mb(&self, text: &str) -> Option<f64> {
        let found: Vec<_> = self.size.captures_iter(text).collect();
        let mut unit = None;
        let mut smallest: Option<f64> = None;
        // Right to left, so "27.3/28.1 GB" applies the trailing unit to both numbers.
        for size in found.iter().rev() {
            if let Some(own) = size.get(2) {
                unit = match own.as_str().to_ascii_uppercase().as_str() {
                    "KB" => Some(1.0 / 1024.0),
                    "MB" => Some(1.0),
                    "GB" => Some(1024.0),
                    _ => Some(1024.0 * 1024.0),
                };
            }
            if let (Some(unit), Ok(number)) = (unit, size[1].replace(',', ".").parse::<f64>()) {
                let mb = number * unit;
                smallest = Some(smallest.map_or(mb, |s| s.min(mb)));
            }
        }
        format!("{:.2}", smallest?).parse().ok()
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
