"""SQLAlchemy models. Enumerations are CHECK-constrained strings (easy to migrate)."""

import uuid
from datetime import datetime

from sqlalchemy import (
    BigInteger,
    Boolean,
    CheckConstraint,
    Computed,
    DateTime,
    Float,
    ForeignKey,
    ForeignKeyConstraint,
    Index,
    Integer,
    MetaData,
    String,
    Text,
    func,
    text,
)
from sqlalchemy.dialects.postgresql import JSONB, TSVECTOR, UUID
from sqlalchemy.orm import DeclarativeBase, Mapped, mapped_column

NAMING = {
    "ix": "ix_%(column_0_label)s",
    "uq": "uq_%(table_name)s_%(column_0_name)s",
    "ck": "ck_%(table_name)s_%(constraint_name)s",
    "fk": "fk_%(table_name)s_%(column_0_name)s_%(referred_table_name)s",
    "pk": "pk_%(table_name)s",
}


class Base(DeclarativeBase):
    metadata = MetaData(naming_convention=NAMING)


def _id() -> Mapped[uuid.UUID]:
    return mapped_column(UUID(as_uuid=True), primary_key=True, default=uuid.uuid4)


def _now() -> Mapped[datetime]:
    return mapped_column(DateTime(timezone=True), server_default=func.now())


def _uuid_fk(target: str, *, ondelete: str, nullable: bool = False, **kw):
    return mapped_column(
        UUID(as_uuid=True), ForeignKey(target, ondelete=ondelete), nullable=nullable, **kw
    )


class User(Base):
    __tablename__ = "users"
    __table_args__ = (
        CheckConstraint("role in ('user','admin')", name="role"),
        CheckConstraint("status in ('active','suspended')", name="status"),
        Index(
            "uq_users_email_lower",
            func.lower(text("email")),
            unique=True,
            postgresql_where=text("email is not null"),
        ),
    )

    id: Mapped[uuid.UUID] = _id()
    name: Mapped[str] = mapped_column(String(200))
    email: Mapped[str | None] = mapped_column(String(320))
    email_verified: Mapped[bool] = mapped_column(Boolean, default=False)
    avatar_url: Mapped[str | None] = mapped_column(Text)
    role: Mapped[str] = mapped_column(String(10), default="user", server_default="user")
    status: Mapped[str] = mapped_column(String(10), default="active", server_default="active")
    invited_by: Mapped[uuid.UUID | None] = _uuid_fk("users.id", ondelete="SET NULL", nullable=True)
    storage_used: Mapped[int] = mapped_column(BigInteger, default=0, server_default="0")
    created_at: Mapped[datetime] = _now()


class Invite(Base):
    __tablename__ = "invites"
    __table_args__ = (CheckConstraint("uses <= max_uses", name="uses_within_max"),)

    id: Mapped[uuid.UUID] = _id()
    token_hash: Mapped[str] = mapped_column(String(64), unique=True)
    created_by: Mapped[uuid.UUID] = _uuid_fk("users.id", ondelete="CASCADE")
    locked_email: Mapped[str | None] = mapped_column(String(320))
    max_uses: Mapped[int] = mapped_column(Integer, default=1, server_default="1")
    uses: Mapped[int] = mapped_column(Integer, default=0, server_default="0")
    expires_at: Mapped[datetime] = mapped_column(DateTime(timezone=True))
    revoked_at: Mapped[datetime | None] = mapped_column(DateTime(timezone=True))
    created_at: Mapped[datetime] = _now()


class InviteRedemption(Base):
    __tablename__ = "invite_redemptions"

    invite_id: Mapped[uuid.UUID] = _uuid_fk("invites.id", ondelete="CASCADE", primary_key=True)
    user_id: Mapped[uuid.UUID] = _uuid_fk("users.id", ondelete="CASCADE", primary_key=True)
    redeemed_at: Mapped[datetime] = _now()


class OAuthAccount(Base):
    __tablename__ = "oauth_accounts"

    provider: Mapped[str] = mapped_column(String(20), primary_key=True)
    provider_user_id: Mapped[str] = mapped_column(String(100), primary_key=True)
    user_id: Mapped[uuid.UUID] = _uuid_fk("users.id", ondelete="CASCADE")


class Session(Base):
    __tablename__ = "sessions"

    id: Mapped[str] = mapped_column(String(64), primary_key=True)  # sha256 of the token
    user_id: Mapped[uuid.UUID] = _uuid_fk("users.id", ondelete="CASCADE", index=True)
    expires_at: Mapped[datetime] = mapped_column(DateTime(timezone=True))
    created_at: Mapped[datetime] = _now()


class Book(Base):
    __tablename__ = "books"
    __table_args__ = (
        CheckConstraint("format in ('pdf','epub')", name="format"),
        CheckConstraint(
            "visibility in ('private','pending','public','rejected')", name="visibility"
        ),
        Index("ix_books_search", "search", postgresql_using="gin"),
        Index("ix_books_sha256", "sha256"),
        Index("ix_books_visibility", "visibility"),
    )

    id: Mapped[uuid.UUID] = _id()
    owner_id: Mapped[uuid.UUID] = _uuid_fk("users.id", ondelete="CASCADE", index=True)
    title: Mapped[str] = mapped_column(Text)
    author: Mapped[str | None] = mapped_column(Text)
    description: Mapped[str | None] = mapped_column(Text)
    language: Mapped[str | None] = mapped_column(String(35))
    format: Mapped[str] = mapped_column(String(4))
    file_key: Mapped[str] = mapped_column(Text)
    cover_key: Mapped[str | None] = mapped_column(Text)
    size_bytes: Mapped[int] = mapped_column(BigInteger)
    sha256: Mapped[str] = mapped_column(String(64))
    has_text_layer: Mapped[bool | None] = mapped_column(Boolean)
    visibility: Mapped[str] = mapped_column(String(10), default="private", server_default="private")
    reject_reason: Mapped[str | None] = mapped_column(Text)
    # Removed from the catalog by an admin. Final: the owner can't submit it again.
    taken_down: Mapped[bool] = mapped_column(Boolean, default=False, server_default=text("false"))
    search = mapped_column(
        TSVECTOR,
        Computed(
            "to_tsvector('simple', coalesce(title,'') || ' ' || coalesce(author,'')"
            " || ' ' || coalesce(description,''))",
            persisted=True,
        ),
    )
    created_at: Mapped[datetime] = _now()
    published_at: Mapped[datetime | None] = mapped_column(DateTime(timezone=True))


class LibraryItem(Base):
    __tablename__ = "library_items"

    user_id: Mapped[uuid.UUID] = _uuid_fk("users.id", ondelete="CASCADE", primary_key=True)
    book_id: Mapped[uuid.UUID] = _uuid_fk("books.id", ondelete="CASCADE", primary_key=True)
    added_at: Mapped[datetime] = _now()


_ZERO = text("'00000000-0000-0000-0000-000000000000'::uuid")


class Tag(Base):
    """owner_id NULL = catalog tag (admin-curated); otherwise a user's personal tag."""

    __tablename__ = "tags"
    __table_args__ = (
        Index(
            "uq_tags_scope_name",
            func.coalesce(text("owner_id"), _ZERO),
            func.coalesce(text("parent_id"), _ZERO),
            func.lower(text("name")),
            unique=True,
        ),
        Index("ix_tags_parent_id", "parent_id"),
    )

    id: Mapped[uuid.UUID] = _id()
    parent_id: Mapped[uuid.UUID | None] = _uuid_fk("tags.id", ondelete="RESTRICT", nullable=True)
    owner_id: Mapped[uuid.UUID | None] = _uuid_fk("users.id", ondelete="CASCADE", nullable=True)
    name: Mapped[str] = mapped_column(String(100))
    slug: Mapped[str] = mapped_column(String(120))
    sort_order: Mapped[int] = mapped_column(Integer, default=0, server_default="0")
    created_at: Mapped[datetime] = _now()


class TagAlias(Base):
    __tablename__ = "tag_aliases"

    tag_id: Mapped[uuid.UUID] = _uuid_fk("tags.id", ondelete="CASCADE", primary_key=True)
    alias: Mapped[str] = mapped_column(String(100), primary_key=True)


class BookTag(Base):
    """Catalog tags only; the service layer enforces tags.owner_id IS NULL."""

    __tablename__ = "book_tags"

    book_id: Mapped[uuid.UUID] = _uuid_fk("books.id", ondelete="CASCADE", primary_key=True)
    tag_id: Mapped[uuid.UUID] = _uuid_fk(
        "tags.id", ondelete="CASCADE", primary_key=True, index=True
    )


class LibraryItemTag(Base):
    """Personal tags only; the service layer enforces tags.owner_id = user_id."""

    __tablename__ = "library_item_tags"
    __table_args__ = (
        ForeignKeyConstraint(
            ["user_id", "book_id"],
            ["library_items.user_id", "library_items.book_id"],
            ondelete="CASCADE",
        ),
    )

    user_id: Mapped[uuid.UUID] = mapped_column(UUID(as_uuid=True), primary_key=True)
    book_id: Mapped[uuid.UUID] = mapped_column(UUID(as_uuid=True), primary_key=True)
    tag_id: Mapped[uuid.UUID] = _uuid_fk("tags.id", ondelete="CASCADE", primary_key=True)


class ReadingProgress(Base):
    __tablename__ = "reading_progress"

    user_id: Mapped[uuid.UUID] = _uuid_fk("users.id", ondelete="CASCADE", primary_key=True)
    book_id: Mapped[uuid.UUID] = _uuid_fk("books.id", ondelete="CASCADE", primary_key=True)
    locator: Mapped[str] = mapped_column(Text)  # EPUB CFI or PDF page number
    percent: Mapped[float] = mapped_column(Float, default=0.0)
    updated_at: Mapped[datetime] = mapped_column(DateTime(timezone=True), server_default=func.now())


class Annotation(Base):
    __tablename__ = "annotations"
    __table_args__ = (
        CheckConstraint("kind in ('bookmark','highlight','note')", name="kind"),
        Index("ix_annotations_user_book", "user_id", "book_id"),
    )

    id: Mapped[uuid.UUID] = _id()
    user_id: Mapped[uuid.UUID] = _uuid_fk("users.id", ondelete="CASCADE")
    book_id: Mapped[uuid.UUID] = _uuid_fk("books.id", ondelete="CASCADE")
    kind: Mapped[str] = mapped_column(String(10))
    locator: Mapped[dict] = mapped_column(JSONB)
    quote: Mapped[str | None] = mapped_column(Text)
    note: Mapped[str | None] = mapped_column(Text)
    color: Mapped[str | None] = mapped_column(String(20))
    created_at: Mapped[datetime] = _now()
    updated_at: Mapped[datetime] = _now()


class ReadingSession(Base):
    __tablename__ = "reading_sessions"
    __table_args__ = (Index("ix_reading_sessions_user_started", "user_id", "started_at"),)

    id: Mapped[int] = mapped_column(BigInteger, primary_key=True, autoincrement=True)
    user_id: Mapped[uuid.UUID] = _uuid_fk("users.id", ondelete="CASCADE")
    book_id: Mapped[uuid.UUID] = _uuid_fk("books.id", ondelete="CASCADE")
    started_at: Mapped[datetime] = _now()
    seconds: Mapped[int] = mapped_column(Integer, default=0)


class Report(Base):
    __tablename__ = "reports"
    __table_args__ = (CheckConstraint("status in ('open','resolved','dismissed')", name="status"),)

    id: Mapped[uuid.UUID] = _id()
    book_id: Mapped[uuid.UUID] = _uuid_fk("books.id", ondelete="CASCADE")
    reporter_id: Mapped[uuid.UUID | None] = _uuid_fk("users.id", ondelete="SET NULL", nullable=True)
    reason: Mapped[str] = mapped_column(Text)
    status: Mapped[str] = mapped_column(String(10), default="open", server_default="open")
    created_at: Mapped[datetime] = _now()
