"""Synthetic 4.0 media, revision and independent wire counterexamples."""

from copy import deepcopy
from dataclasses import replace
from pathlib import Path
from typing import TYPE_CHECKING

import pytest
from jsonschema import ValidationError

from sve_carddb.contracts.profiles import MEDIA
from sve_carddb.contracts.snapshot import validate
from sve_carddb.core.json import (
    array,
    canonical,
    digest,
    integer,
    object_value,
    parse,
    string,
)
from sve_carddb.export.media import prepare_media
from sve_carddb.export.media_urls import MAX_SAFE, display_url
from sve_carddb.export.preview import Roots, write_preview
from sve_carddb.export.preview.media_state import STATE, commit, reserve
from sve_carddb.export.read_api import load_snapshot
from sve_carddb.export.reader import read_index, read_snapshot
from sve_carddb.export.transport import export_snapshot
from sve_carddb.export.transport.measure import update
from sve_carddb.export.transport.wire import encode
from sve_carddb.workflows.image_index import write_images

from .test_snapshot_export import BATCH
from .test_snapshot_preview_images import images as images  # ruff: ignore[useless-import-alias] -- share module-scoped synthetic WebP library

if TYPE_CHECKING:
    from pydantic import JsonValue

    from .test_snapshot_preview_images import PublicImages

GOLDEN = Path(__file__).resolve().parents[3] / "tests/fixtures/snapshot-contract/v3"


def test_leader_manifest_roundtrip_and_closure(
    images: PublicImages, tmp_path: Path
) -> None:
    sample = object_value(parse((GOLDEN / "leader-portraits-4.3.json").read_bytes()))
    base = deepcopy(images.projection)
    base.tables["face_revision"][0]["type_code"] = "leader"
    next(row for row in base.tables["vocabulary"] if row["kind"] == "type")["code"] = (
        "leader"
    )
    plan = prepare_media(base, images.library, revision=7)
    old = replace(plan.projection, program_printings={})
    previous = export_snapshot(old, images.ownership, BATCH)
    projection = replace(
        old, metadata=old.metadata | {"leader_portraits": sample["leader_portraits"]}
    )
    snapshot = export_snapshot(projection, images.ownership, BATCH)
    assert {key: snapshot.manifest[key] for key in sample} == sample
    assert previous.payloads == snapshot.payloads
    snapshot.verify(projection)
    roots = Roots(tmp_path / "preview", tmp_path / "private")
    write_preview(snapshot, roots, {})
    assert load_snapshot(roots.preview).manifest == snapshot.manifest
    with pytest.raises(ValueError, match=r"4\.3\.0"):
        export_snapshot(projection, images.ownership, BATCH, format_version="4.2.0")
    raw = {key: blob.raw for key, blob in snapshot.payloads.items()}
    for portraits in (
        {},
        {"other": object_value(sample["leader_portraits"])["printing"]},
    ):
        with pytest.raises(ValueError, match="Leader portraits differ"):
            read_snapshot(snapshot.manifest | {"leader_portraits": portraits}, raw)
    with pytest.raises(ValidationError):
        read_snapshot(snapshot.manifest | {"leader_portraits": {"printing": {}}}, raw)


def test_project_export_and_preview(images: PublicImages, tmp_path: Path) -> None:
    plan = prepare_media(images.projection, images.library, revision=7)
    snapshot = export_snapshot(
        plan.projection, images.ownership, BATCH, format_version=MEDIA
    )
    snapshot.verify(plan.projection)
    media = plan.projection.tables["printing_image"][0]
    assert (media["card_version"], media["art_version"]) == (7, 7)
    assert media["variants"] == [
        {k: r[k] for k in ("size_key", "width", "height")}
        for r in images.projection.tables["image_variant"]
    ]
    roots = Roots(tmp_path / "preview", tmp_path / "private")
    write_preview(snapshot, roots, {})
    assert not (roots.preview / "images").exists()
    assert not (roots.private / "media-state.json").exists()
    files = {
        string(f["key"]): f
        for r in array(snapshot.manifest["files"])
        for f in (object_value(r),)
    }
    deps = [
        array(f["dependencies"])
        for f in files.values()
        if f["role"] == "images" and "/family-" in string(f["key"])
    ]
    assert deps
    assert all(len(d) >= 2 for d in deps)
    assert all(
        not string(object_value(d)["key"]).startswith("images/")
        for refs in deps
        for d in refs
    )


def test_text_change_keeps_versions_and_same_payloads(images: PublicImages) -> None:
    first = prepare_media(images.projection, images.library, revision=7)
    text = deepcopy(images.projection)
    text.tables["printing"][0]["rarity_raw"] = "Synthetic replacement rarity"
    later = prepare_media(text, images.library, revision=8, previous=first.state)
    assert (
        later.projection.tables["printing_image"]
        == first.projection.tables["printing_image"]
    )
    a = export_snapshot(first.projection, images.ownership, BATCH, format_version=MEDIA)
    b = export_snapshot(later.projection, images.ownership, BATCH, format_version=MEDIA)
    changed = array(update(a, b)["changed_keys"])
    # Bootstrap hashes are exact media dependencies, so changed bases reseal media JSON;
    # their displayed image versions and all three target bytes remain unchanged.
    assert first.assets == later.assets
    assert changed


@pytest.mark.parametrize("missing", ["missing", "unfetched", "pending", "removed"])
def test_restoration_uses_new_event_revision(
    images: PublicImages, missing: str
) -> None:
    first = prepare_media(images.projection, images.library, revision=7)
    absent = deepcopy(images.projection)
    absent.tables["image_variant"] = []
    field = "publication_state" if missing == "pending" else "availability"
    if missing == "removed":
        absent.tables["printing_image"] = []
    for row in absent.tables["printing_image"]:
        row[field] = missing
    second = prepare_media(absent, None, revision=8, previous=first.state)
    for row in second.projection.tables["printing_image"]:
        assert row["card_version"] is None
        assert row["art_version"] is None
        assert row["variants"] == []
    export_snapshot(second.projection, images.ownership, BATCH, format_version=MEDIA)
    restored = prepare_media(
        images.projection, images.library, revision=9, previous=second.state
    )
    assert restored.projection.tables["printing_image"][0]["card_version"] == 9
    assert restored.projection.tables["printing_image"][0]["art_version"] == 9


@pytest.mark.parametrize("group", ["card", "art"])
def test_binding_and_a_b_a_never_reuse_token(
    images: PublicImages, group: str, tmp_path: Path
) -> None:
    import shutil  # ruff: ignore[import-outside-top-level] -- independent private test cache
    from io import BytesIO  # ruff: ignore[import-outside-top-level] -- synthetic bytes only

    from PIL import Image  # ruff: ignore[import-outside-top-level] -- synthesize a changed output of the same dimensions

    shutil.copytree(images.library, tmp_path / "library")
    first = prepare_media(images.projection, images.library, revision=7)
    changed = deepcopy(images.projection)
    row = next(
        r for r in changed.tables["image_variant"] if r["size_key"] == group + "_s"
    )
    raw = BytesIO()
    Image.new(
        "RGB", (integer(row["width"]), integer(row["height"])), (90, 40, 170)
    ).save(raw, format="WEBP")
    content = raw.getvalue()
    hashed = digest(content)[7:]
    row.update(
        path="images/sha256/" + hashed[:2] + "/" + hashed + ".webp", bytes=len(content)
    )
    dest = tmp_path / "library" / string(row["path"])
    dest.parent.mkdir(parents=True, exist_ok=True)
    dest.write_bytes(content)
    second = prepare_media(
        changed, tmp_path / "library", revision=8, previous=first.state
    )
    media = second.projection.tables["printing_image"][0]
    assert media[group + "_version"] == 8
    assert media[("art" if group == "card" else "card") + "_version"] == 7
    restored = prepare_media(
        images.projection, images.library, revision=9, previous=second.state
    )
    assert restored.projection.tables["printing_image"][0][group + "_version"] == 9
    rebound = deepcopy(images.projection)
    rebound.tables["image_asset"][0]["id"] = "new:image"
    for table in ("image_variant", "printing_image"):
        for r in rebound.tables[table]:
            r["image_id"] = "new:image"
    binding = prepare_media(
        rebound, images.library, revision=10, previous=restored.state
    )
    assert binding.projection.tables["printing_image"][0]["card_version"] == 10
    assert binding.projection.tables["printing_image"][0]["art_version"] == 10


@pytest.mark.parametrize(
    ("change", "message"),
    [
        ("version", "Available media requires both image versions"),
        ("missing_size", "Available media requires sorted three display variants"),
        ("duplicate_size", "Available media requires sorted three display variants"),
        ("size_order", "Available media requires sorted three display variants"),
        ("dimensions", "Media dimensions differ from image variant"),
    ],
)
def test_independent_media_counterexamples(
    images: PublicImages, change: str, message: str
) -> None:
    plan = prepare_media(images.projection, images.library, revision=7)
    row = plan.projection.tables["printing_image"][0]
    if change == "version":
        row["card_version"] = None
    elif change == "missing_size":
        array(row["variants"]).pop()
    elif change == "duplicate_size":
        array(row["variants"]).append(array(row["variants"])[-1])
    elif change == "size_order":
        array(row["variants"]).reverse()
    else:
        object_value(array(row["variants"])[0])["width"] = 123
    with pytest.raises(ValueError, match=r"^" + message + "$"):
        export_snapshot(plan.projection, images.ownership, BATCH, format_version=MEDIA)


@pytest.mark.parametrize("version", [0, MAX_SAFE + 1, True])
def test_wire_token_domain(images: PublicImages, version: JsonValue) -> None:
    plan = prepare_media(images.projection, images.library, revision=7)
    row = plan.projection.tables["printing_image"][0]
    row["art_version"] = version
    if version == MAX_SAFE + 1:
        with pytest.raises(ValueError, match=r"^Expected safe integer$"):
            validate("printing_image", encode("printing_image", row, MEDIA), MEDIA)
        return
    with pytest.raises(ValidationError) as exc:
        validate("printing_image", encode("printing_image", row, MEDIA), MEDIA)
    assert exc.value.validator in {"anyOf", "minimum", "maximum", "type"}


def committed(roots: Roots) -> JsonValue:
    return object_value(parse((roots.private / STATE).read_bytes()))["committed"]


def test_failed_reservation_is_not_reused(tmp_path: Path) -> None:
    roots = Roots(tmp_path / "preview", tmp_path / "private")
    assert reserve(roots) == (1, None)
    # An export that fails after reserving never commits; its number stays burned.
    assert reserve(roots) == (2, None)
    assert reserve(roots)[0] == 3
    assert not (roots.preview / STATE).exists()


def test_revision_cannot_reuse_committed_number(images: PublicImages) -> None:
    plan = prepare_media(images.projection, images.library, revision=7)
    with pytest.raises(
        ValueError, match=r"^Media revision must advance the committed state$"
    ):
        prepare_media(
            images.projection, images.library, revision=7, previous=plan.state
        )


def test_text_writer_uses_preallocated_media(
    images: PublicImages, tmp_path: Path
) -> None:
    plan = prepare_media(images.projection, images.library, revision=7)
    snapshot = export_snapshot(
        plan.projection, images.ownership, BATCH, format_version=MEDIA
    )
    roots = Roots(tmp_path / "preview", tmp_path / "private")
    write_preview(snapshot, roots, {})
    assert (roots.preview / "snapshots/preview/current.json").is_file()
    assert not (roots.private / "media-state.json").exists()


def test_index_two_window_and_no_recursive_changes_history() -> None:
    manifest = object_value(parse((GOLDEN / "manifest.json").read_bytes()))

    def entry(value: dict[str, JsonValue]) -> tuple[dict[str, JsonValue], bytes]:
        value["data_version"] = string(value["data_version"]).replace("preview-", "")
        raw = canonical(value)
        h = digest(raw)
        return {
            k: value[k]
            for k in (
                "data_version",
                "published_at",
                "format_version",
                "required_capabilities",
                "engine_support_target",
            )
        } | {
            "manifest_path": "snapshots/manifests/" + h[7:] + ".json",
            "manifest_sha256": h,
        }, raw

    e, raw = entry(manifest)
    index: dict[str, JsonValue] = {
        "index_format": 2,
        "revision": 1,
        "current": e,
        "previous": None,
    }
    assert read_index(index, {string(e["manifest_sha256"]): raw}) == index
    duplicate = index | {"previous": e}
    with pytest.raises(
        ValueError, match=r"^Index current and previous must be distinct releases$"
    ):
        read_index(duplicate, {string(e["manifest_sha256"]): raw})
    with pytest.raises(
        ValueError, match=r"^Index manifest set must equal readable window$"
    ):
        read_index(index, {})
    with pytest.raises(ValidationError):
        validate("Index", index | {"pages": []}, MEDIA)


def test_two_printings_and_permanent_back_ordinal_share_source_not_target(
    images: PublicImages,
) -> None:
    projection = deepcopy(images.projection)
    original = projection.tables["printing"][0]
    another = deepcopy(original)
    another.update(
        id="printing:another", int_id=345, card_no="SYN-EN001aⓈ", region="jp"
    )
    projection.tables["printing"].append(another)
    back = deepcopy(projection.tables["face"][0])
    back.update(id="face:back", ordinal=7, side="back", current=[], wording=[])
    projection.tables["face"].append(back)
    array(projection.tables["card"][0]["faces"]).append("face:back")
    back_printing = deepcopy(object_value(array(original["faces"])[0]))
    back_printing["face_id"] = "face:back"
    # Unknown back text has no adopted observation; the image uses permanent ordinal 7.
    back_printing["observations"] = []
    array(another["faces"]).append(back_printing)
    media = projection.tables["printing_image"][0]
    projection.tables["printing_image"].extend(
        [
            media | {"printing_id": "printing:another", "face_id": "face"},
            media | {"printing_id": "printing:another", "face_id": "face:back"},
        ]
    )
    plan = prepare_media(projection, images.library, revision=7)
    paths = {string(a["path"]) for a in plan.assets}
    assert len(paths) == 9
    assert "images/art_s/345-f7.webp" in paths
    assert "images/card_s/345.webp" in paths
    assert "images/card_s/345-f1.webp" not in paths
    assert len({string(a["sha256"]) for a in plan.assets}) == 3


def test_media_uses_printing_home_not_card_home(images: PublicImages) -> None:
    from sve_carddb.export.transport import Ownership  # ruff: ignore[import-outside-top-level] -- independent build-only ownership input

    projection = deepcopy(images.projection)
    family = deepcopy(projection.tables["product_family"][0])
    family["id"] = "new:home"
    projection.tables["product_family"].append(family)
    homes = {string(p["id"]): "new:home" for p in projection.tables["printing"]}
    plan = prepare_media(projection, images.library, revision=7)
    snapshot = export_snapshot(
        plan.projection, Ownership(homes), BATCH, format_version=MEDIA
    )
    assert any(
        string(object_value(f)["key"]).startswith("images/shared/family-new%3Ahome/")
        for f in array(snapshot.manifest["files"])
    )


@pytest.mark.parametrize("missing", ["card_s", "art_s"])
def test_prepare_requires_complete_verified_outputs(
    images: PublicImages, missing: str
) -> None:
    projection = deepcopy(images.projection)
    projection.tables["image_variant"] = [
        r for r in projection.tables["image_variant"] if r["size_key"] != missing
    ]
    with pytest.raises(
        ValueError, match=r"^Available preview printing image requires all three sizes$"
    ):
        prepare_media(projection, images.library, revision=7)


def test_same_name_capability_nonempty_and_old_profile_rejects(
    images: PublicImages,
) -> None:
    projection = deepcopy(images.projection)
    row = projection.tables["digital_link"][0]
    row.update(
        relation="same_name",
        face_id=None,
        digital_phase=None,
        effect_similarity=None,
        review_level="unreviewed",
    )
    projection.tables["card_voice"] = []
    plan = prepare_media(projection, images.library, revision=7)
    snapshot = export_snapshot(
        plan.projection, images.ownership, BATCH, format_version=MEDIA
    )
    assert "digital-same-name-links-v1" in array(
        snapshot.manifest["required_capabilities"]
    )
    assert (
        read_snapshot(
            snapshot.manifest, {k: b.raw for k, b in snapshot.payloads.items()}
        )["digital_link"][0]["review_level"]
        == "unreviewed"
    )
    with pytest.raises(ValueError, match=r"^Unsupported snapshot format profile$"):
        validate("digital_link", encode("digital_link", row), "1.1.0")


def test_failed_image_group_keeps_committed_state(
    images: PublicImages, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    import sve_carddb.export.preview as writer  # ruff: ignore[import-outside-top-level] -- fault only the image output writer boundary

    roots = Roots(tmp_path / "images", tmp_path / "private")
    revision, previous = reserve(roots)
    plan = prepare_media(
        images.projection, images.library, revision=revision, previous=previous
    )
    write_images(plan, roots, images.library, previous)
    commit(roots, plan.state)
    observed = writer.write_artifact
    count = 0

    def interrupted(
        roots: Roots, path: str, raw: bytes, *, immutable: bool, private: bool = False
    ) -> None:
        nonlocal count
        count += 1
        if count == 3:
            raise RuntimeError("synthetic interrupted group")
        observed(roots, path, raw, immutable=immutable, private=private)

    monkeypatch.setattr(writer, "write_artifact", interrupted)
    with pytest.raises(RuntimeError, match="synthetic interrupted group"):
        write_images(plan, roots, images.library, None)
    assert committed(roots) == plan.state


@pytest.mark.parametrize(("width", "height"), [(128, 96), (12, 16)])
def test_landscape_and_tiny_images_expose_actual_dimensions(
    images: PublicImages, tmp_path: Path, width: int, height: int
) -> None:
    from sve_carddb.images.variants import build_variants  # ruff: ignore[import-outside-top-level] -- reuse the production transform for synthetic inputs

    from ..images.test_image_variants import png, source  # ruff: ignore[import-outside-top-level] -- generated pixels, no real cards

    result = build_variants(
        source(png(width, height)),
        blob_root=tmp_path / "library",
        cache_root=tmp_path / "cache",
    )
    projection = deepcopy(images.projection)
    projection.tables["image_asset"][0].update(width=width, height=height)
    projection.tables["image_variant"] = [
        {
            "image_id": "image",
            "size_key": v.size_key,
            "format": v.format,
            "path": v.path,
            "width": v.width,
            "height": v.height,
            "bytes": v.bytes,
        }
        for v in sorted(result.variants, key=lambda v: v.size_key)
    ]
    plan = prepare_media(projection, tmp_path / "library", revision=7)
    display = {
        string(object_value(v)["size_key"]): object_value(v)
        for v in array(plan.projection.tables["printing_image"][0]["variants"])
    }
    assert display["card_l"]["width"] == width
    assert display["card_l"]["height"] == height
    export_snapshot(plan.projection, images.ownership, BATCH, format_version=MEDIA)


@pytest.mark.parametrize("field", ["width", "bytes"])
def test_media_source_decoded_dimensions_and_length_are_verified(
    images: PublicImages, field: str
) -> None:
    projection = deepcopy(images.projection)
    variant = next(
        r for r in projection.tables["image_variant"] if r["size_key"] == "card_s"
    )
    variant[field] = integer(variant[field]) + 1
    message = "Preview image hash, bytes, format or dimensions mismatch"
    with pytest.raises(ValueError, match="^" + message + "$"):
        prepare_media(projection, images.library, revision=7)


@pytest.mark.parametrize(
    "change",
    ["revision", "fields", "fingerprint", "token", "binding", "empty"],
)
def test_committed_state_rejects_corruption(images: PublicImages, change: str) -> None:
    plan = prepare_media(images.projection, images.library, revision=7)
    previous = deepcopy(plan.state)
    member = next(iter(object_value(previous["members"]).values()))
    row = object_value(member)
    if change == "revision":
        previous["revision"] = 0
    elif change == "fields":
        row["unknown"] = True
    elif change == "fingerprint":
        row["card"] = "sha256:short"
    elif change == "token":
        row["card_version"] = 8
    elif change == "binding":
        array(row["binding"])[1] = True
    else:
        previous = {}
    with pytest.raises(ValueError, match=r"^Invalid committed media state$"):
        prepare_media(images.projection, images.library, revision=8, previous=previous)


def test_group_version_selector_and_disabled_urls(images: PublicImages) -> None:

    plan = prepare_media(images.projection, images.library, revision=7)
    media = plan.projection.tables["printing_image"][0]
    media["art_version"] = 11
    printing, face = (
        images.projection.tables["printing"][0],
        images.projection.tables["face"][0],
    )
    assert string(display_url(printing, face, media, "card_s")).endswith("?v=7")
    assert string(display_url(printing, face, media, "art_s")).endswith("?v=11")
    media["availability"] = "missing"
    assert display_url(printing, face, media, "card_s") is None
    with pytest.raises(
        ValueError, match=r"^Image URL media belongs to another printing face$"
    ):
        display_url(printing | {"id": "other"}, face, media, "card_s")


def test_v2_offline_endpoints_are_present_without_policy_links(
    images: PublicImages,
) -> None:
    projection = deepcopy(images.projection)
    projection.config["digital_endpoints"] = []
    projection.tables["digital_link"] = []
    projection.tables["card_voice"] = []
    plan = prepare_media(projection, images.library, revision=7)
    snapshot = export_snapshot(
        plan.projection, images.ownership, BATCH, format_version=MEDIA
    )
    config = object_value(parse(snapshot.payloads["config"].raw))
    endpoints = [object_value(e) for e in array(config["digital_endpoints"])]
    assert [e["game"] for e in endpoints] == ["sv1", "svwb"]
    assert [e["status"] for e in endpoints] == ["unknown", "unknown"]
    assert [e["refresh_policy"] for e in endpoints] == ["frozen", "on_sve_release"]
    assert [object_value(e["language_map"])["zh-Hant"] for e in endpoints] == [
        "zh-tw",
        "cht",
    ]
    assert (
        endpoints[0]["card_url_template"]
        == "https://shadowverse-portal.com/card/{official_id}?lang={provider_lang}"
    )
    assert (
        endpoints[1]["card_url_template"]
        == "https://shadowverse-wb.com/{provider_lang}/deck/cardslist/card/?card_id={official_id}"
    )
    assert plan.projection.tables["digital_link"] == []
    assert projection.config["digital_endpoints"] == []


def test_prepare_rejects_duplicate_permanent_path(images: PublicImages) -> None:
    projection = deepcopy(images.projection)
    another = deepcopy(projection.tables["printing"][0])
    another["id"] = "printing:collision"
    projection.tables["printing"].append(another)
    projection.tables["printing_image"].append(
        projection.tables["printing_image"][0] | {"printing_id": "printing:collision"}
    )
    with pytest.raises(ValueError, match=r"^Duplicate permanent image path$"):
        prepare_media(projection, images.library, revision=7)


def test_prepare_rejects_face_absent_from_printing(images: PublicImages) -> None:
    projection = deepcopy(images.projection)
    projection.tables["printing"][0]["faces"] = []
    with pytest.raises(ValueError, match=r"^Media face absent from printing$"):
        prepare_media(projection, images.library, revision=7)


@pytest.mark.parametrize(
    "value",
    [
        {"high_water": 0, "committed": None},
        {"high_water": 2, "committed": {"revision": 3, "members": {}}},
        {"high_water": 1},
    ],
)
def test_reservation_rejects_invalid_state(
    tmp_path: Path, value: dict[str, JsonValue]
) -> None:
    roots = Roots(tmp_path / "preview", tmp_path / "private")
    state = roots.destination(STATE, private=True)
    state.parent.mkdir(parents=True)
    state.write_bytes(canonical(value))
    with pytest.raises(ValueError, match=r"^Invalid preview media state$"):
        reserve(roots)
    assert state.read_bytes() == canonical(value)


def test_export_state_keeps_unchanged_tokens_and_burns_failed_numbers(
    images: PublicImages, tmp_path: Path
) -> None:
    roots = Roots(tmp_path / "preview", tmp_path / "private")
    revision, previous = reserve(roots)
    first = prepare_media(
        images.projection, images.library, revision=revision, previous=previous
    )
    write_images(first, roots, images.library, previous)
    commit(roots, first.state)
    assert committed(roots) == first.state
    reserve(roots)
    revision, previous = reserve(roots)
    assert (revision, previous) == (3, first.state)
    text = deepcopy(images.projection)
    text.tables["printing"][0]["rarity_raw"] = "Synthetic replacement rarity"
    later = prepare_media(text, images.library, revision=revision, previous=previous)
    media = later.projection.tables["printing_image"][0]
    assert (media["card_version"], media["art_version"]) == (1, 1)


def test_written_image_corruption_rejected_before_state_commit(
    images: PublicImages, tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    import sve_carddb.export.preview as writer  # ruff: ignore[import-outside-top-level] -- corrupt only the image output boundary

    roots = Roots(tmp_path / "images", tmp_path / "private")
    reserve(roots)
    plan = prepare_media(images.projection, images.library, revision=1)
    original = writer.write_artifact

    def corrupt(
        roots: Roots, path: str, raw: bytes, *, immutable: bool, private: bool = False
    ) -> None:
        original(roots, path, raw, immutable=immutable, private=private)
        roots.destination(path).write_bytes(raw[:-1] + bytes([raw[-1] ^ 1]))

    monkeypatch.setattr(writer, "write_artifact", corrupt)
    with pytest.raises(ValueError, match="Written image differs from source"):
        write_images(plan, roots, images.library, None)
    assert committed(roots) is None
