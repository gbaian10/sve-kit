"""Score each ordered pair and retain completed query rows across interruptions."""

from concurrent.futures import ThreadPoolExecutor
from dataclasses import asdict
from functools import partial
from typing import TYPE_CHECKING, cast

import cv2
import numpy as np
from pydantic import JsonValue

from sve_carddb.core.json import canonical, digest
from sve_carddb.domains.digital.art_matches.loader import load
from sve_carddb.domains.registry.storage import write_files
from sve_carddb.images import art_sift
from sve_carddb.images.art_matching import RECIPE
from sve_carddb.workflows.digital_art.review import Report, Styles, classify

if TYPE_CHECKING:
    from collections.abc import Callable
    from pathlib import Path

    from numpy.typing import NDArray

    from sve_carddb.workflows.digital_art.inputs import Bitmap, Gallery, Query, Run


def _crop(bitmap: Bitmap, *, grey: bool) -> NDArray[np.uint8]:
    flags = cv2.IMREAD_GRAYSCALE if grey else cv2.IMREAD_COLOR
    image = cv2.imdecode(np.frombuffer(bitmap.read(), dtype=np.uint8), flags)
    if image is None:
        raise ValueError("Cannot decode frozen illustration bitmap")
    left, top, right, bottom = bitmap.crop
    if right > image.shape[1] or bottom > image.shape[0]:
        raise ValueError("Frozen illustration crop is outside its bitmap")
    return cast("NDArray[np.uint8]", image[top:bottom, left:right])


def _extract(bitmap: Bitmap) -> art_sift.Features:
    ok, raw = cv2.imencode(".png", _crop(bitmap, grey=True))
    if not ok:
        raise ValueError("Cannot encode illustration crop")
    return art_sift.features(raw.tobytes())


def _checkpoint(output: Path, query: Query, gallery: Gallery) -> Path:
    return output / "scores" / f"{query.art_id[2:]}-{gallery.game}.bin"


def _score(
    query: Query,
    *,
    features: tuple[art_sift.Features, ...],
    output: Path,
    gallery: Gallery,
) -> None:
    left = _extract(query.bitmap)
    scores = np.fromiter(
        (art_sift.inliers(left, right) for right in features),
        dtype="<u2",
        count=len(features),
    )
    raw = scores.tobytes()
    write_files(
        {_checkpoint(output, query, gallery): digest(raw).encode("ascii") + raw}
    )


def _read_scores(path: Path, size: int) -> list[int]:
    recorded = path.read_bytes()
    checksum, raw = recorded[:71], recorded[71:]
    if len(raw) != 2 * size or checksum != digest(raw).encode("ascii"):
        raise ValueError(f"Invalid score checkpoint: {path.name}")
    return [int(score) for score in np.frombuffer(raw, dtype="<u2")]


def _panel(left: NDArray[np.generic], bitmap: Bitmap, score: int) -> bytes:
    right = cv2.resize(
        _crop(bitmap, grey=False), (360, 270), interpolation=cv2.INTER_AREA
    )
    image = cv2.copyMakeBorder(
        np.hstack((left, right)), 30, 0, 0, 0, cv2.BORDER_CONSTANT
    )
    cv2.putText(
        image,
        f"SVE                                   Digital / SIFT {score}",
        (8, 21),
        cv2.FONT_HERSHEY_SIMPLEX,
        0.55,
        (255, 255, 255),
        1,
        cv2.LINE_AA,
    )
    ok, encoded = cv2.imencode(".jpg", image)
    if not ok:
        raise ValueError("Cannot encode side-by-side illustration")
    return encoded.tobytes()


def _plan(run: Run, adopted: str | None) -> bytes:
    witnesses: list[JsonValue] = [
        [
            query.art_id,
            query.card_id,
            query.witness.model_dump(mode="json"),
            {
                game: list[JsonValue](sorted(targets))
                for game, targets in query.targets.items()
            },
        ]
        for query in run.queries
    ]
    libraries: list[JsonValue] = [
        [
            gallery.game,
            gallery.sha256,
            [
                [
                    render.bitmap.sha256,
                    list(render.bitmap.crop),
                    [asdict(role) for role in render.roles],
                ]
                for render in gallery.renders
            ],
        ]
        for gallery in run.galleries
    ]
    return canonical(
        {
            "recipe": RECIPE,
            "opencv": art_sift.opencv_version(),
            "as_of": run.as_of,
            "witnesses": witnesses,
            "galleries": libraries,
            "sv1_omissions": dict[str, JsonValue](run.exclusions),
            "authored_index": adopted,
        }
    )


def _score_gallery(
    output: Path,
    gallery: Gallery,
    queries: tuple[Query, ...],
    workers: int,
    progress: Callable[[str], None],
) -> None:
    pending = tuple(
        query for query in queries if not _checkpoint(output, query, gallery).exists()
    )
    progress(
        f"{gallery.game}: {len(gallery.renders)} images; {len(queries) - len(pending)}/{len(queries)} score rows already on disk"
    )
    if not pending:
        return
    with ThreadPoolExecutor(max_workers=workers) as pool:
        features = tuple(
            pool.map(
                _extract,
                (render.bitmap for render in gallery.renders),
                buffersize=workers,
            )
        )
        score = partial(_score, features=features, output=output, gallery=gallery)
        for i, _ in enumerate(pool.map(score, pending, buffersize=workers), 1):
            progress(f"{gallery.game}: {i}/{len(pending)} new score rows saved")


def compare(
    authored: Path,
    output: Path,
    run: Run,
    *,
    workers: int,
    progress: Callable[[str], None],
) -> Report:
    """Resume under the same input plan and produce a private findings report."""
    cv2.setNumThreads(1)
    adopted = load(authored)
    plan = _plan(run, None if adopted is None else adopted.index_hash)
    plan_path = output / "plan.json"
    if plan_path.exists():
        if plan_path.read_bytes() != plan:
            raise ValueError(
                "Comparison inputs changed; choose a new private output directory"
            )
    else:
        if (output / "scores").exists():
            raise ValueError("Score directory lacks its frozen input plan")
        write_files({plan_path: plan})
    styles = Styles(adopted, run.galleries)
    findings = []
    for gallery in run.galleries:
        _score_gallery(output, gallery, run.queries, workers, progress)
        for query in run.queries:
            scores = _read_scores(
                _checkpoint(output, query, gallery), len(gallery.renders)
            )
            review = classify(query, gallery, scores, styles)
            findings.append(review.finding)
            missing = [
                (index, bitmap)
                for index, bitmap in review.panels.items()
                if not (output / review.finding.pending[index]).exists()
            ]
            if missing:
                left = cv2.resize(
                    _crop(query.bitmap, grey=False),
                    (360, 270),
                    interpolation=cv2.INTER_AREA,
                )
                for index, bitmap in missing:
                    item = review.finding.candidates[int(index) - 1]
                    write_files(
                        {
                            output / review.finding.pending[index]: _panel(
                                left, bitmap, item.inliers
                            )
                        }
                    )
    report = Report(
        run_sha256=digest(plan),
        as_of=run.as_of,
        opencv_version=art_sift.opencv_version(),
        findings=tuple(findings),
    )
    raw = canonical(report.model_dump(mode="json"))
    write_files({output / "findings.json": raw})
    template: JsonValue = {
        "findings_sha256": digest(raw),
        "source": "",
        "reviewed_on": "",
        "verdicts": {
            row.subject: dict.fromkeys(row.pending, "")
            for row in report.findings
            if row.pending
        },
    }
    template_path = output / "decisions.template.json"
    write_files({template_path: canonical(template)})
    return report
