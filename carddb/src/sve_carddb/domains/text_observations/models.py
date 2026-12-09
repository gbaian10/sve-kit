"""Immutable exact face content and provenance at the observation boundary."""

from typing import Protocol

from pydantic import Field, JsonValue, PrivateAttr

from sve_carddb.core.json import canonical, digest, object_value
from sve_carddb.core.models import RecordData
from sve_carddb.core.provenance import Source
from sve_carddb.core.regions import Region
from sve_carddb.domains.registry.records import Observation
from sve_carddb.domains.text_observations.presence import EffectPresence
from sve_carddb.parse.html import parse, select_all, select_one
from sve_carddb.parse.pages.extract_en import OfficialFormat


class FaceContent(RecordData):
    name: str
    effect: str | None
    sections: tuple[str, ...] = ()
    class_raw: str
    type_raw: str
    stats: tuple[str, str, str]
    traits: tuple[str, ...] = ()
    title: str | None = None
    flavor: str | None = None

    def fields(self) -> dict[str, JsonValue]:
        """Keep current-bearing fields exact; flavor belongs to the physical printing."""
        return object_value(self.model_dump(mode="json", exclude={"flavor"}))

    def fingerprint(self) -> str:
        """Hash complete current-bearing content without normalizing wording."""
        return digest(canonical(self.wording_fields()))

    def wording_fields(self) -> dict[str, JsonValue]:
        """Use the wording-face-v1 field names while preserving extractor values."""
        return {
            "name": self.name,
            "class": self.class_raw,
            "type": self.type_raw,
            "cost": self.stats[0],
            "attack": self.stats[1],
            "defense": self.stats[2],
            "traits": list[JsonValue](self.traits),
            "title": self.title,
            "text": self.effect,
            "sections": list[JsonValue](self.sections),
        }

    def possible_no_effect(self) -> bool:
        """Provide a conservative diagnostic hint, never an empty-text inference."""
        return (
            self.effect is None
            and not self.sections
            and self.type_raw in {"フォロワー", "Follower"}
            and all(value.isascii() and value.isdecimal() for value in self.stats)
        )


class TextCard(RecordData):
    source: Source
    observation: Observation
    faces: tuple[FaceContent, ...]
    image_src: tuple[str, ...] = ()
    date_raw: str | None = None
    has_errata_link: bool = False
    official_format: OfficialFormat | None = None
    effect_presence: tuple[EffectPresence, ...] = ()
    raw: bytes | None = Field(default=None, exclude=True)

    _verified: (
        tuple[
            Source,
            Observation,
            tuple[FaceContent, ...],
            tuple[EffectPresence, ...],
            OfficialFormat | None,
        ]
        | None
    ) = PrivateAttr(default=None)
    _whitespace: tuple[str | None, ...] = PrivateAttr(default=())

    def accept_extraction(self, whitespace: tuple[str | None, ...]) -> None:
        """Retain the verified projection, allowing raw bytes and DOM to be released."""
        self._verified = (
            self.source,
            self.observation,
            self.faces,
            self.effect_presence,
            self.official_format,
        )
        self._whitespace = whitespace

    def verify_extraction(self) -> bool:
        """Compare a reused projection with the values accepted at its source boundary."""
        if self._verified is None:
            return False
        source = self._verified[0]
        if self._verified != (
            self.source.model_copy(update={"parser_version": source.parser_version}),
            self.observation,
            self.faces,
            self.effect_presence,
            self.official_format,
        ):
            raise ValueError("Effect presence/extraction cannot be reproduced")
        return True

    def projected(self, index: int) -> FaceContent:
        """Change only proven absence; unknown empty values remain deferred."""
        content = self.faces[index]
        if not self.effect_presence:
            return content
        proof = self.effect_presence[index]
        effect = content.effect
        if proof.result.state == "absent":
            if effect not in {None, ""}:
                raise ValueError("Absent effect presence contradicts extracted effect")
            effect = ""
        elif proof.result.state == "unknown" and effect in {None, ""}:
            effect = None
        elif (
            proof.result.state == "present"
            and effect is not None
            and not effect
            and not content.sections
        ):
            if self._whitespace:
                effect = self._whitespace[index] or effect
                return content.model_copy(update={"effect": effect})
            if self.raw is None:
                return content
            face = select_all(parse(self.raw.decode()), ".cardlist-Detail_Box_Inner")[
                index
            ]
            container = select_one(face, ".detail")
            if (
                container is not None
                and container.text()
                and not container.text().strip()
            ):
                effect = container.text()
        return content.model_copy(update={"effect": effect})


class TextProvider(Protocol):
    def card(self, region: Region, card_no: str) -> TextCard | None:
        """Resolve a pinned source and independently transcribe every physical face."""
        ...


class FaceObservation(RecordData):
    card_id: str
    printing_id: str
    face_id: str
    region: Region
    card_no: str
    source_index: int
    card: TextCard
    content: FaceContent
    correction_keys: tuple[str, ...] = ()
    correction_ids: tuple[str, ...] = ()

    def locator(self) -> str:
        """Bind the use to the original physical source index, never inferred ordinals."""
        return canonical(
            {
                "region": self.region,
                "card_no": self.card_no,
                "face_index": self.source_index,
            }
        ).decode()


def candidate_revision_id(item: FaceObservation) -> str:
    """Bind a candidate identity to its exact face/region/content, never crawl order."""
    identity: list[JsonValue] = [item.face_id, item.region, item.content.fingerprint()]
    if item.correction_keys:
        identity.extend(item.correction_keys)
    return "rev:v1:" + digest(canonical(identity)).removeprefix("sha256:")
