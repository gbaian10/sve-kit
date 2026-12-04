"""Database state, connection settings and corrupted archives stay test-local."""

import sqlite3
from typing import TYPE_CHECKING

import pytest

from ..images.test_image_assets import frozen as frozen  # ruff: ignore[useless-import-alias] -- exercise the actual per-test fixture

if TYPE_CHECKING:
    from pathlib import Path

    from sve_carddb.ingest.archive.frozen_sources import FrozenSources

    from ..support.database_template import DatabaseTemplate


@pytest.mark.parametrize("kind", ["t0", "t1b"])
def test_database_copies_isolate_rows_transactions_and_connection_settings(
    t0_database_template: DatabaseTemplate,
    t1b_database_template: DatabaseTemplate,
    kind: str,
) -> None:
    template = t0_database_template if kind == "t0" else t1b_database_template
    with template.copy() as first:
        expected = first.rows("language")
        with first.transaction():
            first.update("language", {"code": "ja"}, {"display_name": "changed"})
        first._connection.execute("PRAGMA foreign_keys=OFF")
        first._connection.execute("PRAGMA ignore_check_constraints=ON")
        first._connection.execute("BEGIN")
        with template.copy() as second:
            assert second.rows("language") == expected
            assert not second._connection.in_transaction
            assert first._connection is not second._connection
            second.verify()
            with pytest.raises(sqlite3.IntegrityError), second.transaction():
                second._connection.execute("UPDATE card_int_id SET int_id=-1")
            with pytest.raises(sqlite3.IntegrityError), second.transaction():
                second._connection.execute(
                    "UPDATE card_int_id SET printing_id='absent'"
                )
        first._connection.execute("ROLLBACK")
    with template.copy() as later:
        assert later.rows("language") == expected
        later.verify()


def test_image_archive_copy_isolates_files_and_provider_entries(
    frozen: FrozenSources, image_archive_template: tuple[Path, str, str]
) -> None:
    root, _, _ = image_archive_template
    before = {
        p.relative_to(root.parent): p.read_bytes()
        for p in root.parent.rglob("*")
        if p.is_file()
    }
    for name in before:
        (frozen.root.parent / name).write_bytes(b"Corrupt synthetic input")
    frozen.entries.clear()
    assert before == {
        p.relative_to(root.parent): p.read_bytes()
        for p in root.parent.rglob("*")
        if p.is_file()
    }
    assert root != frozen.root
