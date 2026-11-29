"""Exercise the published compare command with a sealed synthetic build bundle."""

from dataclasses import replace
from io import BytesIO
from typing import TYPE_CHECKING

from PIL import Image
from typer.testing import CliRunner

from sve_carddb.cli import app
from sve_carddb.core.json import canonical, digest, object_value, parse
from sve_carddb.core.provenance import BuildContext
from sve_carddb.core.regions import SourceRegion
from sve_carddb.domains.catalog.adoption_models import SourceRef
from sve_carddb.domains.digital.art_matches.importer import populate
from sve_carddb.domains.digital.art_matches.loader import load
from sve_carddb.domains.translations.sources import Sources
from sve_carddb.export.image_index import ImageIndex, ImagePin
from sve_carddb.ingest.archive.frozen_sources import FrozenSources
from sve_carddb.ingest.archive.manifest import Kind
from sve_carddb.ingest.archive.source_archive import ArchiveStore, Scope, seal_batch
from sve_carddb.ingest.archive.store import compress
from sve_carddb.parse.pages import official_sv1, official_svwb
from sve_carddb.workflows.digital_art.review import Report
from sve_carddb.workflows.offline import Inputs, RegionalInput

from ..domains.digital.test_digital_art_matches import ART, publish_art
from ..ingest.test_source_archive import _put, _resource
from ..support.digital_link_import_fixtures import make_fixture
from ..support.image_crop_fixtures import install as install_crops
from ..support.translation_fixtures import HASH, INSTANT
from ..support.translation_fixtures import template as database_template

if TYPE_CHECKING:
    from pathlib import Path

    from ..support.digital_link_import_fixtures import Fixture


SV1_CARD = 123456789
SVE_URL = "https://shadowverse-evolve.com/synthetic.png"
FALLBACK = "https://shadowverse-portal.com/image/card/alternate/synthetic.jpg"


def archive_inputs(fixture: Fixture, art: bytes) -> tuple[str, SourceRef]:
    data = fixture.store.parent / "data"
    store = ArchiveStore(
        data,
        data / "manifest/manifest.sqlite",
        data / "manifest/.lock",
        fixture.store,
        "test-store",
    )
    _put(store, _resource(SVE_URL, "raw/sve.png", art), art)
    api = canonical(
        {
            "data": {
                "errors": [],
                "cards": [{"card_id": SV1_CARD, "resource_card_id": 0, "char_type": 2}],
            }
        }
    )
    url = official_sv1.api_url("ja")
    member = replace(
        _resource(url, "raw/sv1.json", api, Kind.API),
        region=SourceRegion.SV1,
        content_type="application/json",
    )
    _put(store, member, api)
    api_pin = seal_batch(store).batch_id
    frozen = FrozenSources(store.root, store.store_id, api_pin)
    image_pin = seal_batch(store, scope=(Scope(provider="jp", kind="image"),)).batch_id
    version = next(
        row.source_version_id for row in frozen.current_versions if row.url == url
    )
    return image_pin, SourceRef(
        batch_id=api_pin,
        source_version_id=version,
        parser="translation-sv1-v1",
        locator="/data",
        text_hash=HASH,
    )


def write_bitmaps(digital: Path, same: bytes, blank: bytes) -> Path:
    fallback = digital / official_sv1.image_path(FALLBACK)
    fallback.parent.mkdir(parents=True)
    with Image.open(BytesIO(same)) as image:
        image.save(fallback, format="JPEG")
    page = digital / official_sv1.card_path(SV1_CARD)
    page.parent.mkdir(parents=True)
    page.write_bytes(
        compress(
            (
                '<html><h1 class="card-main-title">Synthetic card</h1>'
                f'<div class="card-main-image"><img src="{FALLBACK}"></div>'
                "<!-- " + "x" * 1000 + " --></html>"
            ).encode()
        )
    )
    for letter in "abcd":
        path = digital / official_svwb.image_path(official_svwb.image_url(letter * 32))
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(blank)
    omissions = digital.parent / "omissions.json"
    omissions.write_bytes(
        canonical(
            {
                official_sv1.image_url(
                    SV1_CARD, official_sv1.Face.BASE
                ): "Synthetic card page supplies the fallback."
            }
        )
    )
    return omissions


def write_build(
    tmp_path: Path, fixture: Fixture, pin: str, sv1: SourceRef
) -> tuple[Path, Path, Path]:
    index = ImageIndex(
        recipe=HASH,
        store_id="test-store",
        pins=(ImagePin(region="en", batch_id=pin), ImagePin(region="jp", batch_id=pin)),
        evidence=(),
        bindings=(),
        tables={
            "image_asset": [{"id": "image", "source_url": SVE_URL, "width": 320}],
            "printing_image": [
                {
                    "printing_id": fixture.printing.id,
                    "face_id": fixture.face.id,
                    "image_id": "image",
                    "availability": "available",
                    "publication_state": "approved",
                }
            ],
        },
    )
    image_index = tmp_path / (digest(index.content())[7:] + ".json")
    image_index.write_bytes(index.content())
    recipe = Inputs(
        repo=fixture.root,
        archive=fixture.store,
        store_id="test-store",
        sources=(
            RegionalInput(
                region="en", card_batch=pin, image_batch=pin, parser_version="synthetic"
            ),
            RegionalInput(
                region="jp", card_batch=pin, image_batch=pin, parser_version="synthetic"
            ),
        ),
        revision=fixture.program,
        as_of="2026-11-29",
        published_at=INSTANT,
        data_version="preview-20261129T000000Z-0001",
        feedback_url="https://example.invalid",
        grammar_version="synthetic",
        normalizer_version="synthetic",
    )
    recipe_path = tmp_path / "recipe.json"
    recipe_path.write_text(recipe.model_dump_json(), encoding="utf-8")
    bundle = tmp_path / "bundle"
    bundle.mkdir()
    configuration = object_value(parse(fixture.build.configuration.encode()))
    context = fixture.changed(
        configuration
        | {
            "image_index": digest(index.content()),
            "offline_recipe": recipe.model_dump(
                mode="json", exclude={"repo", "archive", "registry_review_inputs"}
            ),
            "digital_evidence": {
                "refs": [ref.model_dump(mode="json") for ref in (*fixture.refs, sv1)]
            },
        }
    )
    (bundle / "inputs.json").write_bytes(
        canonical({"context": context.model_dump(mode="json")})
    )
    with database_template(("digital_art",)).copy() as db:
        publish_art(db, fixture)
        db.save(bundle / "build.sqlite")
    return recipe_path, bundle, image_index


def test_compare_pack_with_frozen_catalogues(tmp_path: Path) -> None:
    fixture = make_fixture(tmp_path / "repository", art=True)
    install_crops(fixture.root / "authored", [])
    bitmap = BytesIO()
    Image.new("L", (320, 240), 128).save(bitmap, format="PNG")
    raw = bitmap.getvalue()
    pin, sv1 = archive_inputs(fixture, raw)
    digital = tmp_path / "digital"
    omissions = write_bitmaps(digital, raw, raw)
    recipe, bundle, index = write_build(tmp_path, fixture, pin, sv1)
    output = tmp_path / "private"
    result = CliRunner().invoke(
        app,
        [
            "digital-art-matches",
            "compare",
            "--inputs",
            str(recipe),
            "--bundle",
            str(bundle),
            "--image-index",
            str(index),
            "--digital-images",
            str(digital),
            "--output",
            str(output),
            "--sv1-omissions",
            str(omissions),
            "--pack",
            "LINKFIXTURE",
            "--workers",
            "2",
        ],
    )
    assert result.exit_code == 0, result.output
    report = Report.model_validate_json((output / "findings.json").read_bytes())
    assert [(r.art_id, r.game, r.state) for r in report.findings] == [
        (ART, "sv1", "not_found"),
        (ART, "svwb", "not_found"),
    ]
    sv1_finding, svwb_finding = report.findings
    assert sv1_finding.candidates[0].image_url == FALLBACK
    assert sv1_finding.candidates[0].sv1_card_page_sha256 is not None
    assert sv1_finding.coverage.compared == svwb_finding.coverage.compared == 1
    assert (
        sv1_finding.coverage.image_set_sha256 != svwb_finding.coverage.image_set_sha256
    )
    assert_build_accepts_adoption(fixture, bundle, output)


def assert_build_accepts_adoption(fixture: Fixture, bundle: Path, output: Path) -> None:
    result = CliRunner().invoke(
        app,
        [
            "digital-art-matches",
            "adopt",
            "--repo",
            str(fixture.root),
            "--output",
            str(output),
            "--filing",
            "synthetic",
        ],
    )
    assert result.exit_code == 0, result.output
    snapshot = load(fixture.root / "authored")
    assert snapshot is not None
    build = object_value(parse((bundle / "inputs.json").read_bytes()))
    context = BuildContext.model_validate_json(canonical(build["context"]))
    sources = Sources(
        {"test-store": fixture.store},
        fixture.root,
        fixture.changed(
            object_value(parse(context.configuration.encode()))
            | snapshot.configuration()
        ),
    )
    with database_template(("digital_art",)).copy() as db:
        publish_art(db, fixture)
        with db.transaction():
            populate(
                db, snapshot, revision=fixture.authored, links=None, sources=sources
            )
        assert {
            row.values["game"]: row.values["state"]
            for row in db.rows("digital_art_coverage")
        } == {
            "sv1": "not_found",
            "svwb": "not_found",
        }
