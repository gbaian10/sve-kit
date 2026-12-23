"""Production EN evidence recomputed exclusively from sealed raw sources."""

from typing import TYPE_CHECKING

from sve_carddb.domains.registry.preview.archive import FrozenCards
from sve_carddb.domains.registry.preview.evidence import CardEvidence, FaceEvidence
from sve_carddb.parse.pages import extract_en
from sve_carddb.parse.pages.official_en import card_url

if TYPE_CHECKING:
    from sve_carddb.core.regions import Region
    from sve_carddb.domains.registry.preview.archive import FrozenJP
    from sve_carddb.domains.registry.preview.review_inputs import RegistryReviewInputs
    from sve_carddb.domains.registry.records import MappingReviewData


class FrozenEN(FrozenCards):
    def card(self, region: Region, card_no: str) -> CardEvidence | None:
        """Check exact region/URL and compute both observation hashes from raw bytes."""
        if region != "en":
            return None
        result = self._page(region, card_url(card_no))
        if result is None:
            return None
        source, page = result
        record = page.record.get()
        assert isinstance(record, extract_en.CardRecord)
        return CardEvidence(
            source,
            page.observation.get(),
            tuple(
                FaceEvidence(face.info["Rarity"], face.illustrator)
                for face in record.faces
            ),
        )


class FrozenRegions:
    def __init__(
        self,
        *,
        jp: FrozenJP,
        en: FrozenEN,
        review_inputs: RegistryReviewInputs | None = None,
    ) -> None:
        self.jp = jp
        self.en = en
        self.review_inputs = review_inputs

    def card(self, region: Region, card_no: str) -> CardEvidence | None:
        """Dispatch by the explicit region; suffixes never infer identity."""
        return (self.jp if region == "jp" else self.en).card(region, card_no)

    def coverage(self, review: MappingReviewData) -> bool:
        """Historical coverage comes only from independently verified registry inputs."""
        return self.review_inputs is not None and self.review_inputs.coverage(review)
