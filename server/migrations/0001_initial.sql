-- The whole database starts from this one file. Nothing is deployed yet, so it is edited in place
-- until the first release. sqlx notices the change: recreate the database after editing it.

CREATE TABLE users (
    id         uuid        PRIMARY KEY DEFAULT gen_random_uuid(),
    name       text        NOT NULL,
    -- Only an address the sign-in provider vouched for is stored, lowercased.
    email      text        UNIQUE CHECK (email = lower(email)),
    -- "owner" is never stored: it comes from FBOOKS_OWNER_EMAILS.
    role       text        NOT NULL DEFAULT 'member' CHECK (role IN ('member', 'admin')),
    created_at timestamptz NOT NULL DEFAULT now()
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
