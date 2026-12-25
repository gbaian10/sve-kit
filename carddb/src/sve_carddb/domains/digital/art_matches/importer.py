"""Materialize art assertions against the build's pinned digital sources."""

from typing import TYPE_CHECKING

from sve_carddb.build.rows import insert_exact
from sve_carddb.core.json import (
    array,
    canonical,
    digest,
    integer,
    object_value,
    parse,
    string,
)
from sve_carddb.core.provenance import SourceUse
from sve_carddb.core.urls import canonicalize
from sve_carddb.domains.digital.links.evidence import configured_refs
from sve_carddb.domains.translations.digital import import_digital
from sve_carddb.parse.pages import official_sv1, official_svwb

if TYPE_CHECKING:
    from pydantic import JsonValue

    from sve_carddb.build import Database, Value
    from sve_carddb.domains.digital.art_matches.loader import Snapshot
    from sve_carddb.domains.digital.art_matches.models import (
        Candidate,
        Record,
        ShortlistRun,
    )
    from sve_carddb.domains.digital.links.importer import Result as LinkResult
    from sve_carddb.domains.digital.links.models import Phase
    from sve_carddb.domains.translations.sources import Sources


def read_catalogue(
    sources: Sources, negative_games: set[str]
) -> tuple[dict[tuple[str, str], dict[str, JsonValue]], dict[str, str]]:
    """Read the pinned Japanese catalogue and fingerprint complete API scopes."""
    result = {}
    pages: dict[str, dict[str, tuple[int, str]]] = {}
    listed: dict[str, set[str]] = {}
    for ref in configured_refs(sources):
        lang, document, source = sources.document(ref)
        if lang != "ja":
            continue
        sources.uses.append(
            SourceUse(
                source=source, usage="digital_art_candidate_scope", locator="/data"
            )
        )
        game = ref.parser.removeprefix("translation-").removesuffix("-v1")
        data = object_value(object_value(document)["data"])
        entries = (
            array(data["cards"])
            if game == "sv1"
            else object_value(data["card_details"]).values()
        )
        if game in negative_games:
            count = len(entries) if game == "sv1" else data.get("count")
            if type(count) is int:
                pages.setdefault(game, {})[canonicalize(source.url)] = (
                    count,
                    source.sha256,
                )
            # SVWB card_details also carries related cards outside the counted list.
            if game == "svwb":
                listed.setdefault(game, set()).update(
                    str(integer(card)) for card in array(data["sort_card_id_list"])
                )
        for raw in entries:
            item = object_value(raw)
            common = item if game == "sv1" else object_value(item["common"])
            result[game, str(integer(common["card_id"]))] = item
    required = {}
    for game, game_pages in pages.items():
        cards = [item for (g, _), item in result.items() if g == game]
        count = len(listed.get(game, cards))
        expected_urls = (
            {official_sv1.api_url("ja")}
            if game == "sv1"
            else {
                official_svwb.list_url("ja", offset)
                for offset in range(0, count, official_svwb.PAGE_SIZE)
            }
        )
        if (
            count
            and game_pages.keys() == expected_urls
            and {total for total, _ in game_pages.values()} == {count}
        ):
            images = set().union(*(_images(game, item) for item in cards))
            required[game] = digest(
                canonical(
                    [
                        "digital-art-catalogue-v1",
                        game,
                        [[url, sha] for url, (_, sha) in sorted(game_pages.items())],
                        [list(key) for key in sorted(images)],
                    ]
                )
            )
    return result, required


def _images(game: str, item: dict[str, JsonValue]) -> set[tuple[str, str]]:
    if game == "sv1":
        resource = str(integer(item["resource_card_id"]) or integer(item["card_id"]))
        return {
            (phase, resource)
            for phase in (
                ("normal", "evolved") if item["char_type"] == 1 else ("normal",)
            )
        }
    return {(phase, key) for phase, key, _ in svwb_renders(item)}


def svwb_renders(item: dict[str, JsonValue]) -> tuple[tuple[Phase, str, str], ...]:
    """Share the API's render coverage and its normal/evolved style pairing."""
    images: list[tuple[Phase, str, str]] = []
    # The crawler accepts an empty hash only on related cards outside the list.
    if base := string(object_value(item["common"])["card_image_hash"]):
        images.append(("normal", base, "base"))
    if item["evo"]:
        images.append(
            ("evolved", string(object_value(item["evo"])["card_image_hash"]), "base")
        )
    for number, raw in enumerate(array(item["style_card_list"]), 1):
        style = object_value(raw)
        label = f"style-{number}"
        images.append(("normal", string(style["hash"]), label))
        if style["evo_hash"]:
            images.append(("evolved", string(style["evo_hash"]), label))
    return tuple(images)


def _current_images(
    record: Record,
    catalogue: dict[tuple[str, str], dict[str, JsonValue]],
    catalogue_digests: dict[str, str],
    shortlist_run: ShortlistRun | None,
) -> bool:
    required = set()
    for official in record.same_card_targets:
        item = catalogue.get((record.game, official))
        if item is None:
            return False
        required.update(_images(record.game, item))
    present = set()
    for candidate in record.candidates:
        item = catalogue.get((record.game, candidate.official_id))
        if item is None:
            return False
        key = _image_key(record, candidate, item)
        if key is None:
            return False
        present.add(key)
    if record.state != "not_found":
        return True
    coverage = record.catalogue_coverage or shortlist_run
    if coverage is not None:
        return (
            shortlist_run is None or shortlist_run.qualified()
        ) and coverage.catalogue_sha256 == catalogue_digests.get(record.game)
    return bool(required and required <= present)


def _image_key(
    record: Record, candidate: Candidate, item: dict[str, JsonValue]
) -> tuple[str, str] | None:
    known = _images(record.game, item)
    if record.game != "sv1":
        image = candidate.image_url.rsplit("/", 1)[-1].removesuffix(".png")
        key = candidate.phase, image
        if key in known and (
            record.scope == "same_card"
            or candidate.image_url == official_svwb.image_url(image)
        ):
            return key
        return None
    if record.scope == "same_card":
        key = candidate.phase, candidate.official_id
        return key if key in known else None
    if candidate.sv1_card_page_sha256 is not None:
        return _card_page_key(candidate, known)
    return _sv1_template_key(candidate, known)


def _card_page_key(
    candidate: Candidate, known: set[tuple[str, str]]
) -> tuple[str, str] | None:
    if not any(phase == candidate.phase for phase, _ in known):
        return None
    try:
        official_sv1.image_path(candidate.image_url)
    except ValueError:
        return None
    return candidate.phase, candidate.image_url


def _sv1_template_key(
    candidate: Candidate, known: set[tuple[str, str]]
) -> tuple[str, str] | None:
    face = (
        official_sv1.Face.BASE
        if candidate.phase == "normal"
        else official_sv1.Face.EVOLVED
    )
    if not official_sv1.is_template(candidate.image_url, face):
        return None
    identifier = candidate.image_url.rsplit("/", 1)[-1][2:-4]
    key = candidate.phase, identifier
    if key not in known and (
        identifier != candidate.official_id
        or not any(phase == candidate.phase for phase, _ in known)
    ):
        return None
    # The rotation image does not cover the corresponding standard image.
    return candidate.phase, (
        candidate.image_url if "/ts_rotation/" in candidate.image_url else identifier
    )


def _source(db: Database, path: str, sha256: str, revision: str) -> str:
    identifier = (
        "authored:digital-art:" + digest(canonical([path, sha256, revision]))[7:]
    )
    insert_exact(
        db,
        "source_record",
        {
            "id": identifier,
            "kind": "authored",
            "url": None,
            "raw_locator": None,
            "etag": None,
            "last_modified": None,
            "fetched_at": None,
            "sha256": sha256,
            "authored_path": "authored/" + path,
            "authored_revision": revision,
            "parser_version": "digital-art-authored-v1",
        },
        ("id",),
    )
    return identifier


def _audit(db: Database, record: Record, source: str, path: str) -> str:
    decision = (
        "d:" + digest(canonical(["digital-art-v1", record.model_dump(mode="json")]))[7:]
    )
    insert_exact(
        db,
        "decision",
        {
            "id": decision,
            "state": record.review_level,
            "scope": "record",
            "category": "digital_art",
            "membership_hash": None,
            "policy_id": None,
            "sample_ids": None,
            "confidence": None,
            "note": record.reason,
        },
        ("id",),
    )
    insert_exact(
        db,
        "decision_source",
        {
            "decision_id": decision,
            "source_id": source,
            "role": "digital_art_shard",
            "locator": path,
            "quote": None,
        },
        ("decision_id", "source_id", "role"),
    )
    return decision


def _fresh(
    db: Database,
    snapshot: Snapshot,
    *,
    links: LinkResult | None,
    sources: Sources,
) -> list[tuple[Record, str]]:
    art = {str(r.values["id"]): r.values for r in db.rows("art")}
    art_records = snapshot.records()
    negative_games: set[str] = {
        record.game
        for record in art_records
        if record.scope == "catalogue" and record.state == "not_found"
    }
    catalogue, catalogue_digests = (
        read_catalogue(sources, negative_games)
        if links is not None
        or any(record.scope == "catalogue" for record in art_records)
        else ({}, {})
    )
    uses = {
        (r.values["printing_id"], r.values["face_id"]): r.values["art_id"]
        for r in db.rows("printing_face")
    }
    targets: dict[tuple[str, str | None, str], set[str]] = {}
    if links is not None:
        for (card, face), records in links.by_owner.items():
            for link in records:
                if link.value.relation == "same_card":
                    targets.setdefault((card, face, link.subject.game), set()).add(
                        link.subject.official_id
                    )
    fresh: list[tuple[Record, str]] = []
    for record in art_records:
        parent = art.get(record.art_id)
        if parent is None:
            continue
        if (parent["card_id"], parent["face_id"]) != (record.card_id, record.face_id):
            raise ValueError("Art comparison belongs to another registered face")
        current = targets.get((record.card_id, None, record.game), set()) | targets.get(
            (record.card_id, record.face_id, record.game), set()
        )
        witness = record.witness
        valid = (
            (record.scope == "catalogue" or set(record.same_card_targets) == current)
            and _current_images(
                record,
                catalogue,
                catalogue_digests,
                snapshot.index.shortlist_runs[record.shortlist.run]
                if record.shortlist is not None
                else None,
            )
            and (
                witness is not None
                and witness.face_id == record.face_id
                and uses.get((witness.printing_id, witness.face_id)) == record.art_id
            )
        )
        fresh.append((record, record.state if valid else "unknown"))
    return fresh


def _matches(db: Database, record: Record, decision: str, source: str) -> None:
    for candidate in record.matches():
        card = f"digital:{record.game}:{candidate.official_id}"
        identifier = f"digital-art:{record.game}:{candidate.official_id}:{candidate.phase}:{candidate.style_key}"
        values: dict[str, Value] = {
            "id": identifier,
            "digital_face_id": card + ":" + candidate.phase,
            "style_key": candidate.style_key,
            "source_card_id": card,
            "source_image_url": None,
            "image_hash_raw": None,
            "illustrator_raw": None,
            "source_id": source,
        }
        insert_exact(db, "digital_art", values, ("id",))
        insert_exact(
            db,
            "digital_art_link",
            {
                "art_id": record.art_id,
                "digital_art_id": identifier,
                "relation": "same_art",
                "decision_id": decision,
            },
            ("art_id", "digital_art_id"),
        )


def populate(
    db: Database,
    snapshot: Snapshot,
    *,
    revision: str,
    links: LinkResult | None,
    sources: Sources,
) -> dict[str, int]:
    """Run in the caller's transaction; missing or changed scope remains unknown."""
    config = object_value(parse(sources.build.configuration.encode()))
    if (
        config.get("digital_art_authored")
        != snapshot.configuration()["digital_art_authored"]
    ):
        raise ValueError("Build configuration does not pin digital art inputs")
    fresh = _fresh(db, snapshot, links=links, sources=sources)
    positive = tuple(
        sorted(
            {
                (record.game, candidate.official_id)
                for record, state in fresh
                if state == "matched"
                for candidate in record.matches()
            }
        )
    )
    if positive:
        import_digital(
            db, sources, configured_refs(sources), positive, allow_subset=True
        )
    index_source = _source(
        db, "digital/art-matches/index.yaml", snapshot.index_hash, revision
    )
    locations = {}
    for path, raw, shard in snapshot.shards:
        source = _source(db, path, digest(raw), revision)
        for record in shard.records:
            locations[record.art_id, record.game] = source, path
    counts: dict[str, int] = {"matched": 0, "not_found": 0, "unknown": 0}
    for record, state in fresh:
        source, path = locations[record.art_id, record.game]
        decision = _audit(db, record, source, path)
        if state == "matched":
            _matches(db, record, decision, index_source)
        insert_exact(
            db,
            "digital_art_coverage",
            {
                "art_id": record.art_id,
                "game": record.game,
                "state": state,
                "scope": record.scope,
                "as_of": record.as_of or snapshot.index.as_of,
                "decision_id": decision,
            },
            ("art_id", "game"),
        )
        counts[state] += 1
    return counts
