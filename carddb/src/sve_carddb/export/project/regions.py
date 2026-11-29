"""Keep release, mapping, dates and manual engine support as independent axes."""

from typing import TYPE_CHECKING

from sve_carddb.core.json import array, integer, object_value, string
from sve_carddb.export.project.source import json_list

if TYPE_CHECKING:
    from collections.abc import Mapping

    from pydantic import JsonValue

    from sve_carddb.domains.routes.defaults import DefaultPrinting
    from sve_carddb.export.project.evidence import Decisions
    from sve_carddb.export.project.source import Record, Source


class Dates:
    def __init__(self, source: Source, view: dict[str, list[Record]]) -> None:
        products = {row["id"]: row for row in view["product"]}
        self.by_print: dict[str, list[tuple[str, str | None, str]]] = {}
        for row in source.rows(
            "printing_product",
            "printing_id,product_id,first_available_on,first_available_precision,first_available_raw",
        ):
            product = products.get(row["product_id"])
            if product is None:
                continue
            precision = row["first_available_precision"]
            date = row["first_available_on"]
            if precision is None:
                precision, date = product["date_precision"], product["released_on"]
            self.by_print.setdefault(string(row["printing_id"]), []).append(
                (
                    string(precision),
                    None if date is None else string(date),
                    string(row["product_id"]),
                )
            )

    def earliest(self, printing_id: str) -> str | None:
        """A possibly earlier undated inclusion prevents a first-date claim."""
        rows = self.by_print.get(printing_id, [])
        if not rows or any(
            precision != "day" or date is None for precision, date, _ in rows
        ):
            return None
        return min(string(date) for _, date, _ in rows)

    def debut(self, printings: list[Record]) -> tuple[list[str], str]:
        """Return tied first products only when every possible inclusion is dated."""
        dates = [self.earliest(string(row["id"])) for row in printings]
        if not dates or None in dates:
            return [], "unknown"
        earliest = min(string(date) for date in dates)
        products = {
            product
            for printing in printings
            for _, date, product in self.by_print.get(string(printing["id"]), [])
            if date == earliest
        }
        return sorted(products), "known"


def inclusions(source: Source, view: dict[str, list[Record]], dates: Dates) -> None:
    """Expose date overrides, not duplicated effective dates or fabricated first days."""
    raw = {
        (row["printing_id"], row["product_id"]): row
        for row in source.rows(
            "printing_product",
            "printing_id,product_id,first_available_on,first_available_precision,first_available_raw",
        )
    }
    prints = {row["id"]: row for row in view["printing"]}
    regional: dict[tuple[str, str], list[Record]] = {}
    for printing in view["printing"]:
        regional.setdefault(
            (string(printing["card_id"]), string(printing["region"])), []
        ).append(printing)
    for row in view["printing_product"]:
        original = raw[row["printing_id"], row["product_id"]]
        row.update(
            {
                "available_on": original["first_available_on"],
                "date_precision": original["first_available_precision"],
                "date_raw": original["first_available_raw"],
            }
        )
        printing = prints[row["printing_id"]]
        siblings = regional[string(printing["card_id"]), string(printing["region"])]
        debut, state = dates.debut(siblings)
        row["first_inclusion_state"] = (
            "unknown"
            if state == "unknown"
            else "first"
            if row["product_id"] in debut
            else "reprint"
        )


def _role(
    source: Source,
    card: Record,
    region: str,
    faces: list[Record],
    revisions: list[Record],
) -> str | None:
    for override in source.matching(
        "deck_role_override",
        "card_id,region,role,decision_id",
        card_id=card["id"],
        region=region,
    ):
        if source.review(override["decision_id"]) == "confirmed":
            return string(override["role"])
    currents = {
        object_value(raw)["revision_id"]
        for face in faces
        for raw in array(face["current"])
        if object_value(raw)["region"] == region
    }
    roles: set[str] = set()
    for revision in revisions:
        if revision["id"] not in currents:
            continue
        kinds = set(map(string, array(revision["special_kinds"])))
        if not kinds <= {"token", "ep", "sep", "evolve", "advance"} or revision[
            "type_code"
        ] not in {"leader", "follower", "spell", "amulet"}:
            return None
        roles.add(
            "extra"
            if kinds & {"token", "ep", "sep"}
            else "evolve"
            if kinds & {"evolve", "advance"}
            else "leader"
            if revision["type_code"] == "leader"
            else "main"
        )
    return next(iter(roles)) if len(roles) == 1 else None


def _card_rows(
    view: dict[str, list[Record]],
) -> dict[str, dict[str, list[Record]]]:
    faces_by_card: dict[str, list[Record]] = {}
    face_cards: dict[str, str] = {}
    for face in view["face"]:
        card_id = string(face["card_id"])
        faces_by_card.setdefault(card_id, []).append(face)
        face_cards[string(face["id"])] = card_id
    prints_by_card: dict[str, list[Record]] = {}
    for printing in view["printing"]:
        prints_by_card.setdefault(string(printing["card_id"]), []).append(printing)
    revisions_by_card: dict[str, list[Record]] = {}
    for revision in view["face_revision"]:
        revision_card = face_cards.get(string(revision["face_id"]))
        if revision_card is not None:
            revisions_by_card.setdefault(revision_card, []).append(revision)
    return {
        "face": faces_by_card,
        "printing": prints_by_card,
        "face_revision": revisions_by_card,
    }


def _exclusive_regions(
    source: Source,
    view: dict[str, list[Record]],
    prints_by_card: Mapping[str, list[Record]],
) -> None:
    """A pack the other region has not released yet makes a card leading, not exclusive."""
    packs = {
        string(row["id"]): string(row["home_set_id"])
        for row in source.rows("printing", "id,home_set_id")
    }
    released = {
        (packs[string(row["id"])], string(row["region"])) for row in view["printing"]
    }
    for card in view["card"]:
        prints = prints_by_card.get(string(card["id"]), [])
        own = {string(row["region"]) for row in prints}
        exclusive: list[str] = []
        if len(own) == 1:
            (region,) = own
            other = "en" if region == "jp" else "jp"
            reviewed = any(
                object_value(raw)["region"] == region
                and object_value(raw)["mapping_state"] == "confirmed_none"
                for raw in array(card["regions"])
            )
            if reviewed or all(
                (packs[string(row["id"])], other) in released for row in prints
            ):
                exclusive.append(region)
        # Each region's catalog carries only its own RegionView; this tells it the others.
        card["exclusive_regions"] = json_list(exclusive)


def region_views(
    source: Source,
    view: dict[str, list[Record]],
    dates: Dates,
    defaults: Mapping[tuple[str, str], DefaultPrinting],
) -> None:
    """No counterpart printing means unknown release, never confirmed non-release."""
    by_card = _card_rows(view)
    for card in view["card"]:
        own_faces = by_card["face"].get(string(card["id"]), [])
        card["faces"] = [
            face["id"]
            for face in sorted(own_faces, key=lambda row: integer(row["ordinal"]))
        ]
        all_prints = by_card["printing"].get(string(card["id"]), [])
        regions: list[Record] = []
        for region in ("en", "jp"):
            prints = [row for row in all_prints if row["region"] == region]
            counterpart = [row for row in all_prints if row["region"] != region]
            mapping = (
                "confirmed"
                if prints and counterpart and card["identity_state"] == "confirmed"
                else "unmapped"
            )
            reviews = source.matching(
                "region_mapping_review",
                "card_id,target_region,state,as_of,coverage_scope",
                card_id=card["id"],
                target_region="jp" if region == "en" else "en",
            )
            review = (
                max(reviews, key=lambda row: string(row["as_of"])) if reviews else None
            )
            if mapping != "confirmed" and review is not None:
                mapping = (
                    "confirmed_none"
                    if review["state"] == "confirmed_none"
                    else "pending"
                )
            release = (
                "released"
                if any(
                    row["catalog_state"] == "official"
                    or row["review_level"] in {"sampled", "confirmed"}
                    for row in prints
                )
                else "unknown"
            )
            overrides = source.matching(
                "region_availability_override",
                "card_id,region,state,as_of,decision_id",
                card_id=card["id"],
                region=region,
            )
            date: str | None = None
            if (
                release == "unknown"
                and overrides
                and source.review(overrides[0]["decision_id"]) == "confirmed"
            ):
                release, date = (
                    string(overrides[0]["state"]),
                    string(overrides[0]["as_of"]),
                )
            default = defaults.get((string(card["id"]), region))
            debut, debut_state = dates.debut(prints)
            regions.append(
                {
                    "region": region,
                    "release_state": release,
                    "mapping_state": mapping,
                    "availability_override_as_of": date,
                    "mapping_as_of": None if review is None else review["as_of"],
                    "mapping_scope": None
                    if review is None
                    else review["coverage_scope"],
                    "default_printing_id": None
                    if default is None
                    else default.printing_id,
                    "default_method": None if default is None else default.method,
                    "deck_role": _role(
                        source,
                        card,
                        region,
                        own_faces,
                        by_card["face_revision"].get(string(card["id"]), []),
                    ),
                    "debut_product_ids": json_list(debut),
                    "debut_state": debut_state,
                }
            )
        card["regions"] = json_list(regions)
    _exclusive_regions(source, view, by_card["printing"])


def _cards_with_effect_text(view: dict[str, list[Record]]) -> set[str]:
    nonempty = {row["id"] for row in view["text_unit"] if string(row["text"]).strip()}
    effects = {
        row["id"] for row in view["face_revision"] if row["effect_unit_id"] in nonempty
    }
    cards: set[str] = set()
    for face in view["face"]:
        current = {
            item["region"]: item["revision_id"]
            for item in map(object_value, array(face["current"]))
        }
        candidates = (
            object_value(candidate)["revision_id"]
            for wording in map(object_value, array(face["wording"]))
            if wording["region"] not in current
            for candidate in array(wording["candidates"])
        )
        if effects.intersection(current.values()) or any(
            item in effects for item in candidates
        ):
            cards.add(string(face["card_id"]))
    return cards


def support(
    source: Source, view: dict[str, list[Record]], decisions: Decisions
) -> None:
    """Admission supplies a program; execution remains manual until exact engine validation."""
    documents = {
        string(row["card_id"]): row
        for row in source.rows(
            "dsl_document", "id,card_id,dsl_version,status,program_hash"
        )
    }
    cards_with_effect_text = _cards_with_effect_text(view)
    states = {
        (string(row["card_id"]), string(row["region"])): row
        for row in source.rows(
            "card_engine_support",
            "card_id,region,status,dsl_id,dsl_version,candidate_hash,validation_state,reason_codes",
        )
    }
    japanese = {
        string(row["card_id"])
        for row in source.rows("printing", "card_id,region")
        if row["region"] == "jp"
    }
    shared: Record = {
        "status": "missing_dsl",
        "dsl_status": None,
        "dsl_version": None,
        "dsl_id": None,
        "validation_state": "not_applicable",
        "reasons": ["missing_dsl"],
        "reason_detail": None,
        "program_ref": None,
        "ruling_revision_ids": [],
    }
    rows: list[Record] = []
    faces_by_card: dict[str, list[Record]] = {}
    for face in view["face"]:
        faces_by_card.setdefault(string(face["card_id"]), []).append(face)
    for card in view["card"]:
        card_id = string(card["id"])
        blocks: list[Record] = []
        faces = faces_by_card.get(card_id, [])
        for raw in array(card["regions"]):
            region = object_value(raw)
            reasons = _region_reasons(source, card, faces, region, decisions)
            if reasons:
                blocks.append(
                    {"region": region["region"], "reasons": json_list(sorted(reasons))}
                )
        selected = documents.get(card_id)
        card["engine_supported"] = (
            selected is not None or card_id not in cards_with_effect_text
        )
        state = states.get((card_id, "jp" if card_id in japanese else "en"))
        if selected is not None and (
            state is None
            or state["dsl_id"] != selected["id"]
            or state["dsl_version"] != selected["dsl_version"]
            or state["candidate_hash"] != selected["program_hash"]
        ):
            raise ValueError("Program requires matching build support")
        admitted: Record = {}
        if selected is not None:
            assert state is not None
            admitted = {
                "status": state["status"],
                "dsl_status": selected["status"],
                "dsl_version": selected["dsl_version"],
                "dsl_id": selected["id"],
                "validation_state": state["validation_state"],
                "reasons": state["reason_codes"],
                "program_ref": {"file_key": "programs", "entry_id": selected["id"]},
            }
        rows.append(
            {
                "card_id": card["id"],
                "shared": shared
                | {"reasons": ["missing_dsl"], "ruling_revision_ids": []}
                | admitted,
                "overrides": [],
                "region_blocks": json_list(blocks),
            }
        )
    view["card_engine_support"] = rows


def _region_reasons(
    source: Source,
    card: Record,
    faces: list[Record],
    region: Record,
    decisions: Decisions,
) -> set[str]:
    code = string(region["region"])
    reasons: set[str] = set()
    if card["identity_state"] == "retired":
        reasons.add("retired")
    if card["identity_state"] == "provisional":
        reasons.add("identity_unconfirmed")
    currents = [
        any(object_value(item)["region"] == code for item in array(face["current"]))
        for face in faces
    ]
    if not currents or not all(currents):
        reasons.add("missing_region_source")
    if code == "en" and region["mapping_state"] not in {"confirmed", "confirmed_none"}:
        reasons.add("mapping_unconfirmed")
    if code == "en" and (string(card["id"]), code) not in decisions.aligned_regions:
        reasons.add("region_text_unreviewed")
    if _pending(faces, currents, code):
        reasons.add("wording_pending")
    if _divergent(source, card["id"], code):
        reasons.add("region_divergence")
    reasons.update(_supplemental_reasons(card, code, decisions))
    return reasons


def _supplemental_reasons(card: Record, code: str, decisions: Decisions) -> set[str]:
    reasons: set[str] = set()
    for restriction in decisions.supplemental_restrictions:
        if restriction.reason not in {
            "errata_current_pending",
            "source_printing_missing",
        }:
            raise ValueError("Unknown supplemental restriction reason")
        if (restriction.card_id, restriction.region) == (card["id"], code):
            reasons.add(restriction.reason)
            if restriction.announcement_available is False:
                reasons.add("errata_source_missing")
    return reasons


def _pending(faces: list[Record], currents: list[bool], region: str) -> bool:
    return any(
        any(
            object_value(item)["region"] == region
            for item in array(face.get("wording", []))
        )
        and not present
        for face, present in zip(faces, currents, strict=True)
    )


def _divergent(source: Source, card_id: JsonValue, region: str) -> bool:
    rows = source.matching(
        "region_divergence",
        "card_id,region,field_scope,resolved",
        card_id=card_id,
        region=region,
    )
    return any(
        row["resolved"] is False and row["field_scope"] in {"rules", "all"}
        for row in rows
    )


def effective_support(row: Record, region: str) -> Record:
    """Apply override, then blocks; automatic is derived and never stored twice."""
    chosen = object_value(row["shared"])
    for raw in array(row["overrides"]):
        override = object_value(raw)
        if override["region"] == region:
            chosen = object_value(override["support"])
    reasons = set(map(string, array(chosen["reasons"])))
    blocked = False
    for raw in array(row["region_blocks"]):
        block = object_value(raw)
        if block["region"] == region:
            reasons.update(map(string, array(block["reasons"])))
            blocked = True
    status = (
        "reviewed"
        if blocked and chosen["status"] == "engine_passed"
        else chosen["status"]
    )
    return chosen | {
        "effective_status": status,
        "reasons": json_list(sorted(reasons)),
        "automatic": status == "engine_passed",
    }
