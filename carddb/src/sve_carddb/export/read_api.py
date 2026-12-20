"""Read and verify public snapshot closures and related publication metadata."""

import re
import stat
from dataclasses import dataclass, field
from pathlib import Path
from tempfile import TemporaryDirectory
from typing import TYPE_CHECKING, Literal

from jsonschema import ValidationError as SchemaError

from sve_carddb.contracts.profiles import DEPENDENCY_PROFILES, MEDIA, profile
from sve_carddb.contracts.snapshot import definition, validate
from sve_carddb.core.compression import verify_brotli
from sve_carddb.core.json import (
    array,
    canonical,
    digest,
    integer,
    object_value,
    parse,
    string,
)
from sve_carddb.export import construction_index
from sve_carddb.export.battle_input import BattleInputs, build_battle_inputs
from sve_carddb.export.image_scope import ImageScope
from sve_carddb.export.image_upload import (
    IMAGE_KEY,
    ImageInventory,
    ImageObject,
    ImageUpload,
)
from sve_carddb.export.media_urls import display_url
from sve_carddb.export.publication import require_preview
from sve_carddb.export.reader import (
    INDEX_FORMAT,
    PayloadIntegrityError,
    SnapshotCompatibilityError,
    incompatibility,
    join_payloads,
    read_snapshot,
    require_index_format,
    validate_manifest,
    verify_payload_bytes,
)

if TYPE_CHECKING:
    from collections.abc import Callable

    from pydantic import JsonValue

    from sve_carddb.export.reader import Row

type Release = Literal["current", "previous"]

# JSON boundary helpers are part of the public reader contract for remote index consumers.
__all__ = [
    "CONSTRUCTION_KEY",
    "IMAGE_KEY",
    "INDEX",
    "JSON_KEY",
    "POINTER",
    "BattleInputs",
    "Export",
    "ExportError",
    "ImageFile",
    "ImageInventory",
    "ImageObject",
    "ImageScope",
    "ImageUpload",
    "Member",
    "Release",
    "Snapshot",
    "SnapshotFileError",
    "SnapshotValidationError",
    "UnsupportedSnapshotError",
    "array",
    "canonical",
    "closure",
    "construction_keys",
    "current_image_keys",
    "digest",
    "directory",
    "download_snapshot",
    "image_files",
    "integer",
    "load_battle_inputs",
    "load_export",
    "load_image_scope",
    "load_image_upload",
    "load_published_snapshot",
    "load_snapshot",
    "object_value",
    "parse",
    "read_image_inventory",
    "read_index",
    "read_member",
    "retained_manifest",
    "string",
    "validate_index",
    "verify_brotli",
]

POINTER = "snapshots/preview/current.json"
INDEX = "snapshots/versions/index.json"
JSON_KEY = re.compile(r"snapshots/(?:blobs|manifests)/[0-9a-f]{64}\.json(?:\.br)?\Z")
CONSTRUCTION_KEY = re.compile(r"construction/[0-9a-f]{64}/(?:jp|en)\.json\Z")
_MANIFEST_HASH = re.compile(r"sha256:[0-9a-f]{64}\Z")
_FORMAT_VERSION = re.compile(r"[0-9]{1,16}(?:\.[0-9]{1,16}){2}")
_DATA_VERSION = re.compile(string(definition("DataVersion")["pattern"]))
_ENTRY = (
    "data_version",
    "published_at",
    "format_version",
    "required_capabilities",
    "engine_support_target",
)


class ExportError(ValueError):
    """A redacted local contract or publication error safe for operator logs."""


class UnsupportedSnapshotError(ExportError):
    """The reader cannot handle the snapshot format or its requirements."""


class SnapshotFileError(ExportError):
    """A required file is missing, inaccessible, or fails byte integrity checks."""


class SnapshotValidationError(ExportError):
    """Snapshot metadata or content violates the public contract."""


def read_member(root: Path, key: str) -> bytes:
    """Reject symlinks and special files before reading a public member."""
    if key.startswith("/") or ".." in key.split("/"):
        raise ExportError("Invalid public member key")
    target = root / key
    if target.resolve() != target or not stat.S_ISREG(target.lstat().st_mode):
        raise ExportError("Public member is not a regular non-symlink file")
    return target.read_bytes()


@dataclass(frozen=True, repr=False)
class Member:
    key: str
    raw: bytes
    encoding: str | None = None


@dataclass(frozen=True)
class ImageFile:
    key: str
    url: str
    bytes: int


@dataclass(frozen=True, repr=False)
class Export:
    """One manifest's JSON bytes in memory; images are requirements, never read here."""

    root: Path
    entry: dict[str, JsonValue]
    members: tuple[Member, ...]
    images: tuple[ImageFile, ...]
    # Outside the manifest closure: found by the manifest hash (docs/schema/export/construction-index.md).
    construction: tuple[Member, ...]


def directory(root: Path) -> None:
    """Keep explicit input paths from following symlink aliases."""
    if not root.is_absolute() or root.resolve() != root or not root.is_dir():
        raise SnapshotFileError("Explicit existing non-symlink directory required")


def construction_keys(
    manifest_sha256: str, regions: list[JsonValue]
) -> tuple[str, ...]:
    """Where each region's construction index of one snapshot lives."""
    hexdigest = manifest_sha256.removeprefix("sha256:")
    return tuple(
        f"construction/{hexdigest}/{string(region)}.json" for region in regions
    )


def closure(manifest_path: str, manifest: dict[str, JsonValue]) -> set[str]:
    """Changes.from is an identifier, never a recursively retained manifest."""
    if (
        not JSON_KEY.fullmatch(manifest_path)
        or not manifest_path.startswith("snapshots/manifests/")
        or not manifest_path.endswith(".json")
    ):
        raise ExportError("Invalid public manifest path")
    keys = {manifest_path}
    for row in _descriptions(manifest):
        path = string(row["path"])
        keys.add(path)
        encodings = object_value(row["compressed_bytes"])
        if encodings["br"] is not None:
            keys.add(path + ".br")
    return keys


def image_files(tables: dict[str, list[Row]]) -> tuple[ImageFile, ...]:
    """Permanent keys and versioned URLs of every displayable size, never a hash path."""
    prints = {string(r["id"]): r for r in tables["printing"]}
    faces = {string(r["id"]): r for r in tables["face"]}
    sizes = {
        (string(r["image_id"]), string(r["size_key"])): r
        for r in tables["image_variant"]
    }
    result: dict[str, ImageFile] = {}
    for row in tables["printing_image"]:
        for raw in array(row["variants"]):
            variant = object_value(raw)
            size = string(variant["size_key"])
            url = display_url(
                prints[string(row["printing_id"])],
                faces[string(row["face_id"])],
                row,
                size,
            )
            if url is None:
                raise ExportError("Unavailable media cannot list display variants")
            key = url.split("?", 1)[0]
            if key in result or not IMAGE_KEY.fullmatch(key):
                raise ExportError("Duplicate or invalid permanent image key")
            result[key] = ImageFile(
                key, url, integer(sizes[string(row["image_id"]), size]["bytes"])
            )
    return tuple(result[k] for k in sorted(result))


def load_export(root: Path) -> Export:
    """Validate the pointer's whole public JSON closure before credentials or HTTP."""
    path, raw, manifest, members, tables = _verified(root)
    hashed = digest(raw)
    return Export(
        root,
        {k: manifest[k] for k in _ENTRY}
        | {"manifest_path": path, "manifest_sha256": hashed},
        members,
        image_files(tables),
        _construction(root, hashed, manifest),
    )


def _construction(
    root: Path, manifest_sha256: str, manifest: dict[str, JsonValue]
) -> tuple[Member, ...]:
    try:
        return _construction_members(root, manifest_sha256, manifest)
    except ExportError:
        raise
    except ValueError, OSError, KeyError, TypeError:
        raise ExportError("Construction index validation failed") from None


def _construction_members(
    root: Path, manifest_sha256: str, manifest: dict[str, JsonValue]
) -> tuple[Member, ...]:
    """Each region's index must exist, be canonical and name this snapshot and region."""
    found: list[Member] = []
    regions = array(manifest["regions"])
    for key, region in zip(
        construction_keys(manifest_sha256, regions), regions, strict=True
    ):
        try:
            raw = read_member(root, key)
        except FileNotFoundError:
            raise ExportError("Export lacks a construction index") from None
        value = object_value(parse(raw))
        snapshot = object_value(value["snapshot"])
        if (
            canonical(value) != raw
            or integer(value["construction_index_format"]) != construction_index.FORMAT
            or value["region"] != region
            or snapshot["manifest_sha256"] != manifest_sha256
            or string(snapshot["data_version"]) != manifest["data_version"]
        ):
            raise ExportError("Construction index differs from its snapshot")
        found.append(Member(key, raw))
    return tuple(found)


@dataclass(frozen=True, repr=False)
class Snapshot:
    """The pointer's verified manifest and its joined logical rows."""

    manifest: dict[str, JsonValue]
    manifest_sha256: str
    tables: dict[str, list[Row]]
    trigger_icons: Row = field(default_factory=dict)


def load_snapshot(root: Path) -> Snapshot:
    """Read an offline preview, including its declared Brotli representations."""
    _path, raw, manifest, members, tables = _verified(root)
    return _snapshot(raw, manifest, members, tables)


def load_published_snapshot(root: Path, *, version: Release = "current") -> Snapshot:
    """Read current or previous from a local copy of the public version index and JSON."""
    _snapshot_directory(root)
    return _published_snapshot(lambda key: _read_local(root, key), version)


def download_snapshot(
    root: Path, fetch: Callable[[str], bytes], *, version: Release = "current"
) -> Snapshot:
    """Fetch one release's JSON into a new directory and return its verified rows.

    The callback receives public keys relative to the CDN root and returns decoded
    HTTP response bytes. It owns request headers, timeouts, and retry policy.
    """
    _snapshot_directory(root.parent)
    if root.exists() or root.is_symlink():
        raise SnapshotFileError("Download requires a new snapshot directory")
    try:
        with TemporaryDirectory(dir=root.parent) as temporary:
            staging = Path(temporary)
            snapshot = _published_snapshot(
                lambda key: _download_member(staging, fetch, key), version
            )
            _file_call(
                "Cannot move the verified snapshot into place", staging.rename, root
            )
    except OSError:
        pass
    else:
        return snapshot
    raise SnapshotFileError("Cannot prepare or close the snapshot download directory")


def _download_member(staging: Path, fetch: Callable[[str], bytes], key: str) -> bytes:
    raw = _fetch_member(fetch, key)
    target = staging / key
    try:
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(raw)
    except OSError:
        pass
    else:
        return raw
    raise SnapshotFileError("Cannot write snapshot member: " + key)


def _fetch_member(fetch: Callable[[str], bytes], key: str) -> bytes:
    try:
        return fetch(key)
    except Exception:  # ruff: ignore[catch-exception-or-base-exception, try-except-pass] -- transport exceptions can include credentials
        pass
    raise SnapshotFileError("Cannot fetch snapshot member: " + key)


def _snapshot(
    raw: bytes, manifest: Row, members: tuple[Member, ...], tables: dict[str, list[Row]]
) -> Snapshot:
    icons: Row = {}
    if manifest["format_version"] in DEPENDENCY_PROFILES:
        programs = next(
            row
            for row in map(object_value, array(manifest["files"]))
            if row["role"] == "programs"
        )
        attachment = next(
            member.raw for member in members if member.key == programs["path"]
        )
        icons = object_value(object_value(parse(attachment))["trigger_icons"])
    return Snapshot(manifest, digest(raw), tables, icons)


def load_battle_inputs(
    root: Path, region: str, *, published: bool = False
) -> BattleInputs:
    """Build native bytes and reference bindings from the same verified public closure."""
    snapshot = load_snapshot(root)
    try:
        return build_battle_inputs(snapshot, region, published=published)
    except ValueError:
        raise ExportError("Battle snapshot projection is unavailable") from None


def _verified(
    root: Path,
) -> tuple[str, bytes, dict[str, JsonValue], tuple[Member, ...], dict[str, list[Row]]]:
    _snapshot_directory(root)

    def read(key: str) -> bytes:
        return _read_local(root, key)

    path, hashed = _check_content(
        "Invalid preview pointer", _preview_ref, read(POINTER)
    )
    raw, manifest = _read_manifest(read, path, hashed)
    _check_content(
        "Invalid preview snapshot version or regions",
        require_preview,
        manifest,
        regions=tuple(map(string, array(manifest["regions"]))),
    )
    compressed_manifest = (root / (path + ".br")).exists()
    members, tables = _load(read, manifest, include_brotli=True)
    manifest_members = _encoded(read, path, raw, br=compressed_manifest)
    return (
        path,
        raw,
        manifest,
        tuple(sorted(members + manifest_members, key=lambda m: m.key)),
        tables,
    )


def _preview_ref(raw: bytes) -> tuple[str, str]:
    pointer = object_value(parse(raw))
    if set(pointer) != {"manifest_path", "manifest_sha256"}:
        raise SnapshotValidationError("Invalid preview pointer")
    return string(pointer["manifest_path"]), string(pointer["manifest_sha256"])


def _published_snapshot(read: Callable[[str], bytes], version: Release) -> Snapshot:
    if version not in {"current", "previous"}:
        raise SnapshotValidationError("Snapshot version must be current or previous")
    index = read_index(read(INDEX))
    if index[version] is None:
        raise SnapshotFileError("No previous snapshot in the public version index")
    entry = object_value(index[version])
    if (reason := incompatibility(entry)) is not None:
        raise UnsupportedSnapshotError(
            f"Index admission rejected {version} (index_format={INDEX_FORMAT}): {reason}"
        )
    path = string(entry["manifest_path"])
    hashed = string(entry["manifest_sha256"])
    raw, manifest = _read_manifest(read, path, hashed)
    if any(manifest[key] != entry[key] for key in _ENTRY):
        raise SnapshotValidationError("Manifest differs from its index entry")
    members, tables = _load(read, manifest, include_brotli=False)
    return _snapshot(raw, manifest, members, tables)


def _load(
    read: Callable[[str], bytes], manifest: Row, *, include_brotli: bool
) -> tuple[tuple[Member, ...], dict[str, list[Row]]]:
    members: dict[str, Member] = {}
    blobs: dict[str, bytes] = {}
    changes_ref = (
        object_value(manifest["changes_ref"])
        if manifest["changes_ref"] is not None
        else None
    )
    file_paths = {
        string(object_value(file)["path"]) for file in array(manifest["files"])
    }
    descriptions = _check_content(
        "Invalid snapshot file descriptions", _descriptions, manifest
    )
    for row in descriptions:
        # The change summary is outside the joined row payloads.
        is_changes_ref = (
            changes_ref is not None
            and string(row["path"]) == string(changes_ref["path"])
            and string(row["path"]) not in file_paths
        )
        path = string(row["path"])
        if path not in blobs:
            blobs[path] = read(path)
        raw = blobs[path]
        if is_changes_ref:
            _check_content(
                "Invalid snapshot changes file", verify_payload_bytes, row, raw
            )
            if manifest["format_version"] in DEPENDENCY_PROFILES:
                value = _check_content(
                    "Invalid snapshot changes JSON: " + path, parse, raw
                )
                _check_content(
                    "Invalid snapshot changes content: " + path,
                    validate,
                    "Changes",
                    value,
                    string(manifest["format_version"]),
                )
        if include_brotli:
            encoded = _blob_representations(read, row, raw)
        else:
            encoded = (Member(path, raw),)
        members.update((item.key, item) for item in encoded)
    payloads = {
        string(f["key"]): blobs[string(f["path"])]
        for f in map(object_value, array(manifest["files"]))
    }
    tables = _check_content(
        "Snapshot payload content failed validation", join_payloads, manifest, payloads
    )
    return tuple(members[k] for k in sorted(members)), tables


def _read_manifest(
    read: Callable[[str], bytes], path: str, hashed: str
) -> tuple[bytes, Row]:
    if not _MANIFEST_HASH.fullmatch(hashed) or path != _manifest_path(hashed):
        raise SnapshotValidationError("Manifest path differs from its SHA-256")
    raw = read(path)
    if digest(raw) != hashed:
        raise SnapshotFileError("Manifest hash mismatch: " + path)
    manifest = _check_content(
        "Snapshot manifest failed validation: " + path, _parse_manifest, raw
    )
    return raw, manifest


def _parse_manifest(raw: bytes) -> Row:
    manifest = object_value(parse(raw))
    if canonical(manifest) != raw:
        raise ValueError("Noncanonical snapshot manifest")
    try:
        validate_manifest(manifest)
    except SchemaError as error:
        format_version = _version_label(manifest.get("format_version"), _FORMAT_VERSION)
        data_version = _version_label(manifest.get("data_version"), _DATA_VERSION)
        failure = SnapshotValidationError(
            "Snapshot manifest failed validation "
            f"(format_version={format_version}, data_version={data_version}): {error.message}"
        )
    else:
        return manifest
    raise failure


def _version_label(value: JsonValue, pattern: re.Pattern[str]) -> str:
    return (
        value if isinstance(value, str) and pattern.fullmatch(value) else "unavailable"
    )


def _manifest_path(hashed: str) -> str:
    return "snapshots/manifests/" + hashed[7:] + ".json"


def _blob_representations(
    read: Callable[[str], bytes], row: Row, raw: bytes
) -> tuple[Member, ...]:
    path = string(row["path"])
    br_size = object_value(row["compressed_bytes"])["br"]
    encoded = _encoded(read, path, raw, br=br_size is not None)
    if br_size is not None and len(encoded[-1].raw) != br_size:
        raise SnapshotFileError("Brotli length mismatch: " + path + ".br")
    return encoded


def _descriptions(manifest: dict[str, JsonValue]) -> list[dict[str, JsonValue]]:
    rows = [object_value(x) for x in array(manifest["files"])]
    if manifest["changes_ref"] is not None:
        rows.append(object_value(manifest["changes_ref"]))
    for row in rows:
        if (
            string(row["path"])
            != "snapshots/blobs/" + string(row["sha256"])[7:] + ".json"
        ):
            raise ExportError("Invalid immutable payload path")
    return rows


def _encoded(
    read: Callable[[str], bytes], path: str, raw: bytes, *, br: bool
) -> tuple[Member, ...]:
    plain = Member(path, raw)
    if not br:
        return (plain,)
    encoded = read(path + ".br")
    try:
        verify_brotli(encoded, raw)
    except ValueError:
        pass
    else:
        return (plain, Member(path + ".br", encoded, "br"))
    raise SnapshotFileError("Invalid Brotli representation: " + path + ".br")


def _check_content[T, **P](
    message: str, check: Callable[P, T], /, *args: P.args, **kwargs: P.kwargs
) -> T:
    try:
        return check(*args, **kwargs)
    except PayloadIntegrityError as error:
        failure: ExportError = SnapshotFileError(str(error))
    except SnapshotCompatibilityError as error:
        failure = UnsupportedSnapshotError(str(error))
    except SnapshotFileError, SnapshotValidationError, UnsupportedSnapshotError:
        raise
    except ValueError, KeyError, TypeError, RecursionError, SchemaError:
        failure = SnapshotValidationError(message)
    # The original error can contain rejected input, even in a chained traceback.
    raise failure


def _file_call[T, **P](
    message: str, access: Callable[P, T], /, *args: P.args, **kwargs: P.kwargs
) -> T:
    try:
        return access(*args, **kwargs)
    except OSError:
        pass
    raise SnapshotFileError(message)


def _snapshot_directory(root: Path) -> None:
    _file_call(
        "Explicit existing non-symlink snapshot directory required", directory, root
    )


def _read_local(root: Path, key: str) -> bytes:
    try:
        return read_member(root, key)
    except OSError, ExportError:
        pass
    raise SnapshotFileError("Cannot read snapshot member: " + key)


def validate_index(value: dict[str, JsonValue]) -> None:
    """Validate the public current/previous version index shape."""
    try:
        require_index_format(value)
    except SnapshotCompatibilityError as error:
        failure = UnsupportedSnapshotError(str(error))
    else:
        validate("Index", value, MEDIA)
        return
    raise failure


def read_index(raw: bytes) -> dict[str, JsonValue]:
    """Read canonical version index bytes independently of transport metadata."""
    return _check_content("Invalid public version index", _parse_index, raw)


def _parse_index(raw: bytes) -> Row:
    value = object_value(parse(raw))
    if type(value.get("index_format")) is not int:
        detail = "invalid field" if "index_format" in value else "missing field"
        raise SnapshotValidationError(
            f"Invalid public version index: {detail} index_format"
        )
    try:
        validate_index(value)
    except SchemaError as error:
        failure = SnapshotValidationError(
            f"Invalid public version index (index_format={INDEX_FORMAT}): {error.message}"
        )
    else:
        if raw != canonical(value):
            raise SnapshotValidationError("Version index is not canonical")
        return value
    raise failure


def retained_manifest(raw: bytes, entry: dict[str, JsonValue]) -> dict[str, JsonValue]:
    """Verify retained publication metadata without revalidating card data fields."""
    validate("IndexEntry", entry)
    if digest(raw) != entry["manifest_sha256"]:
        raise ExportError("Retained manifests must be intact")
    manifest = object_value(parse(raw))
    try:
        selected = profile(string(manifest["format_version"]))
    except ValueError:
        raise ExportError("Unsupported retained snapshot format") from None
    properties = object_value(definition("Manifest", selected.version)["properties"])
    if manifest.keys() - properties.keys():
        raise ExportError("Retained manifest has unexpected fields")
    path = string(entry["manifest_path"])
    if (
        raw != canonical(manifest)
        or path
        != "snapshots/manifests/" + string(entry["manifest_sha256"])[7:] + ".json"
        or any(manifest[k] != entry[k] for k in _ENTRY)
    ):
        raise ExportError("Manifest differs from its index entry")
    closure(path, manifest)
    # Retained data was validated at publication; only its transport envelope is stable.
    for row in _descriptions(manifest):
        length = object_value(row["compressed_bytes"])["br"]
        if (
            re.fullmatch(r"sha256:[0-9a-f]{64}", string(row["sha256"])) is None
            or integer(row["bytes"]) <= 0
            or (length is not None and integer(length) <= 0)
        ):
            raise ExportError("Invalid retained manifest file description")
    return manifest


def current_image_keys(
    manifest: dict[str, JsonValue], payloads: dict[str, bytes]
) -> set[str]:
    """Images follow current only; callers supply verified retained payload bytes."""
    return {item.key for item in image_files(read_snapshot(manifest, payloads))}


def load_image_upload(path: Path) -> ImageUpload:
    """Read a content-addressed producer description without opening any bitmap."""
    try:
        directory(path.parent)
        raw = read_member(path.parent, path.name)
        result = ImageUpload.model_validate_json(raw)
    except ValueError, OSError:
        raise ExportError("Invalid image upload description") from None
    if raw != result.content() or path.name != digest(raw)[7:] + ".json":
        raise ExportError("Invalid image upload description")
    return result


def read_image_inventory(raw: bytes) -> ImageInventory:
    """Reject damaged or unknown control metadata instead of treating it as empty."""
    try:
        result = ImageInventory.model_validate_json(raw)
    except ValueError:
        raise ExportError("Invalid image upload inventory") from None
    if raw != result.content():
        raise ExportError("Invalid image upload inventory")
    return result


def load_image_scope(path: Path, description: ImageUpload) -> ImageScope:
    """Validate exact upload membership through the public producer boundary."""
    try:
        directory(path.parent)
        raw = read_member(path.parent, path.name)
        result = ImageScope.model_validate_json(raw)
        if raw != result.content() or path.name != digest(raw)[7:] + ".json":
            raise ValueError("Image scope is not content addressed")  # ruff: ignore[raise-within-try] -- wrap all untrusted scope failures in the public error type
        result.require_upload(description)
    except ValueError, OSError:
        raise ExportError("Invalid image scope manifest") from None
    return result
