"""Project frozen scores into review evidence and append validated authored shards."""

import fcntl
import os
import re
from collections import defaultdict
from dataclasses import dataclass
from itertools import count
from pathlib import Path
from tempfile import TemporaryDirectory
from typing import TYPE_CHECKING, Literal

from pydantic import Field

from sve_carddb.core.authored import check_path
from sve_carddb.core.json import digest
from sve_carddb.core.models import Date, Hash, RecordData, Text, UInt
from sve_carddb.core.yaml import MAX_BYTES
from sve_carddb.domains.digital.art_matches.loader import check_images, load
from sve_carddb.domains.digital.art_matches.models import (
    Candidate,
    CandidateKey,
    CatalogueCoverage,
    Index,
    ManualReview,
    Record,
    Shard,
    Witness,
)
from sve_carddb.domains.digital.links.models import Game
from sve_carddb.domains.registry.records import CardId
from sve_carddb.domains.registry.storage import encode, write_files
from sve_carddb.domains.registry.transitions.models import ArtId
from sve_carddb.images.art_matching import REVIEW_MAX, REVIEW_MIN

if TYPE_CHECKING:
    from collections.abc import Sequence

    from sve_carddb.domains.digital.art_matches.loader import Snapshot
    from sve_carddb.domains.digital.links.models import Phase
    from sve_carddb.workflows.digital_art.inputs import (
        Bitmap,
        Gallery,
        Query,
        Render,
        Role,
    )

CROSS_CARD_MIN = 200
type Verdict = Literal["same", "different"]
type StyleIdentity = tuple[Game, str, Phase, str]
type State = Literal["matched", "not_found", "unknown"]


class Finding(RecordData):
    art_id: ArtId
    card_id: CardId
    game: Game
    witness: Witness
    coverage: CatalogueCoverage
    candidates: tuple[Candidate, ...]
    automatic: tuple[UInt, ...]
    pending: dict[str, str]
    state: State

    @property
    def subject(self) -> str:
        """Identify one illustration and game in the decisions file."""
        return f"{self.art_id}/{self.game}"


class Report(RecordData):
    run_sha256: Hash
    as_of: Date
    opencv_version: Text
    findings: tuple[Finding, ...]


class Decisions(RecordData):
    findings_sha256: Hash
    source: Text
    reviewed_on: Date
    verdicts: dict[str, dict[str, Verdict]] = Field(default_factory=dict)
    remaining_different: tuple[str, ...] = ()


class Styles:
    def __init__(
        self, adopted: Snapshot | None, galleries: tuple[Gallery, ...]
    ) -> None:
        records = () if adopted is None else adopted.records()
        self.by_url: dict[StyleIdentity, tuple[str, str]] = {}
        self.by_style: dict[StyleIdentity, tuple[str, str]] = {}
        self.occupied: dict[tuple[Game, str], set[str]] = defaultdict(set)
        self.pairs: dict[tuple[Game, str, str], dict[Phase, str]] = defaultdict(dict)
        for record in records:
            for item in record.candidates:
                self._remember(record.game, item)
        for gallery in galleries:
            for render in gallery.renders:
                for role in render.roles:
                    self.pairs[gallery.game, role.official_id, role.label][
                        role.phase
                    ] = role.url

    def _remember(self, game: Game, candidate: Candidate) -> None:
        official, phase, style = candidate.key()
        self.by_url[game, official, phase, candidate.image_url] = (
            style,
            candidate.image_sha256,
        )
        self.by_style[game, official, phase, style] = (
            candidate.image_url,
            candidate.image_sha256,
        )
        self.occupied[game, official].add(style)

    def _label(self, game: Game, role: Role) -> str:
        official, phase, label = role.official_id, role.phase, role.label
        if (
            label in {"base", "ts-rotation"}
            and (game, official, phase, label) not in self.by_style
        ):
            return label
        other: Phase = "evolved" if phase == "normal" else "normal"
        url = self.pairs[game, official, label].get(other)
        known = (
            self.by_url.get((game, official, other, url)) if url is not None else None
        )
        if known is not None and (game, official, phase, known[0]) not in self.by_style:
            return known[0]
        occupied = self.occupied[game, official]
        return next(
            label for i in count(1) if (label := f"alternate-{i:03d}") not in occupied
        )

    def candidate(
        self, game: Game, render: Render, score: int, *, linked: tuple[Role, ...] = ()
    ) -> Candidate:
        """Keep established style identifiers when a deduplicated bitmap has aliases."""

        def order(role: Role) -> tuple[bool, bool, bool, Role]:
            known = self.by_url.get((game, role.official_id, role.phase, role.url))
            return (
                known is None or known[1] != render.bitmap.sha256,
                role.label != "base",
                not role.url.endswith(f"_{role.official_id}.png")
                if game == "sv1"
                else False,
                role,
            )

        role = min(linked or render.roles, key=order)
        known = self.by_url.get((game, role.official_id, role.phase, role.url))
        if known is not None and known[1] != render.bitmap.sha256:
            raise ValueError("Frozen digital bitmap conflicts with an adopted style")
        item = Candidate(
            official_id=role.official_id,
            phase=role.phase,
            style_key=self._label(game, role) if known is None else known[0],
            image_url=role.url,
            image_sha256=render.bitmap.sha256,
            crop=render.bitmap.crop,
            inliers=score,
            sv1_card_page_sha256=role.card_page_sha256 or None,
        )
        self._remember(game, item)
        return item


@dataclass(frozen=True)
class Review:
    finding: Finding
    panels: dict[str, Bitmap]


def classify(
    query: Query, gallery: Gallery, scores: Sequence[int], styles: Styles
) -> Review:
    """Keep every reviewable score and at least one highest scoring image."""
    ranked = sorted(
        ((i, score) for i, score in enumerate(scores) if score >= REVIEW_MIN),
        key=lambda pair: (-pair[1], pair[0]),
    )
    if not ranked:
        best = max(range(len(scores)), key=scores.__getitem__)
        ranked = [(best, scores[best])]
    pending = {}
    automatic = []
    candidates = []
    panels = {}
    for index, (position, score) in enumerate(ranked, 1):
        render = gallery.renders[position]
        linked = tuple(
            role
            for role in render.roles
            if role.official_id in query.targets[gallery.game]
        )
        within_scope = REVIEW_MAX <= score < CROSS_CARD_MIN and bool(linked)
        candidate = styles.candidate(
            gallery.game, render, score, linked=linked if within_scope else ()
        )
        candidates.append(candidate)
        if score >= CROSS_CARD_MIN or within_scope:
            automatic.append(index)
        elif score >= REVIEW_MIN:
            key = str(index)
            pending[key] = f"review/{query.art_id[2:]}-{gallery.game}-{index}.jpg"
            panels[key] = render.bitmap
    state: State = "matched" if automatic else "unknown" if pending else "not_found"
    return Review(
        Finding(
            art_id=query.art_id,
            card_id=query.card_id,
            game=gallery.game,
            witness=query.witness,
            coverage=CatalogueCoverage(
                catalogue_sha256=gallery.sha256,
                image_set_sha256=gallery.fingerprint,
                compared=len(scores),
                max_inliers=ranked[0][1],
            ),
            candidates=tuple(candidates),
            automatic=tuple(automatic),
            pending=pending,
            state=state,
        ),
        panels,
    )


def _record(finding: Finding, as_of: str, decisions: Decisions | None) -> Record:
    manual = None
    automatic: tuple[CandidateKey, ...] = ()
    candidates = finding.candidates
    state = finding.state
    if finding.pending:
        if decisions is None:
            raise ValueError(
                f"Supply every pending candidate verdict for {finding.subject}"
            )
        verdicts = decisions.verdicts.get(finding.subject, {})
        remaining = finding.subject in decisions.remaining_different
        if verdicts.keys() - finding.pending.keys() or (
            verdicts.keys() != finding.pending.keys() and not (remaining and verdicts)
        ):
            raise ValueError(
                f"Supply every pending candidate verdict for {finding.subject}"
            )
        keys = tuple(
            CandidateKey(
                official_id=item.official_id, phase=item.phase, style_key=item.style_key
            )
            for item in candidates
        )
        automatic = tuple(keys[i - 1] for i in finding.automatic)
        matched = tuple(
            keys[int(i) - 1] for i, value in verdicts.items() if value == "same"
        )
        state = "matched" if matched or automatic else "not_found"
        manual = ManualReview(
            source=decisions.source,
            reviewed_on=decisions.reviewed_on,
            matched_candidates=matched,
            remaining_different=remaining,
        )
        retained = {1, *finding.automatic, *(int(i) for i in verdicts)}
        candidates = tuple(
            item for i, item in enumerate(candidates, 1) if i in retained
        )
    return Record(
        art_id=finding.art_id,
        card_id=finding.card_id,
        face_id=finding.witness.face_id,
        game=finding.game,
        scope="catalogue",
        state=state,
        same_card_targets=(),
        as_of=as_of,
        witness=finding.witness,
        candidates=candidates,
        complete=True,
        catalogue_coverage=finding.coverage,
        manual_review=manual,
        automatic_candidates=automatic,
        review_level="model_reviewed" if manual is None else "confirmed",
        reason=f"以固定 SIFT recipe 逐對驗證 {finding.coverage.compared} 張凍結圖庫圖片。"
        + ("" if manual is None else "人工裁決涵蓋所有待審候選。"),
    )


def _shards(records: tuple[Record, ...]) -> list[bytes]:
    result = []
    for offset in range(0, len(records), 50):
        batch = records[offset : offset + 50]
        pending = [batch]
        while pending:
            group = pending.pop()
            raw = encode(Shard(format=1, kind="digital_art_match_shard", records=group))
            if len(raw) < MAX_BYTES:
                result.append(raw)
            elif len(group) > 1:
                middle = len(group) // 2
                pending.extend((group[middle:], group[:middle]))
            else:
                raise ValueError("Art decision exceeds the authored shard size limit")
    return result


def adopt(
    authored: Path, report_path: Path, decisions_path: Path | None, filing: str
) -> int:
    """Append a new filing only when decisions cover the exact private review."""
    if re.fullmatch(r"[A-Za-z0-9_-]+", filing) is None:
        raise ValueError("Invalid art match filing key")
    raw = report_path.read_bytes()
    report = Report.model_validate_json(raw)
    decisions = (
        None
        if decisions_path is None
        else Decisions.model_validate_json(decisions_path.read_bytes())
    )
    pending = {f.subject for f in report.findings if f.pending}
    if decisions is not None and (
        decisions.findings_sha256 != digest(raw)
        or decisions.verdicts.keys() - pending
        or set(decisions.remaining_different) - pending
    ):
        raise ValueError("Decisions do not refer to this findings report")
    records = tuple(_record(f, report.as_of, decisions) for f in report.findings)
    if not records:
        raise ValueError("No art findings to adopt")
    directory = authored / "digital/art-matches"
    check_path(authored, directory)
    directory.parent.mkdir(parents=True, exist_ok=True)
    descriptor = os.open(directory.parent, os.O_RDONLY | os.O_DIRECTORY)
    try:
        fcntl.flock(descriptor, fcntl.LOCK_EX)
        _install(authored, filing, records, report)
    finally:
        os.close(descriptor)
    return len(records)


def _install(
    authored: Path, filing: str, records: tuple[Record, ...], report: Report
) -> None:
    directory = authored / "digital/art-matches"
    target = directory / filing
    check_path(authored, target)
    shards = {f"{i:03}.yaml": raw for i, raw in enumerate(_shards(records), 1)}
    planned = frozenset(
        (target / name).relative_to(authored).as_posix() for name in shards
    )
    if target.exists() and not (
        target.is_dir()
        and {path.name for path in target.iterdir()} == shards.keys()
        and all(
            (path := target / name).is_file()
            and not path.is_symlink()
            and path.read_bytes() == raw
            for name, raw in shards.items()
        )
    ):
        raise ValueError("Art filing already exists with different content")
    before = load(authored, installing=planned if target.exists() else frozenset())
    old = () if before is None else before.records()
    index = (
        before.index
        if before is not None
        else Index(
            format=1,
            kind="digital_art_match_index",
            as_of=report.as_of,
            opencv_version=report.opencv_version,
            includes=(),
        )
    )
    if index.opencv_version != report.opencv_version:
        raise ValueError("Art match index uses a different OpenCV version")
    indexed = set(index.includes)
    if planned <= indexed:
        return
    subjects = {(r.art_id, r.game) for r in records}
    if len(subjects) != len(records) or subjects.intersection(
        (r.art_id, r.game) for r in old
    ):
        raise ValueError("Art subject is already adopted")
    check_images((*old, *records), {})
    includes = tuple(sorted(indexed | planned))
    new_index = encode(index.model_copy(update={"includes": includes}))
    if len(new_index) >= MAX_BYTES:
        raise ValueError("Art match index exceeds the authored size limit")
    with TemporaryDirectory(dir=directory.parent, prefix=".art-matches-") as staging:
        staged = Path(staging) / directory.name
        if before is None:
            write_files({staged / filing / name: raw for name, raw in shards.items()})
            write_files({staged / "index.yaml": new_index})
            staged.rename(directory)
        else:
            if not target.exists():
                write_files({staged / name: raw for name, raw in shards.items()})
                staged.rename(target)
            staged_index = Path(staging) / "index.yaml"
            write_files({staged_index: new_index})
            staged_index.replace(directory / "index.yaml")
