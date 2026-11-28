"""Published snapshots are read from the version index and exact public JSON."""

from copy import deepcopy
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
        "min_reader_version": manifest["min_reader_version"],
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
    ("field", "value"),
    [
        ("format_version", "99.0.0"),
        ("min_reader_version", "99.0.0"),
        ("required_capabilities", ["some-other-capability"]),
    ],
)
def test_unsupported_release_is_rejected_before_fetching_its_manifest(
    tmp_path: Path, remote: dict[str, bytes], field: str, value: JsonValue
) -> None:
    index = object_value(parse(remote[INDEX]))
    object_value(index["current"])[field] = value
    destination = tmp_path / "snapshot"
    with pytest.raises(UnsupportedSnapshotError):
        download_snapshot(destination, {INDEX: canonical(index)}.__getitem__)
    assert not list(tmp_path.iterdir())


def test_preview_reports_an_unsupported_manifest_format(tmp_path: Path) -> None:
    manifest = object_value(fixture("manifest.json"))
    manifest["format_version"] = "99.0.0"
    remote: dict[str, bytes] = {}
    entry = _entry(remote, manifest)
    remote[POINTER] = canonical(
        {key: entry[key] for key in ("manifest_path", "manifest_sha256")}
    )
    _write(tmp_path, remote)
    with pytest.raises(UnsupportedSnapshotError, match="Unsupported snapshot format"):
        load_snapshot(tmp_path)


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
    assert "private-value" not in str(caught.value)
    assert caught.value.__context__ is None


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
