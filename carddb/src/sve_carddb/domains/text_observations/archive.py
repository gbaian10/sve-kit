"""Independent JP/EN transcription from verified sealed card sources."""

from typing import TYPE_CHECKING

from sve_carddb.core.json import digest
from sve_carddb.domains import physical_sources
from sve_carddb.domains.text_observations.models import FaceContent, TextCard
from sve_carddb.domains.text_observations.presence import detect_presence
from sve_carddb.ingest.archive.frozen_sources import FrozenSources
from sve_carddb.parse.pages import extract_en as official_en
from sve_carddb.parse.pages import extract_jp as official_jp
from sve_carddb.parse.pages import official_en as en
from sve_carddb.parse.pages import official_jp as jp

if TYPE_CHECKING:
    from collections.abc import Mapping
    from pathlib import Path

    from sve_carddb.core.regions import Region


def jp_face(face: official_jp.Face) -> FaceContent:
    """Retain each exact JP field, including absent effects and ordered sections."""
    return FaceContent(
        name=face.name,
        effect=face.text,
        sections=tuple(face.sections),
        class_raw=face.card_class,
        type_raw=face.card_type,
        stats=(face.cost, face.power, face.hp),
        traits=tuple(face.traits),
        title=face.title,
        flavor=face.flavor,
    )


def en_face(face: official_en.Face) -> FaceContent:
    """Use the new EN section transcription rather than its historical full-text shape."""
    return FaceContent(
        name=face.name,
        effect=face.text,
        sections=tuple(face.sections),
        class_raw=face.info["Class"],
        type_raw=face.info["Card Type"],
        stats=(face.stats["cost"], face.stats["power"], face.stats["hp"]),
        traits=tuple(face.traits),
        title=face.info.get("Universe"),
        flavor=face.speech,
    )


def verify_card(card: TextCard) -> None:
    """Reproduce frozen extraction and every result before accepting projected text."""
    if card.raw is None and card.verify_extraction():
        return
    if card.raw is None:
        if card.effect_presence:
            raise ValueError("Effect presence has no frozen source bytes")
        return
    region, number = card.observation.region, card.observation.card_no
    if digest(card.raw) != card.source.sha256:
        raise ValueError("Effect presence frozen source hash mismatch")
    record = (
        official_jp.extract_card(card.raw, number=number)
        if region == "jp"
        else official_en.extract_card(card.raw, number=number)
    )
    faces = tuple(
        jp_face(face) if isinstance(face, official_jp.Face) else en_face(face)
        for face in record.faces
    )
    official_format = (
        record.official_format if isinstance(record, official_en.CardRecord) else None
    )
    expected = tuple(
        detect_presence(
            card.raw, card.source, region=region, number=number, source_index=index
        )
        for index in range(len(faces))
    )
    if (card.faces, card.effect_presence, card.official_format) != (
        faces,
        expected,
        official_format,
    ):
        raise ValueError("Effect presence/extraction cannot be reproduced")


class FrozenTexts:
    def __init__(
        self,
        root: Path,
        store_id: str,
        batch_id: str,
        *,
        region: Region,
        parser_version: str,
        sources: FrozenSources | None = None,
    ) -> None:
        self.sources = sources or FrozenSources(root, store_id, batch_id)
        self.sources.require_scope(root, store_id, batch_id)
        self.region = region
        self.parser_version = parser_version
        self.current = {
            item.url: item.source_version_id for item in self.sources.current_versions
        }
        self._versions: dict[str, tuple[str, ...]] | None = None

    def versions(self, region: Region, card_no: str) -> tuple[str, ...]:
        """Include historical entries even when the batch's current selection changed."""
        if region != self.region:
            return ()
        url = (jp if region == "jp" else en).card_url(card_no)
        if self._versions is None:
            by_url: dict[str, list[str]] = {}
            for version in sorted(self.sources.version_ids):
                descriptor = self.sources.descriptor(version)
                if (descriptor.provider, descriptor.kind) == (self.region, "card"):
                    by_url.setdefault(descriptor.url, []).append(descriptor.id)
            self._versions = {
                key: tuple(sorted(values)) for key, values in by_url.items()
            }
        return self._versions.get(url, ())

    def card(self, region: Region, card_no: str) -> TextCard | None:
        """Reuse verified frozen projections; never visit live or latest."""
        if region != self.region:
            return None
        url = (jp if region == "jp" else en).card_url(card_no)
        version = self.current.get(url)
        if version is None:
            return None
        return self.version(region, card_no, version)

    def version(self, region: Region, card_no: str, version: str) -> TextCard:
        """Read a specified historical version inside this exact sealed batch."""
        if region != self.region:
            raise ValueError("Frozen historical text region mismatch")
        url = (jp if region == "jp" else en).card_url(card_no)
        source, descriptor = self.sources.metadata(
            version, parser_version=self.parser_version
        )
        if (descriptor.provider, descriptor.kind, descriptor.url, source.kind) != (
            region,
            "card",
            url,
            "official_page",
        ):
            raise ValueError("Frozen text source identity/media mismatch")
        page = physical_sources.page(
            self.sources, version, region=region, parser_version=self.parser_version
        )
        text = page.text.get()
        if text.source == source:
            return text
        return text.model_copy(update={"source": source})


class RegionalTexts:
    def __init__(self, providers: Mapping[Region, FrozenTexts]) -> None:
        self.providers = dict(providers)

    def card(self, region: Region, card_no: str) -> TextCard | None:
        """Dispatch only by explicit region; never infer regional identity from suffixes."""
        provider = self.providers.get(region)
        return None if provider is None else provider.card(region, card_no)
