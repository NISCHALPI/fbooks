"""annotations.updated_at

Revision ID: 8d41c7a2b9e0
Revises: 3c2913226f00
"""

import sqlalchemy as sa

from alembic import op

revision = "8d41c7a2b9e0"
down_revision = "3c2913226f00"
branch_labels = None
depends_on = None


def upgrade() -> None:
    op.add_column(
        "annotations",
        sa.Column(
            "updated_at", sa.DateTime(timezone=True), server_default=sa.func.now(), nullable=False
        ),
    )


def downgrade() -> None:
    op.drop_column("annotations", "updated_at")
