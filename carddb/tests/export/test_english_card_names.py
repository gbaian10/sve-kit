"""English ranges use exact regional wording and the referenced target face."""

from typing import TYPE_CHECKING

from sve_carddb.contracts.annotations import AnnotationSet
from sve_carddb.core.json import canonical, digest
from sve_carddb.export.name_annotations import whole_name
from sve_carddb.export.project.english_card_names import add_english_card_names
from sve_carddb.export.text_owners import TextOwners

if TYPE_CHECKING:
    from sve_carddb.export.project.source import Record, View


def test_english_effect_uses_only_referenced_whole_names_on_confirmed_faces() -> None:
    view: View = {
        "card": [],
        "face": [],
        "face_revision": [],
        "printing": [],
        "text_unit": [],
        "qa_version": [],
        "cr_clause": [],
        "product_family": [],
        "product": [],
        "keyword": [],
        "vocabulary": [],
    }
    fields: dict[bytes, Record] = {}
    sets: dict[str, Record] = {}

    def unit(lang: str, content: str) -> Record:
        result: Record = {
            "id": f"t:{lang}:" + digest(content.encode())[7:23],
            "lang": lang,
            "text": content,
        }
        view["text_unit"].append(result)
        return result

    for card_id in ("source", "choice"):
        view["card"].append(
            {
                "id": card_id,
                "regions": [
                    {"region": "jp", "mapping_state": "confirmed"},
                    {"region": "en", "mapping_state": "confirmed"},
                ],
            }
        )
    en_effect = "♥ Choose Silver Queen or Gold Queen. A Gold Queens and a Vampire."
    for face_id, card_id, term, en_name in (
        ("caster", "source", None, "Caster"),
        ("silver", "choice", "silver-term", "Silver Queen"),
        ("gold", "choice", "gold-term", "Gold Queen"),
    ):
        view["face"].append(
            {
                "id": face_id,
                "card_id": card_id,
                "current": [
                    {"region": region, "revision_id": f"{face_id}-{region}"}
                    for region in ("jp", "en")
                ],
            }
        )
        jp_name = unit("ja", "合成名" + face_id)
        english = unit("en", en_name)
        for region, name, concept in (("jp", jp_name, term), ("en", english, None)):
            view["face_revision"].append(
                {
                    "id": f"{face_id}-{region}",
                    "face_id": face_id,
                    "region": region,
                    "name_unit_id": name["id"],
                    "name_concept_id": concept,
                    "effect_unit_id": None,
                    "sections": [],
                }
            )

    jp, en = view["face_revision"][:2]
    jp_text, en_text = unit("ja", "金の女王"), unit("en", en_effect)
    jp["effect_unit_id"], en["effect_unit_id"] = jp_text["id"], en_text["id"]
    original = whole_name(jp_text, "gold-term")
    sets[str(original["id"])] = original
    location: Record = {
        "owner": {"kind": "face_revision", "id": jp["id"]},
        "field": "effect",
        "ordinal": None,
    }
    fields[canonical(location)] = location | {"annotation_set_id": original["id"]}

    add_english_card_names(
        view,
        TextOwners(view),
        fields,
        sets,
        {"gold-term": ("choice",), "silver-term": ("choice",)},
    )
    use = fields[
        canonical(location | {"owner": {"kind": "face_revision", "id": en["id"]}})
    ]
    annotation = AnnotationSet.model_validate_json(
        canonical(sets[str(use["annotation_set_id"])])
    )
    annotation.verify(str(en_text["id"]), "en", en_effect)
    assert [
        (occ.reference.model_dump(), en_effect[span.start : span.end])
        for occ in annotation.occurrences
        for span in occ.ranges
    ] == [({"kind": "card_name", "term_id": "gold-term"}, "Gold Queen")]
