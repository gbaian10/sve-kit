"""Stored semantic positions cross the actual producer and complete wire reader."""

from dataclasses import replace
from pathlib import Path
from typing import TYPE_CHECKING

import pytest

from sve_carddb.build import create_database
from sve_carddb.contracts.annotations import Annotation, AnnotationSet
from sve_carddb.contracts.four_layer import GlossaryReference, Span, hash_payload
from sve_carddb.core.json import digest, object_value, parse
from sve_carddb.domains.translations.four_layer_storage import write_annotation
from sve_carddb.domains.translations.names.annotations import annotate_name
from sve_carddb.export.media import prepare_media
from sve_carddb.export.reader import Fragment, read_snapshot
from sve_carddb.export.reader_annotations import validate_annotations
from sve_carddb.export.semantics import validate_view
from sve_carddb.export.transport import Batch, Ownership, export_snapshot

from ..support.snapshot_media_fixtures import media_rows
from ..support.snapshot_project_fixtures import TEXT, decisions, populate, schema
from .test_snapshot_project import projected

if TYPE_CHECKING:
    from pydantic import JsonValue


def annotation(unit: str, *, empty: bool = False) -> AnnotationSet:
    occurrences = (
        ()
        if empty
        else (
            Annotation(
                ordinal=0,
                reference=GlossaryReference(kind="glossary", key="term"),
                ranges=(Span(start=0, end=9),),
                bold=True,
            ),
        )
    )
    payload = {
        "recipe": "annotation-v1",
        "text_unit_id": unit,
        "occurrences": [a.model_dump(mode="json") for a in occurrences],
    }
    return AnnotationSet(
        id="ann:" + hash_payload(payload), text_unit_id=unit, occurrences=occurrences
    )


def test_nonempty_original_and_target_annotations_use_complete_new_wire() -> None:
    with create_database(schema(with_annotations=True)) as db:
        with db.transaction():
            populate(db)
            target_text = "Synthetic translation"
            target_unit = "t:zh-Hant:" + digest(target_text.encode())[7:23]
            db.insert(
                "text_unit",
                {
                    "id": target_unit,
                    "lang": "zh-Hant",
                    "text": target_text,
                    "content_hash": digest(target_text.encode()),
                },
            )
            original, translated = annotation(TEXT), annotation(target_unit)
            write_annotation(db, original)
            write_annotation(db, translated)
            db.insert(
                "translation_use_annotation",
                {"use_id": "use", "annotation_set_id": original.id},
            )
            db.insert(
                "translation_annotation",
                {"translation_id": "translation", "annotation_set_id": translated.id},
            )
        view = projected(db)
        assert view.tables["field_annotation"] == [
            {
                "owner": {"kind": "face_revision", "id": "revision"},
                "field": "name",
                "ordinal": None,
                "annotation_set_id": original.id,
            }
        ]
        assert len(view.tables["annotation_set"]) == 2
        assert view.tables["translation"][0]["annotation_set_id"] == translated.id
        assert view.tables["annotation_concept"] == [
            {
                "id": "term",
                "category": "keyword",
                "explanations": [{"kind": "keyword", "id": "keyword"}],
                "card_ids": [],
            }
        ]
        view = replace(view, tables=view.tables | media_rows())
        view = prepare_media(view, None, revision=1).projection
        snapshot = export_snapshot(
            view,
            Ownership.from_database(db, view),
            Batch(
                "preview-20261010T010203Z-0001",
                "2026-10-10T01:02:03Z",
                "2026-10-10",
                ("jp",),
            ),
        )
        assert snapshot.manifest["format_version"] == "4.0.0"
        assert (
            read_snapshot(
                snapshot.manifest,
                {key: blob.raw for key, blob in snapshot.payloads.items()},
            )
            == view.tables
        )
        fixture = object_value(
            parse(
                (
                    Path(__file__).resolve().parents[3]
                    / "tests/fixtures/snapshot-contract/v3/annotated-native.json"
                ).read_bytes()
            )
        )
        assert snapshot.manifest == fixture["manifest"]
        assert {
            key: parse(blob.raw) for key, blob in snapshot.payloads.items()
        } == fixture["payloads"]
        assert view.tables == fixture["expected"]


def test_empty_private_sets_emit_no_public_id_use_or_fragment() -> None:
    with create_database(schema(with_annotations=True)) as db:
        with db.transaction():
            populate(db)
            empty = annotation(TEXT, empty=True)
            write_annotation(db, empty)
            db.insert(
                "translation_use_annotation",
                {"use_id": "use", "annotation_set_id": empty.id},
            )
        view = projected(db)
        assert view.tables["annotation_set"] == []
        assert view.tables["field_annotation"] == []
        assert view.tables["annotation_concept"] == []
        assert view.tables["translation"][0]["annotation_set_id"] is None


def test_card_targets_require_explicit_bindings_and_keep_only_public_cards() -> None:
    with create_database(schema(with_annotations=True)) as db:
        with db.transaction():
            populate(db)
            db.update("glossary_term", {"id": "term"}, {"category": "card_name"})
            annotate_name(db, "use", TEXT, "term")
        baseline = projected(db)
        assert baseline.tables["face_revision"][0]["name_concept_id"] == "term"
        assert baseline.tables["annotation_concept"][0]["card_ids"] == []
        card = str(baseline.tables["card"][0]["id"])
        chosen = replace(
            decisions(), card_name_targets={"term": ("withheld-card", card, card)}
        )
        projection = projected(db, chosen)
        assert projection.tables["annotation_concept"][0]["card_ids"] == [card]
        validate_annotations(projection.tables, ("ja", "zh-Hant"))
        projection = replace(projection, tables=projection.tables | media_rows())
        projection = prepare_media(projection, None, revision=1).projection
        snapshot = export_snapshot(
            projection,
            Ownership.from_database(db, projection),
            Batch(
                "preview-20261010T010203Z-0001",
                "2026-10-10T01:02:03Z",
                "2026-10-10",
                ("jp",),
            ),
        )
        assert (
            read_snapshot(
                snapshot.manifest,
                {key: blob.raw for key, blob in snapshot.payloads.items()},
            )
            == projection.tables
        )


def test_reader_rejects_annotation_uses_outside_source_field_partition() -> None:
    with create_database(schema(with_annotations=True)) as db:
        with db.transaction():
            populate(db)
            original = annotation(TEXT)
            write_annotation(db, original)
            db.insert(
                "translation_use_annotation",
                {"use_id": "use", "annotation_set_id": original.id},
            )
        view = projected(db)
        fragments = [
            Fragment(
                file="",
                table=table,
                value={
                    "owner": {
                        "kind": "home_set" if table == "field_annotation" else "global",
                        "id": "family" if table == "field_annotation" else None,
                    },
                    "partition": "bootstrap",
                    "base": None,
                },
                rows=view.tables[table],
            )
            for table in ("field_annotation", "annotation_set", "annotation_concept")
        ]
        manifest: dict[str, JsonValue] = view.metadata | {
            "languages": ["ja", "zh-Hant"],
            "regions": ["jp"],
        }
        validate_view(view.tables, manifest, fragments)
        for fragment in fragments:
            fragment.value["partition"] = "detail"
            if fragment.table == "annotation_set":
                validate_view(view.tables, manifest, fragments)
            else:
                with pytest.raises(ValueError, match=r"annotation|Annotation"):
                    validate_view(view.tables, manifest, fragments)
            fragment.value["partition"] = "bootstrap"
