"""Independent release, source completeness and current/pending counterexamples."""

from dataclasses import replace
from operator import itemgetter
from typing import TYPE_CHECKING

import pytest

from sve_carddb.build import Json, create_database
from sve_carddb.build.t1 import compile_build
from sve_carddb.contracts.snapshot import validate
from sve_carddb.domains.products import load_products
from sve_carddb.domains.registry.snapshot import load_registry
from sve_carddb.domains.text_observations import plan_text_observations
from sve_carddb.domains.text_observations.wording import (
    ObservedText,
    WordingCandidate,
    _candidate_revisions,
    _canonical_observations,
    _display,
    printing_dates,
    printing_observed_texts,
    wording_region_blocks,
    wording_views,
)

from ...support.build_db_fixtures import rows
from ...support.registry_snapshot_fixtures import edit_record
from ...support.source_correction_fixtures import make_correction_case
from ...support.text_observation_fixtures import make_case
from ..registry.test_registry import inputs as inputs  # ruff: ignore[useless-import-alias] -- shared synthetic fixture

if TYPE_CHECKING:
    from pathlib import Path

    from sve_carddb.build import Database
    from sve_carddb.domains.registry.review import Inputs
    from sve_carddb.domains.registry.storage import Entry
    from sve_carddb.domains.text_observations.plan import TextPlan
    from sve_carddb.domains.text_observations.wording import WordingView


def product(
    db: Database,
    printing: str,
    day: str | None,
    precision: str = "day",
    *,
    override: str | None = None,
) -> None:
    fixtures = rows()
    identifier = "synthetic-product-" + str(len(db.rows("product")))
    with db.transaction():
        db.insert(
            "product",
            fixtures["product"]
            | {
                "id": identifier,
                "region": next(
                    row.values["region"]
                    for row in db.rows("printing")
                    if row.values["id"] == printing
                ),
                "name_unit_id": db.rows("text_unit")[0].values["id"],
                "source_id": db.rows("source_record")[0].values["id"],
                "released_on": day,
                "date_precision": precision,
                "date_raw": "Synthetic incomplete date"
                if precision in {"month", "year"}
                else None,
            },
        )
        db.insert(
            "printing_product",
            fixtures["printing_product"]
            | {
                "printing_id": printing,
                "product_id": identifier,
                "first_available_on": None,
                "first_available_precision": override,
                "first_available_raw": None,
                "source_id": db.rows("source_record")[0].values["id"],
            },
        )


def pending(db: Database, plan: TextPlan) -> WordingView:
    view = next(iter(wording_views(db, plan).values()))[0]
    validate("WordingView", view.wire())
    return view


@pytest.mark.parametrize(
    "dates", [("2020-01-01", "2026-01-01"), ("2026-01-01", "2020-01-01")]
)
def test_latest_complete_product_day_is_a_display_and_never_a_current(
    tmp_path: Path, inputs: Inputs, dates: tuple[str, str]
) -> None:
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
        observations = case.plan.groups[0].observations
        for item, day in zip(observations, dates, strict=True):
            product(db, item.printing_id, day)
        view = pending(db, case.plan)
        latest = max(zip(observations, dates, strict=True), key=itemgetter(1))[0]
        own = printing_observed_texts(db, case.plan)
        assert view.display.basis == "latest_known_release"
        assert (
            view.display.revision_id
            == own[latest.printing_id, latest.face_id][0].revision_id
        )
        assert len(view.candidates) == 2
        assert not view.undated_printing_ids
        assert not db.rows("face_current")
        blocks = wording_region_blocks(db, case.plan)
        assert blocks[latest.card_id] == [
            {"region": "jp", "reasons": ["wording_pending"]}
        ]
        assert len(db.rows("printing")) == 2
        assert all(
            row.values["printed_text_state"] == "unknown"
            for row in db.rows("printing_face")
        )


@pytest.mark.parametrize(
    "condition",
    ["same_day", "unknown_override", "source_unavailable", "latest_null"],
)
def test_unavailable_or_undated_latest_is_not_silently_skipped(
    tmp_path: Path, inputs: Inputs, condition: str
) -> None:
    if condition == "latest_null":
        inputs.jp["PR-001"].faces[0].text = None
    case = make_case(tmp_path / "authored", inputs, regions=("jp",))
    if condition == "source_unavailable":
        del case.provider.cards["jp", "PR-001"]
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
        printings = {}
        for row in db.rows("printing"):
            number, identifier = row.values["card_no"], row.values["id"]
            assert isinstance(number, str)
            assert isinstance(identifier, str)
            printings[number] = identifier
        product(db, printings["BP02-071"], "2020-01-01")
        product(
            db,
            printings["PR-001"],
            "2020-01-01" if condition == "same_day" else "2026-01-01",
            override="unknown" if condition == "unknown_override" else None,
        )
        view = pending(db, case.plan)
        assert len(view.candidates) == 2
        if condition in {"same_day", "latest_null", "source_unavailable"}:
            assert view.display.basis == "candidates"
            assert view.display.revision_id is None
        else:
            assert view.display.basis == "latest_known_release"
            assert printings["PR-001"] in view.undated_printing_ids
        if condition in {"latest_null", "source_unavailable"}:
            assert (
                next(
                    c for c in view.candidates if c.printing_id == printings["PR-001"]
                ).revision_id
                is None
            )


def test_multicollection_uses_first_available_day_and_unknown_overrides_block_it(
    tmp_path: Path, inputs: Inputs
) -> None:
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
        first, second = case.plan.groups[0].observations
        product(db, first.printing_id, "2020-01-01")
        product(db, first.printing_id, "2099-01-01")
        product(db, second.printing_id, "2025-01-01")
        assert printing_dates(db)[first.printing_id] == "2020-01-01"
        assert (
            pending(db, case.plan).display.revision_id
            == printing_observed_texts(db, case.plan)[
                second.printing_id, second.face_id
            ][0].revision_id
        )
        product(db, first.printing_id, None, "unknown")
        assert printing_dates(db)[first.printing_id] is None
        assert first.printing_id in pending(db, case.plan).undated_printing_ids


def test_valid_old_current_wins_and_pending_does_not_imply_settled(
    tmp_path: Path, inputs: Inputs
) -> None:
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
        item = case.plan.groups[0].observations[0]
        revision = printing_observed_texts(db, case.plan)[
            item.printing_id, item.face_id
        ][0].revision_id
        with db.transaction():
            db.insert(
                "face_current",
                {
                    "face_id": item.face_id,
                    "region": "jp",
                    "revision_id": revision,
                    "basis": "latest_observed_no_errata",
                },
            )
        view = pending(db, case.plan)
        assert view.display.basis == "current"
        assert view.display.revision_id == revision
        assert len(view.candidates) == 2
        assert not wording_region_blocks(db, case.plan)


def test_unknown_printing_does_not_hide_known_latest_and_block_is_in_support(
    tmp_path: Path, inputs: Inputs
) -> None:
    case = make_case(tmp_path / "authored", inputs, regions=("jp",))
    with create_database(compile_build()) as db:
        with db.transaction():
            case.stage(db)
        group = case.plan.groups[0]
        item = group.observations[0]
        support = rows()["card_engine_support"] | {
            "card_id": item.card_id,
            "region": "jp",
            "reason_codes": Json(["no_formal_candidate"]),
        }
        with db.transaction():
            db.insert("card_engine_support", support)
        with db.transaction():
            case.compose(case.plan.identity).populate(
                db,
                build=case.context(),
                vocabulary=case.vocabulary,
                published=(),
            )
        product(db, item.printing_id, "2026-01-01")
        view = pending(db, case.plan)
        assert view.display.basis == "latest_known_release"
        assert len(view.undated_printing_ids) == 1
        assert db.rows("card_engine_support")[0].values["reason_codes"] == Json(
            ["no_formal_candidate", "wording_pending"]
        )
        assert db.rows("card_engine_support")[0].values["automatic"] is False


def test_identical_latest_is_deduplicated_and_settled_omits_wording(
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
        assert not wording_views(db, case.plan)
        group = case.plan.groups[0]
        with db.transaction():
            db.delete("face_current", {"face_id": group.face_id, "region": "jp"})
        for item in group.observations:
            product(db, item.printing_id, "2025-01-01")
        view = pending(db, case.plan)
        assert view.display.basis == "latest_known_release"
        assert len({item.revision_id for item in view.candidates}) == 1


def test_double_face_keeps_settled_front_and_unknown_back_visible(
    tmp_path: Path, inputs: Inputs
) -> None:
    inputs.mapping.reskins = {}
    for collection in (inputs.jp, inputs.en):
        for card in collection.values():
            card.faces.append(card.faces[0].model_copy(deep=True))
            card.faces[1].name += " back"
    inputs.jp["PR-001"].faces[0].text = "Rule."
    inputs.jp["PR-001"].faces[1].text = None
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
        front = next(g for g in case.plan.groups if g.current() is not None)
        back = next(g for g in case.plan.groups if "missing_effect" in g.reasons)
        for item in back.observations:
            product(
                db,
                item.printing_id,
                "2026-01-01" if item.card_no == "PR-001" else "2020-01-01",
            )
        views = wording_views(db, case.plan)
        assert front.face_id not in views
        assert views[back.face_id][0].display.basis == "candidates"
        assert len(views[back.face_id][0].candidates) == 2
        own = printing_observed_texts(db, case.plan)
        assert len(own) == 4
        assert (
            sum(
                o.state == "missing_effect" for entries in own.values() for o in entries
            )
            == 1
        )
        assert len(db.rows("printing_face")) == 4
        assert len(db.rows("face")) == 2
        assert len(case.plan.publication_identity().included("printing")) == 2


def test_all_sources_unavailable_keep_pending_positions_and_source_urls(
    tmp_path: Path, inputs: Inputs
) -> None:
    case = make_case(tmp_path / "authored", inputs, regions=("jp",))
    case.provider.cards.clear()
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
        view = pending(db, case.plan)
        assert view.display.basis == "candidates"
        assert all(c.revision_id is None for c in view.candidates)
        own = printing_observed_texts(db, case.plan)
        assert len(own) == 2
        assert all(
            o.state == "missing_effect" and o.revision_id is None and o.source_url
            for entries in own.values()
            for o in entries
        )
        assert not db.rows("face_revision")
        assert len(db.rows("printing")) == 2


def test_correction_revision_ids_with_exact_same_content_can_share_display(
    tmp_path: Path, inputs: Inputs
) -> None:
    case = make_correction_case(tmp_path, inputs).texts
    group = next(g for g in case.plan.groups if g.region == "jp")
    assert group.current() is not None
    assert len({item.content.fingerprint() for item in group.observations}) == 1
    with create_database(compile_build(("en", "related", "correction"))) as db:
        with db.transaction():
            case.stage(db)
        with db.transaction():
            case.compose(case.plan.identity).populate(
                db,
                build=case.context(),
                vocabulary=case.vocabulary,
                published=(),
            )
        with db.transaction():
            db.delete("face_current", {"face_id": group.face_id, "region": "jp"})
        for item in group.observations:
            product(db, item.printing_id, "2026-01-01")
        view = next(
            v for v in wording_views(db, case.plan)[group.face_id] if v.region == "jp"
        )
        assert len({c.revision_id for c in view.candidates}) == 2
        assert view.display.revision_id == min(
            c.revision_id for c in view.candidates if c.revision_id is not None
        )
        assert view.display.basis == "latest_known_release"
        own = printing_observed_texts(db, case.plan)
        assert {c.revision_id for c in view.candidates} == {
            own[item.printing_id, item.face_id][0].revision_id
            for item in group.observations
        }


def test_conflicting_correction_retains_its_publication_integrity_gate(
    tmp_path: Path, inputs: Inputs
) -> None:
    fixture = make_correction_case(tmp_path, inputs)
    case = fixture.texts

    def edit(entry: Entry) -> None:
        entry.data["expected_source_hash"] = "sha256:" + "0" * 64

    edit_record(case.root, "source_correction", edit)
    case.identity = replace(case.identity, snapshot=load_registry(case.root))
    case.catalog = load_products(case.root, registry=case.identity.snapshot)
    case.plan = plan_text_observations(
        case.identity, case.provider, images=fixture.images
    )
    with create_database(compile_build(("en", "related", "correction"))) as db:
        with db.transaction():
            case.stage(db)
        with db.transaction():
            case.compose(case.plan.identity).populate(
                db,
                build=case.context(),
                vocabulary=case.vocabulary,
                published=(),
            )
        assert not any(
            v.region == "jp"
            for views in wording_views(db, case.plan).values()
            for v in views
        )
        own = printing_observed_texts(db, case.plan)
        excluded = {
            item.printing_id for item in case.plan.observations if item.region == "jp"
        }
        assert not any(printing in excluded for printing, _ in own)


def test_candidate_projection_requires_materialized_revision(
    tmp_path: Path, inputs: Inputs
) -> None:
    case = make_case(tmp_path / "authored", inputs, regions=("jp",))
    with create_database(compile_build()) as db:
        with db.transaction():
            case.stage(db)
        with pytest.raises(ValueError, match="candidate revision is missing"):
            wording_views(db, case.plan)
        with pytest.raises(ValueError, match="observation revision is missing"):
            printing_observed_texts(db, case.plan)


def test_release_projection_rejects_wrong_regional_product(
    tmp_path: Path, inputs: Inputs
) -> None:
    case = make_case(tmp_path / "authored", inputs, regions=("jp",))
    with create_database(compile_build()) as db:
        with db.transaction():
            case.stage(db)
        printing = case.plan.groups[0].observations[0].printing_id
        product(db, printing, "2026-01-01")
        with db.transaction():
            db.update(
                "product", {"id": db.rows("product")[0].values["id"]}, {"region": "en"}
            )
        with pytest.raises(ValueError, match="product/printing region mismatch"):
            printing_dates(db)


def test_older_correction_does_not_hide_a_complete_latest_display(
    tmp_path: Path, inputs: Inputs
) -> None:
    case = make_correction_case(tmp_path, inputs, state="needs_review").texts
    group = next(g for g in case.plan.groups if g.region == "jp")
    assert "source_correction_pending" in group.reasons
    with create_database(compile_build(("en", "related", "correction"))) as db:
        with db.transaction():
            case.stage(db)
        with db.transaction():
            case.compose(case.plan.identity).populate(
                db,
                build=case.context(),
                vocabulary=case.vocabulary,
                published=(),
            )
        for item in group.observations:
            product(
                db,
                item.printing_id,
                "2026-01-01" if item.card_no == "PR-001" else "2020-01-01",
            )
        projected = next(
            v for v in wording_views(db, case.plan)[group.face_id] if v.region == "jp"
        )
        assert all(c.revision_id is not None for c in projected.candidates)
        assert projected.display.basis == "latest_known_release"
        assert projected.display.revision_id is not None
        assert not any(row.values["region"] == "jp" for row in db.rows("face_current"))
        assert all(
            o.state == "available"
            for entries in printing_observed_texts(db, case.plan).values()
            for o in entries
        )


def test_display_checks_only_the_latest_day_for_unresolved_corrections() -> None:
    candidates = (
        WordingCandidate(printing_id="p:old", revision_id="r:old"),
        WordingCandidate(printing_id="p:new", revision_id="r:new"),
    )
    dates: dict[str, str | None] = {"p:old": "2020-01-01", "p:new": "2026-01-01"}
    content = {"r:old": "synthetic-old", "r:new": "synthetic-new"}
    assert (
        _display(None, candidates, dates, frozenset({"p:old"}), content).revision_id
        == "r:new"
    )
    assert (
        _display(None, candidates, dates, frozenset({"p:new"}), content).revision_id
        is None
    )


def test_candidate_positions_ignore_printings_outside_the_public_parent_scope(
    tmp_path: Path, inputs: Inputs
) -> None:
    case = make_case(tmp_path / "authored", inputs, regions=("jp",))
    with create_database(compile_build()) as db:
        assert case.plan.candidates()
        assert _candidate_revisions(db, case.plan, {}) == {}


@pytest.mark.parametrize("boundary", ["face", "region"])
def test_candidate_revision_must_belong_to_its_face_and_region(
    tmp_path: Path, inputs: Inputs, boundary: str
) -> None:
    case = make_case(tmp_path / "authored", inputs, regions=("jp",))
    with create_database(compile_build(("en",))) as db:
        with db.transaction():
            case.stage(db)
        with db.transaction():
            case.compose(case.plan.identity).populate(
                db,
                build=case.context(),
                vocabulary=case.vocabulary,
                published=(),
            )
        target = db.rows("face_revision")[0].values
        with db.transaction():
            if boundary == "face":
                for row in db.rows("printing_face_observation"):
                    if row.values["revision_id"] == target["id"]:
                        db.delete(
                            "printing_face_observation",
                            {
                                key: row.values[key]
                                for key in ("printing_id", "face_id", "source_id")
                            },
                        )
                db.insert(
                    "face",
                    rows()["face"]
                    | {
                        "id": "synthetic-other-face",
                        "card_id": case.plan.groups[0].observations[0].card_id,
                        "ordinal": 1,
                        "side": "back",
                    },
                )
            db.update(
                "face_revision",
                {"id": target["id"]},
                {"face_id": "synthetic-other-face"}
                if boundary == "face"
                else {"region": "en"},
            )
        with pytest.raises(
            ValueError, match=r"candidate revision.*another face/region"
        ):
            wording_views(db, case.plan)


@pytest.mark.parametrize("distinct", ["revision", "state", "source"])
def test_observations_deduplicate_only_the_complete_public_triple(
    distinct: str,
) -> None:
    original = ObservedText(
        revision_id="r:a", state="available", source_url="https://example.invalid/a"
    )
    changed = ObservedText(
        revision_id="r:b" if distinct == "revision" else "r:a",
        state="correction_conflict" if distinct == "state" else "available",
        source_url="https://example.invalid/b"
        if distinct == "source"
        else original.source_url,
    )
    result = _canonical_observations([original, original, changed])
    assert len(result) == 2
    assert set(result) == {original, changed}


def test_importer_marks_only_the_region_without_a_current(
    tmp_path: Path, inputs: Inputs
) -> None:
    case = make_case(tmp_path / "authored", inputs)
    assert any(g.current() is not None and g.region == "en" for g in case.plan.groups)
    card = case.plan.groups[0].observations[0].card_id
    with create_database(compile_build(("en", "related"))) as db:
        with db.transaction():
            case.stage(db)
            for region in ("jp", "en"):
                db.insert(
                    "card_engine_support",
                    rows()["card_engine_support"]
                    | {
                        "card_id": card,
                        "region": region,
                        "reason_codes": Json(["existing_manual_reason"]),
                    },
                )
        with db.transaction():
            case.compose(case.plan.identity).populate(
                db,
                build=case.context(),
                vocabulary=case.vocabulary,
                published=(),
            )
        support = {
            row.values["region"]: row.values for row in db.rows("card_engine_support")
        }
        assert support["jp"]["reason_codes"] == Json(
            ["existing_manual_reason", "wording_pending"]
        )
        assert support["en"]["reason_codes"] == Json(["existing_manual_reason"])
        assert support["en"]["automatic"] is False
