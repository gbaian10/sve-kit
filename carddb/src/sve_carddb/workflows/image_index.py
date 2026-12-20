"""Build independent image assets and immutable metadata with one version authority."""

from pathlib import Path  # ruff: ignore[typing-only-standard-library-import] -- Typer resolves annotations at runtime
from typing import TYPE_CHECKING, Annotated

import typer
from pydantic import JsonValue

from sve_carddb.core.authored import authored_root
from sve_carddb.core.json import array, canonical, digest, integer, object_value, string
from sve_carddb.domains.manual_printings import load_manual_printings
from sve_carddb.domains.registry.records import AllocationData, FaceData, PrintingData
from sve_carddb.domains.source_corrections import FrozenImages
from sve_carddb.domains.text_observations import (
    FrozenTexts,
    RegionalTexts,
    TextObservations,
)
from sve_carddb.domains.text_observations.type_binding import type_spelling
from sve_carddb.export import preview
from sve_carddb.export.image_index import (
    MEDIA_TABLES,
    ImageBinding,
    ImageEvidence,
    ImageIndex,
    ImagePin,
)
from sve_carddb.export.image_scope import select_printings
from sve_carddb.export.image_upload import upload_description
from sve_carddb.export.media import prepare_media
from sve_carddb.export.media_urls import image_path
from sve_carddb.export.preview import Roots
from sve_carddb.export.preview.media_state import STATE, commit, reserve
from sve_carddb.export.project import Projection
from sve_carddb.export.read_api import POINTER
from sve_carddb.images.assets import (
    MAX_WORKERS,
    EncodedImage,
    ImageBuild,
    PreviewRoots,
    build_regional_assets,
    image_binding_id,
)
from sve_carddb.images.checks import ImageChecks
from sve_carddb.images.crop_report import CropBinding, crop_report
from sve_carddb.images.crops import load_image_crops
from sve_carddb.images.leader_faces import leader_portraits
from sve_carddb.images.manual import (
    ManualImages,
    build_manual_assets,
    manual_image_id,
    manual_source_src,
)
from sve_carddb.images.variants import DEFAULT_RECIPE
from sve_carddb.ingest.archive.frozen_sources import FrozenSources
from sve_carddb.parse.pages.official_jp import image_url
from sve_carddb.workflows.art_matching import art_candidates
from sve_carddb.workflows.image_reuse import (
    ImageReuse,
    PreviousImages,
    ReuseEvidence,
    image_requests,
    printing_membership,
    scope_manifest,
)
from sve_carddb.workflows.offline import Inputs, registry_plan, source_batches
from sve_carddb.workflows.stamps import detect_stamps

if TYPE_CHECKING:
    from sve_carddb.core.provenance import Source
    from sve_carddb.core.regions import Region
    from sve_carddb.domains.registry.records import CorrectionEvidence
    from sve_carddb.domains.text_observations.plan import TextPlan
    from sve_carddb.export.media import MediaPlan
    from sve_carddb.export.project.source import Record

app = typer.Typer(
    no_args_is_help=True, help="Build image assets and pinned image metadata."
)
app.command("detect-stamps")(detect_stamps)
app.command("art-candidates")(art_candidates)


class RegionalImages:
    def __init__(
        self, inputs: Inputs, batches: dict[Region, FrozenSources], *, verify_all: bool
    ) -> None:
        self.providers = {
            pin.region: FrozenImages(
                inputs.archive,
                inputs.store_id,
                pin.image_batch,
                sources=batches[pin.region],
                verify_raw=verify_all,
            )
            for pin in inputs.sources
        }

    def image(self, evidence: CorrectionEvidence) -> Source:
        """Resolve corrections only in their explicitly pinned regional image batch."""
        return self.providers[evidence.region].image(evidence)


def media_projection(  # ruff: ignore[too-many-locals] -- source bindings and public rows are built together before version allocation
    texts: TextPlan, images: ImageBuild, manual: ManualImages | None = None
) -> tuple[Projection, tuple[ImageBinding, ...], tuple[CropBinding, ...]]:
    """Use the same source-bound image identity as the build database projection."""
    identity = texts.publication_identity()
    allocations = {
        item.data.printing_id: item.data.int_id
        for item in identity.included("card_int_id")
        if isinstance(item.data, AllocationData)
    }
    faces = [
        item.data
        for item in identity.included("face")
        if isinstance(item.data, FaceData)
    ]
    by_url = {(item.region, item.source.url): item for item in images.images}
    observations = {
        (item.printing_id, item.face_id): item
        for item in texts.observations
        if item.card.source.id == identity.evidence[item.region, item.card_no].source.id
    }
    assets: dict[str, Record] = {}
    variants: dict[tuple[str, str], Record] = {}
    rows: list[Record] = []
    prints: list[Record] = []
    bindings: list[ImageBinding] = []
    crop_bindings: list[CropBinding] = []
    ordinals = {face.id: face.ordinal for face in faces}
    for record in identity.included("printing"):
        data = record.data
        if not isinstance(data, PrintingData):
            continue
        prints.append(
            {
                "id": data.id,
                "int_id": allocations[data.id],
                "faces": [{"face_id": m.face_id} for m in data.source_face_map],
            }
        )
        for mapping in data.source_face_map:
            observation = observations[data.id, mapping.face_id]
            src = observation.card.image_src[mapping.source_index]
            url = image_url(src, observation.card.source.url)
            item = by_url.get((data.region, url))
            image_id = image_binding_id(
                observation.card.source.id if item is None else item.source.id, src
            )
            assets[image_id] = {
                "id": image_id,
                "source_src_raw": src,
                "source_url": url,
                "width": None if item is None else item.result.source_width,
                "height": None if item is None else item.result.source_height,
                "format": None if item is None else "png",
            }
            rows.append(
                {
                    "printing_id": data.id,
                    "face_id": mapping.face_id,
                    "image_id": image_id,
                    "publication_state": "pending" if item is None else "approved",
                    "availability": "unfetched" if item is None else "available",
                }
            )
            bindings.append(
                ImageBinding(
                    printing_id=data.id,
                    face_id=mapping.face_id,
                    int_id=allocations[data.id],
                    ordinal=ordinals[mapping.face_id],
                )
            )
            if item is not None:
                crop_bindings.append(
                    CropBinding(
                        data.card_id,
                        data.id,
                        mapping.face_id,
                        data.region,
                        data.card_no,
                        url,
                    )
                )
                for variant in item.result.variants:
                    variants[image_id, variant.size_key] = {
                        "image_id": image_id,
                        "size_key": variant.size_key,
                        "format": variant.format,
                        "path": variant.path,
                        "width": variant.width,
                        "height": variant.height,
                        "bytes": variant.bytes,
                    }
    if manual is not None:
        _manual_media(manual, prints, assets, rows, bindings, variants)
    face_rows: list[Record] = [
        {"id": face.id, "ordinal": face.ordinal} for face in faces
    ]
    if manual is not None:
        # Manual printings join a registry face, listed once even when shared.
        listed = {face.id for face in faces}
        face_rows.extend(
            {"id": face_id, "ordinal": 0}
            for face_id in sorted(
                {data.face_id for data in manual.snapshot.printings()} - listed
            )
        )
    tables: dict[str, list[Record]] = {
        "printing": sorted(prints, key=lambda row: string(row["id"])),
        "face": face_rows,
        "image_asset": [assets[key] for key in sorted(assets)],
        "printing_image": sorted(
            rows, key=lambda row: (string(row["printing_id"]), string(row["face_id"]))
        ),
        "image_variant": [variants[key] for key in sorted(variants)],
    }
    return (
        Projection(tables, {}, {}),
        tuple(sorted(bindings, key=lambda item: (item.printing_id, item.face_id))),
        tuple(sorted(crop_bindings, key=lambda item: (item.printing_id, item.face_id))),
    )


def _manual_media(
    manual: ManualImages,
    prints: list[Record],
    assets: dict[str, Record],
    rows: list[Record],
    bindings: list[ImageBinding],
    variants: dict[tuple[str, str], Record],
) -> None:
    """Manual masters bind by authored hash; a missing master stays a pending row."""
    converted = manual.by_printing()
    for data in manual.snapshot.printings():
        prints.append(
            {
                "id": data.id,
                "int_id": data.int_id,
                "faces": [{"face_id": data.face_id}],
            }
        )
        master = converted.get(data.id)
        image_id = manual_image_id(
            data.id, None if data.image is None else data.image.sha256
        )
        assets[image_id] = {
            "id": image_id,
            "source_src_raw": manual_source_src(data),
            "source_url": None if data.image is None else data.image.source_url,
            "width": None if master is None else master.result.source_width,
            "height": None if master is None else master.result.source_height,
            "format": None if master is None else "png",
        }
        rows.append(
            {
                "printing_id": data.id,
                "face_id": data.face_id,
                "image_id": image_id,
                "publication_state": "pending" if master is None else "approved",
                "availability": "missing" if master is None else "available",
            }
        )
        bindings.append(
            ImageBinding(
                printing_id=data.id,
                face_id=data.face_id,
                int_id=data.int_id,
                ordinal=0,
            )
        )
        if master is not None:
            for variant in master.result.variants:
                variants[image_id, variant.size_key] = {
                    "image_id": image_id,
                    "size_key": variant.size_key,
                    "format": variant.format,
                    "path": variant.path,
                    "width": variant.width,
                    "height": variant.height,
                    "bytes": variant.bytes,
                }


def write_images(
    plan: MediaPlan, roots: Roots, library: Path, previous: JsonValue
) -> int:
    """Write changed permanent keys; committed versions describe already verified files."""
    old = {} if previous is None else object_value(object_value(previous)["members"])
    changed: set[str] = set()
    for row in plan.projection.tables["printing_image"]:
        key = canonical([row["printing_id"], row["face_id"]]).decode()
        before = object_value(old[key]) if key in old else {}
        for group in ("card", "art"):
            if row[group + "_version"] != before.get(group + "_version"):
                changed.add(key + ":" + group)
    # Blobs are only opened when their event version changed or a destination is missing.
    prints = {string(row["id"]): row for row in plan.projection.tables["printing"]}
    faces = {string(row["id"]): row for row in plan.projection.tables["face"]}
    paths = {
        image_path(
            integer(prints[string(row["printing_id"])]["int_id"]),
            integer(faces[string(row["face_id"])]["ordinal"]),
            string(object_value(v)["size_key"]),
        )
        for row in plan.projection.tables["printing_image"]
        for v in array(row["variants"])
        if canonical([row["printing_id"], row["face_id"]]).decode()
        + ":"
        + string(object_value(v)["size_key"]).split("_", 1)[0]
        in changed
    }
    count = 0
    for asset in plan.assets:
        path = string(asset["path"])
        target = roots.destination(path)
        if (
            path not in paths
            and target.is_file()
            and target.stat().st_size == asset["bytes"]
        ):
            continue
        raw = (library / string(asset["source"])).read_bytes()
        if digest(raw) != asset["sha256"] or len(raw) != asset["bytes"]:
            raise ValueError("Image output differs from prepared metadata")
        if target.is_file() and target.read_bytes() != raw:
            roots.destination(POINTER).unlink(missing_ok=True)
        preview.write_artifact(roots, path, raw, immutable=False)
        if digest(target.read_bytes()) != asset["sha256"]:
            raise ValueError("Written image differs from source")
        count += 1
    return count


@app.command("build-index")
def build_index_command(  # ruff: ignore[too-many-parameters, too-many-positional-parameters, too-many-locals, complex-structure, too-many-statements] -- the CLI owns explicit isolated roots, source readers and the complete image commit boundary
    inputs: Annotated[Path, typer.Option(exists=True, dir_okay=False)],
    image_assets_dir: Annotated[Path, typer.Option()],
    image_cache_dir: Annotated[Path, typer.Option()],
    image_output_dir: Annotated[Path, typer.Option()],
    private_dir: Annotated[Path, typer.Option()],
    scope: Annotated[
        list[str] | None,
        typer.Option(help="Select registered home_set_id values; repeat for a union."),
    ] = None,
    printing_id: Annotated[
        list[str] | None,
        typer.Option(help="Select registered printing IDs; repeat for a union."),
    ] = None,
    previous_index: Annotated[Path | None, typer.Option()] = None,
    previous_image_upload: Annotated[Path | None, typer.Option()] = None,
    previous_image_dir: Annotated[Path | None, typer.Option()] = None,
    previous_reuse_evidence: Annotated[Path | None, typer.Option()] = None,
    manual_image_dir: Annotated[
        Path | None,
        typer.Option(
            help="Directory of master PNGs for manual printings, matched by SHA-256."
        ),
    ] = None,
    workers: Annotated[int, typer.Option(min=1, max=MAX_WORKERS)] = 2,
    verify_all: Annotated[bool, typer.Option()] = False,
    initial: Annotated[
        bool, typer.Option(help="Initialize a new image version state.")
    ] = False,
) -> None:
    """Convert images and reserve event versions independently of text export."""
    scoped = bool(scope or printing_id)
    previous_paths = (
        previous_index,
        previous_image_upload,
        previous_image_dir,
        previous_reuse_evidence,
    )
    if scoped and (initial or any(path is None for path in previous_paths)):
        raise ValueError(
            "Scoped image builds require all four --previous-* inputs and an existing media state"
        )
    if not scoped and any(path is not None for path in previous_paths):
        raise ValueError("Previous image inputs require --scope or --printing-id")
    if any(path is not None and not path.is_absolute() for path in previous_paths):
        raise ValueError("Previous image inputs must use absolute paths")
    recipe = Inputs.model_validate_json(inputs.read_bytes())
    library = PreviewRoots(image_assets_dir, image_cache_dir)
    roots = Roots(image_output_dir, private_dir)
    roots.verify()
    library.validate(
        (
            *recipe.protected_inputs(),
            inputs,
            roots.preview,
            roots.private,
            *(path for path in previous_paths if path is not None),
        )
    )
    for output in (roots.preview, roots.private):
        for protected in (*recipe.protected_inputs(), inputs):
            if output.resolve().is_relative_to(
                protected.resolve()
            ) or protected.resolve().is_relative_to(output.resolve()):
                raise ValueError("Image outputs overlap protected inputs")
    state_exists = roots.destination(STATE, private=True).exists()
    if initial == state_exists:
        raise ValueError(
            "--initial requires an absent media-state.json"
            if state_exists
            else "Missing media-state.json: restore image state or use --initial for a first build"
        )
    text_batches = source_batches(recipe)
    checks = ImageChecks(reuse=not verify_all)
    batches = {
        pin.region: FrozenSources(
            recipe.archive, recipe.store_id, pin.image_batch, verify_raw=verify_all
        )
        for pin in recipe.sources
    }
    crops = load_image_crops(authored_root(recipe.repo))
    identity = registry_plan(recipe, text_batches)
    manual = load_manual_printings(
        authored_root(recipe.repo),
        registry=identity.snapshot,
    )
    texts = TextObservations(
        identity,
        RegionalTexts(
            {
                pin.region: FrozenTexts(
                    recipe.archive,
                    recipe.store_id,
                    pin.card_batch,
                    region=pin.region,
                    parser_version=pin.parser_version,
                    sources=text_batches.batch(
                        recipe.archive, recipe.store_id, pin.card_batch
                    ),
                )
                for pin in recipe.sources
            }
        ),
        images=RegionalImages(recipe, batches, verify_all=verify_all),
    ).plan
    reuse = None
    reused: tuple[EncodedImage, ...] = ()
    selected_urls = None
    if scoped:
        assert previous_index is not None
        assert previous_image_upload is not None
        assert previous_image_dir is not None
        assert previous_reuse_evidence is not None
        reuse = ImageReuse(
            PreviousImages(
                previous_index,
                previous_image_upload,
                previous_reuse_evidence,
                previous_image_dir,
            ),
            recipe.archive,
            recipe.store_id,
            select_printings(
                printing_membership(texts, manual),
                tuple(scope or ()),
                tuple(printing_id or ()),
            ),
        )
        requests = image_requests(texts)
        reused = reuse.images(requests, batches, crops)
        selected_urls = {
            pin.region: frozenset(
                request.url
                for request in requests
                if request.region == pin.region
                and request.printing_id in reuse.selected
            )
            for pin in recipe.sources
        }
    parts = tuple(
        build_regional_assets(
            batches[pin.region],
            library,
            region=pin.region,
            crops=crops,
            workers=workers,
            checks=checks,
            urls=None if selected_urls is None else selected_urls[pin.region],
        )
        for pin in recipe.sources
    )
    images = ImageBuild(
        tuple(item for part in parts for item in part.images)
        + tuple(
            item
            for item in reused
            if selected_urls is None
            or item.source.url not in selected_urls[item.region]
        ),
        sum(part.elapsed_seconds for part in parts),
    )
    manual_images = build_manual_assets(
        manual, manual_image_dir, library, checks=checks
    )
    projection, bindings, crop_bindings = media_projection(texts, images, manual_images)
    diagnostics = crop_report(crops, images, crop_bindings)
    # This pass precedes vocabulary adoption. Export checks the adopted type codes again.
    included = {(binding.printing_id, binding.face_id) for binding in bindings}
    leaders = {
        (item.printing_id, item.face_id): (item.region, item.card_no)
        for item in texts.observations
        if (item.printing_id, item.face_id) in included
        and type_spelling(texts, item) in {"リーダー", "Leader"}
    }
    _, heads = leader_portraits(authored_root(recipe.repo), projection.tables, leaders)
    revision, previous = reserve(roots)
    if reuse is not None:
        reuse.validate_state(previous)
    plan = prepare_media(
        projection,
        library.preview,
        revision=revision,
        previous=previous,
        checks=checks,
        verify_blobs=verify_all and reuse is None,
    )
    evidence = {
        (source.archive.batch_id, source.id): ImageEvidence(
            region=next(
                pin.region
                for pin in recipe.sources
                if pin.image_batch == source.archive.batch_id
            ),
            source=source,
        )
        for application in texts.corrections
        for source in application.images or ()
    }
    index = ImageIndex(
        recipe=DEFAULT_RECIPE.version,
        store_id=recipe.store_id,
        pins=tuple(
            ImagePin(region=pin.region, batch_id=pin.image_batch)
            for pin in recipe.sources
        ),
        evidence=tuple(evidence[key] for key in sorted(evidence)),
        bindings=bindings,
        tables={key: plan.projection.tables[key] for key in MEDIA_TABLES},
    )
    index.validate_tables()
    if reuse is not None:
        reuse.validate(index)
        reuse.copy_images(roots)
    written = write_images(plan, roots, library.preview, previous)
    content = index.content()
    path = "image-index/" + digest(content)[7:] + ".json"
    preview.write_artifact(roots, path, content, immutable=True, private=True)
    preview.write_artifact(
        roots,
        "image-report.json",
        canonical({"image_index": path, "crops": diagnostics, "leader_faces": heads}),
        immutable=False,
        private=True,
    )
    reuse_content = ReuseEvidence(
        image_index_sha256=digest(content),
        recipe=DEFAULT_RECIPE.definition(),
        crops=tuple(record for _, record in sorted(crops.records.items())),
    ).content()
    reuse_path = "image-reuse/" + digest(reuse_content)[7:] + ".json"
    preview.write_artifact(
        roots, reuse_path, reuse_content, immutable=True, private=True
    )
    description = upload_description(plan, digest(content))
    upload = description.content()
    upload_path = "image-upload/" + digest(upload)[7:] + ".json"
    preview.write_artifact(roots, upload_path, upload, immutable=True)
    membership_content = scope_manifest(texts, index, description, manual).content()
    scope_path = "image-scope/" + digest(membership_content)[7:] + ".json"
    preview.write_artifact(roots, scope_path, membership_content, immutable=True)
    commit(roots, plan.state)
    typer.echo(
        canonical(
            {
                "image_reuse": str(roots.destination(reuse_path, private=True)),
                "image_scope": str(roots.destination(scope_path)),
                "image_index": str(roots.destination(path, private=True)),
                "written_images": written,
                "manual_images": len(manual_images.images),
                "image_upload": str(roots.destination(upload_path)),
                "leader_faces": {
                    "applied_source_images": heads["applied_source_images"],
                    "unused": len(array(heads["unused"])),
                    "annotation_mismatches": len(array(heads["annotation_mismatches"])),
                },
                "crops": {
                    "applied_source_images": diagnostics["applied_source_images"],
                    **{
                        key: len(array(diagnostics[key]))
                        for key in (
                            "unused",
                            "annotation_mismatches",
                            "reprint_candidates",
                        )
                    },
                },
                "image_execution": dict[str, JsonValue](
                    images.execution() | {"workers": workers}
                ),
            }
        ).decode()
    )
