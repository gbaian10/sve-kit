"""Published snapshots are read from the version index and exact public JSON."""

from copy import deepcopy
from traceback import format_exception
from typing import TYPE_CHECKING

import pytest

from sve_carddb.export.read_api import (
    INDEX,
    POINTER,
    ExportError,
    SnapshotFileError,
    SnapshotValidationError,
    UnsupportedSnapshotError,
    array,
    canonical,
    digest,
    download_snapshot,
    load_published_snapshot,
    load_snapshot,
    object_value,
    parse,
    read_index,
    string,
)

from ..support.snapshot_contract_fixtures import fixture, payloads

if TYPE_CHECKING:
    from pathlib import Path

    from pydantic import JsonValue

CURRENT = "20261129T010203Z-0001"
PREVIOUS = "20261128T010203Z-0001"


def _entry(
    remote: dict[str, bytes], manifest: dict[str, JsonValue]
) -> dict[str, JsonValue]:
    raw = canonical(manifest)
    hashed = digest(raw)
    path = f"snapshots/manifests/{hashed[7:]}.json"
    remote[path] = raw
    return {
        "data_version": manifest["data_version"],
        "published_at": manifest["published_at"],
        "format_version": manifest["format_version"],
        "required_capabilities": manifest["required_capabilities"],
        "engine_support_target": manifest["engine_support_target"],
        "manifest_path": path,
        "manifest_sha256": hashed,
    }


@pytest.fixture
def remote() -> dict[str, bytes]:
    manifest = object_value(fixture("manifest.json"))
    by_key = payloads()
    objects: dict[str, bytes] = {}
    for row in map(object_value, array(manifest["files"])):
        row["compressed_bytes"] = {"br": 42}
        objects[string(row["path"])] = by_key[string(row["key"])]
    previous = deepcopy(manifest)
    previous.update(data_version=PREVIOUS, published_at="2026-11-28T01:02:03Z")
    manifest.update(data_version=CURRENT, published_at="2026-11-29T01:02:03Z")
    objects[INDEX] = canonical(
        {
            "index_format": 2,
            "revision": 2,
            "current": _entry(objects, manifest),
            "previous": _entry(objects, previous),
        }
    )
    return objects


def _write(root: Path, remote: dict[str, bytes]) -> None:
    for key, raw in remote.items():
        path = root / key
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(raw)


def test_load_current_release_without_preview_or_brotli_files(
    tmp_path: Path, remote: dict[str, bytes]
) -> None:
    _write(tmp_path, remote)
    snapshot = load_published_snapshot(tmp_path)
    assert snapshot.manifest["data_version"] == CURRENT
    assert snapshot.tables["printing"]


def test_download_previous_release_persists_readable_public_json(
    tmp_path: Path, remote: dict[str, bytes]
) -> None:
    index = object_value(parse(remote[INDEX]))
    previous = object_value(index["previous"])
    object_value(index["current"])["format_version"] = "4.2.1"
    remote[INDEX] = canonical(index)
    path = string(previous["manifest_path"])
    current_path = string(object_value(index["current"])["manifest_path"])
    del remote[current_path]
    destination = tmp_path / "snapshot"

    snapshot = download_snapshot(destination, remote.__getitem__, version="previous")
    assert snapshot.manifest["data_version"] == PREVIOUS
    assert snapshot.manifest_sha256 == previous["manifest_sha256"]
    assert (destination / path).read_bytes() == remote[path]
    assert (destination / INDEX).read_bytes() == remote[INDEX]
    loaded = load_published_snapshot(destination, version="previous")
    assert loaded.tables == snapshot.tables


@pytest.mark.parametrize(
    ("field", "value", "format_version", "reason"),
    [
        ("format_version", "4.0.1", "4.0.1", "unregistered format profile"),
        (
            "required_capabilities",
            ["some-other-capability"],
            "4.0.0",
            "unsupported required_capabilities",
        ),
    ],
)
def test_unsupported_release_is_rejected_before_fetching_its_manifest(
    tmp_path: Path,
    remote: dict[str, bytes],
    field: str,
    value: JsonValue,
    format_version: str,
    reason: str,
) -> None:
    index = object_value(parse(remote[INDEX]))
    object_value(index["current"])[field] = value
    destination = tmp_path / "snapshot"
    with pytest.raises(UnsupportedSnapshotError) as caught:
        download_snapshot(destination, {INDEX: canonical(index)}.__getitem__)
    assert str(caught.value) == (
        f"Index admission rejected current (index_format=2): format_version={format_version} "
        f"(supported profiles: 4.0.0, 4.1.0, 4.2.0, 4.3.0): {reason}"
    )
    assert not list(tmp_path.iterdir())


@pytest.mark.parametrize(
    ("change", "version", "reason"),
    [
        ({"format_version": "99.0.0"}, "99.0.0", "unregistered format profile"),
        (
            {"required_capabilities": ["future-capability"]},
            "4.0.0",
            "unsupported required_capabilities",
        ),
    ],
)
def test_preview_reports_manifest_admission_failures(
    tmp_path: Path, change: dict[str, JsonValue], version: str, reason: str
) -> None:
    manifest = object_value(fixture("manifest.json")) | change
    remote: dict[str, bytes] = {}
    entry = _entry(remote, manifest)
    remote[POINTER] = canonical(
        {key: entry[key] for key in ("manifest_path", "manifest_sha256")}
    )
    _write(tmp_path, remote)
    with pytest.raises(UnsupportedSnapshotError) as caught:
        load_snapshot(tmp_path)
    assert str(caught.value) == (
        f"Manifest admission rejected format_version={version} "
        f"(supported profiles: 4.0.0, 4.1.0, 4.2.0, 4.3.0): {reason}"
    )


def test_unknown_index_format_is_reported_before_entry_validation() -> None:
    with pytest.raises(UnsupportedSnapshotError) as caught:
        read_index(canonical({"index_format": 3, "entries": []}))
    assert str(caught.value) == (
        "Unsupported public version index: index_format=3 "
        "(supported index_format=2; profiles: 4.0.0, 4.1.0, 4.2.0, 4.3.0)"
    )


@pytest.mark.parametrize(
    ("release", "detail"),
    [
        ("current", "unexpected field current.min_reader_version"),
        ("previous", "unexpected field previous.min_reader_version"),
    ],
)
def test_index_reports_rejected_entry_without_values(
    remote: dict[str, bytes], release: str, detail: str
) -> None:
    index = object_value(parse(remote[INDEX]))
    object_value(index[release])["min_reader_version"] = "private-value"
    with pytest.raises(SnapshotValidationError) as caught:
        read_index(canonical(index))
    assert (
        str(caught.value) == f"Invalid public version index (index_format=2): {detail}"
    )
    assert "private-value" not in "".join(format_exception(caught.value))
    assert caught.value.__context__ is None


def test_index_does_not_repeat_a_mistyped_index_format() -> None:
    with pytest.raises(SnapshotValidationError) as caught:
        read_index(canonical({"index_format": "private-value"}))
    assert (
        str(caught.value) == "Invalid public version index: invalid field index_format"
    )


def test_load_selected_manifest_requires_index_agreement(
    tmp_path: Path, remote: dict[str, bytes]
) -> None:
    index = object_value(parse(remote[INDEX]))
    object_value(index["current"])["data_version"] = "20261130T010203Z-0001"
    remote[INDEX] = canonical(index)
    _write(tmp_path, remote)
    with pytest.raises(
        SnapshotValidationError, match="Manifest differs from its index entry"
    ):
        load_published_snapshot(tmp_path)


@pytest.mark.parametrize("remove", [True, False], ids=["missing", "bad-hash"])
def test_blob_files_report_integrity_errors(
    tmp_path: Path, remote: dict[str, bytes], *, remove: bool
) -> None:
    key = next(key for key in remote if key.startswith("snapshots/blobs/"))
    if remove:
        del remote[key]
    else:
        remote[key] = b"damaged"
    _write(tmp_path, remote)
    with pytest.raises(SnapshotFileError, match=key):
        load_published_snapshot(tmp_path)


def test_content_error_redacts_invalid_values_and_exception_context(
    tmp_path: Path, remote: dict[str, bytes]
) -> None:
    index = object_value(parse(remote[INDEX]))
    manifest = object_value(
        parse(remote[string(object_value(index["current"])["manifest_path"])])
    )
    manifest["regions"] = ["private-value"]
    index["current"] = _entry(remote, manifest)
    remote[INDEX] = canonical(index)
    _write(tmp_path, remote)
    with pytest.raises(
        ExportError, match="Snapshot manifest failed validation"
    ) as caught:
        load_published_snapshot(tmp_path)
    assert isinstance(caught.value, SnapshotValidationError)
    assert str(caught.value) == (
        f"Snapshot manifest failed validation (format_version=4.0.0, data_version={CURRENT}): "
        "invalid field regions[0] (enum)"
    )
    assert "private-value" not in "".join(format_exception(caught.value))
    assert caught.value.__context__ is None


@pytest.mark.parametrize(
    ("field", "detail", "data_version"),
    [
        ("min_reader_version", "unexpected field min_reader_version", CURRENT),
        ("data_version", "missing field data_version", "unavailable"),
        ("files", "missing field files", CURRENT),
    ],
)
def test_manifest_reports_rejected_fields(
    tmp_path: Path,
    remote: dict[str, bytes],
    field: str,
    detail: str,
    data_version: str,
) -> None:
    index = object_value(parse(remote[INDEX]))
    manifest = object_value(
        parse(remote[string(object_value(index["current"])["manifest_path"])])
    )
    if field == "min_reader_version":
        manifest[field] = "private-value"
    else:
        del manifest[field]
    raw = canonical(manifest)
    hashed = digest(raw)
    path = f"snapshots/manifests/{hashed[7:]}.json"
    _write(
        tmp_path,
        {
            path: raw,
            POINTER: canonical({"manifest_path": path, "manifest_sha256": hashed}),
        },
    )
    with pytest.raises(SnapshotValidationError) as caught:
        load_snapshot(tmp_path)
    assert str(caught.value) == (
        f"Snapshot manifest failed validation (format_version=4.0.0, data_version={data_version}): "
        f"{detail}"
    )


def test_download_rejects_nonpublic_paths_before_fetching(
    tmp_path: Path, remote: dict[str, bytes]
) -> None:
    index = object_value(parse(remote[INDEX]))
    object_value(index["current"])["manifest_path"] = "private/content.json"
    with pytest.raises(SnapshotValidationError, match="Manifest path differs"):
        download_snapshot(tmp_path / "snapshot", {INDEX: canonical(index)}.__getitem__)
    assert not list(tmp_path.iterdir())


def test_fetch_failure_is_redacted_and_leaves_no_download(
    tmp_path: Path, remote: dict[str, bytes]
) -> None:
    def fetch(key: str) -> bytes:
        if key.startswith("snapshots/blobs/"):
            raise RuntimeError("private transport detail")
        return remote[key]

    with pytest.raises(
        SnapshotFileError, match="Cannot fetch snapshot member"
    ) as caught:
        download_snapshot(tmp_path / "snapshot", fetch)
    assert "private transport detail" not in str(caught.value)
    assert caught.value.__context__ is None
    assert not list(tmp_path.iterdir())


def test_download_rejects_existing_destination(tmp_path: Path) -> None:
    destination = tmp_path / "snapshot"
    destination.mkdir()
    sentinel = destination / "existing"
    sentinel.write_bytes(b"keep")
    with pytest.raises(SnapshotFileError, match="new snapshot directory"):
        download_snapshot(destination, dict[str, bytes]().__getitem__)
    assert sentinel.read_bytes() == b"keep"
