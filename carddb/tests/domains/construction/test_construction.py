"""Build DB constraints on the rows that construction adoption writes."""

import sqlite3
from typing import TYPE_CHECKING

import pytest

from sve_carddb.build import Database, Value, create_database
from sve_carddb.build.t1 import compile_build

from ...support.build_db_fixtures import rows
from ...support.card_extras_fixtures import seed

if TYPE_CHECKING:
    from collections.abc import Iterator

    from sve_carddb.build.compiler import CompiledSchema


@pytest.fixture(scope="module")
def schema() -> CompiledSchema:
    return compile_build(("cr",))


@pytest.fixture(scope="module")
def baseline(schema: CompiledSchema) -> tuple[tuple[str, dict[str, Value]], ...]:
    with create_database(schema) as db:
        seed(db)
        with db.transaction():
            db.insert("rules_name", rows()["rules_name"])
            db.insert(
                "rules_name", rows()["rules_name"] | {"id": "en_name", "region": "en"}
            )
            db.insert("rules_profile", rows()["rules_profile"])
        return tuple(
            (table.name, dict(row.values))
            for table in schema.tables
            for row in db.rows(table.name)
        )


@pytest.fixture
def db(
    schema: CompiledSchema, baseline: tuple[tuple[str, dict[str, Value]], ...]
) -> Iterator[Database]:
    with create_database(schema) as database:
        with database.transaction():
            for table, values in baseline:
                database.insert(table, values)
        yield database


def test_restriction_member_region_mismatch(db: Database) -> None:
    with db.transaction():
        db.insert("restriction", rows()["restriction"])
    with (
        pytest.raises(sqlite3.IntegrityError, match="restriction_member_region"),
        db.transaction(),
    ):
        db.insert(
            "restriction_member",
            rows()["restriction_member"] | {"rules_name_id": "en_name"},
        )


def test_confirmed_restriction_requires_confirmed_decision(db: Database) -> None:
    with db.transaction():
        db.update("decision", {"id": "decision"}, {"state": "proposed"})
    with (
        pytest.raises(sqlite3.IntegrityError, match="confirmed_decision"),
        db.transaction(),
    ):
        db.insert("restriction", rows()["restriction"] | {"decision_id": "decision"})


@pytest.mark.parametrize(
    ("catalog_state", "available"), [("official", True), ("unlisted", False)]
)
def test_unverified_decklog_defaults_follow_catalog_state(
    db: Database, catalog_state: str, available: bool
) -> None:
    with db.transaction():
        db.update(
            "printing",
            {"id": "printing"},
            {
                "catalog_state": catalog_state,
                "decklog_available": available,
                "manual_date_precision": "unknown"
                if catalog_state == "unlisted"
                else None,
            },
        )
    with pytest.raises(sqlite3.IntegrityError), db.transaction():
        db.update("printing", {"id": "printing"}, {"decklog_checked_on": "2026-10-01"})
    with pytest.raises(sqlite3.IntegrityError), db.transaction():
        db.update("printing", {"id": "printing"}, {"decklog_available": not available})
