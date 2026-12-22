//! Where you are in a book, what you marked in it, and how long you read. All of it is private to
//! the person who made it, and outlives the book.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use axum_extra::extract::Query;
use serde::{Deserialize, Deserializer, Serialize};
use time::{Date, Duration, OffsetDateTime};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::{
    app::App,
    error::{ApiError, ErrorBody},
    library::{self, Book, FINISHED_PERCENT},
    session::CurrentUser,
};

const MAX_LOCATOR: usize = 2000;

fn valid_place(locator: &str, percent: f64) -> Result<(), ApiError> {
    if locator.is_empty()
        || locator.chars().count() > MAX_LOCATOR
        || !(0.0..=100.0).contains(&percent)
    {
        return Err(ApiError::invalid("invalid_request"));
    }
    Ok(())
}

// Progress ---------------------------------------------------------------------------------------

#[derive(Serialize, ToSchema)]
pub struct Progress {
    /// An EPUB CFI or a PDF position; the server doesn't read it.
    locator: Option<String>,
    percent: f64,
    /// Goes up with every save. Send it back as `base_revision`. Absent before the first save.
    revision: Option<i64>,
    #[serde(with = "time::serde::rfc3339::option")]
    updated_at: Option<OffsetDateTime>,
}

async fn progress_of(app: &App, user: Uuid, book: Uuid) -> Result<Progress, sqlx::Error> {
    let row = sqlx::query!(
        "SELECT locator, percent, revision, updated_at FROM reading_progress
         WHERE user_id = $1 AND book_id = $2",
        user,
        book,
    )
    .fetch_optional(&app.db)
    .await?;
    Ok(match row {
        Some(row) => Progress {
            locator: Some(row.locator),
            percent: row.percent,
            revision: Some(row.revision),
            updated_at: Some(row.updated_at),
        },
        None => Progress {
            locator: None,
            percent: 0.0,
            revision: None,
            updated_at: None,
        },
    })
}

#[utoipa::path(
    get,
    path = "/api/books/{id}/progress",
    tag = "reading",
    params(("id" = Uuid, Path)),
    responses((status = OK, body = Progress), (status = NOT_FOUND, body = ErrorBody)),
)]
pub async fn get_progress(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<Progress>, ApiError> {
    library::must_read(&app.db, &user, id).await?;
    Ok(Json(progress_of(&app, user.id, id).await?))
}

#[derive(Deserialize, ToSchema)]
pub struct NewProgress {
    locator: String,
    percent: f64,
    /// The revision this device last saw; absent if it has never saved this book.
    base_revision: Option<i64>,
}

/// Saves only if nobody has saved since `base_revision`, so an old tab or a phone that was offline
/// can't overwrite a further position. A 409 carries what is there now, as `current`.
#[utoipa::path(
    put,
    path = "/api/books/{id}/progress",
    tag = "reading",
    params(("id" = Uuid, Path)),
    request_body = NewProgress,
    responses((status = OK, body = Progress), (status = CONFLICT, body = ErrorBody)),
)]
pub async fn put_progress(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(new): Json<NewProgress>,
) -> Result<Json<Progress>, ApiError> {
    valid_place(&new.locator, new.percent)?;
    library::must_read(&app.db, &user, id).await?;
    // One statement, so two saves at once can't both pass the check.
    let saved = sqlx::query!(
        "INSERT INTO reading_progress (user_id, book_id, locator, percent) VALUES ($1, $2, $3, $4)
         ON CONFLICT (user_id, book_id) DO UPDATE
             SET locator = excluded.locator, percent = excluded.percent,
                 revision = reading_progress.revision + 1, updated_at = now()
             WHERE reading_progress.revision = $5
         RETURNING locator, percent, revision, updated_at",
        user.id,
        id,
        new.locator,
        new.percent,
        new.base_revision,
    )
    .fetch_optional(&app.db)
    .await?;
    let Some(row) = saved else {
        let current = progress_of(&app, user.id, id).await?;
        let current = serde_json::to_value(current).map_err(|_| ApiError::internal())?;
        return Err(
            ApiError::new(StatusCode::CONFLICT, "progress_conflict").with("current", current)
        );
    };
    // Later saves don't add it: a tab left open would bring back a book since taken out of the
    // library. Opening it again does, as a new sitting.
    if row.revision == 1 {
        library::keep_while_reading(&app.db, user.id, id).await?;
    }
    Ok(Json(Progress {
        locator: Some(row.locator),
        percent: row.percent,
        revision: Some(row.revision),
        updated_at: Some(row.updated_at),
    }))
}

// Bookmarks, highlights and notes ----------------------------------------------------------------

const MAX_PER_BOOK: i64 = 5000;
const MAX_LABEL: usize = 300;
const MAX_QUOTE: usize = 2000;
const MAX_NOTE: usize = 10_000;

#[derive(Serialize, Deserialize, ToSchema, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Bookmark,
    Highlight,
    Note,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Bookmark => "bookmark",
            Kind::Highlight => "highlight",
            Kind::Note => "note",
        }
    }

    fn from_stored(text: &str) -> Self {
        match text {
            "highlight" => Kind::Highlight,
            "note" => Kind::Note,
            _ => Kind::Bookmark,
        }
    }
}

/// A fixed set: the page turns these into colours, so free text never reaches SVG or CSS.
#[derive(Serialize, Deserialize, ToSchema, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Color {
    Yellow,
    Green,
    Blue,
    Pink,
}

impl Color {
    fn name(self) -> &'static str {
        match self {
            Color::Yellow => "yellow",
            Color::Green => "green",
            Color::Blue => "blue",
            Color::Pink => "pink",
        }
    }

    fn from_stored(text: &str) -> Option<Self> {
        [Color::Yellow, Color::Green, Color::Blue, Color::Pink]
            .into_iter()
            .find(|color| color.name() == text)
    }
}

#[derive(Serialize, ToSchema)]
pub struct Annotation {
    id: Uuid,
    kind: Kind,
    locator: String,
    percent: f64,
    /// Where it is, in words.
    label: String,
    quote: Option<String>,
    note: Option<String>,
    color: Option<Color>,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    updated_at: OffsetDateTime,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewAnnotation {
    kind: Kind,
    locator: String,
    /// Stored so the list can be sorted without opening the book.
    percent: f64,
    #[serde(default)]
    label: String,
    quote: Option<String>,
    note: Option<String>,
    color: Option<Color>,
}

fn too_long(text: Option<&str>, max: usize) -> bool {
    text.is_some_and(|text| text.chars().count() > max)
}

#[utoipa::path(
    get,
    path = "/api/books/{id}/annotations",
    tag = "reading",
    params(("id" = Uuid, Path)),
    responses((status = OK, body = Vec<Annotation>), (status = NOT_FOUND, body = ErrorBody)),
)]
pub async fn list_annotations(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<Annotation>>, ApiError> {
    library::must_read(&app.db, &user, id).await?;
    let rows = sqlx::query!(
        "SELECT id, kind, locator, percent, label, quote, note, color, created_at, updated_at
         FROM annotations WHERE user_id = $1 AND book_id = $2 ORDER BY percent, created_at",
        user.id,
        id,
    )
    .fetch_all(&app.db)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|row| Annotation {
                id: row.id,
                kind: Kind::from_stored(&row.kind),
                locator: row.locator,
                percent: row.percent,
                label: row.label.unwrap_or_default(),
                quote: row.quote,
                note: row.note,
                color: row.color.as_deref().and_then(Color::from_stored),
                created_at: row.created_at,
                updated_at: row.updated_at,
            })
            .collect(),
    ))
}

#[utoipa::path(
    post,
    path = "/api/books/{id}/annotations",
    tag = "reading",
    params(("id" = Uuid, Path)),
    request_body = NewAnnotation,
    responses((status = CREATED, body = Annotation), (status = CONFLICT, body = ErrorBody)),
)]
pub async fn create_annotation(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    Json(new): Json<NewAnnotation>,
) -> Result<(StatusCode, Json<Annotation>), ApiError> {
    valid_place(&new.locator, new.percent)?;
    if too_long(Some(&new.label), MAX_LABEL)
        || too_long(new.quote.as_deref(), MAX_QUOTE)
        || too_long(new.note.as_deref(), MAX_NOTE)
    {
        return Err(ApiError::invalid("invalid_request"));
    }
    library::must_read(&app.db, &user, id).await?;
    let row = sqlx::query!(
        "INSERT INTO annotations
             (user_id, book_id, kind, locator, percent, label, quote, note, color)
         SELECT $1, $2, $3, $4, $5, $6, $7, $8, $9
         WHERE (SELECT count(*) FROM annotations WHERE user_id = $1 AND book_id = $2) < $10
         RETURNING id, created_at, updated_at",
        user.id,
        id,
        new.kind.name(),
        new.locator,
        new.percent,
        new.label,
        new.quote,
        new.note,
        new.color.map(Color::name),
        MAX_PER_BOOK,
    )
    .fetch_optional(&app.db)
    .await?
    .ok_or_else(|| {
        ApiError::new(StatusCode::CONFLICT, "too_many_annotations").with("max", MAX_PER_BOOK)
    })?;
    Ok((
        StatusCode::CREATED,
        Json(Annotation {
            id: row.id,
            kind: new.kind,
            locator: new.locator,
            percent: new.percent,
            label: new.label,
            quote: new.quote,
            note: new.note,
            color: new.color,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }),
    ))
}

/// Tells a field that was sent as `null` from one that wasn't sent.
fn sent<'de, T: Deserialize<'de>, D: Deserializer<'de>>(from: D) -> Result<Option<T>, D::Error> {
    T::deserialize(from).map(Some)
}

/// Only what is named changes; `null` clears it.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AnnotationChange {
    #[serde(default, deserialize_with = "sent")]
    #[schema(value_type = Option<String>)]
    note: Option<Option<String>>,
    #[serde(default, deserialize_with = "sent")]
    #[schema(value_type = Option<Color>)]
    color: Option<Option<Color>>,
}

#[utoipa::path(
    patch,
    path = "/api/books/{id}/annotations/{annotation_id}",
    tag = "reading",
    params(("id" = Uuid, Path), ("annotation_id" = Uuid, Path)),
    request_body = AnnotationChange,
    responses((status = NO_CONTENT), (status = NOT_FOUND, body = ErrorBody)),
)]
pub async fn change_annotation(
    State(app): State<App>,
    user: CurrentUser,
    Path((id, annotation_id)): Path<(Uuid, Uuid)>,
    Json(change): Json<AnnotationChange>,
) -> Result<StatusCode, ApiError> {
    if too_long(change.note.as_ref().and_then(Option::as_deref), MAX_NOTE) {
        return Err(ApiError::invalid("invalid_request"));
    }
    library::must_read(&app.db, &user, id).await?;
    let done = sqlx::query!(
        "UPDATE annotations SET
             note = CASE WHEN $4 THEN $5 ELSE note END,
             color = CASE WHEN $6 THEN $7 ELSE color END,
             updated_at = now()
         WHERE id = $1 AND user_id = $2 AND book_id = $3",
        annotation_id,
        user.id,
        id,
        change.note.is_some(),
        change.note.flatten(),
        change.color.is_some(),
        change.color.flatten().map(Color::name),
    )
    .execute(&app.db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(ApiError::not_found());
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Removes one of your own marks, whether or not its book is still there.
#[utoipa::path(
    delete,
    path = "/api/notes/{id}",
    tag = "reading",
    params(("id" = Uuid, Path)),
    responses((status = NO_CONTENT), (status = NOT_FOUND, body = ErrorBody)),
)]
pub async fn delete_note(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let done = sqlx::query!(
        "DELETE FROM annotations WHERE id = $1 AND user_id = $2",
        id,
        user.id,
    )
    .execute(&app.db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(ApiError::not_found());
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize, ToSchema)]
pub struct KeptNote {
    id: Uuid,
    book_title: String,
    book_author: Option<String>,
    kind: Kind,
    percent: f64,
    label: String,
    quote: Option<String>,
    note: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
}

/// Your marks on books you can no longer open, grouped by book.
#[utoipa::path(get, path = "/api/notes", tag = "reading", responses((status = OK, body = Vec<KeptNote>)))]
pub async fn kept_notes(
    State(app): State<App>,
    user: CurrentUser,
) -> Result<Json<Vec<KeptNote>>, ApiError> {
    let rows = sqlx::query!(
        r#"SELECT a.id, a.kind, a.percent, a.label, a.quote, a.note, a.created_at,
                  coalesce(b.title, a.book_title, '') AS "book_title!",
                  coalesce(b.author, a.book_author) AS book_author
           FROM annotations a LEFT JOIN books b ON b.id = a.book_id
           WHERE a.user_id = $1 AND (b.id IS NULL OR NOT can_read(b, $1, $2))
           ORDER BY 8, a.book_id, a.percent, a.created_at"#,
        user.id,
        library::is_admin(&user),
    )
    .fetch_all(&app.db)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|row| KeptNote {
                id: row.id,
                book_title: row.book_title,
                book_author: row.book_author,
                kind: Kind::from_stored(&row.kind),
                percent: row.percent,
                label: row.label.unwrap_or_default(),
                quote: row.quote,
                note: row.note,
                created_at: row.created_at,
            })
            .collect(),
    ))
}

// Reading time -----------------------------------------------------------------------------------

const MAX_SESSION_SECONDS: i32 = 24 * 3600;
/// How far the device's clock may run ahead of ours.
const CLOCK_SLACK_SECONDS: i32 = 60;

#[derive(Serialize, ToSchema)]
pub struct Sitting {
    id: i64,
    seconds: i32,
}

#[utoipa::path(
    post,
    path = "/api/books/{id}/sessions",
    tag = "reading",
    params(("id" = Uuid, Path)),
    responses((status = CREATED, body = Sitting), (status = NOT_FOUND, body = ErrorBody)),
)]
pub async fn start_session(
    State(app): State<App>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<(StatusCode, Json<Sitting>), ApiError> {
    library::must_read(&app.db, &user, id).await?;
    let session = sqlx::query_scalar!(
        "INSERT INTO reading_sessions (user_id, book_id) VALUES ($1, $2) RETURNING id",
        user.id,
        id,
    )
    .fetch_one(&app.db)
    .await?;
    library::keep_while_reading(&app.db, user.id, id).await?;
    Ok((
        StatusCode::CREATED,
        Json(Sitting {
            id: session,
            seconds: 0,
        }),
    ))
}

#[derive(Deserialize, ToSchema)]
pub struct SessionTotal {
    /// The total for this session so far, not an increment, so a retried save can't count twice.
    seconds: i32,
}

#[utoipa::path(
    put,
    path = "/api/books/{id}/sessions/{session_id}",
    tag = "reading",
    params(("id" = Uuid, Path), ("session_id" = i64, Path)),
    request_body = SessionTotal,
    responses((status = OK, body = Sitting), (status = NOT_FOUND, body = ErrorBody)),
)]
pub async fn save_session(
    State(app): State<App>,
    user: CurrentUser,
    Path((id, session_id)): Path<(Uuid, i64)>,
    Json(total): Json<SessionTotal>,
) -> Result<Json<Sitting>, ApiError> {
    if !(0..=MAX_SESSION_SECONDS).contains(&total.seconds) {
        return Err(ApiError::invalid("invalid_request"));
    }
    library::must_read(&app.db, &user, id).await?;
    // Never goes down, and never exceeds the time that has really passed.
    let seconds = sqlx::query_scalar!(
        "UPDATE reading_sessions SET seconds = greatest(seconds,
             least($4, floor(extract(epoch FROM now() - started_at))::integer + $5))
         WHERE id = $1 AND user_id = $2 AND book_id = $3 RETURNING seconds",
        session_id,
        user.id,
        id,
        total.seconds,
        CLOCK_SLACK_SECONDS,
    )
    .fetch_optional(&app.db)
    .await?
    .ok_or_else(ApiError::not_found)?;
    Ok(Json(Sitting {
        id: session_id,
        seconds,
    }))
}

// Stats ------------------------------------------------------------------------------------------

/// A day counts towards a streak once this much was read.
const STREAK_MIN_SECONDS: i64 = 60;
const YEAR_DAYS: i64 = 53 * 7;
const CONTINUE_READING: i64 = 12;

#[derive(Serialize, ToSchema)]
pub struct Day {
    /// As `2026-03-31`.
    day: String,
    seconds: i64,
}

fn day(date: Date, seconds: i64) -> Day {
    Day {
        day: format!(
            "{:04}-{:02}-{:02}",
            date.year(),
            u8::from(date.month()),
            date.day()
        ),
        seconds,
    }
}

#[derive(Serialize, ToSchema)]
pub struct Stats {
    continue_reading: Vec<Book>,
    finished: i64,
    total_seconds: i64,
    week_seconds: i64,
    month_seconds: i64,
    current_streak: u32,
    longest_streak: u32,
    /// The last 30 local days, oldest first, empty ones included.
    days: Vec<Day>,
    /// Days with reading in the last 53 weeks, oldest first.
    year: Vec<Day>,
}

/// (current, longest) runs of consecutive days, from days in order. The current run may end
/// yesterday: a streak isn't broken until a whole day has passed without reading.
fn streaks(active: &[Date], today: Date) -> (u32, u32) {
    let (mut longest, mut run) = (0, 0);
    let mut previous: Option<Date> = None;
    let mut last_run = 0;
    for &date in active {
        run = if previous.and_then(Date::next_day) == Some(date) {
            run + 1
        } else {
            1
        };
        longest = longest.max(run);
        previous = Some(date);
        last_run = run;
    }
    let still_going =
        previous == Some(today) || previous.is_some_and(|d| d.next_day() == Some(today));
    (if still_going { last_run } else { 0 }, longest)
}

/// Names that browsers still send for zones since renamed. The database's list has only the new ones.
pub const RENAMED_ZONES: &[(&str, &str)] = &[
    ("Africa/Asmera", "Africa/Asmara"),
    ("America/Buenos_Aires", "America/Argentina/Buenos_Aires"),
    ("America/Catamarca", "America/Argentina/Catamarca"),
    ("America/Cordoba", "America/Argentina/Cordoba"),
    ("America/Godthab", "America/Nuuk"),
    ("America/Indianapolis", "America/Indiana/Indianapolis"),
    ("America/Jujuy", "America/Argentina/Jujuy"),
    ("America/Louisville", "America/Kentucky/Louisville"),
    ("America/Mendoza", "America/Argentina/Mendoza"),
    ("Asia/Calcutta", "Asia/Kolkata"),
    ("Asia/Katmandu", "Asia/Kathmandu"),
    ("Asia/Rangoon", "Asia/Yangon"),
    ("Asia/Saigon", "Asia/Ho_Chi_Minh"),
    ("Atlantic/Faeroe", "Atlantic/Faroe"),
    ("Europe/Kiev", "Europe/Kyiv"),
    ("Pacific/Enderbury", "Pacific/Kanton"),
    ("Pacific/Ponape", "Pacific/Pohnpei"),
    ("Pacific/Truk", "Pacific/Chuuk"),
];

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct StatsQuery {
    /// An IANA time zone, such as `Europe/Paris`. UTC if left out.
    tz: Option<String>,
}

#[utoipa::path(
    get,
    path = "/api/stats",
    tag = "reading",
    params(StatsQuery),
    responses((status = OK, body = Stats), (status = UNPROCESSABLE_ENTITY, body = ErrorBody)),
)]
pub async fn stats(
    State(app): State<App>,
    user: CurrentUser,
    Query(query): Query<StatsQuery>,
) -> Result<Json<Stats>, ApiError> {
    let tz = query.tz.as_deref().unwrap_or("UTC");
    let tz = RENAMED_ZONES
        .iter()
        .find(|(old, _)| *old == tz)
        .map_or(tz, |(_, new)| new);
    // Postgres does the date arithmetic, so Postgres says which zone names are valid.
    let known = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM pg_timezone_names WHERE name = $1) AS "known!""#,
        tz,
    )
    .fetch_one(&app.db)
    .await?;
    if !known {
        return Err(ApiError::invalid("unknown_timezone"));
    }
    let today = sqlx::query_scalar!(r#"SELECT (now() AT TIME ZONE $1)::date AS "today!""#, tz)
        .fetch_one(&app.db)
        .await?;
    // No join with books: time spent on a book that is gone still counts.
    let per_day = sqlx::query!(
        r#"SELECT (started_at AT TIME ZONE $1)::date AS "day!", sum(seconds)::bigint AS "seconds!"
           FROM reading_sessions WHERE user_id = $2 GROUP BY 1 ORDER BY 1"#,
        tz,
        user.id,
    )
    .fetch_all(&app.db)
    .await?;
    let reading = sqlx::query_scalar!(
        r#"SELECT p.book_id AS "id!"
           FROM reading_progress p
           JOIN library_items l ON l.book_id = p.book_id AND l.user_id = p.user_id
           WHERE p.user_id = $1 AND p.percent > 0 AND p.percent < $2
           ORDER BY p.updated_at DESC LIMIT $3"#,
        user.id,
        FINISHED_PERCENT,
        CONTINUE_READING,
    )
    .fetch_all(&app.db)
    .await?;
    let finished = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM reading_progress WHERE user_id = $1 AND percent >= $2"#,
        user.id,
        FINISHED_PERCENT,
    )
    .fetch_one(&app.db)
    .await?;

    let since = |days: i64| {
        let first = today - Duration::days(days - 1);
        per_day
            .iter()
            .filter(|row| row.day >= first)
            .map(|row| row.seconds)
            .sum()
    };
    let active: Vec<Date> = per_day
        .iter()
        .filter(|row| row.seconds >= STREAK_MIN_SECONDS)
        .map(|row| row.day)
        .collect();
    let (current_streak, longest_streak) = streaks(&active, today);
    let days = (0..30)
        .rev()
        .map(|back| {
            let date = today - Duration::days(back);
            let seconds = per_day.iter().find(|row| row.day == date);
            day(date, seconds.map_or(0, |row| row.seconds))
        })
        .collect();
    let year_start = today - Duration::days(YEAR_DAYS);
    let year = per_day
        .iter()
        .filter(|row| row.day > year_start && row.seconds > 0)
        .map(|row| day(row.day, row.seconds))
        .collect();

    Ok(Json(Stats {
        continue_reading: library::books(&app.db, &user, &reading).await?,
        finished,
        total_seconds: per_day.iter().map(|row| row.seconds).sum(),
        week_seconds: since(7),
        month_seconds: since(30),
        current_streak,
        longest_streak,
        days,
        year,
    }))
}

#[cfg(test)]
mod tests {
    use super::streaks;
    use time::{Date, Month};

    #[test]
    fn streaks_of_days() {
        let march = |d| Date::from_calendar_date(2026, Month::March, d).unwrap();
        let days = [march(1), march(2), march(3), march(7), march(8)];
        assert_eq!(streaks(&days, march(8)), (2, 3));
        assert_eq!(streaks(&days, march(9)), (2, 3), "today isn't over");
        assert_eq!(streaks(&days, march(10)), (0, 3));
        assert_eq!(streaks(&[], march(10)), (0, 0));
    }
}
