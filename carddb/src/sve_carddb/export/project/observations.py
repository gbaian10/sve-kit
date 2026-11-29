"""Project frozen observations and externally adopted wording without choosing chronology."""

from collections import defaultdict
from typing import TYPE_CHECKING

from sve_carddb.core.json import array, canonical, object_value, string
from sve_carddb.export.common_names import common_name

if TYPE_CHECKING:
    from sve_carddb.export.project.evidence import Decisions
    from sve_carddb.export.project.source import Record, Source


def observations(
    source: Source, view: dict[str, list[Record]], decisions: Decisions
) -> None:
    """Unknown main text is missing_effect, never an empty effect string."""
    for printing in view["printing"]:
        for raw_face in array(printing["faces"]):
            face = object_value(raw_face)
            records: dict[bytes, Record] = {}
            parent = string(printing["id"]), string(face["face_id"])
            rows = (
                []
                if parent in decisions.observed_texts
                else source.matching(
                    "printing_face_observation",
                    "printing_id,face_id,source_id,revision_id",
                    printing_id=printing["id"],
                    face_id=face["face_id"],
                )
            )
            for row in rows:
                key = (
                    string(printing["id"]),
                    string(face["face_id"]),
                    string(row["source_id"]),
                )
                state = decisions.observation_states.get(
                    key, "missing_effect" if row["revision_id"] is None else "available"
                )
                if state not in {"available", "missing_effect", "correction_conflict"}:
                    raise ValueError("Unknown observation state")
                if (state == "available" and row["revision_id"] is None) or (
                    state == "missing_effect" and row["revision_id"] is not None
                ):
                    raise ValueError("Observation state/revision mismatch")
                item: Record = {
                    "revision_id": row["revision_id"],
                    "state": state,
                    "source_url": source.url(row["source_id"]),
                }
                records[canonical(item)] = item
            if parent in decisions.observed_texts:
                records = {
                    canonical(item): dict(item)
                    for item in decisions.observed_texts[parent]
                }
            ordered = sorted(
                records.values(),
                key=lambda row: (
                    string(row["source_url"]),
                    string(row["state"]),
                    "" if row["revision_id"] is None else string(row["revision_id"]),
                ),
            )
            face["observations"] = list(ordered)
    selected_regions = {row["region"] for row in view["printing"]}
    for face in view["face"]:
        face["wording"] = [
            dict(row)
            for row in decisions.wording.get(string(face["id"]), ())
            if row["region"] in selected_regions
        ]
    validate_wording(view)
    revisions = {string(row["id"]): row for row in view["face_revision"]}
    for face in view["face"]:
        for raw in array(face["wording"]):
            wording = object_value(raw)
            wording["common_name"] = common_name(wording, revisions)
    printed_names(view, revisions)


def _display_revisions(faces: list[Record]) -> dict[tuple[str, str], str]:
    shown: dict[tuple[str, str], str] = {}
    for face in faces:
        for raw in array(face["current"]):
            item = object_value(raw)
            shown[string(face["id"]), string(item["region"])] = string(
                item["revision_id"]
            )
        for raw in array(face["wording"]):
            wording = object_value(raw)
            display = object_value(wording["display"])["revision_id"]
            if display is not None:
                shown.setdefault(
                    (string(face["id"]), string(wording["region"])), string(display)
                )
    return shown


def printed_names(view: dict[str, list[Record]], revisions: dict[str, Record]) -> None:
    """Name a printing by its own text where it differs from its face's display name.

    Catalog lists need a collab or merged printing's own name without loading printing
    details. Printings of a token family that print different names share one face, so
    each of them names itself, including the one that matches the display name.
    """
    shown = _display_revisions(view["face"])
    named: dict[tuple[str, str], list[tuple[Record, Record]]] = defaultdict(list)
    for printing in view["printing"]:
        for raw in array(printing["faces"]):
            face = object_value(raw)
            own = {
                string(item["revision_id"])
                for item in map(object_value, array(face["observations"]))
                if item["revision_id"] is not None
            }
            key = string(face["face_id"]), string(printing["region"])
            if len(own) != 1 or key not in shown:
                continue
            named[key].append((face, revisions[own.pop()]))
    for key, printing_faces in named.items():
        display_name = revisions[shown[key]]["name_unit_id"]
        token_names = {
            string(revision["name_unit_id"])
            for _, revision in printing_faces
            if "token" in array(revision["special_kinds"])
        }
        for face, revision in printing_faces:
            name = revision["name_unit_id"]
            if name == display_name and (
                len(token_names) <= 1 or "token" not in array(revision["special_kinds"])
            ):
                continue
            face["name_unit_id"] = name
            # The name keeps its own translations; the card's name keeps the card's.
            face["name_translations"] = [
                dict(object_value(item))
                for item in array(revision["translations"])
                if object_value(item)["field"] == "name"
            ]


def _candidates(
    face: Record, wording: Record, printings: dict[str, Record]
) -> set[tuple[str, str | None]]:
    result: set[tuple[str, str | None]] = set()
    for raw in array(wording["candidates"]):
        candidate = object_value(raw)
        if set(candidate) != {"printing_id", "revision_id"}:
            raise ValueError("Wording candidate whitelist mismatch")
        identifier = string(candidate["printing_id"])
        revision_id = (
            None
            if candidate["revision_id"] is None
            else string(candidate["revision_id"])
        )
        marker = identifier, revision_id
        if marker in result:
            raise ValueError("Duplicate wording candidate")
        result.add(marker)
        printing = printings[identifier]
        if printing["region"] != wording["region"]:
            raise ValueError("Wording candidate crosses region")
        owners = [
            object_value(item)
            for item in array(printing["faces"])
            if object_value(item)["face_id"] == face["id"]
        ]
        if len(owners) != 1 or not any(
            object_value(item)["revision_id"] == revision_id
            for item in array(owners[0]["observations"])
        ):
            raise ValueError("Wording candidate has no matching observation")
    if not result:
        raise ValueError("Pending wording requires candidates")
    return result


def _display(
    face: Record,
    wording: Record,
    candidates: set[tuple[str, str | None]],
    revisions: dict[str, Record],
) -> None:
    display = object_value(wording["display"])
    if set(display) != {"revision_id", "basis"} or display["basis"] not in {
        "current",
        "latest_known_release",
        "candidates",
    }:
        raise ValueError("Wording display whitelist mismatch")
    if (display["basis"] == "candidates") != (display["revision_id"] is None):
        raise ValueError("Wording display basis/revision mismatch")
    current = [
        object_value(item)
        for item in array(face["current"])
        if object_value(item)["region"] == wording["region"]
    ]
    if current and (
        display["basis"] != "current"
        or display["revision_id"] != current[0]["revision_id"]
    ):
        raise ValueError("Wording display is not the adopted current")
    if display["basis"] == "current" and not current:
        raise ValueError("Wording display is not the adopted current")
    if display["revision_id"] is not None:
        revision = revisions[string(display["revision_id"])]
        if revision["face_id"] != face["id"] or revision["region"] != wording["region"]:
            raise ValueError("Wording display crosses face/region")
        if not current and not any(
            revision_id == display["revision_id"] for _, revision_id in candidates
        ):
            raise ValueError("Wording display outside candidates")


def validate_wording(view: dict[str, list[Record]]) -> None:
    """Validate adapter shape and same-printing/face/region public linkage."""
    revisions = {string(row["id"]): row for row in view["face_revision"]}
    printings = {string(row["id"]): row for row in view["printing"]}
    _observed_revisions(view, revisions)
    _wording_completeness(view)
    for face in view["face"]:
        regions: set[str] = set()
        for raw in array(face["wording"]):
            wording = object_value(raw)
            if (
                set(wording)
                != {
                    "region",
                    "state",
                    "display",
                    "candidates",
                    "undated_printing_ids",
                    "classification",
                    "method",
                    "reason",
                    "basis_printing_id",
                    "basis_released_on",
                }
                or wording["state"] != "pending"
            ):
                raise ValueError("Wording whitelist/state mismatch")
            region = string(wording["region"])
            if region not in {"jp", "en"} or region in regions:
                raise ValueError("Wording regions must be unique")
            regions.add(region)
            candidates = _candidates(face, wording, printings)
            _display(face, wording, candidates, revisions)
            undated = list(map(string, array(wording["undated_printing_ids"])))
            if undated != sorted(set(undated)) or not set(undated) <= {
                printing for printing, _ in candidates
            }:
                raise ValueError("Undated wording printing outside candidates")
            wording["candidates"] = [
                {"printing_id": printing, "revision_id": revision}
                for printing, revision in sorted(
                    candidates, key=lambda pair: (pair[0], pair[1] or "")
                )
            ]
        face["wording"] = sorted(
            array(face["wording"]), key=lambda raw: string(object_value(raw)["region"])
        )


def _observed_revisions(
    view: dict[str, list[Record]], revisions: dict[str, Record]
) -> None:
    for printing in view["printing"]:
        for raw in array(printing["faces"]):
            face = object_value(raw)
            for item in array(face["observations"]):
                observation = object_value(item)
                if set(observation) != {"revision_id", "state", "source_url"}:
                    raise ValueError("Observation whitelist mismatch")
                if observation["state"] not in {
                    "available",
                    "missing_effect",
                    "correction_conflict",
                }:
                    raise ValueError("Unknown observation state")
                if (
                    observation["state"] == "available"
                    and observation["revision_id"] is None
                ) or (
                    observation["state"] == "missing_effect"
                    and observation["revision_id"] is not None
                ):
                    raise ValueError("Observation state/revision mismatch")
                string(observation["source_url"])
                if observation["revision_id"] is not None:
                    revision = revisions[string(observation["revision_id"])]
                    if (
                        revision["face_id"] != face["face_id"]
                        or revision["region"] != printing["region"]
                    ):
                        raise ValueError("Observed revision crosses face/region")


def corrections(source: Source, view: dict[str, list[Record]]) -> None:
    """A correction marker belongs only to successfully changed reference uses."""
    records = source.index(
        "source_correction",
        "id,printing_id,face_id,field,expected_raw_value,corrected_value,expected_raw_sections,corrected_sections,reason,state",
    )
    printings = {string(row["id"]): row for row in view["printing"]}
    revisions = {string(row["id"]): row for row in view["face_revision"]}
    for application in source.rows(
        "correction_application", "correction_id,source_id,face_revision_id,status"
    ):
        if application["status"] != "applied":
            continue
        correction = records[string(application["correction_id"])]
        if correction["state"] not in {"active", "upstream_fixed"}:
            raise ValueError("Applied correction is not adopted")
        printing = printings.get(string(correction["printing_id"]))
        if printing is None:
            continue
        marker: Record = {
            "field": correction["field"],
            "corrected_from": correction["expected_raw_value"],
            "is_corrected": True,
            "reason": correction["reason"],
            "source_url": source.url(application["source_id"]),
        }
        markers = (
            [marker]
            if correction["expected_raw_value"] != correction["corrected_value"]
            else []
        )
        if (
            correction["expected_raw_sections"] is not None
            and correction["expected_raw_sections"] != correction["corrected_sections"]
        ):
            markers.append(
                {
                    **marker,
                    "field": "other",
                    "corrected_from": "\n\n".join(
                        string(value)
                        for value in array(correction["expected_raw_sections"])
                    ),
                }
            )
        revision_id = application["face_revision_id"]
        if revision_id is not None:
            revision = revisions[string(revision_id)]
            if (
                revision["face_id"] != correction["face_id"]
                or revision["region"] != printing["region"]
            ):
                raise ValueError("Correction revision crosses source owner")
            array(revision["corrections"]).extend(dict(value) for value in markers)
        for raw in array(printing["faces"]):
            face = object_value(raw)
            if face["face_id"] == correction["face_id"]:
                array(face["corrections"]).extend(dict(value) for value in markers)


def _wording_completeness(view: dict[str, list[Record]]) -> None:
    observed: dict[str, set[str]] = {}
    for printing in view["printing"]:
        for raw in array(printing["faces"]):
            face = object_value(raw)
            if array(face["observations"]):
                observed.setdefault(string(face["face_id"]), set()).add(
                    string(printing["region"])
                )
    for face in view["face"]:
        known = {object_value(raw)["region"] for raw in array(face["current"])} | {
            object_value(raw)["region"] for raw in array(face["wording"])
        }
        if not observed.get(string(face["id"]), set()) <= known:
            raise ValueError("Unadopted observations require wording projection")
