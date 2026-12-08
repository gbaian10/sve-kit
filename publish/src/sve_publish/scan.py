"""Upload one scanner release (docs/schema/scan/artifacts.md): hashed files first, manifest last."""

import hashlib
import json
import re
from dataclasses import dataclass
from functools import partial
from math import isfinite
from typing import TYPE_CHECKING, cast

from sve_carddb.export.read_api import (
    ExportError,
    directory,
    read_member,
    verify_brotli,
)

from sve_publish.adapter import SCAN_PREFIXES
from sve_publish.headers import INDEX_HEADERS, JSON_HEADERS, SCAN_BINARY_HEADERS
from sve_publish.parallel import UploadObject, UploadPool

if TYPE_CHECKING:
    from collections.abc import Callable
    from pathlib import Path

    from sve_publish.adapter import R2Store

FORMAT = 1
MANIFEST = "scan/manifest.json"
EDITIONS = ("jp", "en")
INDEX_PARTS = {"vectors": ".i8", "scale": ".scale", "hub": ".hub", "cards": ".json"}
SHA256 = re.compile(r"[0-9a-f]{64}")
FLOAT32 = 4
REC_INPUT_SIDES = 2  # [height, width]

type Json = dict[str, object]


@dataclass(frozen=True)
class ScanFile:
    """`file` is relative to the release folder; the R2 key adds the `scan/` prefix."""

    file: str
    bytes: int
    sha256: str
    stored_bytes: int | None = None

    @property
    def key(self) -> str:
        """Published object key."""
        return "scan/" + self.file


@dataclass(frozen=True)
class Recogniser:
    version: int
    index: dict[str, Json]


@dataclass(frozen=True, repr=False)
class Release:
    """A release folder whose manifest and every referenced file were verified."""

    root: Path
    manifest: bytes
    det: int
    rec: Recogniser
    files: tuple[ScanFile, ...]
    small: Recogniser | None = None


def _object(value: object, at: str) -> Json:
    if not isinstance(value, dict):
        raise ExportError(f"Scan manifest {at} must be an object")
    return cast("Json", value)


def _positive(value: object, at: str) -> int:
    if type(value) is not int or value <= 0:
        raise ExportError(f"Scan manifest {at} must be a positive integer")
    return value


def _number(value: object, at: str) -> float:
    if (
        isinstance(value, bool)
        or not isinstance(value, int | float)
        or not isfinite(value)
    ):
        raise ExportError(f"Scan manifest {at} must be a finite number")
    return float(value)


def _read(root: Path, file: str, at: str) -> bytes:
    try:
        return read_member(root, file)
    except OSError:
        raise ExportError(f"Scan {at} file is missing: {file}") from None


def _file(root: Path, value: object, at: str, folder: str, suffix: str) -> ScanFile:
    """The file name must be the declared hash, and the bytes must hash to it."""
    row = _object(value, at)
    sha256 = row.get("sha256")
    if not isinstance(sha256, str) or not SHA256.fullmatch(sha256):
        raise ExportError(f"Scan manifest {at}.sha256 is not a SHA-256")
    size = _positive(row.get("bytes"), f"{at}.bytes")
    file = f"{folder}/{sha256}{suffix}"
    if row.get("file") != file:
        raise ExportError(f"Scan manifest {at}.file must be {folder}/<sha256>{suffix}")
    raw = _read(root, file, at)
    if len(raw) != size:
        raise ExportError(f"Scan {at} size differs from the manifest: {file}")
    if hashlib.sha256(raw).hexdigest() != sha256:
        raise ExportError(f"Scan {at} SHA-256 differs from the manifest: {file}")
    if suffix == INDEX_PARTS["cards"]:
        stored = _positive(row.get("stored_bytes"), f"{at}.stored_bytes")
        item = ScanFile(file, size, sha256, stored)
        _brotli_copy(root, item, raw, at)
        return item
    return ScanFile(file, size, sha256)


def _brotli_copy(root: Path, item: ScanFile, raw: bytes, at: str) -> bytes:
    encoded = _read(root, item.file + ".br", at)
    try:
        verify_brotli(encoded, raw)
    except ValueError:
        raise ExportError(f"Scan {at} Brotli copy differs: {item.file}.br") from None
    if len(encoded) != item.stored_bytes:
        raise ExportError(f"Scan {at} Brotli size differs from the manifest")
    return encoded


def _det(root: Path, value: object) -> tuple[int, ScanFile]:
    det = _object(value, "det")
    version = _positive(det.get("version"), "det.version")
    side = _positive(det.get("input"), "det.input")
    if side % _positive(det.get("stride"), "det.stride"):
        raise ExportError("Scan manifest det.input must be a multiple of det.stride")
    if _number(det.get("grow"), "det.grow") <= 0:
        raise ExportError("Scan manifest det.grow must be positive")
    return version, _file(root, det, "det", "models", ".onnx")


def _rec(root: Path, value: object, at: str) -> tuple[int, int, ScanFile]:
    rec = _object(value, at)
    version = _positive(rec.get("version"), f"{at}.version")
    shape = rec.get("input")
    if not isinstance(shape, list) or len(shape) != REC_INPUT_SIDES:
        raise ExportError(f"Scan manifest {at}.input must be [height, width]")
    for side in shape:
        _positive(side, f"{at}.input")
    dim = _positive(rec.get("dim"), f"{at}.dim")
    scoring = _object(rec.get("scoring"), f"{at}.scoring")
    for name in ("hubWeight", "accept", "margin"):
        _number(scoring.get(name), f"{at}.scoring.{name}")
    return version, dim, _file(root, rec, at, "models", ".onnx")


def _index(
    root: Path, at: str, value: object, rec: int, dim: int
) -> tuple[Json, list[ScanFile]]:
    row = _object(value, at)
    if _positive(row.get("rec"), f"{at}.rec") != rec:
        raise ExportError(f"Scan manifest {at} was built for another recogniser")
    data_version = row.get("data_version")
    if not isinstance(data_version, str) or not data_version:
        raise ExportError(f"Scan manifest {at}.data_version is missing")
    count = _positive(row.get("count"), f"{at}.count")
    files = {
        part: _file(root, row.get(part), f"{at}.{part}", "index", suffix)
        for part, suffix in INDEX_PARTS.items()
    }
    # One int8 row of `dim` values, then one float32 scale and hub value per card.
    if (files["vectors"].bytes, files["scale"].bytes, files["hub"].bytes) != (
        count * dim,
        count * FLOAT32,
        count * FLOAT32,
    ):
        raise ExportError(f"Scan manifest {at} sizes do not match its card count")
    return {"data_version": data_version, "count": count}, list(files.values())


def _recogniser(
    root: Path, source: Json, prefix: str = ""
) -> tuple[Recogniser, list[ScanFile]]:
    rec, dim, model = _rec(root, source.get("rec"), f"{prefix}rec")
    at = f"{prefix}index"
    editions = _object(source.get("index"), at)
    if unknown := set(editions) - set(EDITIONS):
        raise ExportError(f"Scan manifest {at} has unknown editions: {sorted(unknown)}")
    index: dict[str, Json] = {}
    files = [model]
    for edition in sorted(editions):
        index[edition], parts = _index(
            root, f"{at}.{edition}", editions[edition], rec, dim
        )
        files.extend(parts)
    return Recogniser(rec, index), files


def _not_json(constant: str) -> object:
    raise ValueError(constant)


def load_release(root: Path) -> Release:
    """Refuse anything the site reader would reject or that differs from its manifest."""
    directory(root)
    raw = _read(root, "manifest.json", "manifest")
    try:
        # The site's JSON.parse rejects the whole file on NaN or Infinity, wherever they appear.
        value = json.loads(raw.decode("utf-8"), parse_constant=_not_json)
    except UnicodeDecodeError, ValueError:
        raise ExportError("Scan manifest is not JSON") from None
    manifest = _object(value, "root")
    if type(manifest.get("format")) is not int or manifest["format"] != FORMAT:
        raise ExportError(f"Scan manifest format must be {FORMAT}")
    det, det_file = _det(root, manifest.get("det"))
    rec, files = _recogniser(root, manifest)
    small = None
    if "small" in manifest:
        small, small_files = _recogniser(
            root, _object(manifest["small"], "small"), "small."
        )
        files.extend(small_files)
    unique = {item.key: item for item in (det_file, *files)}
    return Release(root, raw, det, rec, tuple(unique.values()), small)


def report(release: Release) -> dict[str, object]:
    """Local facts only; which files the bucket already holds is unknown offline."""
    summary: dict[str, object] = {
        "mode": "dry_run",
        "format": FORMAT,
        "det": f"det-{release.det}",
        "rec": f"rec-{release.rec.version}",
        "index": release.rec.index,
        "files": len(release.files),
        "bytes": sum(item.bytes for item in release.files),
        "manifest_sha256": hashlib.sha256(release.manifest).hexdigest(),
        "remote": "not_checked",
    }
    if release.small is not None:
        summary["small"] = {
            "rec": f"rec-s{release.small.version}",
            "index": release.small.index,
        }
    return summary


def _verified(root: Path, item: ScanFile) -> bytes:
    """Reread at PUT time, so a file changed after validation is never published."""
    raw = _read(root, item.file, "release")
    if len(raw) != item.bytes or hashlib.sha256(raw).hexdigest() != item.sha256:
        raise ExportError("Scan file changed after validation")
    if item.stored_bytes is None:
        return raw
    try:
        return _brotli_copy(root, item, raw, "release")
    except ExportError:
        raise ExportError("Scan file changed after validation") from None


def _headers(item: ScanFile) -> dict[str, str]:
    if item.stored_bytes is not None:
        return JSON_HEADERS | {"content-encoding": "br"}
    return SCAN_BINARY_HEADERS


def _missing_files(store: R2Store, release: Release) -> list[ScanFile]:
    stored = {key for prefix in sorted(SCAN_PREFIXES) for key in store.keys(prefix)}
    missing = []
    for item in release.files:
        if item.key not in stored:
            missing.append(item)
        elif item.stored_bytes is not None:
            # A card list's key hashes the decoded JSON, so it can also name a legacy raw object.
            remote = store.get(item.key)
            if remote is None:
                missing.append(item)
            elif remote.headers != _headers(item) or remote.raw != _verified(
                release.root, item
            ):
                raise ExportError(f"Stored scan card list differs: {item.key}")
    return missing


def upload_scan(
    store: R2Store,
    release: Release,
    *,
    jobs: int = 16,
    progress: Callable[[str], None] | None = None,
) -> dict[str, object]:
    """A failed run leaves the old manifest current; rerunning the same release resumes."""
    if jobs < 1:
        raise ExportError("Upload jobs must be at least 1")
    before = store.get(MANIFEST)
    missing = _missing_files(store, release)
    pool = UploadPool(store, jobs, len(missing), progress)
    pool.sync(
        UploadObject(
            item.key,
            partial(_verified, release.root, item),
            _headers(item),
        )
        for item in missing
    )
    current = (
        before is not None
        and before.raw == release.manifest
        and before.headers == INDEX_HEADERS
    )
    if not current:
        if store.get(MANIFEST) != before:
            raise ExportError("Scan manifest changed during upload")
        if not store.put(
            MANIFEST,
            release.manifest,
            INDEX_HEADERS,
            expected=None if before is None else before.etag,
        ):
            raise ExportError("Scan manifest conditional write failed")
    final = store.get(MANIFEST)
    if final is None or final.raw != release.manifest:
        raise ExportError("Scan manifest read-back differs from this release")
    return {
        "mode": "execute",
        "written_files": pool.written,
        "unchanged_files": len(release.files) - pool.written,
        "manifest": "unchanged" if current else "updated",
        "cdn_verification": "not_checked",
    }
