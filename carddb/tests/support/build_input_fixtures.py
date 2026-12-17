"""Synthetic sealed raw inputs shared by identity and product evidence tests."""

from dataclasses import replace
from typing import TYPE_CHECKING

from sve_carddb.core.json import canonical
from sve_carddb.core.provenance import SourceUse
from sve_carddb.core.regions import SourceRegion
from sve_carddb.domains.products.evidence import resolve_evidence
from sve_carddb.domains.registry.inputs import Card
from sve_carddb.domains.registry.preview.evidence import CardEvidence, FaceEvidence
from sve_carddb.domains.registry.records import Observation
from sve_carddb.domains.registry.review import observation
from sve_carddb.domains.registry.storage import read_yaml
from sve_carddb.ingest.archive.frozen_sources import FrozenSources
from sve_carddb.ingest.archive.manifest import Kind
from sve_carddb.ingest.archive.source_archive import seal_batch
from sve_carddb.parse.pages import official_en
from sve_carddb.parse.pages.official_jp import card_url

from ..ingest.test_source_archive import _put, _resource, _store
from .identity_evidence_fixtures import MemoryEvidence
from .product_fixtures import first_record, install, obj

if TYPE_CHECKING:
    from pathlib import Path

    from sve_carddb.core.regions import Region as CardRegion
    from sve_carddb.domains.products.loader import ProductSnapshot
    from sve_carddb.domains.registry.preview import PreviewPlan
    from sve_carddb.domains.registry.review import Inputs

NAME = "products/family/BP02/001.yaml"


def frozen_provider(inputs: Inputs, temporary: Path) -> tuple[MemoryEvidence, Path]:
    store = _store(temporary)
    cards = {("jp", item.number): item for item in inputs.jp.values()}
    cards.update({("en", item.number): item for item in inputs.en.values()})
    for (region, number), card in cards.items():
        raw = b"<html>" + card.model_dump_json().encode() + b"</html>"
        url = card_url(number) if region == "jp" else official_en.card_url(number)
        _put(
            store,
            replace(
                _resource(url, f"raw/{region}-{number}.html", raw, Kind.CARD),
                region=SourceRegion.JP if region == "jp" else SourceRegion.EN,
            ),
            raw,
        )
    sealed = seal_batch(store)
    sources = FrozenSources(store.root, store.store_id, sealed.batch_id)
    found: dict[tuple[CardRegion, str], CardEvidence] = {}
    for current in sources.inventory.current:
        source, raw, descriptor = sources.read(
            current.source_version_id, parser_version="synthetic-json-html-v1"
        )
        card = Card.model_validate_json(raw[len(b"<html>") : -len(b"</html>")])
        observed_region: CardRegion = "jp" if descriptor.provider == "jp" else "en"
        found[observed_region, card.number] = CardEvidence(
            source,
            Observation.model_validate_json(
                canonical(observation(card, observed_region))
            ),
            tuple(FaceEvidence("LG", None) for _ in card.faces),
        )
    return MemoryEvidence(found, frozenset({inputs.jp_hash})), store.root


def reference_identity_source(root: Path, provider: MemoryEvidence) -> None:
    source = provider.cards["jp", "BP02-071"].source
    raw = obj(read_yaml(root / NAME))
    first_record(raw)["evidence"] = [
        {
            "batch_id": source.archive.batch_id,
            "source_version_id": source.id,
            "locator": "product block 0",
            "role": "family review",
        }
    ]
    install(root, NAME, raw)


def expected_uses(
    catalog: ProductSnapshot, plan: PreviewPlan, store: Path
) -> tuple[SourceUse, ...]:
    references = tuple(
        ref for record in catalog.records.values() for ref in record.evidence
    )
    evidence = resolve_evidence(references, {"test-store": store})
    products = tuple(
        SourceUse(
            source=evidence[ref].source,
            usage="product_evidence_closure",
            locator=canonical(ref.model_dump(mode="json")).decode(),
        )
        for ref in references
    )
    return (*products, *plan.source_uses())
