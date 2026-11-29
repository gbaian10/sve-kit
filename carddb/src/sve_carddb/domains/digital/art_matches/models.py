"""Reviewable image evidence and explicit unknown results."""

from typing import Annotated, Literal
from urllib.parse import urlsplit

from pydantic import Field, field_validator, model_validator

from sve_carddb.core.json import canonical, digest
from sve_carddb.core.models import Date, Hash, RecordData, Text, UInt
from sve_carddb.domains.digital.links.models import Game, Phase
from sve_carddb.domains.registry.records import CardId, FaceId, PrintingId
from sve_carddb.domains.registry.transitions.models import ArtId
from sve_carddb.images.art_matching import RECIPE, REVIEW_MAX, REVIEW_MIN

type Box = tuple[UInt, UInt, UInt, UInt]
type StyleKey = Annotated[str, Field(pattern=r"^[a-z][a-z0-9_-]*\Z")]

RANK_CUTOFF = 50


class Witness(RecordData):
    printing_id: PrintingId
    face_id: FaceId
    image_url: Text
    image_sha256: Hash
    crop: Box


class CandidateKey(RecordData):
    official_id: Text
    phase: Phase
    style_key: StyleKey

    def key(self) -> tuple[str, Phase, str]:
        """Identify an image style independently of its bytes."""
        return self.official_id, self.phase, self.style_key


class Candidate(CandidateKey):
    image_url: Text
    image_sha256: Hash
    crop: Box
    inliers: UInt
    sv1_card_page_sha256: Hash | None = Field(
        default=None, exclude_if=lambda value: value is None
    )


class ManualReview(RecordData):
    source: Text
    reviewed_on: Date
    matched_candidates: tuple[CandidateKey, ...]
    remaining_different: bool = Field(default=False, exclude_if=lambda value: not value)

    @field_validator("source")
    @classmethod
    def _source(cls, value: str) -> str:
        if not value.strip():
            raise ValueError("Manual art review requires a nonblank source")
        return value


class CatalogueCoverage(RecordData):
    catalogue_sha256: Hash
    max_inliers: UInt
    image_set_sha256: Hash | None = Field(
        default=None, exclude_if=lambda value: value is None
    )
    compared: Annotated[int, Field(gt=0)] | None = Field(
        default=None, exclude_if=lambda value: value is None
    )

    @model_validator(mode="after")
    def _image_set(self) -> CatalogueCoverage:
        if (self.compared is None) != (self.image_set_sha256 is None):
            raise ValueError(
                "Exact gallery evidence requires both the image-set hash and compared count"
            )
        return self


class ShortlistRun(RecordData):
    game: Game
    catalogue_sha256: Hash
    recipe: Literal["sift800-ratio075-ransac5-v1"]
    top_k: Literal[100]
    known_pairs: Annotated[int, Field(gt=0)]
    known_top50: UInt
    known_top100: UInt
    cross_scope_pairs: Annotated[int, Field(gt=0)]
    cross_scope_max_rank: Annotated[int, Field(ge=1, le=100)]
    cross_scope_over_50: UInt

    def key(self) -> str:
        """Include the ranking and calibration measurements in the decision identity."""
        return digest(canonical(self.model_dump(mode="json")))

    def qualified(self) -> bool:
        """The ranking validation is per digital game."""
        return (
            self.known_top50 * 100 >= self.known_pairs * 99
            and self.cross_scope_over_50 == 0
        )

    @model_validator(mode="after")
    def _rank_counts(self) -> ShortlistRun:
        if not self.known_top50 <= self.known_top100 <= self.known_pairs:
            raise ValueError("Invalid shortlist calibration counts")
        if self.cross_scope_over_50 > self.cross_scope_pairs or (
            bool(self.cross_scope_over_50) != (self.cross_scope_max_rank > RANK_CUTOFF)
        ):
            raise ValueError("Invalid cross-scope rank measurements")
        return self


class ShortlistEvidence(RecordData):
    run: Hash
    compared: Annotated[int, Field(ge=100)]
    max_inliers: UInt


class Record(RecordData):
    art_id: ArtId
    card_id: CardId
    face_id: FaceId
    game: Game
    state: Literal["matched", "not_found", "unknown"]
    same_card_targets: tuple[Text, ...]
    witness: Witness | None
    candidates: tuple[Candidate, ...]
    complete: bool
    review_level: Literal["model_reviewed", "sampled", "confirmed"]
    reason: Text
    scope: Literal["same_card", "catalogue"] = Field(
        default="same_card", exclude_if=lambda value: value == "same_card"
    )
    as_of: Date | None = Field(default=None, exclude_if=lambda value: value is None)
    catalogue_coverage: CatalogueCoverage | None = Field(
        default=None, exclude_if=lambda value: value is None
    )
    shortlist: ShortlistEvidence | None = Field(
        default=None, exclude_if=lambda value: value is None
    )
    manual_review: ManualReview | None = Field(
        default=None, exclude_if=lambda value: value is None
    )

    automatic_candidates: tuple[CandidateKey, ...] = Field(
        default=(), exclude_if=lambda value: not value
    )

    def matches(self) -> tuple[Candidate, ...]:
        """Return only candidates adopted by this conclusion."""
        if self.state != "matched":
            return ()
        if self.manual_review is not None:
            selected = {
                item.key()
                for item in (
                    *self.automatic_candidates,
                    *self.manual_review.matched_candidates,
                )
            }
            return tuple(c for c in self.candidates if c.key() in selected)
        return tuple(c for c in self.candidates if c.inliers >= REVIEW_MAX)

    def _validate_manual_review(
        self, scores: dict[tuple[str, Phase, str], int]
    ) -> None:
        manual = self.manual_review
        if self.automatic_candidates and (
            manual is None
            or self.catalogue_coverage is None
            or self.catalogue_coverage.compared is None
        ):
            raise ValueError(
                "Explicit automatic matches require an exhaustive result with manual review"
            )
        if manual is None:
            return
        if self.review_level != "confirmed" or self.state == "unknown":
            raise ValueError("Manual art review requires a confirmed conclusion")
        selected = {item.key() for item in manual.matched_candidates}
        if (
            len(selected) != len(manual.matched_candidates)
            or not selected <= scores.keys()
        ):
            raise ValueError("Manual art review must select unique existing candidates")
        automatic = {item.key() for item in self.automatic_candidates}
        if (
            len(automatic) != len(self.automatic_candidates)
            or automatic & selected
            or any(scores.get(key, 0) < REVIEW_MAX for key in automatic)
        ):
            raise ValueError(
                "Automatic art matches require distinct decisive candidates"
            )
        if (self.state == "matched") != bool(selected | automatic):
            raise ValueError("Manual art review matches must agree with its state")

    def _validate_catalogue(self) -> None:
        coverage = self.catalogue_coverage
        exhaustive = coverage is not None and coverage.compared is not None
        needs_coverage = (
            self.scope == "catalogue"
            and self.state == "not_found"
            and self.shortlist is None
        )
        if needs_coverage and coverage is None:
            raise ValueError("Catalogue absence requires complete catalogue evidence")
        if coverage is not None and not (
            needs_coverage
            or (exhaustive and self.scope == "catalogue" and self.shortlist is None)
        ):
            raise ValueError("Catalogue evidence requires an exhaustive comparison")
        compared = None if coverage is None else coverage.compared
        if compared is not None and (
            not self.complete
            or self.witness is None
            or not self.candidates
            or len(self.candidates) > compared
        ):
            raise ValueError(
                "Exhaustive evidence requires complete candidates and a witness"
            )
        if (self.scope == "catalogue") != (self.as_of is not None):
            raise ValueError("Catalogue evidence requires a comparison date")
        if coverage is not None and coverage.max_inliers != max(
            (candidate.inliers for candidate in self.candidates), default=-1
        ):
            raise ValueError("Catalogue evidence must retain a highest scoring image")

    def _validate_shortlist(self) -> None:
        shortlist = self.shortlist
        if shortlist is None:
            return
        if self.scope != "catalogue" or self.state == "matched" or self.manual_review:
            raise ValueError(
                "Shortlist evidence records absence or unresolved coverage"
            )
        if not self.candidates or self.witness is None or not self.complete:
            raise ValueError(
                "Shortlist evidence requires the completed shortlist and its witness"
            )
        if shortlist.max_inliers != max(
            candidate.inliers for candidate in self.candidates
        ):
            raise ValueError("Shortlist evidence must retain a highest scoring image")

    @model_validator(mode="after")
    def _comparison(self) -> Record:
        if (self.scope == "same_card") != bool(self.same_card_targets):
            raise ValueError("Only same-card scope requires same-card targets")
        if tuple(sorted(set(self.same_card_targets))) != self.same_card_targets:
            raise ValueError("Art targets must be sorted and unique")
        identifiers = (
            *self.same_card_targets,
            *(c.official_id for c in self.candidates),
        )
        if any(
            len(value) != (9 if self.game == "sv1" else 8)
            or not value.isascii()
            or not value.isdecimal()
            for value in identifiers
        ):
            raise ValueError("Digital art official ID width mismatch")
        scores = {c.key(): c.inliers for c in self.candidates}
        if len(scores) != len(self.candidates):
            raise ValueError("Duplicate digital art candidate")
        manual = self.manual_review
        self._validate_manual_review(scores)
        if self.state != "unknown" and (self.witness is None or not self.candidates):
            raise ValueError("Art conclusions require images and a witness")
        self._validate_catalogue()
        self._validate_shortlist()
        if self.state == "not_found" and (
            not self.complete
            or (
                manual is None and any(c.inliers >= REVIEW_MIN for c in self.candidates)
            )
        ):
            raise ValueError("Art absence requires all candidates below review")
        if (
            self.state == "matched"
            and manual is None
            and not any(c.inliers >= REVIEW_MAX for c in self.candidates)
        ):
            raise ValueError("Art match requires a decisive candidate")
        host = "shadowverse-portal.com" if self.game == "sv1" else "shadowverse-wb.com"
        if any(c.sv1_card_page_sha256 for c in self.candidates) and (
            self.game != "sv1"
            or self.catalogue_coverage is None
            or self.catalogue_coverage.compared is None
        ):
            raise ValueError("Card-page fallback requires an exhaustive SV1 comparison")
        if any(
            urlsplit(c.image_url).scheme != "https"
            or urlsplit(c.image_url).hostname != host
            for c in self.candidates
        ):
            raise ValueError("Digital art requires official image URLs")
        return self

    @field_validator("reason")
    @classmethod
    def _reason(cls, value: str) -> str:
        if not value.strip():
            raise ValueError("Art comparison reason must be nonblank")
        return value


class Index(RecordData):
    format: Literal[1]
    kind: Literal["digital_art_match_index"]
    recipe: Literal["sift800-ratio075-ransac5-v1"] = RECIPE
    opencv_version: Text
    as_of: Date
    includes: tuple[str, ...]
    shortlist_runs: dict[Hash, ShortlistRun] = Field(
        default_factory=dict, exclude_if=lambda value: not value
    )

    @model_validator(mode="after")
    def _run_keys(self) -> Index:
        if any(key != run.key() for key, run in self.shortlist_runs.items()):
            raise ValueError("Invalid shortlist run identity")
        return self


class Shard(RecordData):
    format: Literal[1]
    kind: Literal["digital_art_match_shard"]
    records: Annotated[tuple[Record, ...], Field(min_length=1)]
