"""Shared-fixture isolation and validation-preserving load regressions."""

from typing import TYPE_CHECKING

import pytest
from pydantic import ValidationError

from sve_carddb.core.json import canonical, digest
from sve_carddb.domains.registry import storage
from sve_carddb.domains.registry.records import PrintingData

from ...support.registry_snapshot_fixtures import registry_root as registry_root  # ruff: ignore[useless-import-alias] -- expose synthetic pytest fixture
from .test_registry import inputs as inputs  # ruff: ignore[useless-import-alias] -- expose dependency of the synthetic registry fixture

if TYPE_CHECKING:
    from pathlib import Path

    from sve_carddb.domains.registry.snapshot import RegistrySnapshot


def test_shared_snapshot_rejects_nested_pollution(
    official_snapshot: RegistrySnapshot,
) -> None:
    printing = next(
        record
        for record in official_snapshot.records.values()
        if isinstance(record.data, PrintingData)
    )
    assert isinstance(printing.data, PrintingData)
    observation = printing.data.observation
    before = observation.card_no
    with pytest.raises(ValidationError, match="frozen"):
        observation.card_no = "polluted"  # ty: ignore[invalid-assignment] -- exercise runtime frozen validation
    assert printing.data.observation.card_no == before
    with pytest.raises(TypeError):
        official_snapshot.records["polluted"] = printing  # ty: ignore[invalid-assignment] -- exercise runtime mapping immutability
    first = printing.entry()
    first.data.clear()
    assert printing.entry().data


def test_canonical_input_hashes_match_registry_files(registry_root: Path) -> None:
    files = storage.read_registry_files(registry_root)
    for shard in files.shards:
        assert shard.content_hash == digest(
            canonical(storage.read_yaml(registry_root / shard.path))
        )
