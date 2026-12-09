"""Fixed owner and column partitions, derived only from verified logical rows."""

from dataclasses import dataclass
from typing import TYPE_CHECKING

from pydantic import JsonValue

from sve_carddb.contracts.profiles import MEDIA, profile
from sve_carddb.contracts.snapshot import columns, definition
from sve_carddb.core.json import array, object_value, string
from sve_carddb.export.buckets import bucket
from sve_carddb.export.project.source import Source
from sve_carddb.export.semantics import row_key

if TYPE_CHECKING:
    from collections.abc import Mapping

    from sve_carddb.build import Database
    from sve_carddb.export.project import Projection

type Record = dict[str, JsonValue]
type View = dict[str, list[Record]]

CARD_TABLES = frozenset(
    {
        "card",
        "face",
        "face_revision",
        "card_engine_support",
        "mechanic_projection",
        "card_mechanic_coverage",
        "card_related",
        "card_mentioned_by",
        "digital_link",
        "digital_link_coverage",
        "card_voice",
    }
)
PRINT_TABLES = frozenset({"printing", "printing_product", "printing_image"})
ART_TABLES = frozenset({"art", "digital_art_link", "digital_art_coverage"})
IMAGE_TABLES = frozenset({"image_asset", "printing_image", "image_variant"})


@dataclass(frozen=True, order=True)
class Group:
    """One deterministic file group; global IDs use an empty internal sentinel."""

    role: str
    partition: str
    kind: str
    identifier: str
    bucket: int

    @property
    def owner(self) -> Record:
        """Encode the required nullable global owner ID."""
        return {"kind": self.kind, "id": self.identifier or None}


@dataclass(frozen=True)
class Ownership:
    """Build-only printing ownership, never added to public rows."""

    printing_home: Mapping[str, str]

    @classmethod
    def from_database(cls, db: Database, projection: Projection) -> Ownership:
        """Read exact registered homes through the typed SQLite boundary."""
        public = {row["id"] for row in projection.tables["printing"]}
        return cls(
            {
                string(row["id"]): string(row["home_set_id"])
                for row in Source(db).rows("printing", "id,home_set_id")
                if row["id"] in public
            }
        )


class Layout:
    """Indexes for fixed partitioning; no nearest-reference owner inference."""

    def __init__(
        self, view: View, ownership: Ownership, count: int, format_version: str = MEDIA
    ) -> None:
        self.profile = profile(format_version)
        self.view = view
        self.count = count
        self.ownership = ownership
        self.cards = {string(row["id"]): row for row in view["card"]}
        self.faces = {string(row["id"]): row for row in view["face"]}
        self.revisions = {string(row["id"]): row for row in view["face_revision"]}
        self.printings = {string(row["id"]): row for row in view["printing"]}
        self.arts = {string(row["id"]): row for row in view["art"]}
        self.display = (
            {
                string(object_value(item)["revision_id"])
                for row in view["face"]
                for item in array(row["current"])
            }
            | {
                string(display["revision_id"])
                for row in view["face"]
                for raw in array(row["wording"])
                for display in (object_value(object_value(raw)["display"]),)
                if display["revision_id"] is not None
            }
            | {
                string(candidate["revision_id"])
                for row in view["face"]
                for raw in array(row["wording"])
                for entry in array(object_value(raw)["candidates"])
                for candidate in (object_value(entry),)
                if candidate["revision_id"] is not None
            }
        )
        if set(ownership.printing_home) != {row["id"] for row in view["printing"]}:
            raise ValueError("Exact public printing ownership required")
        homes = {row["id"] for row in view["product_family"]}
        if not set(ownership.printing_home.values()) <= homes:
            raise ValueError("Printing home must be a public product family")

    def group(self, table: str, row: Record, partition: str) -> Group:
        """Hash the complete primary entity key and use its registered home."""
        if table == "field_annotation":
            owner = object_value(row["owner"])
            if owner["kind"] == "face_revision":
                return self.group(
                    "face_revision", self.revisions[string(owner["id"])], partition
                )
            if owner["kind"] == "printing_face":
                return self.group(
                    "printing", self.printings[string(owner["id"])], partition
                )
        identifier = ""
        key: list[JsonValue]
        if table in PRINT_TABLES:
            entity = string(row["id" if table == "printing" else "printing_id"])
            identifier = self.ownership.printing_home[entity]
            key = [entity]
        elif table in ART_TABLES:
            entity = string(row["id" if table == "art" else "art_id"])
            identifier = string(
                self.cards[string(self.arts[entity]["card_id"])]["home_set_id"]
            )
            key = [entity]
        elif table in CARD_TABLES:
            entity = string(
                row["id"]
                if table == "card"
                else self.faces[string(row["face_id"])]["card_id"]
                if table == "face_revision"
                else row["from_card_id"]
                if table == "card_related"
                else row["card_id"]
            )
            identifier = string(self.cards[entity]["home_set_id"])
            key = [entity]
        elif table in {
            "image_asset",
            "image_variant",
        }:
            key = [row["id" if table == "image_asset" else "image_id"]]
        else:
            key = [
                row[string(field)]
                for field in array(definition(table)["x-primary-key"])
            ]
        role = (
            "images"
            if table in IMAGE_TABLES
            else "bootstrap"
            if partition == "bootstrap"
            else "text"
        )
        return Group(
            role,
            partition,
            "home_set" if identifier else "global",
            identifier,
            bucket(key, self.count),
        )

    def field_partition(self, row: Record) -> str:
        """An annotation use stays beside its exact original field, including history."""
        owner = object_value(row["owner"])
        kind = owner["kind"]
        if kind == "face_revision":
            if owner["id"] not in self.display:
                return "history"
            return "bootstrap" if row["field"] == "name" else "detail"
        return (
            "bootstrap"
            if kind in {"keyword", "vocabulary", "product", "product_family"}
            else "detail"
        )

    def record(self, table: str, row: Record, partition: str, index: int) -> Record:
        """Split each public value exactly once, including permanent face ordinals."""
        if table == "printing":
            if partition == "bootstrap":
                return row | {
                    "faces": [
                        {
                            field: object_value(item)[field]
                            for field in columns("PrintingFaceBootstrap")
                        }
                        for item in array(row["faces"])
                    ]
                }
            return {
                "row_index": index,
                "faces": [
                    {
                        "face_ordinal": self.faces[
                            string(object_value(item)["face_id"])
                        ]["ordinal"]
                    }
                    | {
                        field: object_value(item)[field]
                        for field in columns("PrintingFaceDetail")
                        if field != "face_ordinal"
                    }
                    for item in array(row["faces"])
                ],
            }
        if table == "face_revision" and partition != "history":
            names = columns("face_revision_" + partition)
            return (
                {field: row[field] for field in names if field != "row_index"}
                | {
                    "translations": [
                        item
                        for item in array(row["translations"])
                        if (object_value(item)["field"] == "name")
                        == (partition == "bootstrap")
                    ]
                }
                | ({"row_index": index} if partition == "detail" else {})
            )
        return row.copy()


def references(value: JsonValue) -> tuple[set[str], set[str]]:
    """Find bootstrap text/translation closure without following optional history."""
    texts: set[str] = set()
    translations: set[str] = set()
    if isinstance(value, dict):
        for field, item in value.items():
            if item is not None and field.endswith("_unit_id"):
                texts.add(string(item))
            if item is not None and field == "translation_id":
                translations.add(string(item))
            nested_texts, nested_translations = references(item)
            texts |= nested_texts
            translations |= nested_translations
    elif isinstance(value, list):
        for item in value:
            nested_texts, nested_translations = references(item)
            texts |= nested_texts
            translations |= nested_translations
    return texts, translations


def _key(row: Record, fields: list[str]) -> tuple[tuple[int, int | str | bytes], ...]:
    return tuple(row_key(row[field]) for field in fields)


def ordered(table: str, rows: list[Record]) -> list[Record]:
    """Fix the complete PK order before interpreting positional detail indices."""
    fields = [string(item) for item in array(definition(table)["x-primary-key"])]
    keys = [_key(row, fields) for row in rows]
    if len(set(keys)) != len(keys):
        raise ValueError("Duplicate public primary key")
    return sorted(rows, key=lambda row: _key(row, fields))


def concept_references(row: Record) -> set[str]:
    """Collect annotation concepts while leaving vocabulary in the shared catalog."""
    result: set[str] = set()
    for raw in array(row["occurrences"]):
        reference = object_value(object_value(raw)["reference"])
        if reference["kind"] != "vocabulary":
            result.add(
                string(
                    reference["term_id"]
                    if reference["kind"] == "card_name"
                    else reference["key"]
                )
            )
    return result
