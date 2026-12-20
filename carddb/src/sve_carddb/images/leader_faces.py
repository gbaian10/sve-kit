"""Match head measurements to exact source versions without opening any bitmaps."""

from typing import TYPE_CHECKING, Annotated, Literal

from pydantic import Field, JsonValue, ValidationError, field_validator

from sve_carddb.core.authored import read
from sve_carddb.core.json import integer, object_value, string
from sve_carddb.core.models import Hash, RecordData
from sve_carddb.core.regions import Region
from sve_carddb.images.assets import image_binding_id
from sve_carddb.images.crops import HexHash, Nonnegative, Positive, image_source_key
from sve_carddb.ingest.archive.source_archive import source_version_id

if TYPE_CHECKING:
    from collections.abc import Mapping
    from pathlib import Path

FILE = "images/leader-faces.yaml"
type Row = dict[str, JsonValue]
type Labels = Mapping[tuple[str, str], tuple[str, str]]


def _ppm(pixels: int, size: int) -> int:
    return (pixels * 1_000_000 + size // 2) // size


class LeaderFace(RecordData):
    source_key: Hash
    source_sha256: HexHash
    x: Nonnegative
    y: Nonnegative
    radius: Positive
    head_percent: Annotated[int, Field(ge=1, le=100)] = 76
    region: Region
    card_no: str
    note: str | None = None

    @field_validator("card_no", "note")
    @classmethod
    def _nonblank(cls, value: str | None) -> str:
        if value is None or not value.strip():
            raise ValueError("Expected nonblank leader annotation")
        return value

    def label(self) -> Row:
        """Keep source pins and review labels in private diagnostics."""
        return {
            "source_key": self.source_key,
            "source_sha256": self.source_sha256,
            "region": self.region,
            "card_no": self.card_no,
        }

    def portrait(self, width: int, height: int) -> Row:
        """Scale each axis independently because public variants round their dimensions."""
        if self.x >= width or self.y >= height or self.radius > min(width, height):
            raise ValueError(
                f"Leader head outside source: {self.card_no} {self.source_key}"
            )
        if self.radius * 200 > min(width, height) * self.head_percent and not self.note:
            raise ValueError(
                f"Oversized leader crop requires a note: {self.card_no} {self.source_key}"
            )
        return {
            "x_ppm": _ppm(self.x, width),
            "y_ppm": _ppm(self.y, height),
            "radius_x_ppm": _ppm(self.radius, width),
            "radius_y_ppm": _ppm(self.radius, height),
            "head_percent": self.head_percent,
        }


class LeaderFaces(RecordData):
    format: Literal[1]
    kind: Literal["leader_face_centers"]
    records: tuple[LeaderFace, ...]

    @field_validator("format", mode="before")
    @classmethod
    def _format(cls, value: object) -> object:
        if type(value) is not int:
            raise ValueError("Leader face format must be an integer")
        return value


def load_leader_faces(authored: Path) -> tuple[LeaderFace, ...]:
    """Validate every row, including preserved measurements of older images."""
    _, content = read(authored / FILE, root=authored)
    try:
        records = LeaderFaces.model_validate_json(content).records
    except ValidationError as error:
        details = "; ".join(
            ".".join(map(str, issue["loc"])) + ":" + issue["type"]
            for issue in error.errors(include_input=False, include_context=False)
        )
        raise ValueError("Invalid leader face fields: " + details) from None
    if len({(r.source_key, r.source_sha256) for r in records}) != len(records):
        raise ValueError("Duplicate leader face source key and hash")
    return records


def leader_portraits(
    authored: Path, tables: dict[str, list[Row]], labels: Labels
) -> tuple[Row, Row]:
    """Reproduce the image producer's binding to verify both the URL and the raw hash."""
    records = load_leader_faces(authored)
    by_key: dict[str, list[LeaderFace]] = {}
    for record in records:
        by_key.setdefault(record.source_key, []).append(record)
    assets = {string(row["id"]): row for row in tables["image_asset"]}
    images = {
        (string(row["printing_id"]), string(row["face_id"])): assets[
            string(row["image_id"])
        ]
        for row in tables["printing_image"]
        if (row["printing_id"], row["face_id"]) in labels
    }
    applied: set[LeaderFace] = set()
    mismatches: list[JsonValue] = []
    missing: list[str] = []
    portraits: Row = {}
    for (printing, face), (region, number) in sorted(labels.items()):
        asset = images[printing, face]
        key = image_source_key(region, string(asset["source_url"]))
        src = string(asset["source_src_raw"])
        match = next(
            (
                r
                for r in by_key.get(key, ())
                if image_binding_id(
                    source_version_id(key, "sha256:" + r.source_sha256), src
                )
                == asset["id"]
            ),
            None,
        )
        if match is None:
            unfetched = " (image not fetched)" if asset["width"] is None else ""
            missing.append(f"{region} {number} source_key={key}{unfetched}")
            continue
        applied.add(match)
        if (match.region, match.card_no) != (region, number):
            mismatches.append(
                match.label() | {"printing_id": printing, "face_id": face}
            )
        object_value(portraits.setdefault(printing, {}))[face] = match.portrait(
            integer(asset["width"]), integer(asset["height"])
        )
    if missing:
        raise ValueError(f"Missing or stale {FILE}: " + "; ".join(missing))
    return portraits, {
        "applied_source_images": len(applied),
        "unused": [r.label() for r in records if r not in applied],
        "annotation_mismatches": mismatches,
    }
