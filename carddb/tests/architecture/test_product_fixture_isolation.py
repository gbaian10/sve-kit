"""Destructive consumers cannot change later synthetic fixture copies."""

from dataclasses import FrozenInstanceError
from typing import TYPE_CHECKING

import pytest
from pydantic import ValidationError

from sve_carddb.domains.products import load_products
from sve_carddb.domains.registry.review import Correction
from sve_carddb.domains.registry.snapshot import load_registry

from ..domains.registry.test_registry import make_inputs
from ..support.fixture_files import FrozenFiles, freeze_files, restore_files
from ..support.product_identity_fixtures import NAME, add_page, commit, html
from ..support.registry_snapshot_fixtures import restore_registry

if TYPE_CHECKING:
    from pathlib import Path

    from ..support.product_identity_fixtures import IdentityTemplate
    from ..support.registry_snapshot_fixtures import RegistryTemplate


def test_identity_copies_isolate_checkout_archive_and_git(
    identity_template: IdentityTemplate, tmp_path: Path
) -> None:
    first = identity_template.copy(tmp_path / "first")
    before_checkout = freeze_files(identity_template.root.parent)
    before_archive = freeze_files(identity_template.store.parent)
    added = add_page(first, html(number="TEST-002"))
    assert added.card_no == "TEST-002"
    (first.root / NAME).write_bytes(b"Destroyed synthetic shard")
    assert commit(first.root) != identity_template.revision
    next((first.store / "raw").rglob("*.raw")).write_bytes(b"Corrupt bytes")
    first.pages = ()
    first.revision = "changed"

    second = identity_template.copy(tmp_path / "second")
    assert freeze_files(second.root.parent) == before_checkout
    assert freeze_files(second.store.parent) == before_archive
    assert freeze_files(identity_template.root.parent) == before_checkout
    assert freeze_files(identity_template.store.parent) == before_archive
    assert second.pages == identity_template.pages
    assert second.revision == identity_template.revision
    assert second.official().products


def test_shared_identity_values_reject_nested_mutation(
    identity_template: IdentityTemplate, tmp_path: Path
) -> None:
    copy = identity_template.copy(tmp_path / "consumer")
    source = copy.pages[0].source
    with pytest.raises(ValidationError, match="frozen"):
        source.archive.batch_id = "sha256:" + "0" * 64  # ty: ignore[invalid-assignment] -- exercise frozen nested provenance
    evidence = next(iter(copy.preview.evidence.values()))
    with pytest.raises(TypeError):
        copy.preview.evidence["jp", "changed"] = evidence  # ty: ignore[invalid-assignment] -- exercise immutable evidence mapping
    record = next(iter(copy.catalog.records.values()))
    with pytest.raises(TypeError):
        copy.catalog.records["changed"] = record  # ty: ignore[invalid-assignment] -- exercise immutable catalog mapping
    with pytest.raises(FrozenInstanceError):
        identity_template.revision = "changed"  # ty: ignore[invalid-assignment] -- exercise immutable template holder
    assert copy.pages == identity_template.pages


def test_registry_and_product_files_restore_independent_consumers(
    registry_template: RegistryTemplate,
    product_files: FrozenFiles,
    tmp_path: Path,
) -> None:
    first, second = tmp_path / "first", tmp_path / "second"
    files = (*registry_template.files, *product_files)
    restore_files(files, first)
    for path in first.rglob("*.yaml"):
        path.write_bytes(b"Destroyed synthetic input")
    corrections = [
        Correction.model_validate_json(value) for value in registry_template.corrections
    ]
    corrections[0].corrected_value = "polluted"
    restore_files(files, second)
    assert freeze_files(second) == tuple(sorted(files))
    assert load_products(second, registry=load_registry(second)).records
    assert (
        Correction.model_validate_json(registry_template.corrections[0]).corrected_value
        != "polluted"
    )


def test_registry_restores_independent_correction_objects(
    registry_template: RegistryTemplate, tmp_path: Path
) -> None:
    first, second = make_inputs(), make_inputs()
    restore_registry(registry_template, first, tmp_path / "first")
    restore_registry(registry_template, second, tmp_path / "second")
    assert first.decisions.corrections == second.decisions.corrections
    assert first.decisions.corrections is not second.decisions.corrections
    assert all(
        left is not right
        for left, right in zip(
            first.decisions.corrections, second.decisions.corrections, strict=True
        )
    )
    expected = tuple(value.model_dump_json() for value in second.decisions.corrections)
    first.decisions.corrections[0].corrected_value = "polluted"
    first.decisions.corrections.clear()
    assert (
        tuple(value.model_dump_json() for value in second.decisions.corrections)
        == expected
    )
    third = make_inputs()
    restore_registry(registry_template, third, tmp_path / "third")
    assert (
        tuple(value.model_dump_json() for value in third.decisions.corrections)
        == expected
    )
    assert freeze_files(tmp_path / "third") == registry_template.files
