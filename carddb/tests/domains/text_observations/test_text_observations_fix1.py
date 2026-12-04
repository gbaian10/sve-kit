"""Independent regressions for text staging and observation validation."""

from dataclasses import replace
from types import MappingProxyType
from typing import TYPE_CHECKING

import pytest

from sve_carddb.build import create_database
from sve_carddb.build.t1 import compile_build
from sve_carddb.domains.registry.records import PrintingData
from sve_carddb.domains.text_observations import importer, plan_text_observations
from sve_carddb.domains.text_observations.composition import populate_text_preview

from ...support.registry_preview_fixtures import REVISION
from ...support.text_observation_fixtures import LANGUAGES, make_case
from ..registry.test_registry import inputs as inputs  # ruff: ignore[useless-import-alias] -- shared synthetic fixture

if TYPE_CHECKING:
    from pathlib import Path

    from sve_carddb.domains.registry.review import Inputs

    from ...support.shared_case_fixtures import TextCaseTemplate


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
