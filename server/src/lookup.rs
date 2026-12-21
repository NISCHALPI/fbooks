//! "Fetch details": asks Open Library, then Crossref, about an ISBN or a title (#5, Q24).
//!
//! Only the ISBN or the title is sent, which is what the terms say.

use std::time::Duration;

use reqwest::Client;
use serde::Serialize;
use serde_json::Value;
use utoipa::ToSchema;

use crate::extract::{MAX_AUTHOR, MAX_TITLE, clean};

/// More than five results of the fields asked for is not this long.
const MAX_ANSWER_BYTES: usize = 1024 * 1024;
const RESULTS: &str = "5";

/// The services' addresses. Tests put a stand-in here; nothing in the settings can.
pub struct LookupEndpoints {
    pub open_library: String,
    pub crossref: String,
}

impl Default for LookupEndpoints {
    fn default() -> Self {
        Self {
            open_library: "https://openlibrary.org/search.json".into(),
            crossref: "https://api.crossref.org/works".into(),
        }
    }
}

pub enum Wanted {
    /// Digits only, but for a final X.
    Isbn(String),
    Title(String),
}

/// The ISBN without its hyphens and spaces, if it looks like one.
pub fn isbn(text: &str) -> Option<String> {
    let kept: String = text
        .chars()
        .filter(|&c| c != '-' && !c.is_whitespace())
        .map(|c| c.to_ascii_uppercase())
        .collect();
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    let ok = match kept.len() {
        13 => digits(&kept),
        10 => digits(&kept[..9]) && (digits(&kept[9..]) || kept.ends_with('X')),
        _ => false,
    };
    ok.then_some(kept)
}

#[derive(Serialize, ToSchema, Debug, PartialEq)]
pub struct Found {
    pub title: String,
    pub author: Option<String>,
    pub publisher: Option<String>,
    pub published_year: Option<i32>,
    pub isbn: Option<String>,
    pub language: Option<String>,
}

/// A service that couldn't be asked, or didn't answer properly.
#[derive(Debug)]
pub struct Unavailable;

/// An error only if neither service could be asked.
pub async fn find(
    http: &Client,
    endpoints: &LookupEndpoints,
    wanted: &Wanted,
) -> Result<Vec<Found>, Unavailable> {
    let first = open_library(http, &endpoints.open_library, wanted).await;
    if let Ok(found) = &first
        && !found.is_empty()
    {
        return first;
    }
    let second = crossref(http, &endpoints.crossref, wanted).await;
    second.or(first)
}

async fn answer(http: &Client, url: &str, query: &[(&str, &str)]) -> Result<Value, Unavailable> {
    let failed = |error: reqwest::Error| {
        tracing::warn!("a book lookup failed: {}", error.without_url());
        Unavailable
    };
    let mut response = http
        .get(url)
        .query(query)
        .timeout(Duration::from_secs(8))
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(failed)?;
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(failed)? {
        if body.len() + chunk.len() > MAX_ANSWER_BYTES {
            tracing::warn!("a book lookup answered with too much");
            return Err(Unavailable);
        }
        body.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&body).map_err(|_| Unavailable)
}

fn list(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

fn first_text(value: &Value) -> Option<&str> {
    value.as_str().or_else(|| value.get(0)?.as_str())
}

fn text(value: Option<&str>, max: usize) -> Option<String> {
    clean(value?, max, false)
}

fn titled(title: Option<&str>, subtitle: Option<&str>) -> Option<String> {
    let title = title?;
    match subtitle {
        Some(subtitle) => text(Some(&format!("{title}: {subtitle}")), MAX_TITLE),
        None => text(Some(title), MAX_TITLE),
    }
}

/// The last four-digit number in a date written any way.
fn year_in(date: &str) -> Option<i32> {
    date.split(|c: char| !c.is_ascii_digit())
        .filter(|part| part.len() == 4)
        .filter_map(|part| part.parse().ok())
        .next_back()
}

/// Open Library names languages with three letters; books mostly use two.
fn language(code: &str) -> String {
    match code {
        "eng" => "en",
        "fre" | "fra" => "fr",
        "ger" | "deu" => "de",
        "spa" => "es",
        "ita" => "it",
        "por" => "pt",
        "rus" => "ru",
        "chi" | "zho" => "zh",
        "jpn" => "ja",
        other => other,
    }
    .to_owned()
}

async fn open_library(
    http: &Client,
    url: &str,
    wanted: &Wanted,
) -> Result<Vec<Found>, Unavailable> {
    const FIELDS: &str = "title,subtitle,author_name,first_publish_year,editions,editions.title,\
                          editions.subtitle,editions.publisher,editions.publish_date,\
                          editions.isbn,editions.language";
    let by_isbn;
    let (name, value) = match wanted {
        Wanted::Isbn(isbn) => {
            by_isbn = format!("isbn:{isbn}");
            ("q", by_isbn.as_str())
        }
        Wanted::Title(title) => ("title", title.as_str()),
    };
    let body = answer(
        http,
        url,
        &[(name, value), ("fields", FIELDS), ("limit", RESULTS)],
    )
    .await?;
    Ok(list(&body["docs"])
        .filter_map(|work| {
            // The edition that matched says who printed it and when; the work only the first time.
            let edition = &work["editions"]["docs"][0];
            let title = titled(
                edition["title"].as_str().or(work["title"].as_str()),
                edition["subtitle"].as_str().or(work["subtitle"].as_str()),
            )?;
            let authors: Vec<&str> = list(&work["author_name"])
                .filter_map(Value::as_str)
                .collect();
            let year = first_text(&edition["publish_date"])
                .and_then(year_in)
                .or_else(|| work["first_publish_year"].as_i64()?.try_into().ok());
            let number = match wanted {
                Wanted::Isbn(isbn) => Some(isbn.clone()),
                Wanted::Title(_) => list(&edition["isbn"])
                    .filter_map(Value::as_str)
                    .find_map(isbn),
            };
            Some(Found {
                title,
                author: text(Some(&authors.join(", ")), MAX_AUTHOR),
                publisher: text(first_text(&edition["publisher"]), 200),
                published_year: year.filter(|year| (0..=2999).contains(year)),
                isbn: number,
                language: first_text(&edition["language"]).map(language),
            })
        })
        .collect())
}

async fn crossref(http: &Client, url: &str, wanted: &Wanted) -> Result<Vec<Found>, Unavailable> {
    // Without the types, a search for a book mostly finds its chapters.
    const BOOKS: &str = "type:book,type:monograph,type:edited-book,type:reference-book";
    const FIELDS: &str = "title,subtitle,author,editor,publisher,published,ISBN";
    let mut filter = BOOKS.to_owned();
    let mut query = vec![("select", FIELDS), ("rows", RESULTS)];
    match wanted {
        Wanted::Isbn(isbn) => filter = format!("isbn:{isbn},{BOOKS}"),
        Wanted::Title(title) => query.push(("query.bibliographic", title)),
    }
    query.push(("filter", &filter));
    let body = answer(http, url, &query).await?;
    Ok(list(&body["message"]["items"])
        .filter_map(|work| {
            let title = titled(first_text(&work["title"]), first_text(&work["subtitle"]))?;
            let people = if work["author"].is_array() {
                &work["author"]
            } else {
                &work["editor"]
            };
            let authors: Vec<String> = list(people)
                .filter_map(|person| {
                    let given = person["given"].as_str().unwrap_or_default();
                    let family = person["family"].as_str().or(person["name"].as_str())?;
                    Some(format!("{given} {family}").trim().to_owned())
                })
                .collect();
            let number = match wanted {
                Wanted::Isbn(isbn) => Some(isbn.clone()),
                Wanted::Title(_) => list(&work["ISBN"]).filter_map(Value::as_str).find_map(isbn),
            };
            Some(Found {
                title,
                author: text(Some(&authors.join(", ")), MAX_AUTHOR),
                publisher: text(work["publisher"].as_str(), 200),
                published_year: work["published"]["date-parts"][0][0]
                    .as_i64()
                    .and_then(|year| year.try_into().ok())
                    .filter(|year| (0..=2999).contains(year)),
                isbn: number,
                language: None,
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn isbns_and_years() {
        assert_eq!(isbn("978-0-07-054235-8").as_deref(), Some("9780070542358"));
        assert_eq!(isbn("0 201 00650 x").as_deref(), Some("020100650X"));
        for not in ["", "12345", "978007054235X", "97800705423588", "abcdefghij"] {
            assert_eq!(isbn(not), None, "{not}");
        }
        assert_eq!(year_in("March 3, 1976"), Some(1976));
        assert_eq!(year_in("1976"), Some(1976));
        assert_eq!(year_in("undated"), None);
    }
}
