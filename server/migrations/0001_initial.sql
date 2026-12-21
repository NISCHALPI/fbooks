-- The whole database starts from this one file. Nothing is deployed yet, so it is edited in place
-- until the first release. sqlx notices the change: recreate the database after editing it.
--
-- The rules it enforces are listed in PLAN.md (phase 2) and tested in tests/database.rs. Constraints
-- are named so that a refusal says which rule it was.
--
-- One idea is used several times: `scope_id` is the owner of a book or tag, or the all-zero id for
-- the shared catalog. A foreign key that includes it can then say "only your own, or the catalog".

-- People ---------------------------------------------------------------------------------------

CREATE TABLE users (
    id                  uuid        PRIMARY KEY DEFAULT gen_random_uuid()
        CONSTRAINT users_id_is_not_the_catalog CHECK (id <> '00000000-0000-0000-0000-000000000000'),
    name                text        NOT NULL CONSTRAINT users_name_not_blank CHECK (btrim(name) <> ''),
    -- Only an address the sign-in provider vouched for is stored, lowercased.
    email               text        CONSTRAINT users_email_unique UNIQUE
        CONSTRAINT users_email_lowercase CHECK (email = lower(email)),
    avatar_url          text,
    -- "owner" is never stored: it comes from FBOOKS_OWNER_EMAILS.
    role                text        NOT NULL DEFAULT 'member'
        CONSTRAINT users_role CHECK (role IN ('member', 'admin')),
    invited_by          uuid        REFERENCES users (id) ON DELETE SET NULL,
    -- NULL means the default limit in app_settings.
    upload_limit_bytes  bigint      CONSTRAINT users_upload_limit CHECK (upload_limit_bytes >= 0),
    suspended_at        timestamptz,
    -- A soft delete: locked out except for downloading, then gone at purge_after. Kept apart from
    -- suspension so that undoing a deletion leaves a suspension in place.
    deleted_at          timestamptz,
    deleted_by          uuid        REFERENCES users (id) ON DELETE SET NULL,
    deletion_reason     text        CONSTRAINT users_deletion_reason_not_blank
        CHECK (btrim(deletion_reason) <> ''),
    purge_after         timestamptz,
    terms_version       integer,
    terms_accepted_at   timestamptz,
    created_at          timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT users_soft_delete_is_complete CHECK (
        (deleted_at IS NULL) = (purge_after IS NULL)
        AND (deleted_at IS NULL) = (deletion_reason IS NULL)
        AND (deleted_at IS NOT NULL OR deleted_by IS NULL)
    ),
    CONSTRAINT users_terms_are_complete
        CHECK ((terms_version IS NULL) = (terms_accepted_at IS NULL))
);

-- The identities at sign-in providers that open an account.
CREATE TABLE sign_in_accounts (
    provider         text NOT NULL,
    provider_user_id text NOT NULL,
    user_id          uuid NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    PRIMARY KEY (provider, provider_user_id)
);
CREATE INDEX ON sign_in_accounts (user_id);

CREATE TABLE sessions (
    -- SHA-256 of the cookie value. The value itself is never stored.
    token_hash bytea       PRIMARY KEY,
    user_id    uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    created_at timestamptz NOT NULL DEFAULT now(),
    expires_at timestamptz NOT NULL
);
CREATE INDEX ON sessions (user_id);

CREATE TABLE invites (
    id            uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
    token_hash    bytea       NOT NULL CONSTRAINT invites_token_unique UNIQUE,
    -- Kept when its maker's account is deleted, with their name copied, so the record of who
    -- joined through it stays. Deleting the account revokes the link first.
    created_by    uuid        REFERENCES users (id) ON DELETE SET NULL,
    created_by_name text      NOT NULL,
    -- Recorded when made, since owner status is not stored on the user. Only an owner's invite lets
    -- a removed person back in.
    made_by_owner boolean     NOT NULL DEFAULT false,
    locked_email  text        CONSTRAINT invites_email_lowercase CHECK (locked_email = lower(locked_email)),
    max_uses      integer     NOT NULL DEFAULT 1 CONSTRAINT invites_max_uses CHECK (max_uses > 0),
    uses          integer     NOT NULL DEFAULT 0,
    expires_at    timestamptz NOT NULL,
    revoked_at    timestamptz,
    created_at    timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT invites_uses_within_max CHECK (uses BETWEEN 0 AND max_uses)
);

CREATE TABLE invite_redemptions (
    invite_id   uuid        NOT NULL REFERENCES invites (id) ON DELETE CASCADE,
    user_id     uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    redeemed_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (invite_id, user_id)
);

-- People who were removed, remembered only as hashes so that any invite doesn't let them back in.
-- One row per identity (email address, provider account); person_id ties one person's together.
CREATE TABLE blocked_people (
    identity_hash bytea       PRIMARY KEY
        CONSTRAINT blocked_people_hash CHECK (octet_length(identity_hash) = 32),
    person_id     uuid        NOT NULL,
    blocked_at    timestamptz NOT NULL DEFAULT now()
);

-- Books ----------------------------------------------------------------------------------------

-- One row per distinct file, shared by every book made from it. The path follows from the hash.
CREATE TABLE files (
    sha256         bytea       PRIMARY KEY CONSTRAINT files_hash CHECK (octet_length(sha256) = 32),
    format         text        NOT NULL CONSTRAINT files_format CHECK (format IN ('pdf', 'epub')),
    size_bytes     bigint      NOT NULL CONSTRAINT files_size CHECK (size_bytes > 0),
    has_text_layer boolean,
    has_cover      boolean     NOT NULL DEFAULT false,
    created_at     timestamptz NOT NULL DEFAULT now()
);

-- A book with an owner is personal. One without is a catalog copy, made when a personal book is
-- submitted. Rejecting, withdrawing and taking down delete the copy.
CREATE TABLE books (
    id             uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
    owner_id       uuid        REFERENCES users (id) ON DELETE CASCADE,
    scope_id       uuid        NOT NULL GENERATED ALWAYS AS
        (coalesce(owner_id, '00000000-0000-0000-0000-000000000000'::uuid)) STORED,
    file_sha256    bytea       NOT NULL CONSTRAINT books_file_exists
        REFERENCES files (sha256) ON DELETE RESTRICT,
    title          text        NOT NULL CONSTRAINT books_title_not_blank CHECK (btrim(title) <> ''),
    author         text,
    description    text,
    language       text,
    isbn           text,
    publisher      text,
    published_year integer     CONSTRAINT books_year CHECK (published_year BETWEEN 0 AND 2999),
    edition        text,
    -- Catalog books that are editions or better scans of one another share this.
    edition_group  uuid,
    -- An admin can make a catalog book read-only: members read it here but can't save the file.
    downloads_allowed boolean  NOT NULL DEFAULT true,
    catalog_status text        CONSTRAINT books_catalog_status
        CHECK (catalog_status IN ('pending', 'published', 'removed')),
    submitted_by   uuid        REFERENCES users (id) ON DELETE SET NULL,
    submitted_at   timestamptz,
    published_at   timestamptz,
    removed_at     timestamptz,
    created_at     timestamptz NOT NULL DEFAULT now(),
    updated_at     timestamptz NOT NULL DEFAULT now(),
    search         tsvector    GENERATED ALWAYS AS (to_tsvector('simple',
        title || ' ' || coalesce(author, '') || ' ' || coalesce(description, '') || ' '
        || coalesce(isbn, ''))) STORED,
    CONSTRAINT books_id_scope UNIQUE (id, scope_id),
    CONSTRAINT books_owned_or_in_catalog CHECK ((owner_id IS NULL) = (catalog_status IS NOT NULL)),
    CONSTRAINT books_personal_has_no_submission CHECK (
        owner_id IS NULL
        OR (submitted_by IS NULL AND submitted_at IS NULL AND edition_group IS NULL)
    ),
    CONSTRAINT books_personal_downloads_allowed CHECK (owner_id IS NULL OR downloads_allowed),
    CONSTRAINT books_catalog_was_submitted CHECK (owner_id IS NOT NULL OR submitted_at IS NOT NULL),
    CONSTRAINT books_catalog_has_author
        CHECK (owner_id IS NOT NULL OR btrim(coalesce(author, '')) <> ''),
    -- Deleting a member therefore fails until their pending submissions are withdrawn.
    CONSTRAINT books_pending_has_submitter
        CHECK (catalog_status IS DISTINCT FROM 'pending' OR submitted_by IS NOT NULL),
    CONSTRAINT books_published_at CHECK (
        coalesce(catalog_status IN ('published', 'removed'), false) = (published_at IS NOT NULL)
    ),
    CONSTRAINT books_removed_at CHECK (
        coalesce(catalog_status = 'removed', false) = (removed_at IS NOT NULL)
    )
);
CREATE UNIQUE INDEX books_one_personal_copy ON books (owner_id, file_sha256)
    WHERE owner_id IS NOT NULL;
CREATE UNIQUE INDEX books_one_catalog_copy ON books (file_sha256)
    WHERE catalog_status IN ('pending', 'published');
CREATE INDEX ON books (file_sha256);
CREATE INDEX ON books (submitted_by);
CREATE INDEX ON books (catalog_status, published_at);
CREATE INDEX books_search ON books USING gin (search);

-- Files whose catalog book was taken down: they can't be submitted again.
CREATE TABLE blocked_files (
    sha256     bytea       PRIMARY KEY
        CONSTRAINT blocked_files_hash CHECK (octet_length(sha256) = 32),
    title      text        NOT NULL,
    -- Shown to whoever still has a personal copy.
    reason     text,
    blocked_at timestamptz NOT NULL DEFAULT now()
);

-- What is in someone's library: their own personal books, and catalog books they added.
CREATE TABLE library_items (
    user_id    uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    book_id    uuid        NOT NULL,
    book_scope uuid        NOT NULL,
    added_at   timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, book_id),
    CONSTRAINT library_items_own_or_catalog CHECK
        (book_scope = user_id OR book_scope = '00000000-0000-0000-0000-000000000000'),
    CONSTRAINT library_items_book FOREIGN KEY (book_id, book_scope)
        REFERENCES books (id, scope_id) ON DELETE CASCADE
);
CREATE INDEX ON library_items (book_id);

-- Who may open a book. Every query that hands out a book or its file asks this.
--   A personal book: its owner, and nobody else, admins and owners included.
--   A catalog book: everyone once published; admins while it waits for review; and after a
--   removal, admins and whoever has it in their library.
CREATE FUNCTION can_read(book books, reader uuid, reader_is_admin boolean) RETURNS boolean
    LANGUAGE sql STABLE AS $$
    SELECT CASE
        WHEN book.owner_id IS NOT NULL THEN book.owner_id = reader
        WHEN book.catalog_status = 'published' THEN true
        WHEN book.catalog_status = 'pending' THEN reader_is_admin
        ELSE reader_is_admin OR EXISTS
            (SELECT 1 FROM library_items i WHERE i.book_id = book.id AND i.user_id = reader)
    END
$$;

-- Tags -----------------------------------------------------------------------------------------

-- A tag without an owner is a catalog tag, kept by admins. Depth and cycles are checked by the
-- server, under a lock.
CREATE TABLE tags (
    id         uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
    owner_id   uuid        REFERENCES users (id) ON DELETE CASCADE,
    scope_id   uuid        NOT NULL GENERATED ALWAYS AS
        (coalesce(owner_id, '00000000-0000-0000-0000-000000000000'::uuid)) STORED,
    parent_id  uuid,
    name       text        NOT NULL CONSTRAINT tags_name_not_blank CHECK (btrim(name) <> ''),
    sort_order integer     NOT NULL DEFAULT 0,
    created_at timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT tags_id_scope UNIQUE (id, scope_id),
    CONSTRAINT tags_not_its_own_parent CHECK (parent_id <> id),
    -- Checked at the end of the statement, so a whole tree can go at once.
    CONSTRAINT tags_parent_in_same_tree FOREIGN KEY (parent_id, scope_id)
        REFERENCES tags (id, scope_id)
);
CREATE UNIQUE INDEX tags_name_unique_among_siblings ON tags (owner_id, parent_id, lower(name))
    NULLS NOT DISTINCT;
CREATE INDEX ON tags (parent_id);

CREATE TABLE tag_aliases (
    tag_id uuid NOT NULL REFERENCES tags (id) ON DELETE CASCADE,
    alias  text NOT NULL CONSTRAINT tag_aliases_not_blank CHECK (btrim(alias) <> ''),
    PRIMARY KEY (tag_id, alias)
);

-- Catalog tags on catalog books. The two scope columns exist only to make that a foreign key.
CREATE TABLE book_tags (
    book_id    uuid NOT NULL,
    book_scope uuid NOT NULL DEFAULT '00000000-0000-0000-0000-000000000000'
        CONSTRAINT book_tags_catalog_book_only
        CHECK (book_scope = '00000000-0000-0000-0000-000000000000'),
    tag_id     uuid NOT NULL,
    tag_scope  uuid NOT NULL DEFAULT '00000000-0000-0000-0000-000000000000'
        CONSTRAINT book_tags_catalog_tag_only
        CHECK (tag_scope = '00000000-0000-0000-0000-000000000000'),
    PRIMARY KEY (book_id, tag_id),
    CONSTRAINT book_tags_book FOREIGN KEY (book_id, book_scope)
        REFERENCES books (id, scope_id) ON DELETE CASCADE,
    CONSTRAINT book_tags_tag FOREIGN KEY (tag_id, tag_scope)
        REFERENCES tags (id, scope_id) ON DELETE CASCADE
);
CREATE INDEX ON book_tags (tag_id);

-- A member's own tags on what is in their library.
CREATE TABLE library_item_tags (
    user_id uuid NOT NULL,
    book_id uuid NOT NULL,
    tag_id  uuid NOT NULL,
    PRIMARY KEY (user_id, book_id, tag_id),
    CONSTRAINT library_item_tags_item FOREIGN KEY (user_id, book_id)
        REFERENCES library_items (user_id, book_id) ON DELETE CASCADE,
    CONSTRAINT library_item_tags_own_tag FOREIGN KEY (tag_id, user_id)
        REFERENCES tags (id, scope_id) ON DELETE CASCADE
);
CREATE INDEX ON library_item_tags (tag_id);

-- Reading --------------------------------------------------------------------------------------
--
-- These outlive their book. While it exists they point at it; when it is deleted the trigger below
-- copies its title here and the link is cleared. They go only with the member.

CREATE TABLE reading_progress (
    id          uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id     uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    book_id     uuid        REFERENCES books (id) ON DELETE SET NULL,
    book_title  text,
    book_author text,
    -- EPUB CFI or PDF page number.
    locator     text        NOT NULL,
    percent     double precision NOT NULL
        CONSTRAINT reading_progress_percent CHECK (percent BETWEEN 0 AND 100),
    -- Goes up with every save. A save names the revision it started from, so an old tab can't
    -- overwrite newer progress.
    revision    bigint      NOT NULL DEFAULT 1,
    updated_at  timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT reading_progress_names_a_book CHECK (book_id IS NOT NULL OR book_title IS NOT NULL),
    CONSTRAINT reading_progress_one_per_book UNIQUE (user_id, book_id)
);
CREATE INDEX ON reading_progress (book_id);

CREATE TABLE annotations (
    id          uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id     uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    book_id     uuid        REFERENCES books (id) ON DELETE SET NULL,
    book_title  text,
    book_author text,
    kind        text        NOT NULL
        CONSTRAINT annotations_kind CHECK (kind IN ('bookmark', 'highlight', 'note')),
    locator     text        NOT NULL,
    percent     double precision NOT NULL
        CONSTRAINT annotations_percent CHECK (percent BETWEEN 0 AND 100),
    -- Where it is, in words: a chapter or page.
    label       text,
    quote       text,
    note        text,
    color       text,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT annotations_names_a_book CHECK (book_id IS NOT NULL OR book_title IS NOT NULL)
);
CREATE INDEX ON annotations (user_id, book_id);
CREATE INDEX ON annotations (book_id);

CREATE TABLE reading_sessions (
    id          bigint      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    user_id     uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    book_id     uuid        REFERENCES books (id) ON DELETE SET NULL,
    book_title  text,
    book_author text,
    started_at  timestamptz NOT NULL DEFAULT now(),
    seconds     integer     NOT NULL DEFAULT 0
        CONSTRAINT reading_sessions_seconds CHECK (seconds >= 0),
    CONSTRAINT reading_sessions_names_a_book CHECK (book_id IS NOT NULL OR book_title IS NOT NULL)
);
CREATE INDEX ON reading_sessions (user_id, started_at);
CREATE INDEX ON reading_sessions (book_id);

CREATE FUNCTION keep_titles_of_deleted_book() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    UPDATE reading_progress SET book_title = OLD.title, book_author = OLD.author
        WHERE book_id = OLD.id;
    UPDATE annotations SET book_title = OLD.title, book_author = OLD.author
        WHERE book_id = OLD.id;
    UPDATE reading_sessions SET book_title = OLD.title, book_author = OLD.author
        WHERE book_id = OLD.id;
    RETURN OLD;
END $$;
CREATE TRIGGER books_keep_titles BEFORE DELETE ON books
    FOR EACH ROW EXECUTE FUNCTION keep_titles_of_deleted_book();

-- Running the catalog ---------------------------------------------------------------------------

CREATE TABLE reports (
    id          uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
    book_id     uuid        NOT NULL,
    book_scope  uuid        NOT NULL DEFAULT '00000000-0000-0000-0000-000000000000'
        CONSTRAINT reports_catalog_book_only
        CHECK (book_scope = '00000000-0000-0000-0000-000000000000'),
    reporter_id uuid        REFERENCES users (id) ON DELETE SET NULL,
    reason      text        NOT NULL CONSTRAINT reports_reason_not_blank CHECK (btrim(reason) <> ''),
    status      text        NOT NULL DEFAULT 'open'
        CONSTRAINT reports_status CHECK (status IN ('open', 'resolved', 'dismissed')),
    created_at  timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT reports_book FOREIGN KEY (book_id, book_scope)
        REFERENCES books (id, scope_id) ON DELETE CASCADE
);
CREATE INDEX ON reports (book_id);
-- One open report per person and book, even when two arrive at once.
CREATE UNIQUE INDEX reports_one_open_per_reporter ON reports (book_id, reporter_id)
    WHERE status = 'open';

-- A submitter asking for their catalog book to be removed.
CREATE TABLE removal_requests (
    id            uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
    book_id       uuid        NOT NULL,
    book_scope    uuid        NOT NULL DEFAULT '00000000-0000-0000-0000-000000000000'
        CONSTRAINT removal_requests_catalog_book_only
        CHECK (book_scope = '00000000-0000-0000-0000-000000000000'),
    requester_id  uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    reason        text        NOT NULL
        CONSTRAINT removal_requests_reason_not_blank CHECK (btrim(reason) <> ''),
    status        text        NOT NULL DEFAULT 'open'
        CONSTRAINT removal_requests_status CHECK (status IN ('open', 'approved', 'refused')),
    decided_by    uuid        REFERENCES users (id) ON DELETE SET NULL,
    decided_at    timestamptz,
    decision_note text,
    created_at    timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT removal_requests_decided CHECK ((status = 'open') = (decided_at IS NULL)),
    CONSTRAINT removal_requests_book FOREIGN KEY (book_id, book_scope)
        REFERENCES books (id, scope_id) ON DELETE CASCADE
);
CREATE UNIQUE INDEX removal_requests_one_open ON removal_requests (book_id) WHERE status = 'open';

-- A new catalog tag proposed with a submission, settled when it is reviewed.
CREATE TABLE tag_suggestions (
    book_id      uuid NOT NULL PRIMARY KEY,
    book_scope   uuid NOT NULL DEFAULT '00000000-0000-0000-0000-000000000000'
        CONSTRAINT tag_suggestions_catalog_book_only
        CHECK (book_scope = '00000000-0000-0000-0000-000000000000'),
    name         text NOT NULL CONSTRAINT tag_suggestions_name_not_blank CHECK (btrim(name) <> ''),
    parent_id    uuid,
    parent_scope uuid NOT NULL DEFAULT '00000000-0000-0000-0000-000000000000'
        CONSTRAINT tag_suggestions_catalog_parent_only
        CHECK (parent_scope = '00000000-0000-0000-0000-000000000000'),
    CONSTRAINT tag_suggestions_book FOREIGN KEY (book_id, book_scope)
        REFERENCES books (id, scope_id) ON DELETE CASCADE,
    CONSTRAINT tag_suggestions_parent FOREIGN KEY (parent_id, parent_scope)
        REFERENCES tags (id, scope_id) ON DELETE SET NULL (parent_id)
);

-- Messages shown in the app (fbooks sends no email).
CREATE TABLE notices (
    id         uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id    uuid        NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    kind       text        NOT NULL CONSTRAINT notices_kind CHECK (kind IN (
        'submission_approved', 'submission_rejected', 'removal_approved', 'removal_refused',
        'catalog_book_removed', 'catalog_book_taken_down', 'personal_book_removed'
    )),
    book_id    uuid        REFERENCES books (id) ON DELETE SET NULL,
    book_title text        NOT NULL,
    reason     text,
    created_at timestamptz NOT NULL DEFAULT now(),
    read_at    timestamptz
);
CREATE INDEX ON notices (user_id, created_at);

-- Who did what to the catalog, and every account deletion. No foreign keys: the names and titles
-- are copies, so they stay after the account or book is gone. Rows are never changed.
CREATE TABLE history (
    id                  bigint      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    happened_at         timestamptz NOT NULL DEFAULT now(),
    event               text        NOT NULL CONSTRAINT history_event CHECK (event IN (
        'submitted', 'withdrawn', 'approved', 'rejected', 'removal_requested', 'removal_refused',
        'removal_approved', 'removed', 'restored', 'taken_down', 'details_edited',
        'downloads_turned_off', 'downloads_turned_on',
        'personal_book_removed', 'account_soft_deleted', 'account_deletion_undone',
        'account_hard_deleted', 'account_self_deleted', 'account_purged'
    )),
    actor_id            uuid        NOT NULL,
    actor_name          text        NOT NULL,
    -- Whose account or book it was done to.
    subject_id          uuid,
    subject_name        text,
    book_id             uuid,
    book_title          text,
    -- The content of the book, so a personal copy can show what became of its submission.
    file_sha256         bytea,
    reason              text,
    details             jsonb       NOT NULL DEFAULT '{}',
    -- The submitter ticked that they are allowed to share the book.
    confirmed_may_share boolean,
    CONSTRAINT history_submission_was_confirmed
        CHECK (event <> 'submitted' OR confirmed_may_share IS TRUE),
    CONSTRAINT history_book_events_name_the_book
        CHECK (starts_with(event, 'account_') OR book_title IS NOT NULL),
    CONSTRAINT history_account_events_name_the_person
        CHECK (NOT starts_with(event, 'account_') OR subject_name IS NOT NULL),
    CONSTRAINT history_reason_required CHECK (
        event NOT IN ('rejected', 'removal_requested', 'personal_book_removed',
                      'account_soft_deleted')
        OR btrim(coalesce(reason, '')) <> ''
    )
);
CREATE INDEX ON history (happened_at);
CREATE INDEX ON history (file_sha256, id) WHERE file_sha256 IS NOT NULL;

CREATE FUNCTION refuse_history_change() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'history is only ever added to'
        USING ERRCODE = 'restrict_violation', CONSTRAINT = 'history_is_append_only';
END $$;
CREATE TRIGGER history_is_append_only BEFORE UPDATE OR DELETE ON history
    FOR EACH ROW EXECUTE FUNCTION refuse_history_change();

-- Settings changed in the app -------------------------------------------------------------------

-- Exactly one row.
CREATE TABLE app_settings (
    only_row                   boolean PRIMARY KEY DEFAULT true
        CONSTRAINT app_settings_one_row CHECK (only_row),
    default_upload_limit_bytes bigint  NOT NULL
        CONSTRAINT app_settings_upload_limit CHECK (default_upload_limit_bytes >= 0)
);
INSERT INTO app_settings (default_upload_limit_bytes) VALUES (2147483648); -- 2 GiB
