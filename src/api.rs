//! Thin client for the site's public WordPress REST API.

use std::cell::Cell;
use std::time::Duration;

use serde::Deserialize;

use crate::{Error, Result, log};

pub const API_URL: &str = "https://fitgirl-repacks.site/wp-json/wp/v2";
const FIELDS: &str = "id,date_gmt,modified,modified_gmt,link,title,content";
const USER_AGENT: &str = "Mozilla/5.0 (compatible; wp-json-client/1.0)";
const TRIES: u32 = 5;
const MAX_WAIT: Duration = Duration::from_secs(60);
/// The largest page so far is 3.1 MB.
const MAX_BODY: u64 = 32 * 1024 * 1024;

#[derive(Debug, Clone, Deserialize)]
pub struct Post {
    pub id: i64,
    pub link: String,
    pub date_gmt: String,
    pub modified_gmt: String,
    /// In the site's local time, which is what `modified_after` is compared with.
    pub modified: String,
    pub title: Rendered,
    pub content: Rendered,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Rendered {
    pub rendered: String,
}

#[derive(Debug)]
pub struct Page {
    pub posts: Vec<Post>,
    pub total_pages: u32,
    /// Posts on all pages of this request together, if the site says so.
    pub total_posts: Option<u32>,
}

pub struct Api {
    agent: ureq::Agent,
    url: String,
    per_page: u32,
    /// First wait after a failure (doubles each time), and between two requests.
    backoff: Duration,
    pause: Duration,
    requests: Cell<u32>,
}

impl Api {
    pub fn new() -> Self {
        // 100 is the maximum of WordPress.
        Self::with(API_URL, 100, Duration::from_secs(2), Duration::from_millis(250))
    }

    pub fn with(url: &str, per_page: u32, backoff: Duration, pause: Duration) -> Self {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(60)))
            .timeout_connect(Some(Duration::from_secs(15)))
            .http_status_as_error(false)
            .max_redirects(3)
            .user_agent(USER_AGENT)
            .build()
            .into();
        Self { agent, url: url.to_owned(), per_page, backoff, pause, requests: Cell::new(0) }
    }

    /// Requests made so far, repeated ones included.
    pub fn requests(&self) -> u32 {
        self.requests.get()
    }

    /// Posts modified after a local time, the oldest change first.
    pub fn posts(&self, modified_after: Option<&str>, page: u32) -> Result<Page> {
        if self.requests.get() > 0 {
            std::thread::sleep(self.pause);
        }
        let mut wait = self.backoff;
        let mut tries = 1;
        loop {
            self.requests.set(self.requests.get() + 1);
            let (problem, asked_wait) = match self.request(modified_after, page)? {
                Answer::Page(page) => return Ok(page),
                Answer::TryLater { problem, wait } => (problem, wait),
            };
            if tries == TRIES {
                return Err(Error::Unreachable(problem));
            }
            log(&format!("{problem}; trying again"));
            let wait_now = asked_wait.map_or(wait, |asked| asked.max(wait));
            if wait_now > MAX_WAIT {
                return Err(Error::Unreachable(format!("{problem}, asks to wait {} s", wait_now.as_secs())));
            }
            std::thread::sleep(wait_now);
            wait *= 2;
            tries += 1;
        }
    }

    fn request(&self, modified_after: Option<&str>, page: u32) -> Result<Answer> {
        let mut request = self
            .agent
            .get(format!("{}/posts", self.url))
            .query("per_page", self.per_page.to_string())
            .query("page", page.to_string())
            .query("orderby", "modified")
            .query("order", "asc")
            .query("_fields", FIELDS);
        if let Some(after) = modified_after {
            request = request.query("modified_after", after);
        }
        let mut response = match request.call() {
            Ok(response) => response,
            Err(error) => return failure(&error),
        };

        let status = response.status().as_u16();
        let number =
            |name: &str| -> Option<u32> { response.headers().get(name)?.to_str().ok()?.trim().parse().ok() };
        match status {
            200 => {}
            429 | 500.. => {
                let wait = number("retry-after").map(|s| Duration::from_secs(s.into()));
                return Ok(Answer::TryLater { problem: format!("HTTP {status}"), wait });
            }
            401 | 403 => return Err(Error::Blocked(status)),
            _ => return Err(Error::UnexpectedAnswer(format!("HTTP {status}"))),
        }
        // A challenge or maintenance page can come with 200 too.
        let Some(total_pages) = number("x-wp-totalpages") else {
            return Err(Error::UnexpectedAnswer("not from the WordPress API".into()));
        };
        let total_posts = number("x-wp-total");
        let body = match response.body_mut().with_config().limit(MAX_BODY).read_to_vec() {
            Ok(body) => body,
            Err(error) => return failure(&error),
        };
        let posts = serde_json::from_slice(&body).map_err(|error| {
            if error.is_data() {
                Error::FormatChanged(format!("a post does not look as expected: {error}"))
            } else {
                Error::UnexpectedAnswer(format!("not JSON: {error}"))
            }
        })?;
        Ok(Answer::Page(Page { posts, total_pages, total_posts }))
    }
}

impl Default for Api {
    fn default() -> Self {
        Self::new()
    }
}

/// Most failures pass; an endless redirect or a huge answer does not.
fn failure(error: &ureq::Error) -> Result<Answer> {
    match error {
        ureq::Error::TooManyRedirects | ureq::Error::BodyExceedsLimit(_) => {
            Err(Error::UnexpectedAnswer(error.to_string()))
        }
        _ => Ok(Answer::TryLater { problem: error.to_string(), wait: None }),
    }
}

enum Answer {
    Page(Page),
    TryLater { problem: String, wait: Option<Duration> },
}
