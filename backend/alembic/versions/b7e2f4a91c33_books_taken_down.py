"""books.taken_down

Revision ID: b7e2f4a91c33
Revises: 8d41c7a2b9e0
"""

import sqlalchemy as sa

from alembic import op

revision = "b7e2f4a91c33"
down_revision = "8d41c7a2b9e0"
branch_labels = None
depends_on = None


def upgrade() -> None:
    op.add_column(
        "books",
        sa.Column("taken_down", sa.Boolean(), server_default=sa.text("false"), nullable=False),
    )


def downgrade() -> None:
    op.drop_column("books", "taken_down")
