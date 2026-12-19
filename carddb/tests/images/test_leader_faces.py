"""Source-bound head annotations must not silently follow replacement images."""

from pathlib import Path
from typing import TYPE_CHECKING

import pytest

from sve_carddb.core.json import canonical, object_value, parse
from sve_carddb.images.assets import image_binding_id
from sve_carddb.images.crops import image_source_key
from sve_carddb.images.leader_faces import FILE, leader_portraits, load_leader_faces
from sve_carddb.ingest.archive.source_archive import source_version_id

if TYPE_CHECKING:
    from pydantic import JsonValue

    from sve_carddb.images.leader_faces import Row

KEY = image_source_key("jp", "https://example.invalid/head.png")
SHA = "b" * 64
MARK: Row = {
    "source_key": KEY,
    "source_sha256": SHA,
    "region": "jp",
    "card_no": "TEST-001",
    "x": 120,
    "y": 56,
    "radius": 40,
}
LABELS = {("printing", "face"): ("jp", "TEST-001")}
GOLDEN = Path(__file__).resolve().parents[3] / "tests/fixtures/snapshot-contract/v3"


def install(root: Path, *records: Row) -> None:
    (root / FILE).parent.mkdir(exist_ok=True)
    (root / FILE).write_bytes(
        canonical(
            {"format": 1, "kind": "leader_face_centers", "records": list(records)}
        )
    )


def media() -> dict[str, list[Row]]:
    src = "head.png"
    image = image_binding_id(source_version_id(KEY, "sha256:" + SHA), src)
    return {
        "image_asset": [
            {
                "id": image,
                "source_src_raw": src,
                "source_url": "https://example.invalid/head.png",
                "width": 160,
                "height": 224,
            }
        ],
        "printing_image": [
            {"image_id": image, "printing_id": "printing", "face_id": "face"}
        ],
    }


def test_source_versions_and_shared_printings(tmp_path: Path) -> None:
    install(tmp_path, MARK | {"head_percent": 84}, MARK | {"source_sha256": "a" * 64})
    portraits, report = leader_portraits(tmp_path, media(), LABELS)
    sample = object_value(parse((GOLDEN / "leader-portraits-4.3.json").read_bytes()))
    assert portraits == sample["leader_portraits"]
    assert report["applied_source_images"] == 1
    assert report["annotation_mismatches"] == []
    assert report["unused"] == [
        {
            "source_key": KEY,
            "source_sha256": "a" * 64,
            "region": "jp",
            "card_no": "TEST-001",
        }
    ]
    tables = media()
    tables["printing_image"].append(
        tables["printing_image"][0] | {"printing_id": "other"}
    )
    shared, report = leader_portraits(
        tmp_path, tables, LABELS | {("other", "face"): ("jp", "OTHER")}
    )
    assert shared["other"] == shared["printing"]
    assert report["applied_source_images"] == 1
    assert report["annotation_mismatches"]


@pytest.mark.parametrize("field", ["source_key", "source_sha256", "missing"])
def test_missing_or_stale_source_is_actionable(tmp_path: Path, field: str) -> None:
    if field == "missing":
        install(tmp_path)
    else:
        install(
            tmp_path,
            MARK | {field: ("sha256:" if field == "source_key" else "") + "a" * 64},
        )
    with pytest.raises(ValueError, match=f"TEST-001 source_key={KEY}"):
        leader_portraits(tmp_path, media(), LABELS)


def test_unfetched_image_is_not_reported_as_a_missing_annotation(
    tmp_path: Path,
) -> None:
    install(tmp_path, MARK)
    tables = media()
    asset = tables["image_asset"][0]
    asset |= {"id": "img:binding:" + "c" * 64, "width": None, "height": None}
    tables["printing_image"][0]["image_id"] = asset["id"]
    with pytest.raises(ValueError, match=r"TEST-001 .*\(image not fetched\)$"):
        leader_portraits(tmp_path, tables, LABELS)


@pytest.mark.parametrize(
    ("key", "value"),
    [
        ("x", True),
        ("radius", 0),
        ("head_percent", 0),
        ("head_percent", 101),
        ("y", "2"),
        ("note", None),
        ("card_no", " "),
        ("other", 1),
    ],
)
def test_strict_annotation_fields(tmp_path: Path, key: str, value: JsonValue) -> None:
    install(tmp_path, MARK | {key: value})
    with pytest.raises(ValueError, match="Invalid leader face fields"):
        load_leader_faces(tmp_path)


def test_duplicate_bounds_and_oversize(tmp_path: Path) -> None:
    install(tmp_path, MARK, MARK)
    with pytest.raises(ValueError, match="Duplicate"):
        load_leader_faces(tmp_path)
    install(tmp_path, MARK)
    (face,) = load_leader_faces(tmp_path)
    assert face.head_percent == 76
    with pytest.raises(ValueError, match="outside source"):
        face.portrait(120, 224)
    with pytest.raises(ValueError, match="requires a note"):
        face.portrait(160, 100)
    assert (
        face.model_copy(update={"note": "Two heads"}).portrait(160, 100)["radius_y_ppm"]
        == 400000
    )
