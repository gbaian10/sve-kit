"""Match confirmed JP card-name references against the exact EN wording."""

import re
from collections import defaultdict
from typing import TYPE_CHECKING

from sve_carddb.contracts.four_layer import hash_payload
from sve_carddb.core.json import array, canonical, integer, object_value, string

if TYPE_CHECKING:
    from collections.abc import Iterable, Mapping

    from pydantic import JsonValue

    from sve_carddb.export.project.source import Record, View
    from sve_carddb.export.text_owners import TextOwner, TextOwners

_ICON = re.compile(r"\{[^{}\n]*\}")


def _current_pairs(
    view: View, owners: TextOwners
) -> Iterable[tuple[TextOwner, TextOwner]]:
    for face in view["face"]:
        current = {
            item["region"]: owners.get(
                {"kind": "face_revision", "id": item["revision_id"]}
            )
            for item in map(object_value, array(face["current"]))
        }
        jp, en = current.get("jp"), current.get("en")
        if (
            jp is not None
            and en is not None
            and jp.mapping_state == en.mapping_state == "confirmed"
        ):
            yield jp, en


def _terms_by_revision(
    fields: Iterable[Record],
    sets: Mapping[str, Record],
) -> dict[str, set[str]]:
    terms: dict[str, set[str]] = defaultdict(set)
    for field in fields:
        owner = object_value(field["owner"])
        if owner["kind"] != "face_revision" or field["field"] not in {
            "effect",
            "section",
        }:
            continue
        annotation = sets[string(field["annotation_set_id"])]
        for raw in array(annotation["occurrences"]):
            reference = object_value(object_value(raw)["reference"])
            if reference["kind"] == "card_name":
                terms[string(owner["id"])].add(string(reference["term_id"]))
    return terms


def _aliases(
    pairs: Iterable[tuple[TextOwner, TextOwner]],
    targets: Mapping[str, tuple[str, ...]],
    texts: Mapping[str, str],
) -> dict[str, set[str]]:
    aliases: dict[str, set[str]] = defaultdict(set)
    for jp, en in pairs:
        concept = jp.row["name_concept_id"]
        if concept is not None and jp.card_id in targets.get(string(concept), ()):
            aliases[string(concept)].add(texts[en.field("name", None)])
    return aliases


def _locations(owner: TextOwner) -> Iterable[tuple[str, int | None, str]]:
    effect = (
        "effect_unit_id"
        if owner.owner["kind"] == "face_revision"
        else "printed_effect_unit_id"
    )
    if (unit := owner.row[effect]) is not None:
        yield "effect", None, string(unit)
    for raw in array(owner.row["sections"]):
        section = object_value(raw)
        yield "section", integer(section["ordinal"]), string(section["text_unit_id"])


def _matches(
    text: str, names: Mapping[str, set[str]]
) -> Iterable[tuple[str, int, int]]:
    if not names:
        return
    # Preserve offsets while hiding icon marker names and their alternate text.
    visible = _ICON.sub(lambda icon: "\0" * len(icon[0]), text)
    longest_first = sorted(names, key=lambda name: (-len(name), name))
    pattern = r"(?<!\w)(?:" + "|".join(map(re.escape, longest_first)) + r")(?!\w)"
    for match in re.finditer(pattern, visible):
        terms = names[match[0]]
        if len(terms) == 1:
            yield next(iter(terms)), match.start(), match.end()


def _printed_fields(
    owners: TextOwners,
    fields: dict[bytes, Record],
    sets: Mapping[str, Record],
    derived: Mapping[bytes, Record],
) -> None:
    for printing in owners.by_owner.values():
        if printing.owner["kind"] != "printing_face" or printing.region != "en":
            continue
        observations = [
            object_value(raw) for raw in array(printing.row["observations"])
        ]
        if len(observations) != 1 or observations[0]["state"] != "available":
            continue
        revision: Record = {
            "kind": "face_revision",
            "id": observations[0]["revision_id"],
        }
        for field, ordinal, unit in _locations(printing):
            pointer: Record = {
                "owner": printing.owner,
                "field": field,
                "ordinal": ordinal,
            }
            key = canonical(pointer)
            original = derived.get(canonical(pointer | {"owner": revision}))
            if original is None or key in fields:
                continue
            identifier = string(original["annotation_set_id"])
            if sets[identifier]["text_unit_id"] == unit:
                fields[key] = pointer | {"annotation_set_id": identifier}


def add_english_card_names(
    view: View,
    owners: TextOwners,
    fields: dict[bytes, Record],
    sets: dict[str, Record],
    targets: Mapping[str, tuple[str, ...]],
) -> None:
    """Emit ranges only for whole names anchored to a confirmed JP target face."""
    pairs = tuple(_current_pairs(view, owners))
    if not pairs:
        return
    texts = {string(row["id"]): string(row["text"]) for row in view["text_unit"]}
    terms = _terms_by_revision(fields.values(), sets)
    aliases = _aliases(pairs, targets, texts)
    derived: dict[bytes, Record] = {}
    for jp, en in pairs:
        names: dict[str, set[str]] = defaultdict(set)
        for term in terms.get(string(jp.owner["id"]), ()):
            for name in aliases.get(term, ()):
                names[name].add(term)
        _add_original(en, names, texts, fields, sets, derived)
    fields.update(derived)
    _printed_fields(owners, fields, sets, derived)


def _add_original(
    owner: TextOwner,
    names: Mapping[str, set[str]],
    texts: Mapping[str, str],
    fields: Mapping[bytes, Record],
    sets: dict[str, Record],
    derived: dict[bytes, Record],
) -> None:
    if not names:
        return
    for field, ordinal, unit in _locations(owner):
        pointer: Record = {"owner": owner.owner, "field": field, "ordinal": ordinal}
        key = canonical(pointer)
        if key in fields:
            continue
        occurrences: list[JsonValue] = [
            {
                "ordinal": index,
                "reference": {"kind": "card_name", "term_id": term},
                "ranges": [{"start": start, "end": end}],
                "bold": True,
            }
            for index, (term, start, end) in enumerate(_matches(texts[unit], names))
        ]
        if occurrences:
            annotation: Record = {"text_unit_id": unit, "occurrences": occurrences}
            identifier = "ann:" + hash_payload(
                {"recipe": "annotation-v1", **annotation}
            )
            sets[identifier] = annotation | {"id": identifier}
            derived[key] = pointer | {"annotation_set_id": identifier}
