"""Independent synthetic image bytes, authored corrections and typed text parents."""

from dataclasses import dataclass, replace
from typing import TYPE_CHECKING, Literal

from sve_carddb.core.json import digest
from sve_carddb.core.regions import SourceRegion
from sve_carddb.domains.registry.records import CorrectionData
from sve_carddb.domains.registry.review import Correction
from sve_carddb.domains.source_corrections import FrozenImages
from sve_carddb.domains.source_corrections.images import evidence_url
from sve_carddb.domains.text_observations import (
    Binding,
    Vocabulary,
    plan_text_observations,
)
from sve_carddb.ingest.archive.source_archive import seal_batch

from ..ingest.test_source_archive import _put, _resource, _store
from .build_input_fixtures import frozen_provider
from .text_observation_fixtures import make_case

if TYPE_CHECKING:
    from pathlib import Path

    from sve_carddb.core.regions import Region
    from sve_carddb.domains.registry.records import CorrectionField
    from sve_carddb.domains.registry.review import Inputs

    from .text_observation_fixtures import Case

RAW_IMAGE = b"\x89PNG\r\n\x1a\nsynthetic correction evidence"


@dataclass
class CorrectionCase:
    texts: Case
    images: FrozenImages
    image_store: Path


def make_correction_case(  # ruff: ignore[too-many-parameters] -- explicit before/after fields keep missing-type evidence independent of its corrected value
    root: Path,
    inputs: Inputs,
    *,
    region: Region = "jp",
    field: CorrectionField = "effect",
    state: Literal["active", "needs_review"] = "active",
    corrected: str | None = None,
    raw_type: str = "Spell",
    reason: str = "Synthetic source transcription correction",
    fold: bool = False,
) -> CorrectionCase:
    number = "BP02-071" if region == "jp" else "BP02-070EN"
    original = (inputs.jp if region == "jp" else inputs.en)[number].faces[0]
    if region == "en" and field == "card_type":
        original.info["Card Type"] = raw_type
    source_version = None
    if region == "en" and field == "cost":
        original.stats["cost"] = "3"
        inputs.jp["BP02-071"].faces[0].cost = "-"
        inputs.mapping.reskins.clear()
        card_pages, _ = frozen_provider(inputs, root / "reviewed-card-pages")
        source_version = card_pages.cards[region, number].source.id
    expected = (
        original.text
        if field == "effect"
        else original.name
        if field == "name"
        else original.stats["cost"]
        if field == "cost"
        else original.card_type
        if region == "jp"
        else original.info["Card Type"]
    )
    assert expected is not None
    value = (
        corrected
        if corrected is not None
        else "Rule. (Reminder.)"
        if field == "effect"
        else "Corrected name"
        if field == "name"
        else "-"
        if field == "cost"
        else "Follower"
    )
    inputs.decisions.corrections = [
        Correction(
            region=region,
            card_no=number,
            field=field,
            expected_raw_value=expected,
            corrected_value=value,
            expected_source_version_id=source_version,
            image_sha256=digest(RAW_IMAGE),
            locator="Synthetic field box",
            state=state,
            reason=reason,
        )
    ]
    case = make_case(root / "authored", inputs, fold=fold)
    store = replace(_store(root / "images"), store_id="image-store")
    for record in case.identity.snapshot.records.values():
        if isinstance(record.data, CorrectionData):
            for evidence in record.data.evidence:
                _put(
                    store,
                    replace(
                        _resource(
                            evidence_url(evidence), "images/evidence.png", RAW_IMAGE
                        ),
                        region=SourceRegion(evidence.region),
                    ),
                    RAW_IMAGE,
                )
    sealed = seal_batch(store)
    images = FrozenImages(store.root, store.store_id, sealed.batch_id)
    if field == "card_type":
        case.vocabulary = Vocabulary(
            bindings=(
                *case.vocabulary.bindings,
                Binding(region=region, kind="type", raw="Spell", code="spell"),
            )
        )
    case.images = images
    case.plan = plan_text_observations(case.identity, case.provider, images=images)
    return CorrectionCase(case, images, store.root)
