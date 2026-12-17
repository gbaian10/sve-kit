"""Independent counterexamples for raw retention, initial selection and quarantine."""

from dataclasses import replace
from types import MappingProxyType
from typing import TYPE_CHECKING, Literal

import pytest

from sve_carddb.build import Json, create_database
from sve_carddb.build.t1 import compile_build
from sve_carddb.core.json import digest
from sve_carddb.domains.products.models import LocalizedText
from sve_carddb.domains.registry.records import PrintingData
from sve_carddb.domains.registry.review import Correction
from sve_carddb.domains.registry.snapshot import load_registry
from sve_carddb.domains.text_observations import (
    Binding,
    Vocabulary,
    importer,
    models,
    plan_text_observations,
)
from sve_carddb.domains.text_observations.composition import populate_text_preview
from sve_carddb.domains.text_observations.importer import stat
from sve_carddb.domains.text_observations.intern import TextInterner

from ...support.registry_preview_fixtures import REVISION
from ...support.registry_snapshot_fixtures import edit_record
from ...support.text_observation_fixtures import LANGUAGES, make_case
from ..registry.test_registry import inputs as inputs  # ruff: ignore[useless-import-alias] -- shared synthetic fixture

if TYPE_CHECKING:
    from pathlib import Path

    from sve_carddb.build import Value
    from sve_carddb.domains.registry.review import Inputs
    from sve_carddb.domains.registry.storage import Entry

    from ...support.shared_case_fixtures import TextCaseTemplate


def test_exact_initial_keeps_every_physical_source_and_one_revision_per_face_region(
    tmp_path: Path, inputs: Inputs
) -> None:
    inputs.jp["PR-001"].faces[0].text = "Rule."
    case = make_case(tmp_path / "authored", inputs)
    assert case.plan.report()["initial_current_count"] == 3
    schema = compile_build(("en", "related"))
    with create_database(schema) as db:
        with db.transaction():
            case.stage(db)
        with db.transaction():
            case.compose(case.plan.identity).populate(
                db,
                build=case.context(),
                vocabulary=case.vocabulary,
                published=(),
            )
        assert len(db.rows("printing_face_observation")) == 4
        assert len(db.rows("face_revision")) == 3
        assert len(db.rows("face_current")) == 3
        assert all(row.values["decision_id"] is None for row in db.rows("face_current"))
        assert all(
            row.values["effective_from"] is None
            and row.values["temporal_status"] == "unknown"
            for row in db.rows("face_revision")
        )
        assert all(
            row.values["printed_effect_unit_id"] is None
            and row.values["printed_text_state"] == "unknown"
            for row in db.rows("printing_face")
        )
        assert {
            row.values["source_id"] for row in db.rows("printing_face_observation")
        } == {item.card.source.id for item in case.plan.observations}


def test_empty_correction_plan_rejects_stale_correction_rows(
    tmp_path: Path, inputs: Inputs
) -> None:
    case = make_case(tmp_path / "authored", inputs)
    assert case.plan.corrections == ()
    item = case.plan.observations[0]
    with create_database(compile_build(("en", "related", "correction"))) as db:
        with db.transaction():
            case.stage(db)
            db.insert(
                "source_correction",
                {
                    "id": "stale-correction",
                    "printing_id": item.printing_id,
                    "face_id": item.face_id,
                    "field": "card_type",
                    "expected_source_unit_id": None,
                    "expected_raw_value": Json("Spell"),
                    "corrected_value": Json("Follower"),
                    "expected_raw_sections": None,
                    "corrected_sections": None,
                    "expected_source_hash": item.card.observation.observation_hash,
                    "reason": "Stale synthetic correction",
                    "reported_to_official": False,
                    "reported_on": None,
                    "report_url": None,
                    "state": "needs_review",
                },
            )
        with pytest.raises(ValueError, match="Correction database inventory"):
            with db.transaction():
                case.compose().populate(
                    db,
                    build=case.context(),
                    vocabulary=case.vocabulary,
                    published=(),
                )
        assert not db.rows("face_revision")


@pytest.mark.parametrize("missing", [None, ""])
def test_missing_effect_stays_distinct_from_present_empty(
    tmp_path: Path, inputs: Inputs, missing: str | None
) -> None:
    for card in inputs.jp.values():
        card.faces[0].text = missing
    case = make_case(tmp_path / "authored", inputs, regions=("jp",))
    report = case.plan.report()
    assert report["total_observations"] == 2
    assert report["materialized_observations"] == (0 if missing is None else 2)
    assert report["deferred_missing_effect_observations"] == (
        2 if missing is None else 0
    )
    assert report["initial_current_count"] == (0 if missing is None else 1)
    assert len(case.plan.source_uses()) == 4
    possible = report["possible_no_effect_follower_observations"]
    assert isinstance(possible, list)
    assert len(possible) == (2 if missing is None else 0)
    with create_database(compile_build()) as db:
        with db.transaction():
            case.stage(db)
        with db.transaction():
            result = case.compose(case.plan.identity).populate(
                db,
                build=case.context(),
                vocabulary=case.vocabulary,
                published=(),
            )
        assert len(result.uses) == 4
        assert len(db.rows("printing_face_observation")) == (
            0 if missing is None else 2
        )
        assert len(db.rows("face_revision")) == (0 if missing is None else 1)
        if missing is None:
            assert all(row.values["text"] for row in db.rows("text_unit"))
        else:
            assert "" in {row.values["text"] for row in db.rows("text_unit")}
        assert all(
            row.values["parser_version"] is None
            for row in db.rows("source_record")
            if row.values["kind"] != "authored"
        )


def test_sections_are_ordered_unknown_and_not_removed_from_diffs(
    tmp_path: Path, inputs: Inputs
) -> None:
    inputs.jp["PR-001"].faces[0].text = "Rule."
    inputs.jp["BP02-071"].faces[0].sections = ["First.", "", "Last."]
    inputs.jp["PR-001"].faces[0].sections = ["Last.", "", "First."]
    case = make_case(tmp_path / "authored", inputs, regions=("jp",))
    assert case.plan.groups[0].current() is None
    with create_database(compile_build()) as db:
        with db.transaction():
            case.stage(db)
        with db.transaction():
            case.compose(case.plan.identity).populate(
                db,
                build=case.context(),
                vocabulary=case.vocabulary,
                published=(),
            )
        assert len(db.rows("face_revision")) == 2
        assert len(db.rows("face_text_section")) == 6
        assert {row.values["kind"] for row in db.rows("face_text_section")} == {
            "unknown"
        }
        assert all(
            row.values["decision_id"] is None for row in db.rows("face_text_section")
        )
        assert not db.rows("face_current")
        assert not db.rows("printing_text_section")


def test_revision_ordinals_survive_a_hash_recipe_change(
    tmp_path: Path, inputs: Inputs, monkeypatch: pytest.MonkeyPatch
) -> None:
    raw_effects = {"BP02-071": "Raw one.", "PR-001": "Raw two."}
    inputs.decisions.corrections = []
    for number, effect in raw_effects.items():
        inputs.jp[number].faces[0].text = effect
        inputs.decisions.corrections.append(
            Correction(
                region="jp",
                card_no=number,
                field="effect",
                expected_raw_value=effect,
                corrected_value=f"Corrected {number}.",
                image_sha256="sha256:" + "1" * 64,
                locator="effect",
                state="active",
                reason="Synthetic correction",
            )
        )
    case = make_case(tmp_path / "authored", inputs, regions=("jp",))
    schema = compile_build(("correction",))
    observations = case.compose()

    def build_revisions() -> dict[Value, tuple[Value, Value]]:
        with create_database(schema) as db, db.transaction():
            case.stage(db)
            observations.populate(
                db, build=case.context(), vocabulary=case.vocabulary, published=()
            )
            return {
                row.values["effect_unit_id"]: (row.values["id"], row.values["revision"])
                for row in db.rows("face_revision")
            }

    def reverse_revision_hash_order(payload: bytes) -> str:
        hashed = digest(payload)
        if payload.startswith(b"["):
            # Complement the revision identity's hex digits to reverse its sort order.
            return "sha256:" + hashed.removeprefix("sha256:").translate(
                str.maketrans("0123456789abcdef", "fedcba9876543210")
            )
        return hashed

    before = build_revisions()
    monkeypatch.setattr(models, "digest", reverse_revision_hash_order)
    after = build_revisions()

    assert len(before) == 4
    assert {effect: ordinal for effect, (_, ordinal) in before.items()} == {
        effect: ordinal for effect, (_, ordinal) in after.items()
    }
    assert all(
        identifier != after[effect][0] for effect, (identifier, _) in before.items()
    )


@pytest.mark.parametrize("field", ["sections", "stats", "traits", "name"])
def test_each_current_field_difference_is_independently_pending(
    tmp_path: Path, inputs: Inputs, field: str
) -> None:
    inputs.jp["PR-001"].faces[0].text = "Rule."
    case = make_case(tmp_path / "authored", inputs)
    card = case.provider.cards["jp", "PR-001"]
    changes = {
        "sections": ("Extra.",),
        "stats": ("3", "2", "1"),
        "traits": ("Synthetic trait",),
        "name": "Different name",
    }
    content = card.faces[0].model_copy(update={field: changes[field]})
    case.provider.cards["jp", "PR-001"] = card.model_copy(update={"faces": (content,)})
    plan = plan_text_observations(case.identity, case.provider)
    group = next(group for group in plan.groups if group.region == "jp")
    assert group.reasons == ("observation_difference",)
    assert group.current() is None


def test_declared_collab_name_alone_is_not_a_pending_difference(
    tmp_path: Path, inputs: Inputs
) -> None:
    inputs.jp["PR-001"].faces[0].text = "Rule."
    case = make_case(tmp_path / "authored", inputs)
    card = case.provider.cards["jp", "PR-001"]
    content = card.faces[0].model_copy(update={"name": "Collab name"})
    case.provider.cards["jp", "PR-001"] = card.model_copy(update={"faces": (content,)})
    group = next(
        group
        for group in plan_text_observations(case.identity, case.provider).groups
        if group.region == "jp"
    )
    collab = {(group.face_id, "jp"): frozenset({digest(b"Collab name")})}
    plan = plan_text_observations(case.identity, case.provider, collab_names=collab)
    group = next(group for group in plan.groups if group.region == "jp")
    assert group.reasons == ()
    current = group.current()
    # The initial current keeps the card's own name rather than the collab one.
    assert current is not None
    assert current.content.name != "Collab name"
    assert plan.configuration()["collab_names"] == [
        [group.face_id, "jp", [digest(b"Collab name")]]
    ]
    changed = content.model_copy(update={"stats": ("3", "2", "1")})
    case.provider.cards["jp", "PR-001"] = card.model_copy(update={"faces": (changed,)})
    plan = plan_text_observations(case.identity, case.provider, collab_names=collab)
    group = next(group for group in plan.groups if group.region == "jp")
    assert group.reasons == ("observation_difference",)


@pytest.mark.parametrize("value", ["-1", "1.5", "unknown"])
def test_unrepresentable_numeric_stats_are_not_invented(value: str) -> None:
    with pytest.raises(ValueError, match="Unrepresentable"):
        stat(value)


@pytest.mark.parametrize("value", ["-", "X", "Q"])
def test_unknown_and_symbolic_stats_stay_null(value: str) -> None:
    assert stat(value) is None
    assert stat("0") == 0
    assert stat("17") == 17


def test_missing_source_blocks_a_good_sibling_instead_of_selecting_it(
    tmp_path: Path, inputs: Inputs
) -> None:
    inputs.jp["PR-001"].faces[0].text = "Rule."
    case = make_case(tmp_path / "authored", inputs)
    del case.provider.cards["jp", "PR-001"]
    plan = plan_text_observations(case.identity, case.provider)
    group = next(group for group in plan.groups if group.region == "jp")
    assert group.reasons == ("missing_source",)
    assert group.current() is None
    assert len(plan.unavailable) == 1


def test_errata_link_keeps_even_identical_observations_pending(
    tmp_path: Path, inputs: Inputs
) -> None:
    inputs.jp["PR-001"].faces[0].text = "Rule."
    case = make_case(tmp_path / "authored", inputs)
    card = case.provider.cards["jp", "PR-001"]
    case.provider.cards["jp", "PR-001"] = card.model_copy(
        update={"has_errata_link": True}
    )
    plan = plan_text_observations(case.identity, case.provider)
    group = next(group for group in plan.groups if group.region == "jp")
    assert group.reasons == ("errata_pending",)
    assert group.current() is None


@pytest.mark.parametrize("field", ["class_raw", "type_raw", "title"])
def test_each_additional_current_field_difference_is_pending(
    tmp_path: Path, inputs: Inputs, field: str
) -> None:
    inputs.jp["PR-001"].faces[0].text = "Rule."
    case = make_case(tmp_path / "authored", inputs)
    card = case.provider.cards["jp", "PR-001"]
    face = card.faces[0].model_copy(update={field: "Synthetic different"})
    case.provider.cards["jp", "PR-001"] = card.model_copy(update={"faces": (face,)})
    plan = plan_text_observations(case.identity, case.provider)
    assert (
        next(group for group in plan.groups if group.region == "jp").current() is None
    )


def test_flavor_is_physical_and_does_not_choose_a_different_current(
    tmp_path: Path, inputs: Inputs
) -> None:
    inputs.jp["PR-001"].faces[0].text = "Rule."
    inputs.jp["PR-001"].faces[0].speech = "Different physical flavor"
    case = make_case(tmp_path / "authored", inputs)
    group = next(group for group in case.plan.groups if group.region == "jp")
    assert group.current() is not None
    with create_database(compile_build(("en", "related"))) as db:
        with db.transaction():
            case.stage(db)
        with db.transaction():
            case.compose(case.plan.identity).populate(
                db,
                build=case.context(),
                vocabulary=case.vocabulary,
                published=(),
            )
        flavors = {
            row.values["flavor_unit_id"]
            for row in db.rows("printing_face")
            if row.values["printing_id"]
            in {item.printing_id for item in group.observations}
        }
        assert len(flavors) == 2


@pytest.mark.parametrize(
    ("speech", "expected_flavor"),
    [
        ("Reveal a rune.\nDraw an omen.", None),
        ("Reveal a rune.\nThe omen waits.\nRing a bell.", "The omen waits."),
    ],
)
def test_en_speech_excludes_duplicate_rules_without_changing_wording(
    tmp_path: Path, inputs: Inputs, speech: str, expected_flavor: str | None
) -> None:
    number = "BP02-070EN"
    face = inputs.en[number].faces[0]
    face.text = "Draw an omen.\nReveal a rune."
    face.sections = ["Return an omen.\nRing a bell."]
    face.speech = speech

    case = make_case(tmp_path / "authored", inputs)
    item = next(item for item in case.plan.observations if item.card_no == number)
    assert item.card.faces[0].flavor == speech
    assert item.content.flavor == expected_flavor
    assert item.content.fingerprint() == item.card.faces[0].fingerprint()


def test_reversed_source_indices_use_authored_faces_not_face_ordinals(
    tmp_path: Path, inputs: Inputs
) -> None:
    inputs.mapping.reskins = {}
    for collection in (inputs.jp, inputs.en):
        for card in collection.values():
            card.faces.append(card.faces[0].model_copy(deep=True))
            card.faces[1].name += " back"
    case = make_case(tmp_path / "authored", inputs)

    def reverse(entry: Entry) -> None:
        mappings = entry.data["source_face_map"]
        assert isinstance(mappings, list)
        assert isinstance(mappings[0], dict)
        assert isinstance(mappings[1], dict)
        mappings[0]["face_id"], mappings[1]["face_id"] = (
            mappings[1]["face_id"],
            mappings[0]["face_id"],
        )

    edit_record(case.root, "printing", reverse, region="en")
    identity = replace(case.identity, snapshot=load_registry(case.root))
    plan = plan_text_observations(identity, case.provider)
    target = next(
        o
        for o in plan.observations
        if o.region == "en" and o.source_index == 0 and o.card_no == "BP02-070EN"
    )
    face = identity.snapshot.records["face:" + target.face_id].data
    assert face.model_dump()["ordinal"] == 1
    assert target.content.name == inputs.en["BP02-070EN"].faces[0].name


@pytest.mark.parametrize("state", ["active", "needs_review"])
def test_only_active_registered_correction_applies_without_image_reads(
    tmp_path: Path, inputs: Inputs, state: Literal["active", "needs_review"]
) -> None:
    inputs.jp["PR-001"].faces[0].text = "Rule."
    inputs.decisions.corrections = [
        Correction(
            region="jp",
            card_no="BP02-071",
            field="effect",
            expected_raw_value="Rule.",
            corrected_value="Correction candidate",
            image_sha256="sha256:" + "1" * 64,
            locator="effect",
            state=state,
            reason="Synthetic correction",
        )
    ]
    case = make_case(tmp_path / "authored", inputs)
    group = next(group for group in case.plan.groups if group.region == "jp")
    assert group.current() is None
    assert all(
        item.content.effect == "Rule."
        for item in case.plan.observations
        if item.region == "jp"
    )
    effects = {item.card_no: item.content.effect for item in group.observations}
    if state == "active":
        (application,) = case.plan.corrections
        assert (application.status, application.images) == ("applied", None)
        assert group.reasons == ("observation_difference",)
        assert effects == {"BP02-071": "Correction candidate", "PR-001": "Rule."}
    else:
        assert group.reasons == ("source_correction_pending",)
        assert set(effects.values()) == {"Rule."}


def test_explicit_special_kinds_traits_and_titles_are_all_materialized(
    tmp_path: Path, inputs: Inputs
) -> None:
    case = make_case(tmp_path / "authored", inputs, regions=("jp",))
    bindings = list(case.vocabulary.bindings)
    for number, special in (("BP02-071", "evolved"), ("PR-001", "token")):
        original = case.provider.cards["jp", number]
        content = original.faces[0].model_copy(
            update={
                "type_raw": "Synthetic " + special,
                "title": "Synthetic universe",
                "traits": ("Synthetic trait",),
            }
        )
        case.provider.cards["jp", number] = original.model_copy(
            update={"faces": (content,)}
        )
        bindings.extend(
            (
                Binding(
                    region="jp",
                    kind="type",
                    raw=content.type_raw,
                    code="follower",
                    special_kinds=(special,),
                ),
                Binding(region="jp", kind="special_kind", raw=special, code=special),
            )
        )
    bindings.extend(
        (
            Binding(
                region="jp",
                kind="title",
                raw="Synthetic universe",
                code="synthetic_title",
            ),
            Binding(
                region="jp", kind="trait", raw="Synthetic trait", code="synthetic_trait"
            ),
        )
    )
    case.vocabulary = Vocabulary(bindings=tuple(bindings))
    case.plan = plan_text_observations(case.identity, case.provider)
    with create_database(compile_build()) as db:
        with db.transaction():
            case.stage(db)
        with db.transaction():
            case.compose(case.plan.identity).populate(
                db,
                build=case.context(),
                vocabulary=case.vocabulary,
                published=(),
            )
        assert len(db.rows("face_title")) == 2
        assert len(db.rows("face_trait")) == 2
        assert {
            row.values["special_kind_code"] for row in db.rows("face_special_kind")
        } == {"evolved", "token"}


def test_initial_current_basis_never_claims_authored_adoption(
    tmp_path: Path, inputs: Inputs
) -> None:
    inputs.jp["PR-001"].faces[0].text = "Rule."
    case = make_case(tmp_path / "authored", inputs, regions=("jp",))
    with create_database(compile_build()) as db:
        with db.transaction():
            case.stage(db)
        with db.transaction():
            case.compose(case.plan.identity).populate(
                db,
                build=case.context(),
                vocabulary=case.vocabulary,
                published=(),
            )
        currents = db.rows("face_current")
        assert len(currents) == 1
        assert currents[0].values["basis"] == "latest_observed_no_errata"
        assert currents[0].values["decision_id"] is None


def test_excluded_identity_variant_keeps_identical_group_pending(
    tmp_path: Path, inputs: Inputs
) -> None:
    inputs.jp["PR-001"].faces[0].text = "Rule."
    case = make_case(tmp_path / "authored", inputs, regions=("jp",))
    excluded = next(
        record
        for record in case.identity.included("printing")
        if isinstance(record.data, PrintingData) and record.data.card_no == "PR-001"
    )
    identity = replace(
        case.identity,
        projections=tuple(
            replace(
                item,
                disposition="excluded",
                regions=(),
                reasons=("synthetic_identity_pending",),
            )
            if item.record_key == excluded.record_key
            else item
            for item in case.identity.projections
        ),
    )
    plan = plan_text_observations(identity, case.provider)
    assert len(plan.groups) == 1
    group = plan.groups[0]
    assert len(group.observations) == 2
    assert len({item.content.fingerprint() for item in group.observations}) == 1
    assert group.reasons == ("identity_pending",)
    assert group.current() is None


def test_incomplete_source_face_map_fails_directly_during_planning(
    tmp_path: Path, inputs: Inputs
) -> None:
    inputs.mapping.reskins = {}
    for collection in (inputs.jp, inputs.en):
        for card in collection.values():
            card.faces.append(card.faces[0].model_copy(deep=True))
            card.faces[1].name += " back"
    case = make_case(tmp_path / "authored", inputs)
    records = dict(case.identity.snapshot.records)
    original = next(
        record for record in records.values() if isinstance(record.data, PrintingData)
    )
    assert isinstance(original.data, PrintingData)
    records[original.record_key] = replace(
        original,
        data=original.data.model_copy(
            update={"source_face_map": original.data.source_face_map[:1]}
        ),
    )
    identity = replace(
        case.identity,
        snapshot=replace(case.identity.snapshot, records=MappingProxyType(records)),
    )
    with pytest.raises(ValueError, match="Text source face map is incomplete"):
        plan_text_observations(identity, case.provider)


class TestDefaultTextInputs:
    def test_wording_difference_never_selects_latest_date_or_overwrites_source(
        self, tmp_path: Path, default_text_case: TextCaseTemplate
    ) -> None:
        case = default_text_case.copy(tmp_path)
        for key, value in tuple(case.provider.cards.items()):
            case.provider.cards[key] = value.model_copy(
                update={
                    "date_raw": "2099-12-31" if key[1] == "PR-001" else "1900-01-01"
                }
            )
        plan = plan_text_observations(case.identity, case.provider)
        jp = [group for group in plan.groups if group.region == "jp"]
        assert len(jp) == 1
        assert jp[0].reasons == ("observation_difference",)
        assert jp[0].current() is None
        assert len(jp[0].observations) == 2
        report = plan.report()
        assert report["total_observations"] == 4
        assert report["materialized_observations"] == 4
        assert report["difference_face_region_count"] == 1
        assert "Rule." not in str(report)
        assert "Reminder" not in str(report)
        assert report["initial_current_count"] == 2

    @pytest.mark.parametrize("field", ["region", "card_no", "source_id"])
    def test_staged_printing_metadata_must_match_the_independent_plan(
        self, tmp_path: Path, default_text_case: TextCaseTemplate, field: str
    ) -> None:
        case = default_text_case.copy(tmp_path)
        schema = compile_build(("en", "related"))
        item = next(item for item in case.plan.observations if item.region == "jp")
        replacement = {
            "region": "en",
            "card_no": "Wrong",
            "source_id": case.plan.observations[-1].card.source.id,
        }[field]
        with create_database(schema) as db:
            with db.transaction():
                case.stage(db)
                db.update("printing", {"id": item.printing_id}, {field: replacement})
            before = {table.name: db.rows(table.name) for table in schema.tables}
            with pytest.raises(ValueError, match="identity parent"):
                with db.transaction():
                    case.compose(case.plan.identity).populate(
                        db,
                        build=case.context(),
                        vocabulary=case.vocabulary,
                        published=(),
                    )
            assert before == {
                table.name: db.rows(table.name) for table in schema.tables
            }

    @pytest.mark.parametrize(
        "problem", ["missing", "duplicate", "special_reference", "existing", "inactive"]
    )
    def test_explicit_vocabulary_errors_roll_back_text_staging(
        self, tmp_path: Path, default_text_case: TextCaseTemplate, problem: str
    ) -> None:
        case = default_text_case.copy(tmp_path)
        bindings = case.vocabulary.bindings
        if problem == "missing":
            bindings = tuple(b for b in bindings if b.kind != "type")
        elif problem == "duplicate":
            bindings = (*bindings, bindings[0])
        elif problem == "special_reference":
            bindings = (
                bindings[0].model_copy(update={"special_kinds": ("evolved",)}),
                *bindings[1:],
            )
        case.vocabulary = Vocabulary(bindings=bindings)
        schema = compile_build(("en", "related"))
        with create_database(schema) as db:
            with db.transaction():
                case.stage(db)
                if problem in {"existing", "inactive"}:
                    db.insert(
                        "vocabulary",
                        {
                            "kind": "type",
                            "code": "follower",
                            "active": problem != "inactive",
                            "label_unit_id": TextInterner(db).intern(
                                LocalizedText(lang="ja", text="フォロワー")
                            )
                            if problem == "inactive"
                            else db.rows("product_family")[0].values["name_unit_id"],
                        },
                    )
            before = {table.name: db.rows(table.name) for table in schema.tables}
            with pytest.raises(ValueError, match="vocabulary"):
                with db.transaction():
                    case.compose(case.plan.identity).populate(
                        db,
                        build=case.context(),
                        vocabulary=case.vocabulary,
                        published=(),
                    )
            assert before == {
                table.name: db.rows(table.name) for table in schema.tables
            }

    def test_provider_metadata_disagreement_is_rejected_before_planning(
        self, tmp_path: Path, default_text_case: TextCaseTemplate
    ) -> None:
        case = default_text_case.copy(tmp_path)
        card = case.provider.cards["jp", "PR-001"]
        changed = card.source.model_copy(update={"etag": "Changed metadata"})
        case.provider.cards["jp", "PR-001"] = card.model_copy(
            update={"source": changed}
        )
        with pytest.raises(ValueError, match="independently verified"):
            plan_text_observations(case.identity, case.provider)

    def test_pending_wording_keeps_staged_observations(
        self, tmp_path: Path, default_text_case: TextCaseTemplate
    ) -> None:
        case = default_text_case.copy(tmp_path)
        assert any(group.reasons for group in case.plan.groups)
        schema = compile_build(("en", "related"))
        with create_database(schema) as db, db.transaction():
            populate_text_preview(
                db,
                case.catalog,
                case.compose(case.plan.identity),
                authored_revision=REVISION,
                build=case.context(),
                vocabulary=case.vocabulary,
                published=(),
                languages=LANGUAGES,
                stores={"test-store": case.store},
            )
            assert len(db.rows("printing")) == 4
            assert len(db.rows("face_revision")) == 4
            assert len(db.rows("printing_face_observation")) == 4

    def test_nonfresh_text_graph_fails_before_any_new_source_write(
        self,
        tmp_path: Path,
        default_text_case: TextCaseTemplate,
        monkeypatch: pytest.MonkeyPatch,
    ) -> None:
        case = default_text_case.copy(tmp_path)
        schema = compile_build(("en", "related"))
        with create_database(schema) as db:
            with db.transaction():
                case.stage(db)
            with db.transaction():
                case.compose(case.plan.identity).populate(
                    db,
                    build=case.context(),
                    vocabulary=case.vocabulary,
                    published=(),
                )
            before = {table.name: db.rows(table.name) for table in schema.tables}

            def forbidden(*_args: object, **_kwargs: object) -> None:
                raise AssertionError(
                    "Nonfresh staging must fail before writing sources"
                )

            monkeypatch.setattr(importer, "insert_raw_sources", forbidden)
            with pytest.raises(ValueError, match="fresh text staging graph"):
                with db.transaction():
                    case.compose(case.plan.identity).populate(
                        db,
                        build=case.context(),
                        vocabulary=case.vocabulary,
                        published=(),
                    )
            assert before == {
                table.name: db.rows(table.name) for table in schema.tables
            }
