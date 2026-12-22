//! Uploading, the library, a book and its file, and who may see what.

mod common;

use std::{
    collections::BTreeSet,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use axum::{
    Router,
    body::Body,
    http::{StatusCode, header},
};
use common::{samples::*, *};
use serde_json::{Value, json};
use sqlx::PgPool;

/// Every file in the storage folder, as paths below it.
fn files(folder: &Path) -> BTreeSet<String> {
    fn walk(root: &Path, at: &Path, found: &mut BTreeSet<String>) {
        let Ok(entries) = std::fs::read_dir(at) else {
            return;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, found);
            } else {
                let name = path.strip_prefix(root).unwrap().to_string_lossy();
                found.insert(name.into_owned());
            }
        }
    }
    let mut found = BTreeSet::new();
    walk(folder, folder, &mut found);
    found
}

/// Nothing half-arrived, and nothing kept that no book points to.
async fn nothing_left_over(db: &PgPool, folder: &Path, label: &str) {
    let used: Vec<String> = sqlx::query_scalar("SELECT encode(file_sha256, 'hex') FROM books")
        .fetch_all(db)
        .await
        .unwrap();
    for file in files(folder) {
        assert!(!file.starts_with("tmp/"), "{label}: left {file}");
        assert!(
            used.iter().any(|sha| file.contains(sha)),
            "{label}: no book uses {file}"
        );
    }
}

async fn error_of(response: axum::http::Response<Body>) -> (StatusCode, String) {
    let status = response.status();
    let code = body_of(response).await["code"].as_str().unwrap().to_owned();
    (status, code)
}

// Upload -----------------------------------------------------------------------------------------

#[sqlx::test]
async fn a_pdf_keeps_its_title_author_and_cover(db: PgPool) {
    let (server, folder) = library(db.clone(), &[]);
    let owner = owner(&server).await;
    let book = added(&server, &owner, &pdf("a"), "whatever.pdf").await;
    assert_eq!(book["title"], "Real Analysis");
    assert_eq!(book["author"], "W. Rudin");
    assert_eq!(book["description"], "A test subject");
    assert_eq!(book["format"], "pdf");
    assert_eq!(book["has_text_layer"], true);
    assert_eq!(book["has_cover"], true);
    assert_eq!(book["is_catalog"], false);
    assert_eq!(book["is_owner"], true);
    assert_eq!(book["in_library"], true);
    nothing_left_over(&db, folder.path(), "pdf").await;

    let cover = get(&format!("/api/books/{}/cover", id_of(&book)))
        .cookie(&owner)
        .send(&server)
        .await;
    assert_eq!(cover.status(), StatusCode::OK);
    assert_eq!(cover.headers()[header::CONTENT_TYPE], "image/webp");
    assert!(
        cover.headers()[header::CACHE_CONTROL]
            .to_str()
            .unwrap()
            .contains("private")
    );
    let picture = image::load_from_memory(&bytes_of(cover).await).unwrap();
    assert!(picture.width() <= 400 && picture.height() <= 600);
}

#[sqlx::test]
async fn a_scan_is_flagged(db: PgPool) {
    let (server, _folder) = library(db, &[]);
    let owner = owner(&server).await;
    let scan = Pdf {
        text: false,
        ..Pdf::default()
    };
    let book = added(&server, &owner, &scan.bytes(), "scan.pdf").await;
    assert_eq!(book["has_text_layer"], false);
    assert_eq!(book["has_cover"], true);
}

#[sqlx::test]
async fn an_epub_keeps_its_details_and_cover(db: PgPool) {
    let (server, _folder) = library(db, &[]);
    let owner = owner(&server).await;
    let book = added(&server, &owner, &epub("e"), "x.epub").await;
    assert_eq!(book["title"], "Functional Analysis");
    assert_eq!(book["author"], "P. Lax");
    assert_eq!(book["language"], "en");
    assert_eq!(book["format"], "epub");
    assert_eq!(book["description"], "A fine book & more");
    assert_eq!(book["has_cover"], true);
    let file = get(&format!("/api/books/{}/file", id_of(&book)))
        .cookie(&owner)
        .send(&server)
        .await;
    assert_eq!(file.headers()[header::CONTENT_TYPE], "application/epub+zip");
}

#[sqlx::test]
async fn a_file_with_no_title_is_called_after_its_name(db: PgPool) {
    let (server, _folder) = library(db, &[]);
    let owner = owner(&server).await;
    let bare = Pdf {
        title: "",
        author: "",
        ..Pdf::default()
    };
    let book = added(&server, &owner, &bare.bytes(), "my_great-book.pdf").await;
    assert_eq!(book["title"], "my great book");
    assert_eq!(book["author"], Value::Null);
}

#[sqlx::test]
async fn the_file_comes_back_whole_and_in_parts(db: PgPool) {
    let (server, _folder) = library(db, &[]);
    let owner = owner(&server).await;
    // A PDF writes Ä as this escape, in its own character set.
    let data = Pdf {
        title: "\\304pfel: a/study",
        ..Pdf::default()
    }
    .bytes();
    let book = added(&server, &owner, &data, "x.pdf").await;
    let address = format!("/api/books/{}/file", id_of(&book));

    let whole = get(&address).cookie(&owner).send(&server).await;
    assert_eq!(whole.status(), StatusCode::OK);
    assert_eq!(whole.headers()[header::CONTENT_TYPE], "application/pdf");
    assert_eq!(whole.headers()[header::ACCEPT_RANGES], "bytes");
    assert_eq!(whole.headers()[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    assert_eq!(
        whole.headers()[header::CONTENT_SECURITY_POLICY],
        "default-src 'none'; sandbox"
    );
    let name = whole.headers()[header::CONTENT_DISPOSITION]
        .to_str()
        .unwrap();
    assert!(
        name.starts_with("inline; filename=\"_pfel astudy.pdf\""),
        "{name}"
    );
    assert!(
        name.contains("filename*=UTF-8''%C3%84pfel%20astudy%2Epdf"),
        "{name}"
    );
    assert_eq!(bytes_of(whole).await, data);

    let saved = get(&format!("{address}?download=true"))
        .cookie(&owner)
        .send(&server)
        .await;
    let name = saved.headers()[header::CONTENT_DISPOSITION]
        .to_str()
        .unwrap();
    assert!(name.starts_with("attachment;"), "{name}");

    for (range, expected) in [
        ("bytes=10-49", &data[10..50]),
        ("bytes=-20", &data[data.len() - 20..]),
    ] {
        let part = get(&address)
            .cookie(&owner)
            .header("range", range)
            .send(&server)
            .await;
        assert_eq!(part.status(), StatusCode::PARTIAL_CONTENT, "{range}");
        let described = part.headers()[header::CONTENT_RANGE]
            .to_str()
            .unwrap()
            .to_owned();
        assert!(
            described.ends_with(&format!("/{}", data.len())),
            "{described}"
        );
        assert_eq!(bytes_of(part).await, expected, "{range}");
    }
    let beyond = get(&address)
        .cookie(&owner)
        .header("range", "bytes=999999-")
        .send(&server)
        .await;
    assert_eq!(beyond.status(), StatusCode::RANGE_NOT_SATISFIABLE);
}

#[sqlx::test]
async fn files_that_are_not_books_are_refused(db: PgPool) {
    let (server, folder) = library(db.clone(), &[]);
    let owner = owner(&server).await;
    let wrong_type = zip(&[
        ("mimetype", b"application/zip"),
        ("META-INF/container.xml", CONTAINER.as_bytes()),
    ]);
    let cases: [(&str, &[u8], StatusCode, &str); 6] = [
        (
            "program",
            b"MZ\x90\x00 an executable",
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_format",
        ),
        (
            "text",
            b"just some text",
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_format",
        ),
        (
            "zip",
            &zip(&[("hello.txt", b"hi")]),
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_format",
        ),
        (
            "wrong mimetype",
            &wrong_type,
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_format",
        ),
        (
            "not a pdf",
            b"%PDF-1.4\nnot really a pdf\n",
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_file",
        ),
        ("empty", b"", StatusCode::BAD_REQUEST, "empty_upload"),
    ];
    for (label, data, status, code) in cases {
        let refused = error_of(upload(&server, &owner, data, "x.pdf").await).await;
        assert_eq!(refused, (status, code.to_owned()), "{label}");
        nothing_left_over(&db, folder.path(), label).await;
    }
}

// Hostile files ----------------------------------------------------------------------------------

/// Whatever the bytes are, the answer is a clean accept or a clean refusal, and nothing is left.
async fn survives(
    server: &Router,
    cookie: &str,
    db: &PgPool,
    folder: &Path,
    data: &[u8],
    label: &str,
) -> Value {
    let response = upload(server, cookie, data, "hostile").await;
    let status = response.status();
    assert!(
        matches!(status.as_u16(), 201 | 400 | 409 | 413 | 415 | 422),
        "{label}: {status}"
    );
    let body = body_of(response).await;
    nothing_left_over(db, folder, label).await;
    if status == StatusCode::CREATED {
        let file = get(&format!("/api/books/{}/file", id_of(&body)))
            .cookie(cookie)
            .send(server)
            .await;
        assert_eq!(file.status(), StatusCode::OK, "{label}");
    }
    body
}

/// Overwrites a 16-bit field of every member's headers after the first.
fn set_zip_field(mut data: Vec<u8>, in_local: usize, in_central: usize, value: u16) -> Vec<u8> {
    for (signature, offset) in [(b"PK\x03\x04", in_local), (b"PK\x01\x02", in_central)] {
        let starts: Vec<usize> = (0..data.len() - 4)
            .filter(|&i| data[i..].starts_with(signature))
            .collect();
        for start in starts.into_iter().skip(1) {
            data[start + offset..start + offset + 2].copy_from_slice(&value.to_le_bytes());
        }
    }
    data
}

/// A tiny picture whose header claims 60000 by 60000 pixels.
fn picture_bomb() -> Vec<u8> {
    let mut data = png(1, 1);
    data[16..20].copy_from_slice(&60_000u32.to_be_bytes());
    data[20..24].copy_from_slice(&60_000u32.to_be_bytes());
    // The header's checksum must match or it is refused for that instead.
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in &data[12..29] {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    data[29..33].copy_from_slice(&(!crc).to_be_bytes());
    data
}

fn opf_with_cover(href: &str) -> Vec<u8> {
    package("x", "T", href, "").into_bytes()
}

fn laughs() -> Vec<u8> {
    let mut entities = String::from(r#"<!ENTITY a "ha">"#);
    for (new, old) in "bcdefghij".chars().zip("abcdefghi".chars()) {
        let ten = format!("&{old};").repeat(10);
        entities.push_str(&format!(r#"<!ENTITY {new} "{ten}">"#));
    }
    format!(r#"<?xml version="1.0"?><!DOCTYPE c [{entities}]><container>&j;</container>"#)
        .into_bytes()
}

#[sqlx::test]
async fn crafted_files_are_handled_cleanly(db: PgPool) {
    let (server, folder) = library(db.clone(), &[]);
    let owner = owner(&server).await;
    let good = epub("fields");
    let pdf_bytes = pdf("trunc");
    let too_big = vec![b' '; 20 * 1024 * 1024 + 1];
    let many: Vec<String> = (0..20_001).map(|i| format!("f{i}")).collect();
    let many: Vec<(&str, &[u8])> = many.iter().map(|n| (n.as_str(), &b""[..])).collect();
    let deep = format!("{}{}", "<a>".repeat(100_000), "</a>".repeat(100_000));
    let xxe = br#"<?xml version="1.0"?><!DOCTYPE c [<!ENTITY x SYSTEM "file:///etc/passwd">]><container>&x;</container>"#;
    let random: Vec<u8> = (0..4096u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect();
    let both = [pdf("poly"), epub("poly")].concat();

    let corpus: Vec<(&str, Vec<u8>)> = vec![
        ("random", random),
        ("html with a pdf marker", b"<html><script>alert(1)</script>%PDF-1.4</html>".to_vec()),
        ("pdf marker only", b"%PDF-1.4\n".to_vec()),
        ("truncated pdf", pdf_bytes[..300].to_vec()),
        ("nul in pdf title", Pdf { title: "a\\000b", author: "c\\000d", ..Pdf::default() }.bytes()),
        ("broken utf-16 title", Pdf { mark: "u16", title: "\\376\\377\\330\\000", ..Pdf::default() }.bytes()),
        ("zip magic only", b"PK\x03\x04".to_vec()),
        ("too many entries", zip(&many)),
        ("opf inflates past the cap", epub_with("big-opf", None, Some(&too_big), None)),
        ("cover inflates past the cap", epub_with("big-cover", None, None, Some(&too_big))),
        ("cover path escapes", epub_with("up", None, Some(&opf_with_cover("../../../../etc/passwd")), None)),
        ("cover path absolute", epub_with("abs", None, Some(&opf_with_cover("/etc/passwd")), None)),
        ("cover path has nul", epub_with("nul", None, Some(&opf_with_cover("a%00b.png")), None)),
        ("rootfile escapes", epub_with("root", Some(br#"<container><rootfiles><rootfile full-path="../../x.opf"/></rootfiles></container>"#), None, None)),
        ("xxe", epub_with("xxe", Some(xxe), None, None)),
        ("billion laughs", epub_with("laughs", Some(&laughs()), None, None)),
        ("deeply nested opf", epub_with("deep", None, Some(deep.as_bytes()), None)),
        ("cover is a bomb", epub_with("bomb", None, None, Some(&picture_bomb()))),
        ("cover is garbage", epub_with("junk", None, None, Some(b"\x89PNG\r\n\x1a\nnope"))),
        ("cover is cut short", epub_with("short", None, None, Some(&png(800, 1200)[..200]))),
        ("unknown compression", set_zip_field(good.clone(), 8, 10, 99)),
        ("members marked encrypted", set_zip_field(good, 6, 8, 1)),
        ("pdf and zip at once", both),
    ];
    for (label, data) in &corpus {
        survives(&server, &owner, &db, folder.path(), data, label).await;
    }
}

#[sqlx::test]
async fn an_epub_cannot_read_the_servers_files(db: PgPool) {
    let (server, folder) = library(db.clone(), &[]);
    let owner = owner(&server).await;
    let doctype = r#"<!DOCTYPE package [<!ENTITY x SYSTEM "file:///etc/passwd">]>"#;
    let opf = package("x", "safe&x;", "images/cover.png", doctype);
    let data = epub_with("x", None, Some(opf.as_bytes()), None);
    let book = survives(&server, &owner, &db, folder.path(), &data, "xxe title").await;
    assert_eq!(book["title"], "safe");
}

/// Damaged in many ways, the same ones every run.
#[sqlx::test]
async fn mutated_files_are_handled_cleanly(db: PgPool) {
    use rand::{Rng, RngExt, SeedableRng, rngs::StdRng};

    let (server, folder) = library(db.clone(), &[("FBOOKS_MAX_UPLOADS_PER_HOUR", "100000")]);
    let owner = owner(&server).await;
    let mut random = StdRng::seed_from_u64(20261215);
    for (name, seed, rounds) in [("pdf", pdf("mutate"), 80), ("epub", epub("mutate"), 240)] {
        for round in 0..rounds {
            let mut data = seed.clone();
            match round % 4 {
                0 => data.truncate(random.random_range(1..data.len())),
                1 => {
                    for _ in 0..random.random_range(1..=12) {
                        let at = random.random_range(0..data.len());
                        data[at] ^= 1 << random.random_range(0..8);
                    }
                }
                2 => {
                    let at = random.random_range(0..data.len());
                    let end = (at + random.random_range(1..=64)).min(data.len());
                    let mut junk = vec![0; random.random_range(0..=64)];
                    random.fill_bytes(&mut junk);
                    data.splice(at..end, junk);
                }
                // Keep the signature, scramble the tail, where zip and pdf keep their index.
                _ => {
                    let at = random.random_range(data.len() * 2 / 3..data.len());
                    random.fill_bytes(&mut data[at..]);
                }
            }
            let label = format!("{name} mutation {round}");
            survives(&server, &owner, &db, folder.path(), &data, &label).await;
        }
    }
}

// Limits -----------------------------------------------------------------------------------------

/// A PDF padded to exactly this size.
fn pdf_of_size(mark: &str, size: usize) -> Vec<u8> {
    let mut data = pdf(mark);
    data.resize(size, b'\n');
    data
}

/// Sent in pieces, so nothing says beforehand how long it is.
fn in_pieces(data: Vec<u8>) -> Body {
    let pieces: Vec<Result<Vec<u8>, std::io::Error>> = data
        .chunks(64 * 1024)
        .map(|piece| Ok(piece.to_vec()))
        .collect();
    Body::from_stream(futures_util::stream::iter(pieces))
}

#[sqlx::test]
async fn a_file_at_the_size_limit_is_accepted_and_one_byte_over_is_refused(db: PgPool) {
    let (server, folder) = library(db.clone(), &[("FBOOKS_MAX_UPLOAD_FILE_MB", "2")]);
    let owner = owner(&server).await;
    let limit = 2 * 1024 * 1024;
    let send = async |body: Body| {
        post("/api/books")
            .signed(&owner)
            .body(body)
            .send(&server)
            .await
    };

    // With the length declared, and without.
    added(&server, &owner, &pdf_of_size("declared", limit), "a.pdf").await;
    let response = send(in_pieces(pdf_of_size("streamed", limit))).await;
    assert_eq!(response.status(), StatusCode::CREATED);

    let over = pdf_of_size("over", limit + 1);
    let refused = body_of(upload(&server, &owner, &over, "b.pdf").await).await;
    assert_eq!(
        refused,
        json!({ "code": "file_too_large", "max_bytes": limit })
    );
    let response = send(in_pieces(over)).await;
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    nothing_left_over(&db, folder.path(), "too large").await;
}

// Behind a proxy, answering before the file has all arrived turns the reason into "bad gateway".
#[sqlx::test]
async fn a_refused_upload_is_read_to_the_end_first(db: PgPool) {
    let (server, _folder) = library(db, &[("FBOOKS_MAX_UPLOAD_FILE_MB", "1")]);
    let owner = owner(&server).await;
    let size = 1024 * 1024 + 4096;

    // Refused on the declared length, and part way through one that declares none.
    for declared in [true, false] {
        let read = Arc::new(AtomicUsize::new(0));
        let count = read.clone();
        let pieces = (0..size / 4096).map(move |_| {
            count.fetch_add(4096, Ordering::SeqCst);
            Ok::<_, std::io::Error>(vec![b'x'; 4096])
        });
        let mut call = post("/api/books").signed(&owner);
        if declared {
            call = call.header("content-length", &size.to_string());
        }
        let body = Body::from_stream(futures_util::stream::iter(pieces));
        let response = call.body(body).send(&server).await;
        assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
        assert_eq!(read.load(Ordering::SeqCst), size, "declared: {declared}");
    }
}

#[sqlx::test]
async fn an_abandoned_upload_leaves_nothing(db: PgPool) {
    let (server, folder) = library(db.clone(), &[]);
    let owner = owner(&server).await;
    let pieces: Vec<Result<Vec<u8>, std::io::Error>> = vec![
        Ok(pdf("half")),
        Err(std::io::Error::other("the connection dropped")),
    ];
    let body = Body::from_stream(futures_util::stream::iter(pieces));
    let response = post("/api/books")
        .signed(&owner)
        .body(body)
        .send(&server)
        .await;
    assert_eq!(
        error_of(response).await,
        (StatusCode::BAD_REQUEST, "upload_interrupted".into())
    );
    assert_eq!(files(folder.path()), BTreeSet::new());
}

async fn used(server: &Router, cookie: &str) -> i64 {
    let response = get("/api/storage").cookie(cookie).send(server).await;
    body_of(response).await["used_bytes"].as_i64().unwrap()
}

async fn set_default_limit(db: &PgPool, bytes: usize) {
    sqlx::query("UPDATE app_settings SET default_upload_limit_bytes = $1")
        .bind(bytes as i64)
        .execute(db)
        .await
        .unwrap();
}

#[sqlx::test]
async fn uploads_stop_at_the_members_limit(db: PgPool) {
    let (server, folder) = library(db.clone(), &[]);
    let owner = owner(&server).await;
    let first = pdf("q1");
    set_default_limit(&db, first.len() + 50).await;
    added(&server, &owner, &first, "a.pdf").await;
    let refused = body_of(upload(&server, &owner, &pdf("q2"), "b.pdf").await).await;
    assert_eq!(
        refused,
        json!({ "code": "quota_exceeded", "limit_bytes": first.len() + 50 })
    );
    // Also when the length wasn't declared, which only the database step catches.
    let response = post("/api/books")
        .signed(&owner)
        .body(in_pieces(pdf("q3")))
        .send(&server)
        .await;
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(used(&server, &owner).await, first.len() as i64);
    nothing_left_over(&db, folder.path(), "over the limit").await;

    // A member's own limit beats the default.
    sqlx::query("UPDATE users SET upload_limit_bytes = 1000000")
        .execute(&db)
        .await
        .unwrap();
    added(&server, &owner, &pdf("q2"), "b.pdf").await;
}

#[sqlx::test]
async fn a_nearly_full_disk_takes_no_more_files(db: PgPool) {
    let (before, folder) = library(db.clone(), &[]);
    let owner = owner(&before).await;
    let book = added(&before, &owner, &pdf("d1"), "a.pdf").await;
    let kept = files(folder.path());

    // More than any disk has.
    let server = server(
        db.clone(),
        &[
            ("FBOOKS_FILE_STORAGE_DIR", folder.path().to_str().unwrap()),
            ("FBOOKS_MIN_FREE_DISK_MB", "4294967295"),
        ],
    );
    let full = (StatusCode::INSUFFICIENT_STORAGE, "server_full".to_owned());
    let declared = upload(&server, &owner, &pdf("d2"), "b.pdf").await;
    assert_eq!(error_of(declared).await, full);
    let undeclared = post("/api/books")
        .signed(&owner)
        .body(in_pieces(pdf("d3")))
        .send(&server)
        .await;
    assert_eq!(error_of(undeclared).await, full);
    // Twice: a refusal gives back the member's turn.
    for _ in 0..2 {
        for path in ["/api/account/download", "/api/account/download/check"] {
            let zip = get(path).cookie(&owner).send(&server);
            assert_eq!(error_of(zip.await).await, full);
        }
    }
    assert_eq!(files(folder.path()), kept);

    // Reading goes on, and so does making room.
    let path = format!("/api/books/{}", id_of(&book));
    let file = get(&format!("{path}/file")).cookie(&owner).send(&server);
    assert_eq!(file.await.status(), StatusCode::OK);
    let storage = get("/api/admin/storage").cookie(&owner).send(&server);
    let storage = body_of(storage.await).await;
    assert!(storage["disk_free_bytes"].as_u64() < storage["min_free_bytes"].as_u64());
    let gone = delete(&path).signed(&owner).send(&server).await;
    assert_eq!(gone.status(), StatusCode::NO_CONTENT);
    assert_eq!(files(folder.path()), BTreeSet::new());
}

#[sqlx::test]
async fn files_missing_from_the_disk_are_not_found(db: PgPool) {
    let (server, folder) = library(db, &[]);
    let owner = owner(&server).await;
    let book = added(&server, &owner, &pdf("m1"), "a.pdf").await;
    let check = get("/api/account/download/check").cookie(&owner);
    assert_eq!(check.send(&server).await.status(), StatusCode::NO_CONTENT);
    for path in files(folder.path()) {
        std::fs::remove_file(folder.path().join(path)).unwrap();
    }
    for part in ["file", "cover"] {
        let path = format!("/api/books/{}/{part}", id_of(&book));
        let response = get(&path).cookie(&owner).send(&server).await;
        assert_eq!(
            error_of(response).await,
            (StatusCode::NOT_FOUND, "not_found".into()),
            "{part}"
        );
    }
    // The download says what it leaves out.
    let zip = get("/api/account/download").cookie(&owner).send(&server);
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes_of(zip.await).await)).unwrap();
    assert_eq!(zip.len(), 1);
    let list = std::io::read_to_string(zip.by_name("missing-books.txt").unwrap()).unwrap();
    assert!(list.contains(book["title"].as_str().unwrap()), "{list}");
}

#[sqlx::test]
async fn a_page_past_the_end_still_says_how_many_there_are(db: PgPool) {
    let (server, _folder) = library(db.clone(), &[]);
    let owner = owner(&server).await;
    added(&server, &owner, &pdf("t1"), "a.pdf").await;
    added(&server, &owner, &pdf("t2"), "b.pdf").await;
    sqlx::query(
        "INSERT INTO books (file_sha256, title, author, catalog_status, submitted_at, published_at)
         SELECT file_sha256, title, 'A', 'published', now(), now() FROM books",
    )
    .execute(&db)
    .await
    .unwrap();
    for (path, total) in [("books", 2), ("catalog", 2), ("books?q=nothing&x=1", 0)] {
        let mark = if path.contains('?') { '&' } else { '?' };
        let page = get(&format!("/api/{path}{mark}offset=50")).cookie(&owner);
        let page = body_of(page.send(&server).await).await;
        assert_eq!(page["items"], json!([]), "{path}");
        assert_eq!(page["total"], total, "{path}");
    }
}

#[sqlx::test]
async fn two_uploads_at_once_cannot_both_squeeze_under_the_limit(db: PgPool) {
    let (server, folder) = library(db.clone(), &[]);
    let owner = owner(&server).await;
    let (a, b) = (pdf("p1"), pdf("p2"));
    set_default_limit(&db, a.len().max(b.len()) + 50).await;
    let (first, second) = tokio::join!(
        upload(&server, &owner, &a, "a.pdf"),
        upload(&server, &owner, &b, "b.pdf")
    );
    let mut statuses = [first.status().as_u16(), second.status().as_u16()];
    statuses.sort_unstable();
    assert_eq!(statuses, [201, 413]);
    nothing_left_over(&db, folder.path(), "race").await;
}

#[sqlx::test]
async fn the_same_file_twice_is_one_book(db: PgPool) {
    let (server, folder) = library(db.clone(), &[]);
    let owner = owner(&server).await;
    let data = pdf("d");
    let (a, b, c, d) = tokio::join!(
        upload(&server, &owner, &data, "a.pdf"),
        upload(&server, &owner, &data, "a.pdf"),
        upload(&server, &owner, &data, "a.pdf"),
        upload(&server, &owner, &data, "a.pdf"),
    );
    let mut statuses = [a, b, c, d].map(|response| response.status().as_u16());
    statuses.sort_unstable();
    assert_eq!(statuses, [201, 409, 409, 409]);

    let again = body_of(upload(&server, &owner, &data, "a.pdf").await).await;
    assert_eq!(again["code"], "duplicate");
    let list = body_of(get("/api/books").cookie(&owner).send(&server).await).await;
    assert_eq!(list["total"], 1);
    assert_eq!(again["book_id"], list["items"][0]["id"]);
    assert_eq!(used(&server, &owner).await, data.len() as i64);
    nothing_left_over(&db, folder.path(), "duplicates").await;
}

#[sqlx::test]
async fn a_shared_file_stays_until_its_last_book_is_deleted(db: PgPool) {
    let (server, folder) = library(db.clone(), &[]);
    let owner = owner(&server).await;
    let bob = join(&server, &owner, "bob").await;
    let data = pdf("shared");
    let mine = added(&server, &owner, &data, "a.pdf").await;
    let theirs = added(&server, &bob, &data, "a.pdf").await;
    assert_ne!(mine["id"], theirs["id"]);
    let kept = files(folder.path());
    assert_eq!(kept.len(), 2, "one book and one cover: {kept:?}");

    let gone = delete(&format!("/api/books/{}", id_of(&mine)))
        .signed(&owner)
        .send(&server)
        .await;
    assert_eq!(gone.status(), StatusCode::NO_CONTENT);
    assert_eq!(files(folder.path()), kept, "bob still has it");
    let file = get(&format!("/api/books/{}/file", id_of(&theirs)))
        .cookie(&bob)
        .send(&server)
        .await;
    assert_eq!(bytes_of(file).await, data);

    let gone = delete(&format!("/api/books/{}", id_of(&theirs)))
        .signed(&bob)
        .send(&server)
        .await;
    assert_eq!(gone.status(), StatusCode::NO_CONTENT);
    assert_eq!(files(folder.path()), BTreeSet::new());
    assert_eq!(
        (used(&server, &owner).await, used(&server, &bob).await),
        (0, 0)
    );
}

// Who may see what -------------------------------------------------------------------------------

/// A catalog copy of a book, put there without the steps that usually make one.
async fn catalog_copy(db: &PgPool, of: &str, status: &str) -> String {
    let id: uuid::Uuid = sqlx::query_scalar(
        "INSERT INTO books (file_sha256, title, author, catalog_status, submitted_by,
                            submitted_at, published_at, removed_at)
         SELECT file_sha256, title, 'An Author', $2, owner_id, now(),
                CASE WHEN $2 <> 'pending' THEN now() END,
                CASE WHEN $2 = 'removed' THEN now() END
         FROM books WHERE id = $1::uuid RETURNING id",
    )
    .bind(of)
    .bind(status)
    .fetch_one(db)
    .await
    .unwrap();
    id.to_string()
}

async fn status_of(server: &Router, cookie: &str, path: &str) -> u16 {
    get(path)
        .cookie(cookie)
        .send(server)
        .await
        .status()
        .as_u16()
}

#[sqlx::test]
async fn a_personal_book_is_invisible_to_everyone_else_admins_and_owner_included(db: PgPool) {
    let (server, _folder) = library(db.clone(), &[]);
    let owner = owner(&server).await;
    let admin = join(&server, &owner, "ada").await;
    let member = join(&server, &owner, "mel").await;
    let other = join(&server, &owner, "oto").await;
    sqlx::query("UPDATE users SET role = 'admin' WHERE name = 'ada'")
        .execute(&db)
        .await
        .unwrap();
    let book = added(&server, &member, &pdf("private"), "a.pdf").await;
    let id = id_of(&book);

    for (who, cookie) in [("owner", &owner), ("admin", &admin), ("member", &other)] {
        for path in [
            format!("/api/books/{id}"),
            format!("/api/books/{id}/file"),
            format!("/api/books/{id}/cover"),
        ] {
            assert_eq!(status_of(&server, cookie, &path).await, 404, "{who} {path}");
        }
        let edited = put(&format!("/api/books/{id}"))
            .signed(cookie)
            .json(json!({ "title": "mine now" }))
            .send(&server)
            .await;
        assert_eq!(edited.status(), StatusCode::NOT_FOUND, "{who}");
        let deleted = delete(&format!("/api/books/{id}"))
            .signed(cookie)
            .send(&server)
            .await;
        assert_eq!(deleted.status(), StatusCode::NOT_FOUND, "{who}");
        let list = body_of(get("/api/books").cookie(cookie).send(&server).await).await;
        assert_eq!(list["total"], 0, "{who}");
    }
}

#[sqlx::test]
async fn catalog_books_follow_their_status(db: PgPool) {
    let (server, _folder) = library(db.clone(), &[]);
    let owner = owner(&server).await;
    let member = join(&server, &owner, "mel").await;
    let holder = join(&server, &owner, "hal").await;
    let source = added(&server, &member, &pdf("cat"), "a.pdf").await;
    let path = |id: &str| format!("/api/books/{id}/file");

    let waiting = catalog_copy(&db, id_of(&source), "pending").await;
    assert_eq!(
        status_of(&server, &owner, &path(&waiting)).await,
        200,
        "admins review it"
    );
    assert_eq!(status_of(&server, &holder, &path(&waiting)).await, 404);

    sqlx::query("DELETE FROM books WHERE owner_id IS NULL")
        .execute(&db)
        .await
        .unwrap();
    let published = catalog_copy(&db, id_of(&source), "published").await;
    assert_eq!(status_of(&server, &holder, &path(&published)).await, 200);
    let seen = body_of(
        get(&format!("/api/books/{published}"))
            .cookie(&holder)
            .send(&server)
            .await,
    )
    .await;
    assert_eq!(seen["book"]["is_catalog"], true);
    assert_eq!(seen["book"]["can_edit"], false);
    assert_eq!(seen["book"]["in_library"], false);
    // Its file counts against nobody.
    assert_eq!(used(&server, &holder).await, 0);
    let refused = delete(&format!("/api/books/{published}"))
        .signed(&member)
        .send(&server)
        .await;
    assert_eq!(refused.status(), StatusCode::FORBIDDEN);

    sqlx::query(
        "INSERT INTO library_items (user_id, book_id, book_scope)
         SELECT id, $1::uuid, '00000000-0000-0000-0000-000000000000' FROM users WHERE name = 'hal'",
    )
    .bind(&published)
    .execute(&db)
    .await
    .unwrap();
    sqlx::query(
        "UPDATE books SET catalog_status = 'removed', removed_at = now() WHERE id = $1::uuid",
    )
    .bind(&published)
    .execute(&db)
    .await
    .unwrap();
    assert_eq!(
        status_of(&server, &holder, &path(&published)).await,
        200,
        "they keep it"
    );
    assert_eq!(status_of(&server, &member, &path(&published)).await, 404);
    assert_eq!(
        status_of(&server, &owner, &path(&published)).await,
        200,
        "admins can still open it, to decide about restoring it"
    );
}

// Editing and the library ------------------------------------------------------------------------

async fn edit(
    server: &Router,
    cookie: &str,
    id: &str,
    details: Value,
) -> axum::http::Response<Body> {
    put(&format!("/api/books/{id}"))
        .signed(cookie)
        .json(details)
        .send(server)
        .await
}

#[sqlx::test]
async fn details_can_be_changed_by_the_right_person(db: PgPool) {
    let (server, _folder) = library(db.clone(), &[]);
    let owner = owner(&server).await;
    let member = join(&server, &owner, "mel").await;
    let book = added(&server, &member, &pdf("ed"), "a.pdf").await;
    let id = id_of(&book);

    let response = edit(
        &server,
        &member,
        id,
        json!({ "title": " Better\u{0} Title ", "author": "Me", "isbn": "978-0", "published_year": 1987 }),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let saved = body_of(response).await["book"].clone();
    assert_eq!(saved["title"], "Better Title");
    assert_eq!(saved["isbn"], "978-0");
    assert_eq!(saved["published_year"], 1987);
    assert_eq!(saved["description"], Value::Null, "left out means cleared");

    let refused = error_of(edit(&server, &member, id, json!({ "title": "  " })).await).await;
    assert_eq!(refused.1, "title_required");
    let refused = error_of(
        edit(
            &server,
            &member,
            id,
            json!({ "title": "t", "published_year": 3000 }),
        )
        .await,
    )
    .await;
    assert_eq!(refused.1, "invalid_year");

    let shared = catalog_copy(&db, id, "published").await;
    let refused = edit(
        &server,
        &member,
        &shared,
        json!({ "title": "t", "author": "a" }),
    )
    .await;
    assert_eq!(refused.status(), StatusCode::FORBIDDEN, "only admins");
    let refused = error_of(edit(&server, &owner, &shared, json!({ "title": "t" })).await).await;
    assert_eq!(refused.1, "author_required");
    let done = edit(
        &server,
        &owner,
        &shared,
        json!({ "title": "Right", "author": "Name" }),
    )
    .await;
    assert_eq!(done.status(), StatusCode::OK);
    let noted: (String, String) = sqlx::query_as("SELECT event, book_title FROM history")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(noted, ("details_edited".to_owned(), "Right".to_owned()));
}

async fn titles(server: &Router, cookie: &str, query: &str) -> Vec<String> {
    let response = get(&format!("/api/books?{query}"))
        .cookie(cookie)
        .send(server)
        .await;
    assert_eq!(response.status(), StatusCode::OK, "{query}");
    body_of(response).await["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|book| book["title"].as_str().unwrap().to_owned())
        .collect()
}

#[sqlx::test]
async fn the_library_is_listed_searched_and_sorted(db: PgPool) {
    let (server, _folder) = library(db.clone(), &[]);
    let owner = owner(&server).await;
    let mut ids = std::collections::HashMap::new();
    for (title, author) in [
        ("zeta", "Adams"),
        ("alpha", "Young"),
        ("Mid 100%_", "baker"),
    ] {
        let data = Pdf {
            mark: title,
            title,
            author,
            text: true,
        }
        .bytes();
        let book = added(&server, &owner, &data, "a.pdf").await;
        ids.insert(title, id_of(&book).to_owned());
    }
    let of = |query: &'static str| titles(&server, &owner, query);
    assert_eq!(of("").await, ["Mid 100%_", "alpha", "zeta"], "newest first");
    assert_eq!(of("sort=title").await, ["alpha", "Mid 100%_", "zeta"]);
    assert_eq!(of("sort=author").await, ["zeta", "Mid 100%_", "alpha"]);
    // While still typing, and case doesn't matter.
    assert_eq!(of("q=alph").await, ["alpha"]);
    assert_eq!(of("q=ADAMS").await, ["zeta"]);
    assert_eq!(
        of("q=subject&sort=title").await.len(),
        3,
        "words in the description"
    );
    // The pattern characters are only themselves.
    assert_eq!(of("q=%25").await, ["Mid 100%_"]);
    assert_eq!(of("q=0%25_").await, ["Mid 100%_"]);
    assert_eq!(of("q=nothing").await, [""; 0]);

    let page = body_of(get("/api/books?limit=2").cookie(&owner).send(&server).await).await;
    assert_eq!(page["total"], 3);
    assert_eq!(of("limit=2&offset=2").await, ["zeta"]);
    for bad in ["limit=0", "limit=101", "offset=-1", "sort=nope", "q=%00"] {
        let status = status_of(&server, &owner, &format!("/api/books?{bad}")).await;
        assert!(matches!(status, 400 | 422), "{bad}: {status}");
    }

    for (title, percent) in [("zeta", 30.0), ("alpha", 100.0), ("Mid 100%_", 0.0)] {
        let response = put(&format!("/api/books/{}/progress", ids[title]))
            .signed(&owner)
            .json(json!({ "locator": "p1", "percent": percent }))
            .send(&server)
            .await;
        assert_eq!(response.status(), StatusCode::OK);
    }
    assert_eq!(of("sort=recent").await, ["Mid 100%_", "alpha", "zeta"]);
    assert_eq!(of("sort=progress").await, ["alpha", "zeta", "Mid 100%_"]);
    assert_eq!(of("reading=true").await, ["zeta"]);
}

// Limits set by admins ---------------------------------------------------------------------------

#[sqlx::test]
async fn admins_set_members_limits_and_the_owner_sets_the_rest(db: PgPool) {
    let (server, folder) = library(db.clone(), &[]);
    let owner = owner(&server).await;
    let admin = join(&server, &owner, "ada").await;
    let member = join(&server, &owner, "mel").await;
    sqlx::query("UPDATE users SET role = 'admin' WHERE name = 'ada'")
        .execute(&db)
        .await
        .unwrap();
    let data = pdf("lim");
    added(&server, &member, &data, "a.pdf").await;

    let members = async |cookie: &str| {
        let response = get("/api/admin/members").cookie(cookie).send(&server).await;
        body_of(response).await
    };
    let find = |all: &Value, name: &str| {
        let found = all.as_array().unwrap().iter().find(|m| m["name"] == name);
        found.unwrap().clone()
    };
    let seen = members(&admin).await;
    let mel = find(&seen, "mel");
    assert_eq!(mel["used_bytes"], data.len());
    assert_eq!(mel["upload_limit_bytes"], Value::Null);
    assert_eq!(mel["limit_bytes"], 2_147_483_648u64);
    assert_eq!(mel["can_set_limit"], true);
    assert_eq!(find(&seen, "ada")["can_set_limit"], false, "not their own");
    let owners_name = me(&server, &owner).await["name"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(find(&seen, &owners_name)["can_set_limit"], false);

    let set = async |cookie: &str, of: &Value, limit: Value| {
        put(&format!("/api/admin/members/{}/upload-limit", id_of(of)))
            .signed(cookie)
            .json(json!({ "limit_bytes": limit }))
            .send(&server)
            .await
            .status()
    };
    // Lowering blocks what is new and deletes nothing.
    assert_eq!(set(&admin, &mel, json!(10)).await, StatusCode::NO_CONTENT);
    let refused = upload(&server, &member, &pdf("more"), "b.pdf").await;
    assert_eq!(refused.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(used(&server, &member).await, data.len() as i64);
    nothing_left_over(&db, folder.path(), "lowered").await;
    assert_eq!(set(&admin, &mel, Value::Null).await, StatusCode::NO_CONTENT);
    added(&server, &member, &pdf("more"), "b.pdf").await;

    let ada = find(&seen, "ada");
    let boss = find(&seen, &owners_name);
    assert_eq!(set(&admin, &ada, json!(1)).await, StatusCode::FORBIDDEN);
    assert_eq!(set(&admin, &boss, json!(1)).await, StatusCode::FORBIDDEN);
    assert_eq!(set(&member, &ada, json!(1)).await, StatusCode::FORBIDDEN);
    assert_eq!(set(&owner, &ada, json!(1)).await, StatusCode::NO_CONTENT);
    assert_eq!(set(&owner, &boss, json!(1)).await, StatusCode::NO_CONTENT);
    assert_eq!(
        set(&owner, &mel, json!(-1)).await,
        StatusCode::UNPROCESSABLE_ENTITY
    );

    let storage = body_of(get("/api/admin/storage").cookie(&admin).send(&server).await).await;
    assert_eq!(storage["can_change_default"], false);
    assert!(storage["books_bytes"].as_u64().unwrap() > 0);
    assert!(storage["disk_total_bytes"].as_u64() >= storage["disk_free_bytes"].as_u64());
    let change = async |cookie: &str| {
        put("/api/admin/storage")
            .signed(cookie)
            .json(json!({ "default_limit_bytes": 5 }))
            .send(&server)
            .await
            .status()
    };
    assert_eq!(change(&admin).await, StatusCode::FORBIDDEN);
    assert_eq!(change(&owner).await, StatusCode::NO_CONTENT);
    let mine = body_of(get("/api/storage").cookie(&member).send(&server).await).await;
    assert_eq!(mine["limit_bytes"], 5);
}

#[sqlx::test]
async fn books_are_sorted_out_by_type(db: PgPool) {
    let (server, _folder) = library(db.clone(), &[]);
    let owner = owner(&server).await;
    let member = join(&server, &owner, "mel").await;
    let mut ids = Vec::new();
    for title in ["one", "two", "three"] {
        let book = added(&server, &member, &pdf(title), &format!("{title}.pdf")).await;
        assert_eq!(book["document_type"], Value::Null, "nobody has said");
        ids.push(id_of(&book).to_owned());
    }
    let set = async |cookie: &str, id: &str, body: Value| {
        put(&format!("/api/books/{id}/type"))
            .signed(cookie)
            .json(body)
            .send(&server)
            .await
            .status()
    };
    let paper = json!({ "document_type": "paper" });
    assert_eq!(set(&member, &ids[0], paper.clone()).await, 204);
    assert_eq!(set(&member, &ids[1], paper.clone()).await, 204);
    assert_eq!(set(&owner, &ids[2], paper.clone()).await, 404, "not theirs");
    let wrong = set(&member, &ids[2], json!({ "document_type": "poster" })).await;
    assert!(wrong.is_client_error(), "{wrong}");

    let page = async |query: &str| {
        let response = get(&format!("/api/books?{query}"))
            .cookie(&member)
            .send(&server)
            .await;
        assert_eq!(response.status(), StatusCode::OK, "{query}");
        let page = body_of(response).await;
        let shown = page["items"].as_array().unwrap().len();
        (shown, page["total"].as_i64().unwrap())
    };
    assert_eq!(page("document_type=paper").await, (2, 2));
    assert_eq!(page("document_type=paper&offset=5").await, (0, 2));
    assert_eq!(page("document_type=thesis").await, (0, 0));
    assert_eq!(page("untyped=true").await, (1, 1));
    assert_eq!(page("").await, (3, 3));

    let response = get("/api/books/types").cookie(&member).send(&server).await;
    let counts = body_of(response).await;
    let count = |kind: Value| {
        let row = |row: &&Value| row["document_type"] == kind;
        counts.as_array().unwrap().iter().find(row).unwrap()["count"].clone()
    };
    assert_eq!(
        (count(json!("paper")), count(Value::Null)),
        (2.into(), 1.into())
    );

    // Saving every detail says the type too, so leaving it out clears it.
    let kept = json!({ "title": "One", "document_type": "thesis" });
    let saved = body_of(edit(&server, &member, &ids[0], kept).await).await;
    assert_eq!(saved["book"]["document_type"], "thesis");
    let saved = body_of(edit(&server, &member, &ids[0], json!({ "title": "One" })).await).await;
    assert_eq!(saved["book"]["document_type"], Value::Null);
    // Saying only the type changes nothing else.
    assert_eq!(
        set(&member, &ids[0], json!({ "document_type": null })).await,
        204
    );
    assert_eq!(set(&member, &ids[0], paper.clone()).await, 204);
    assert_eq!(
        titles(&server, &member, "document_type=paper&sort=title").await,
        ["One", "Real Analysis"]
    );

    // In the catalog that is for admins, and is noted once for a real change.
    let shared = catalog_copy(&db, &ids[1], "published").await;
    assert_eq!(set(&member, &shared, paper.clone()).await, 403);
    assert_eq!(set(&owner, &shared, paper.clone()).await, 204);
    assert_eq!(set(&owner, &shared, paper).await, 204);
    let noted: Vec<String> = sqlx::query_scalar("SELECT event FROM history")
        .fetch_all(&db)
        .await
        .unwrap();
    assert_eq!(noted, ["details_edited"]);
}
