"""Run exhaustive SIFT, resume the score matrix and adopt reviewed findings."""

from dataclasses import replace
from typing import TYPE_CHECKING

import numpy as np
import pytest
from PIL import Image
from typer.testing import CliRunner

from sve_carddb.cli import app
from sve_carddb.core.json import canonical, digest
from sve_carddb.domains.digital.art_matches.loader import load
from sve_carddb.domains.digital.art_matches.models import Witness
from sve_carddb.domains.registry.storage import encode
from sve_carddb.images.art_sift import opencv_version
from sve_carddb.parse.pages.official_svwb import image_url
from sve_carddb.workflows.digital_art.inputs import (
    Bitmap,
    Gallery,
    Query,
    Render,
    Role,
    Run,
)
from sve_carddb.workflows.digital_art.review import Report, Styles, adopt, classify
from sve_carddb.workflows.digital_art.scoring import compare

if TYPE_CHECKING:
    from pathlib import Path

    from numpy.typing import NDArray

    from sve_carddb.domains.digital.art_matches.loader import Snapshot
    from sve_carddb.workflows.digital_art.review import Finding

CARD = "c:" + "1" * 32
FACE = "f:" + "2" * 32
PRINTING = "p:" + "3" * 32
AS_OF = "2026-11-29"


def bitmap(path: Path, pixels: NDArray[np.uint8]) -> Bitmap:
    Image.fromarray(pixels).save(path)
    return Bitmap(path, digest(path.read_bytes()), (0, 0, 320, 240))


def query(number: int, image: Bitmap) -> Query:
    return Query(
        f"a:{number:032x}",
        CARD,
        Witness(
            printing_id=PRINTING,
            face_id=FACE,
            image_url="https://shadowverse-evolve.com/synthetic.png",
            image_sha256=image.sha256,
            crop=image.crop,
        ),
        image,
        {"svwb": frozenset()},
    )


@pytest.fixture
def comparison(tmp_path: Path) -> Run:
    rng = np.random.default_rng(2719)
    art = rng.integers(0, 256, (240, 320), dtype=np.uint8)
    blank = np.full_like(art, 160)
    partial = blank.copy()
    partial[80:180, 80:180] = art[80:180, 80:180]
    identical = bitmap(tmp_path / "same.png", art)
    gallery = Gallery(
        "svwb",
        digest(b"synthetic library"),
        (
            Render(
                identical, (Role(image_url("a" * 32), "22345678", "normal", "base"),)
            ),
        ),
    )
    return Run(
        AS_OF,
        (
            query(1, identical),
            query(2, bitmap(tmp_path / "partial.png", partial)),
            query(3, bitmap(tmp_path / "blank.png", blank)),
        ),
        (gallery,),
        {},
    )


def assert_review_and_resume(
    authored: Path, work: Path, comparison: Run, report: Report, grey: Finding
) -> None:
    [panel] = grey.pending.values()
    with Image.open(work / panel) as rendered:
        assert rendered.width > rendered.height
    score_paths = sorted((work / "scores").glob("*.bin"))
    saved = score_paths[0].stat().st_ino
    score_paths[1].unlink()
    assert (
        compare(authored, work, comparison, workers=1, progress=lambda _: None)
        == report
    )
    assert score_paths[0].stat().st_ino == saved
    with pytest.raises(ValueError, match="inputs changed"):
        compare(
            authored,
            work,
            replace(comparison, as_of="2026-11-30"),
            workers=1,
            progress=lambda _: None,
        )


def assert_append(repo: Path, other: Path, comparison: Run, snapshot: Snapshot) -> None:
    authored = repo / "authored"
    old_path = authored / snapshot.index.includes[0]
    old_bytes = old_path.read_bytes()
    compare(
        authored,
        other,
        replace(comparison, queries=(query(4, comparison.queries[0].bitmap),)),
        workers=1,
        progress=lambda _: None,
    )
    appended = CliRunner().invoke(
        app,
        [
            "digital-art-matches",
            "adopt",
            "--repo",
            str(repo),
            "--output",
            str(other),
            "--filing",
            "later",
        ],
    )
    assert appended.exit_code == 0, appended.output
    current = load(authored)
    assert current is not None
    assert current.index.includes == (
        "digital/art-matches/later/001.yaml",
        *snapshot.index.includes,
    )
    assert old_path.read_bytes() == old_bytes
    index_path = authored / "digital/art-matches/index.yaml"
    index_path.write_bytes(encode(snapshot.index))
    with pytest.raises(ValueError, match="closure"):
        load(authored)
    retried = CliRunner().invoke(
        app,
        [
            "digital-art-matches",
            "adopt",
            "--repo",
            str(repo),
            "--output",
            str(other),
            "--filing",
            "later",
        ],
    )
    assert retried.exit_code == 0, retried.output
    assert load(authored) == current


def test_exhaustive_resume_and_adoption(tmp_path: Path, comparison: Run) -> None:
    repo = tmp_path / "repo"
    work = tmp_path / "run"
    authored = repo / "authored"
    report = compare(authored, work, comparison, workers=2, progress=lambda _: None)
    matched, grey, negative = report.findings
    assert [r.state for r in report.findings] == ["matched", "unknown", "not_found"]
    assert matched.coverage.max_inliers >= 200
    assert 10 <= grey.coverage.max_inliers < 100
    assert negative.coverage.max_inliers == 0
    assert_review_and_resume(authored, work, comparison, report, grey)

    arguments = [
        "digital-art-matches",
        "adopt",
        "--repo",
        str(repo),
        "--output",
        str(work),
        "--filing",
        "synthetic",
    ]
    denied = CliRunner().invoke(app, arguments)
    assert denied.exit_code == 1
    assert "Supply every pending candidate verdict" in denied.output
    assert load(authored) is None
    decisions = tmp_path / "decisions.json"
    decisions.write_bytes(
        canonical(
            {
                "findings_sha256": digest((work / "findings.json").read_bytes()),
                "source": "Synthetic visual review",
                "reviewed_on": AS_OF,
                "verdicts": {grey.subject: {"1": "different"}},
            }
        )
    )
    accepted = CliRunner().invoke(app, [*arguments, "--decisions", str(decisions)])
    assert accepted.exit_code == 0, accepted.output
    snapshot = load(authored)
    assert snapshot is not None
    assert snapshot.index.includes == ("digital/art-matches/synthetic/001.yaml",)
    positive, reviewed, absent = snapshot.records()
    assert positive.state == "matched"
    assert reviewed.state == absent.state == "not_found"
    assert reviewed.catalogue_coverage == grey.coverage
    assert reviewed.manual_review is not None
    assert reviewed.manual_review.matched_candidates == ()
    assert absent.manual_review is None

    assert_append(repo, tmp_path / "run-next", comparison, snapshot)


def test_same_card_scope_includes_deduplicated_aliases(comparison: Run) -> None:
    [gallery] = comparison.galleries
    [render] = gallery.renders
    alias = Role(image_url("b" * 32), "32345678", "normal", "base")
    expanded = replace(
        gallery, renders=(replace(render, roles=(*render.roles, alias)),)
    )
    subject = comparison.queries[0]
    styles = Styles(None, (expanded,))
    assert classify(subject, expanded, [199], styles).finding.state == "unknown"
    linked = replace(subject, targets={"svwb": frozenset({alias.official_id})})
    finding = classify(linked, expanded, [100], styles).finding
    assert finding.state == "matched"
    assert finding.pending == {}
    assert finding.candidates[0].official_id == alias.official_id


def test_review_records_keep_automatic_and_human_matches_distinct(
    tmp_path: Path, comparison: Run
) -> None:
    [gallery] = comparison.galleries
    renders = tuple(
        Render(
            item.bitmap,
            (Role(image_url(letter * 32), f"2234567{i}", "normal", "base"),),
        )
        for i, (item, letter) in enumerate(
            zip(comparison.queries, "abc", strict=True), 1
        )
    )
    gallery = replace(gallery, renders=renders)
    finding = classify(
        comparison.queries[0], gallery, [220, 151, 37], Styles(None, (gallery,))
    ).finding
    report_path = tmp_path / "findings.json"
    report = Report(
        run_sha256=digest(b"synthetic report"),
        as_of=AS_OF,
        opencv_version=opencv_version(),
        findings=(finding,),
    )
    raw = canonical(report.model_dump(mode="json"))
    report_path.write_bytes(raw)
    decisions = tmp_path / "verdicts.json"
    decisions.write_bytes(
        canonical(
            {
                "findings_sha256": digest(raw),
                "source": "Synthetic review",
                "reviewed_on": AS_OF,
                "verdicts": {finding.subject: {"3": "same"}},
                "remaining_different": [finding.subject],
            }
        )
    )
    authored = tmp_path / "authored"
    assert adopt(authored, report_path, decisions, "hybrid") == 1
    snapshot = load(authored)
    assert snapshot is not None
    [record] = snapshot.records()
    assert [candidate.inliers for candidate in record.matches()] == [220, 37]
    assert [candidate.inliers for candidate in record.candidates] == [220, 37]
    assert record.manual_review is not None
    [manual] = record.manual_review.matched_candidates
    assert manual.official_id == "22345673"
