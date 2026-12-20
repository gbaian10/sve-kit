"""Current name rules keep own-source eligibility without review receipts."""

import shutil
from dataclasses import replace
from typing import TYPE_CHECKING

import pytest
from pydantic import JsonValue

from sve_carddb.build import create_database
from sve_carddb.build.t1 import compile_build
from sve_carddb.contracts.four_layer import CardNameReference, Span
from sve_carddb.core.json import canonical, digest, object_value, parse
from sve_carddb.core.provenance import BuildContext
from sve_carddb.domains.digital.name_policies.application import Inputs, populate
from sve_carddb.domains.digital.name_policies.projection import (
    apply,
    materialize,
    prepare,
)
from sve_carddb.domains.registry.storage import read_yaml
from sve_carddb.domains.translations.four_layer_labels import labels
from sve_carddb.domains.translations.four_layer_storage import read_annotation
from sve_carddb.domains.translations.glossary.importer import populate_glossary
from sve_carddb.domains.translations.glossary.records import (
    AssignmentData,
    AssignmentRecord,
    ChoiceRecord,
    TermRecord,
)
from sve_carddb.domains.translations.inputs import Inputs as TranslationInputs
from sve_carddb.domains.translations.models import PrintingOwner, RevisionOwner
from sve_carddb.domains.translations.names.resolve import prepare as prepare_names
from sve_carddb.domains.translations.names.sources import NameOwner, name_source

from ...support.adoption_fixtures import commit
from ...support.database_template import DatabaseTemplate
from ...support.digital_name_policy_fixtures import NAMES
from ...support.name_application_fixtures import (
    ApplicationCase,
    application_case,
    printed_owner,
)
from ...support.translation_fixtures import choice, name_term, write

RUNTIME: tuple[str, ...] = ()


if TYPE_CHECKING:
    from pathlib import Path


@pytest.fixture(scope="module")
def base_case(tmp_path_factory: pytest.TempPathFactory) -> ApplicationCase:
    return application_case(tmp_path_factory.mktemp("current-names"))


def current_case(  # ruff: ignore[too-many-locals,too-many-parameters] -- one synthetic fixture composes policy, glossary, publication and schema inputs
    case: ApplicationCase,
    root: Path,
    *,
    excluded: bool = False,
    ambiguous: bool = False,
    choice_text: str | None = None,
    override: bool = False,
    frozen_source: bool = False,
) -> ApplicationCase:
    shutil.copytree(case.fixture.root, root)
    base = root / "authored/digital/policies"
    document = object_value(read_yaml(base / "names.yaml"))
    content = object_value(document["content"])
    content["excluded_names"] = (
        [
            {
                "source_lang": "ja",
                "source_name_hash": digest(b"Synthetic card"),
                "reason": "Synthetic exclusion",
            }
        ]
        if excluded
        else []
    )
    if override:
        with case.database.copy() as db:
            owner = str(db.rows("face_revision")[0].values["id"])
        content["name_overrides"] = [
            {
                "owner": {"kind": "face_revision", "revision_id": owner},
                "source_hash": digest(b"Synthetic card"),
                "term_id": "term:name.test",
            }
        ]
    policy: dict[str, JsonValue] = {
        "format": 2,
        "kind": "digital_name_policy",
        "policy_id": NAMES,
        "purpose": "names",
        "content": content,
        "origin": "official",
        "low_confidence": False,
        "note": "",
    }
    (base / "names.yaml").write_bytes(canonical(policy))
    values: list[dict[str, JsonValue]] = []
    for identifier in ["name.test", "name.other"] if ambiguous else ["name.test"]:
        raw = name_term(identifier)
        if frozen_source:
            ref = case.fixture.owner().name_ref
            assert ref is not None
            object_value(raw["data"]).update(
                source_ref=ref.model_dump(mode="json"),
                authored_source_ja=None,
                missing_source_reason=None,
            )
        values.append(
            TermRecord.model_validate_json(canonical(raw)).model_dump(
                round_trip=True, mode="json"
            )
        )
    if choice_text is not None:
        selected = ChoiceRecord.model_validate_json(
            canonical(choice("name.test", value=choice_text))
        )
        values.append(
            selected.model_copy(
                update={"origin": "machine", "low_confidence": True}
            ).model_dump(mode="json", round_trip=True)
        )
    ordered = values
    write(
        root / "authored",
        {
            "translations/glossary/concepts/001.yaml": {
                "format": 3,
                "kind": "translation_shard",
                "records": list[JsonValue](ordered),
            }
        },
    )
    revision = commit(root)
    inputs = Inputs(root / "authored", root, revision)
    translations = TranslationInputs(root / "authored", root, revision)
    snapshot = translations.load()
    config = (
        object_value(parse(case.context.configuration.encode()))
        | inputs.configuration()
        | translations.configuration()
    )
    object_value(config["catalog_registry"])["authored_revision"] = revision
    context = BuildContext.from_inputs(revision, config)
    schema = compile_build(("t0", "translation_names"))
    with create_database(schema) as db, case.database.copy() as old:
        with db.transaction():
            for table in schema.tables:
                if old.has_table(table.name):
                    for row in old.rows(table.name):
                        db.insert(table.name, dict(row.values))
        database = DatabaseTemplate(schema, db._connection.serialize())
    originals = tuple(
        (
            r.data.id,
            case.sources().text(r.data.source_ref)[1]
            if r.data.source_ref is not None
            else str(r.data.authored_source_ja),
        )
        for r in snapshot.current_records()
        if isinstance(r, TermRecord)
    )
    prepared = replace(
        case,
        inputs=inputs,
        context=context,
        replay=replace(case.replay, snapshot=snapshot, originals=originals),
        database=database,
        fixture=replace(
            case.fixture,
            digital=replace(
                case.fixture.digital,
                root=root,
                store=root / case.fixture.digital.store.relative_to(case.fixture.root),
            ),
        ),
    )
    with prepared.database.copy() as db:
        with db.transaction():
            populate_glossary(
                db,
                translations,
                build=context,
                stores={"test-store": prepared.fixture.digital.store},
                sources=prepared.sources(),
            )
        database = DatabaseTemplate(schema, db._connection.serialize())
    return replace(prepared, database=database)


@pytest.mark.parametrize("excluded", [False, True])
def test_current_policy_no_audit_and_ambiguous_name_is_independent(
    base_case: ApplicationCase,
    tmp_path: Path,
    excluded: bool,
) -> None:
    case = current_case(base_case, tmp_path / "repo", excluded=excluded, ambiguous=True)
    with case.database.copy() as db, db.transaction():
        decisions = db.rows("decision")
        result = populate(
            db, case.inputs, case.texts, sources=case.sources(), replay=case.replay
        )
        assert db.rows("decision") == decisions
        assert result.report["warning_owners"] == 1
        assert result.report["covered_owners"] == int(not excluded)
        if not excluded:
            row = db.rows("translation")[0].values
            assert row["text"] == "合成測試名"
            assert row["origin"] == "official"
            assert row["low_confidence"] is False
            assert "decision_id" not in row
            assert "status" not in row
            assert len(result.bindings) == 1
        else:
            assert not db.rows("translation")


def test_current_render_quality_changes_id_but_note_does_not(
    base_case: ApplicationCase,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    case = current_case(base_case, tmp_path / "repo")
    with case.database.copy() as db, db.transaction():
        plan = prepare(
            db, case.inputs, case.texts, sources=case.sources(), replay=case.replay
        )
        owner = plan.owners[0]
        assert owner.candidate is not None
        context = "test-context"
        db.insert(
            "translation_context",
            {
                "id": context,
                "source_unit_id": owner.source.unit_id,
                "semantic_variant": "default",
            },
        )
        first = materialize(db, owner.source, context, owner.candidate)
        assert materialize(db, owner.source, context, owner.candidate) == first
        low = materialize(
            db, owner.source, context, replace(owner.candidate, low_confidence=True)
        )
        assert low != first
        # Digital names share the four-layer renderer version in their dependency key.
        with monkeypatch.context() as patch:
            patch.setattr(
                "sve_carddb.domains.digital.name_policies.projection.RENDERER_VERSION",
                "four-layer-renderer-test",
            )
            assert materialize(db, owner.source, context, owner.candidate) != first
        annotated = materialize(
            db, owner.source, context, owner.candidate, term_id="term:name.test"
        )
        assert annotated != first
        assert (
            db.select("translation", ("text",), where={"id": annotated})[0].values[
                "text"
            ]
            == owner.candidate.text
        )
        with pytest.raises(ValueError, match="exact card-name concept"):
            materialize(
                db, owner.source, context, owner.candidate, term_id="term:missing"
            )


@pytest.mark.parametrize("override", [False, True])
def test_current_explicit_override_and_low_machine_name(
    base_case: ApplicationCase,
    tmp_path: Path,
    override: bool,
) -> None:
    case = current_case(
        base_case, tmp_path / "repo", choice_text="合成低信心名稱", override=override
    )
    with case.database.copy() as db, db.transaction():
        result = populate(
            db, case.inputs, case.texts, sources=case.sources(), replay=case.replay
        )
        row = db.rows("translation")[0].values
        if override:
            assert row["text"] == "合成低信心名稱"
            assert row["origin"] == "machine"
            assert row["low_confidence"] is True
        else:
            assert row["text"] == "合成測試名"
            assert row["origin"] == "official"
            assert row["low_confidence"] is False
        assert len(result.bindings) == 1
        original_use = db.rows("translation_use_annotation")[0].values
        original = read_annotation(db, str(original_use["annotation_set_id"]))
        translated_use = db.rows("translation_annotation")[0].values
        translated = read_annotation(db, str(translated_use["annotation_set_id"]))
        assert len(original.occurrences) == len(translated.occurrences) == 1
        assert (
            original.occurrences[0].reference
            == translated.occurrences[0].reference
            == CardNameReference(kind="card_name", term_id="term:name.test")
        )
        assert original.occurrences[0].ranges == (
            Span(start=0, end=len("Synthetic card")),
        )
        assert translated.occurrences[0].ranges == (
            Span(start=0, end=len(str(row["text"]))),
        )


def test_untranslated_resolved_name_keeps_its_original_annotation(
    base_case: ApplicationCase,
    tmp_path: Path,
) -> None:
    case = current_case(base_case, tmp_path / "repo", excluded=True)
    with case.database.copy() as db, db.transaction():
        result = populate(
            db, case.inputs, case.texts, sources=case.sources(), replay=case.replay
        )
        assert result.report["covered_owners"] == 0
        assert not db.rows("translation")
        assert not db.rows("translation_annotation")
        assert len(db.rows("translation_use_annotation")) == 1
        assert len(db.rows("annotation_set")) == 1


@pytest.mark.parametrize("cards", [1, 2])
def test_card_targets_reverse_the_annotated_owner_binding(
    base_case: ApplicationCase, tmp_path: Path, cards: int
) -> None:
    case = current_case(base_case, tmp_path / "repo", frozen_source=True, excluded=True)
    with case.database.copy() as db, db.transaction():
        plan = prepare(
            db, case.inputs, case.texts, sources=case.sources(), replay=case.replay
        )
        selected = plan.owners[0]
        expected = {selected.source.card_id}
        owners = [selected, selected]
        if cards == 2:
            for table, identifier, changes in (
                ("card", selected.source.card_id, {"id": "second-card"}),
                (
                    "face",
                    selected.source.face_id,
                    {"id": "second-face", "card_id": "second-card"},
                ),
                (
                    "face_revision",
                    selected.source.owner.identifier,
                    {"id": "second-revision", "face_id": "second-face"},
                ),
            ):
                original = db.select(
                    table, db.columns(table), where={"id": identifier}
                )[0]
                db.insert(table, dict(original.values) | changes)
            source = name_source(db, NameOwner("face_revision", "second-revision"))
            assert source is not None
            owners.append(replace(selected, source=source))
            expected.add("second-card")
        result = apply(db, replace(plan, owners=tuple(owners)), case.context)
        assert result.card_name_targets == {"term:name.test": tuple(sorted(expected))}
        assert not result.bindings
        for row in db.rows("annotation_set"):
            annotation = read_annotation(db, str(row.values["id"]))
            assert annotation.occurrences[0].reference == CardNameReference(
                kind="card_name", term_id="term:name.test"
            )


@pytest.mark.parametrize("scenario", ["fragment", "missing", "ambiguous"])
def test_card_targets_require_a_resolved_whole_name(
    base_case: ApplicationCase, tmp_path: Path, scenario: str
) -> None:
    case = current_case(
        base_case,
        tmp_path / "repo",
        frozen_source=scenario != "fragment",
        ambiguous=scenario == "ambiguous",
    )
    replay = case.replay
    if scenario == "missing":
        replay = replace(
            replay, originals=(("term:name.test", "Absent synthetic name"),)
        )
    with case.database.copy() as db, db.transaction():
        result = populate(
            db, case.inputs, case.texts, sources=case.sources(), replay=replay
        )
        assert result.card_name_targets == {}
        assert ("term:name.test" in result.card_name_fragments) == (
            scenario == "fragment"
        )


def test_current_variant_cannot_select_two_concepts(
    base_case: ApplicationCase,
    tmp_path: Path,
) -> None:
    case = current_case(base_case, tmp_path / "repo", ambiguous=True)
    with case.database.copy() as db, db.transaction():
        printed = printed_owner(db, case)
        owners: tuple[RevisionOwner | PrintingOwner, ...] = (
            RevisionOwner(
                kind="face_revision",
                revision_id=str(db.rows("face_revision")[0].values["id"]),
            ),
            PrintingOwner(
                kind="printing_face",
                printing_id=printed.identifier,
                face_id=str(printed.face_id),
            ),
        )
        assignments = []
        for owner, concept in zip(owners, ("name.test", "name.other"), strict=True):
            record = AssignmentRecord(
                kind="context_assignment",
                origin="project",
                low_confidence=False,
                note="",
                data=AssignmentData(
                    owner=owner,
                    field="name",
                    ordinal=None,
                    source_hash=digest(b"Synthetic card"),
                    variant="distinct",
                    concept_key=concept,
                    reason="Synthetic homonym selection",
                ),
            )
            assignments.append(record.model_dump(mode="json", round_trip=True))
        ordered_assignments = assignments
        content = canonical(
            {
                "format": 3,
                "kind": "translation_shard",
                "records": list[JsonValue](ordered_assignments),
            }
        )
        snapshot = replace(
            case.replay.snapshot,
            closure=(
                *case.replay.snapshot.closure,
                ("translations/overrides/names/001.yaml", content, content),
            ),
            shards=(
                *case.replay.snapshot.shards,
                ("translations/overrides/names/001.yaml", content, content),
            ),
        )
        inputs = TranslationInputs(
            case.inputs.root, case.inputs.repository, case.inputs.authored_revision
        )
        with pytest.raises(
            ValueError, match=r"^Name semantic variant selects conflicting concepts$"
        ):
            prepare_names(
                snapshot, dict(case.replay.originals), inputs, case.sources(), db
            )


@pytest.mark.parametrize("mode", ["no_choice", "excluded", "override"])
def test_reference_name_uses_same_frozen_rule_without_owner_exceptions(
    base_case: ApplicationCase, tmp_path: Path, mode: str
) -> None:
    case = current_case(
        base_case,
        tmp_path / "repo",
        frozen_source=True,
        excluded=mode == "excluded",
        override=mode == "override",
        choice_text="自編後備詞" if mode != "no_choice" else None,
    )
    with case.database.copy() as db, db.transaction():
        result = populate(
            db, case.inputs, case.texts, sources=case.sources(), replay=case.replay
        )
        ref = CardNameReference(kind="card_name", term_id="term:name.test")
        label = labels(db, "zh-Hant", result.reference_names)[
            canonical(ref.model_dump(mode="json")), "zh-Hant"
        ]
        if mode == "excluded":
            assert result.reference_names == {}
            assert label.text == "自編後備詞"
            assert label.origin == "machine"
            assert label.low_confidence
        else:
            assert label.text == "合成測試名"
            assert label.origin == "official"
            assert label.low_confidence is False
            assert label.bold is True
        displayed = db.rows("translation")[0].values["text"]
        assert displayed == (
            "自編後備詞" if mode in {"excluded", "override"} else label.text
        )
