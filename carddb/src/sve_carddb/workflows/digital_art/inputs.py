"""Prepare private comparisons from an offline build and frozen card images."""

from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor
from dataclasses import asdict, dataclass
from functools import cached_property, partial
from io import BytesIO
from pathlib import Path, PurePosixPath
from typing import TYPE_CHECKING, Literal

from PIL import Image
from pydantic import JsonValue, TypeAdapter

from sve_carddb.build.database import open_database
from sve_carddb.build.t1 import compile_build
from sve_carddb.core.json import canonical, digest, integer, object_value, parse, string
from sve_carddb.core.provenance import BuildContext
from sve_carddb.domains.digital.art_matches.importer import read_catalogue, svwb_renders
from sve_carddb.domains.digital.art_matches.loader import load
from sve_carddb.domains.digital.art_matches.models import Witness
from sve_carddb.domains.translations.sources import Sources
from sve_carddb.export.image_index import ImageIndex
from sve_carddb.images.crops import load_image_crops
from sve_carddb.images.variants import CropBox, crop_box
from sve_carddb.ingest.archive.frozen_sources import FrozenSources
from sve_carddb.ingest.archive.store import decompress, resolve_within
from sve_carddb.parse.pages import official_sv1, official_svwb

if TYPE_CHECKING:
    from collections.abc import Iterable

    from sve_carddb.build import Database, Row
    from sve_carddb.core.regions import Region
    from sve_carddb.domains.digital.art_matches.loader import Snapshot
    from sve_carddb.domains.digital.art_matches.models import Box, Record
    from sve_carddb.domains.digital.links.models import Game, Phase
    from sve_carddb.images.crops import ImageCrops
    from sve_carddb.ingest.archive.source_archive import Descriptor
    from sve_carddb.workflows.offline import Inputs

GAMES: tuple[Game, ...] = ("sv1", "svwb")


@dataclass(frozen=True)
class Bitmap:
    path: Path
    sha256: str
    crop: Box

    def read(self) -> bytes:
        """Refuse a changed render even if its path still resolves."""
        raw = self.path.read_bytes()
        if digest(raw) != self.sha256:
            raise ValueError("Frozen bitmap changed during comparison")
        return raw


@dataclass(frozen=True, order=True)
class Role:
    url: str
    official_id: str
    phase: Phase
    label: str
    card_page_sha256: str = ""


@dataclass(frozen=True)
class Render:
    bitmap: Bitmap
    roles: tuple[Role, ...]


@dataclass(frozen=True)
class Gallery:
    game: Game
    sha256: str
    renders: tuple[Render, ...]
    omissions: tuple[tuple[str, str], ...] = ()

    @cached_property
    def inventory(self) -> JsonValue:
        """Bind the API and the exact ordered, deduplicated library to the result."""
        return [
            "digital-art-image-set-v1",
            self.game,
            self.sha256,
            [list[JsonValue](omission) for omission in self.omissions],
            [
                [
                    render.bitmap.sha256,
                    list[JsonValue](render.bitmap.crop),
                    [asdict(role) for role in render.roles],
                ]
                for render in self.renders
            ],
        ]

    @cached_property
    def fingerprint(self) -> str:
        """Identify the actual library independently of local file paths."""
        return digest(canonical(self.inventory))


@dataclass(frozen=True)
class Query:
    art_id: str
    card_id: str
    witness: Witness
    bitmap: Bitmap
    targets: dict[Game, frozenset[str]]


def _bitmap(
    path: Path, kind: Literal["sve", "sv1", "svwb"], override: CropBox | None = None
) -> Bitmap:
    raw = path.read_bytes()
    with Image.open(BytesIO(raw)) as image:
        width, height = image.size
    if kind == "sve":
        box = crop_box(width, height, override)
    else:
        l_pct, t_pct, w_pct = (14, 23, 76) if kind == "sv1" else (12, 22, 82)
        left, top = width * l_pct // 100, height * t_pct // 100
        units = min(width * w_pct // 400, (width - left) // 4, (height - top) // 3)
        if units <= 0:
            raise ValueError("Digital bitmap is too small for its illustration crop")
        box = CropBox(left, top, 4 * units, 3 * units)
    return Bitmap(
        path,
        digest(raw),
        (box.left, box.top, box.left + box.width, box.top + box.height),
    )


def _sv1_roles(
    cards: dict[str, dict[str, JsonValue]], root: Path, exclusions: dict[str, str]
) -> dict[str, set[Role]]:
    roles: dict[str, set[Role]] = defaultdict(set)
    missing = set()
    for official, card in cards.items():
        resource = integer(card["resource_card_id"]) or int(official)
        phases: tuple[tuple[Phase, official_sv1.Face], ...] = (
            ("normal", official_sv1.Face.BASE),
        )
        if card["char_type"] == official_sv1.FOLLOWER:
            phases += (("evolved", official_sv1.Face.EVOLVED),)
        for phase, face in phases:
            base = official_sv1.image_url(resource, face)
            if not (root / official_sv1.image_path(base)).is_file():
                missing.add(base)
            for number in {resource, int(official)}:
                url = official_sv1.image_url(number, face)
                prefix, name = url.rsplit("/", 1)
                for variant, label in (
                    (url, "base"),
                    (f"{prefix}/ts_rotation/{name}", "ts-rotation"),
                ):
                    if (root / official_sv1.image_path(variant)).is_file():
                        roles[variant].add(Role(variant, official, phase, label))
    if missing != exclusions.keys() or any(
        not reason.strip() for reason in exclusions.values()
    ):
        raise ValueError(
            f"SV1 omissions differ from review (missing {len(missing)}, declared {len(exclusions)}): "
            + ", ".join(sorted(missing - exclusions.keys()))
        )
    _sv1_extra_roles(cards, root, roles)
    return roles


def _sv1_extra_roles(
    cards: dict[str, dict[str, JsonValue]], root: Path, roles: dict[str, set[Role]]
) -> None:
    image_dir = root / "media/images/sv1/image/card"
    present = {
        official_sv1.resolve_image(
            "/" + path.relative_to(image_dir.parent.parent).as_posix()
        )
        for path in image_dir.rglob("*")
        if path.is_file() and path.suffix.lower() in {".png", ".jpg", ".jpeg"}
    }
    pages = root / "raw/sv1/card"
    for path in sorted(pages.glob("*.html.zst")):
        official = path.name.removesuffix(".html.zst")
        if official in cards:
            page = resolve_within(root, official_sv1.card_path(int(official)))
            _sv1_page_roles(official, cards[official], page, present, roles)
    if present - roles.keys():
        raise ValueError(
            "SV1 library contains images absent from the API and frozen card pages"
        )


def _sv1_page_roles(
    official: str,
    card: dict[str, JsonValue],
    path: Path,
    present: set[str],
    roles: dict[str, set[Role]],
) -> None:
    raw = decompress(path.read_bytes())
    urls = official_sv1.parse_card_images(raw).urls
    phases: tuple[Phase, ...] = (
        ("normal", "evolved")
        if card["char_type"] == official_sv1.FOLLOWER
        else ("normal",)
    )
    for phase, url in zip(phases, urls, strict=False):
        if url in present and not any(
            role.official_id == official and role.phase == phase for role in roles[url]
        ):
            roles[url].add(Role(url, official, phase, "base", digest(raw)))


def _svwb_roles(cards: dict[str, dict[str, JsonValue]]) -> dict[str, set[Role]]:
    roles: dict[str, set[Role]] = defaultdict(set)
    for official, card in cards.items():
        for phase, key, label in svwb_renders(card):
            url = official_svwb.image_url(key)
            roles[url].add(Role(url, official, phase, label))
    return roles


def galleries(
    sources: Sources, root: Path, exclusions: dict[str, str], workers: int
) -> tuple[Gallery, ...]:
    """Check API scope and deduplicate each frozen library by original image bytes."""
    cards, fingerprints = read_catalogue(sources, set(GAMES))
    result = []
    for game in GAMES:
        if game not in fingerprints:
            raise ValueError(f"Incomplete frozen {game} API catalogue")
        entries = {official: card for (g, official), card in cards.items() if g == game}
        if game == "sv1":
            roles = _sv1_roles(entries, root, exclusions)
            image_path = official_sv1.image_path
        else:
            roles = _svwb_roles(entries)
            image_path = official_svwb.image_path
        paths = (resolve_within(root, image_path(url)) for url in sorted(roles))
        unique: dict[str, Render] = {}
        with ThreadPoolExecutor(max_workers=workers) as pool:
            for url, bitmap in zip(
                sorted(roles),
                pool.map(partial(_bitmap, kind=game), paths, buffersize=workers),
                strict=True,
            ):
                previous = unique.get(bitmap.sha256)
                aliases = tuple(sorted(roles[url]))
                unique[bitmap.sha256] = (
                    Render(bitmap, aliases)
                    if previous is None
                    else Render(previous.bitmap, previous.roles + aliases)
                )
        if not unique:
            raise ValueError(f"Empty frozen {game} bitmap library")
        omissions = tuple(sorted(exclusions.items())) if game == "sv1" else ()
        result.append(
            Gallery(game, fingerprints[game], tuple(unique.values()), omissions)
        )
    return tuple(result)


def _printing_members(db: Database, packs: frozenset[str]) -> set[str]:
    families = {
        str(row.values["id"])
        for row in db.select("product_family", ("id", "code", "public_code"))
        if row.values["code"] in packs or row.values["public_code"] in packs
    }
    products = {
        str(row.values["id"])
        for row in db.select("product", ("id", "product_code", "family_id"))
        if row.values["product_code"] in packs or row.values["family_id"] in families
    }
    products.update(
        str(row.values["product_id"])
        for row in db.select("product_family_member", ("product_id", "family_id"))
        if row.values["family_id"] in families
    )
    return {
        str(row.values["id"])
        for row in db.select("printing", ("id", "home_set_id"))
        if row.values["home_set_id"] in families
    } | {
        str(row.values["printing_id"])
        for row in db.select("printing_product", ("printing_id", "product_id"))
        if row.values["product_id"] in products
    }


def _targets(db: Database) -> dict[tuple[str, str | None, str], set[str]]:
    result: dict[tuple[str, str | None, str], set[str]] = defaultdict(set)
    digital = {
        row.values["id"]: (str(row.values["game"]), str(row.values["official_id"]))
        for row in db.select("digital_card", ("id", "game", "official_id"))
    }
    for row in db.select(
        "digital_link",
        ("card_id", "face_id", "digital_card_id"),
        where={"relation": "same_card"},
    ):
        card, face = row.values["card_id"], row.values["face_id"]
        game, official = digital[row.values["digital_card_id"]]
        result[str(card), None if face is None else str(face), game].add(official)
    return result


def _sve_versions(
    recipe: Inputs, index: ImageIndex
) -> dict[tuple[Region, str], tuple[Path, Descriptor]]:
    pins = {(pin.region, pin.batch_id) for pin in index.pins}
    if index.store_id != recipe.store_id or pins != {
        (p.region, p.image_batch) for p in recipe.sources
    }:
        raise ValueError(
            "SVE image index differs from the recipe's frozen image batches"
        )
    result = {}
    for region, batch in sorted(pins):
        sources = FrozenSources(
            recipe.archive, recipe.store_id, batch, verify_raw=False
        )
        for entry in sources.current_versions:
            member = sources.entries[entry.source_version_id]
            descriptor = sources.descriptor(entry.source_version_id)
            if descriptor.kind == "image":
                result[region, descriptor.url] = (
                    resolve_within(recipe.archive, PurePosixPath(member.blob.path)),
                    descriptor,
                )
    return result


@dataclass(frozen=True)
class Selection:
    packs: tuple[str, ...] = ()
    art_ids: frozenset[str] = frozenset()

    def ids(
        self,
        db: Database,
        art: set[str],
        bindings: tuple[Row, ...],
        prior: tuple[Record, ...],
    ) -> set[str]:
        """Resolve explicit selectors or return illustrations absent from prior adoption."""
        if not (self.packs or self.art_ids):
            return art - {record.art_id for record in prior}
        selected = set(self.art_ids)
        if selected - art:
            raise ValueError("Selected art ID is absent from the offline build")
        for pack in self.packs:
            printings = _printing_members(db, frozenset({pack}))
            members = {
                str(row.values["art_id"])
                for row in bindings
                if row.values["printing_id"] in printings
                and row.values["art_id"] is not None
            }
            if not members:
                raise ValueError(f"Selected pack has no registered art: {pack}")
            selected.update(members)
        return selected


@dataclass(frozen=True)
class PrintingImage:
    printing_id: str
    region: Region
    card_no: str
    decorated: bool
    width: int
    url: str
    path: Path
    source: Descriptor


def _printing_images(
    db: Database,
    index: ImageIndex,
    versions: dict[tuple[Region, str], tuple[Path, Descriptor]],
) -> dict[tuple[str, str], PrintingImage]:
    printings = {
        row.values["id"]: row.values
        for row in db.select("printing", ("id", "region", "card_no", "stamp", "serial"))
    }
    assets = {string(row["id"]): row for row in index.tables["image_asset"]}
    result = {}
    for row in index.tables["printing_image"]:
        if (row["availability"], row["publication_state"]) != ("available", "approved"):
            continue
        printing_id, face_id = string(row["printing_id"]), string(row["face_id"])
        if printing_id not in printings:
            continue
        card = printings[printing_id]
        region: Region = "en" if card["region"] == "en" else "jp"
        asset = assets[string(row["image_id"])]
        url = asset["source_url"]
        if isinstance(url, str) and (source := versions.get((region, url))) is not None:
            path, descriptor = source
            result[printing_id, face_id] = PrintingImage(
                printing_id,
                region,
                str(card["card_no"]),
                card["stamp"] is not None or card["serial"] is True,
                integer(asset["width"]),
                url,
                path,
                descriptor,
            )
    return result


def _witness(
    aid: str,
    face: str,
    options: Iterable[PrintingImage],
    previous: set[Witness],
    crops: ImageCrops,
) -> tuple[Witness, Bitmap]:
    by_identity = {
        (w.printing_id, w.image_url, w.image_sha256): w
        for w in sorted(previous, key=lambda w: w.crop, reverse=True)
    }

    def order(img: PrintingImage) -> tuple[bool, bool, bool, int, str, str]:
        return (
            (img.printing_id, img.url, img.source.raw_sha256) not in by_identity,
            img.decorated,
            img.region != "jp",
            -img.width,
            img.card_no,
            img.printing_id,
        )

    image = min(options, key=order, default=None)
    if image is None:
        raise ValueError(f"No frozen approved SVE image for {aid}")
    sha256 = image.source.raw_sha256
    historic = by_identity.get((image.printing_id, image.url, sha256))
    bitmap = _bitmap(image.path, "sve", crops.box(image.source))
    if bitmap.sha256 != sha256 or (
        historic is not None and bitmap.crop != historic.crop
    ):
        raise ValueError(f"Frozen SVE witness differs from its evidence for {aid}")
    return Witness(
        printing_id=image.printing_id,
        face_id=face,
        image_url=image.url,
        image_sha256=sha256,
        crop=bitmap.crop,
    ), bitmap


def _queries(
    recipe: Inputs,
    db: Database,
    index: ImageIndex,
    adopted: Snapshot | None,
    selection: Selection,
) -> tuple[Query, ...]:
    prior = () if adopted is None else adopted.records()
    art = {
        str(row.values["id"]): (str(row.values["card_id"]), str(row.values["face_id"]))
        for row in db.select("art", ("id", "card_id", "face_id"))
    }
    bindings = db.select("printing_face", ("printing_id", "face_id", "art_id"))
    selected = selection.ids(db, set(art), bindings, prior)
    if not selected:
        return ()
    images = _printing_images(db, index, _sve_versions(recipe, index))
    by_art: dict[str, list[PrintingImage]] = defaultdict(list)
    for row in bindings:
        aid = str(row.values["art_id"])
        if (
            aid in selected
            and (
                image := images.get(
                    (str(row.values["printing_id"]), str(row.values["face_id"]))
                )
            )
            is not None
        ):
            by_art[aid].append(image)
    previous: dict[str, set[Witness]] = defaultdict(set)
    for record in prior:
        if record.witness is not None:
            previous[record.art_id].add(record.witness)
    crops = load_image_crops(recipe.repo / "authored")
    targets = _targets(db)
    result = []
    for aid in sorted(selected):
        card, face = art[aid]
        witness, bitmap = _witness(aid, face, by_art[aid], previous[aid], crops)
        result.append(
            Query(
                aid,
                card,
                witness,
                bitmap,
                {
                    game: frozenset(
                        targets[card, None, game] | targets[card, face, game]
                    )
                    for game in GAMES
                },
            )
        )
    return tuple(result)


@dataclass(frozen=True)
class Run:
    as_of: str
    queries: tuple[Query, ...]
    galleries: tuple[Gallery, ...]
    exclusions: dict[str, str]


@dataclass(frozen=True)
class RunInputs:
    bundle: Path
    image_index: Path
    digital_images: Path
    omitted: Path | None


def prepare(
    recipe: Inputs, inputs: RunInputs, selection: Selection, workers: int
) -> Run:
    """Reopen the same offline build inputs so a retry can verify the score plan."""
    build = object_value(parse((inputs.bundle / "inputs.json").read_bytes()))
    context = BuildContext.model_validate_json(canonical(build["context"]))
    configuration = object_value(parse(context.configuration.encode()))
    if context.program_revision != recipe.revision or configuration.get(
        "offline_recipe"
    ) != recipe.model_dump(
        mode="json", exclude={"repo", "archive", "registry_review_inputs"}
    ):
        raise ValueError("Offline bundle does not pin this build recipe")
    index = ImageIndex.read(inputs.image_index)
    if configuration.get("image_index") != digest(index.content()):
        raise ValueError("Offline build does not pin this image index")
    adopted = load(recipe.repo / "authored")
    with open_database(
        compile_build(("t0", "art", "translation_evidence")),
        inputs.bundle / "build.sqlite",
    ) as db:
        selected = _queries(recipe, db, index, adopted, selection)
    if not selected:
        return Run(recipe.as_of, (), (), {})
    omissions = (
        {}
        if inputs.omitted is None
        else TypeAdapter(dict[str, str]).validate_python(
            parse(inputs.omitted.read_bytes()), strict=True
        )
    )
    sources = Sources({recipe.store_id: recipe.archive}, recipe.repo, context)
    return Run(
        recipe.as_of,
        selected,
        galleries(sources, inputs.digital_images, omissions, workers),
        omissions,
    )
