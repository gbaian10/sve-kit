"""Compose regional card-page supplements without granting formal release coverage."""

from dataclasses import dataclass, replace
from pathlib import Path
from typing import TYPE_CHECKING, Literal

from pydantic import JsonValue, model_validator

from sve_carddb.build import create_database
from sve_carddb.build.output import save as save_build
from sve_carddb.build.source_rows import insert_raw_sources
from sve_carddb.build.t1 import MINIMUM_CAPABILITIES, compile_build
from sve_carddb.contracts.snapshot import validate
from sve_carddb.core.authored import authored_root
from sve_carddb.core.json import array, canonical, digest, object_value, parse
from sve_carddb.core.models import Hash, Instant, RecordData, Text
from sve_carddb.core.provenance import BuildContext, Revision, input_record
from sve_carddb.core.regions import Region
from sve_carddb.core.stage_log import mark
from sve_carddb.domains.card_extras import (
    FrozenCardExtras,
    applicable_reskin_regions,
    plan_card_extras,
    populate_planned_card_extras,
    require_card_extras_ready,
)
from sve_carddb.domains.card_extras.reviewed_errata import (
    configuration as errata_configuration,
)
from sve_carddb.domains.card_extras.reviewed_errata import read as read_errata
from sve_carddb.domains.catalog.adoption_loader import load_adoptions
from sve_carddb.domains.catalog.default_overrides import (
    load_overrides,
    populate_overrides,
)
from sve_carddb.domains.catalog.rules_name_adoptions import collab_hashes, evaluate
from sve_carddb.domains.construction.adoption import Settings as ConstructionSettings
from sve_carddb.domains.construction.adoption import prepare as prepare_construction
from sve_carddb.domains.construction.adoption_models import (
    ProfileRecord,
    RestrictionRecord,
)
from sve_carddb.domains.digital.links.loader import link_id
from sve_carddb.domains.effects.author_current import (
    CurrentAuthorSources,
    english_only_cards,
)
from sve_carddb.domains.effects.author_inputs import AuthorSchemas
from sve_carddb.domains.effects.author_set import load_author_set
from sve_carddb.domains.effects.programs import populate as populate_programs
from sve_carddb.domains.manual_printings import (
    load_manual_printings,
    populate_manual_printings,
)
from sve_carddb.domains.mechanics import apply as apply_mechanics
from sve_carddb.domains.mechanics import load as load_mechanics
from sve_carddb.domains.mechanics import register as register_mechanics
from sve_carddb.domains.parsed_cards.reader import read as read_parsed
from sve_carddb.domains.parsed_cards.sources import ParsedBatches
from sve_carddb.domains.products import (
    FrozenProducts,
    load_product_identities,
    load_products,
    plan_official_products,
)
from sve_carddb.domains.products.models import Date
from sve_carddb.domains.registry.badges import load_badges, populate_badges
from sve_carddb.domains.registry.leader_frames import (
    load_leader_frames,
    populate_leader_frames,
)
from sve_carddb.domains.registry.marks import load_marks, populate_marks
from sve_carddb.domains.registry.preview import (
    FrozenEN,
    FrozenJP,
    FrozenRegions,
    plan_preview,
)
from sve_carddb.domains.registry.preview.review_inputs import (
    RegistryReviewInputs,
    ReviewInputPin,
)
from sve_carddb.domains.registry.rarity import populate as populate_rarities
from sve_carddb.domains.registry.records import EnglishPrintingData, PrintingData
from sve_carddb.domains.registry.reprints import load_reprints, populate_reprints
from sve_carddb.domains.registry.snapshot import load_registry
from sve_carddb.domains.registry.transitions.files import read_transition_files
from sve_carddb.domains.registry.transitions.renewal import load_trusted_registry
from sve_carddb.domains.registry.transitions.review_sources import ReviewSources
from sve_carddb.domains.registry.trigger_icons import load_trigger_icons
from sve_carddb.domains.routes import populate_routes
from sve_carddb.domains.rulings.historical import rebuild as rebuild_rulings
from sve_carddb.domains.rulings.reader import load as load_rulings
from sve_carddb.domains.rulings.storage import PROFILE as RULING_PROFILE
from sve_carddb.domains.rulings.storage import write as write_rulings
from sve_carddb.domains.text_observations import (
    FrozenTexts,
    RegionalTexts,
    TextObservations,
)
from sve_carddb.domains.text_observations.composition import populate_text_preview
from sve_carddb.domains.text_observations.equivalence import load_decisions
from sve_carddb.domains.text_observations.intern import text_values
from sve_carddb.domains.translations.corrected_sources import Corrections
from sve_carddb.domains.translations.errata import apply as apply_errata_translations
from sve_carddb.domains.translations.errata import load as load_errata_translations
from sve_carddb.domains.translations.flavor import apply as apply_flavor
from sve_carddb.domains.translations.flavor import load as load_flavor
from sve_carddb.domains.translations.four_layer_build import Settings as FrameSettings
from sve_carddb.domains.translations.four_layer_build import apply as apply_templates
from sve_carddb.domains.translations.glossary.records import (
    ChoiceRecord,
    ConceptRecord,
    TermRecord,
)
from sve_carddb.domains.translations.jp_sources import display_bindings
from sve_carddb.domains.translations.labels import apply as apply_labels
from sve_carddb.domains.translations.models import EffectTerm, SourceValue
from sve_carddb.domains.translations.names.resolve import prepare as prepare_names
from sve_carddb.domains.translations.qa import apply as apply_qa
from sve_carddb.domains.translations.qa import load as load_qa
from sve_carddb.domains.translations.recognition.rules import load as load_rules
from sve_carddb.domains.translations.sources import Sources as TranslationSources
from sve_carddb.export.project import Decisions, Projection, Settings, project
from sve_carddb.export.reader_media import leader_printing_faces
from sve_carddb.export.transport import Batch, Ownership
from sve_carddb.export.trigger_icons import vanguard_printing_faces
from sve_carddb.images.leader_faces import leader_portraits
from sve_carddb.ingest.archive.frozen_sources import FrozenBatches
from sve_carddb.workflows.offline_names import composer

if TYPE_CHECKING:
    from sve_carddb.build import Database
    from sve_carddb.core.provenance import InputRecord
    from sve_carddb.domains.card_extras import ErrataPage, ExtrasPlan
    from sve_carddb.domains.catalog.adoption_importer import AdoptionInputs
    from sve_carddb.domains.catalog.loader import Prepared
    from sve_carddb.domains.construction.adoption import Adopted
    from sve_carddb.domains.registry.preview.plan import PreviewPlan
    from sve_carddb.domains.registry.snapshot import RegistrySnapshot
    from sve_carddb.domains.translations.four_layer_authored import (
        Inputs as FrameInputs,
    )
    from sve_carddb.domains.translations.names.resolve import Names
    from sve_carddb.export.image_index import ImageIndex


# Templates and flavor translate Japanese source text into this display language.
LANG = "zh-Hant"


class RegionalInput(RecordData):
    region: Region
    card_batch: Hash
    image_batch: Hash
    parser_version: Text


class Inputs(RecordData):
    repo: Path
    archive: Path
    store_id: Text
    sources: tuple[RegionalInput, ...]
    revision: Revision
    as_of: Date
    data_version: Text
    published_at: Instant
    feedback_url: Text
    grammar_version: Text
    normalizer_version: Text
    name_policy: Literal["approved-frozen-v1"] | None = None
    registry_review_inputs: ReviewInputPin | None = None
    source_mode: Literal["parsed", "archive"] = "parsed"
    construction: ConstructionSettings | None = None

    @model_validator(mode="after")
    def regional_scope(self) -> Inputs:
        """Require both launch regions and their languages, without implicit defaults."""
        if tuple(pin.region for pin in self.sources) != ("en", "jp"):
            raise ValueError("Offline launch inputs require sorted EN and JP pins")
        validate("DataVersion", self.data_version)
        if not self.data_version.startswith("preview-"):
            raise ValueError("Offline composition requires a preview- data version")
        return self

    def protected_inputs(self) -> tuple[Path, ...]:
        """Output must never overwrite permanent review inputs either."""
        return (
            (self.repo, self.archive)
            + (
                (self.registry_review_inputs.root,)
                if self.registry_review_inputs
                else ()
            )
            + (
                ()
                if self.construction is None
                else self.construction.protected_inputs()
            )
        )

    def batch(self) -> Batch:
        """Keep the launch scope explicit rather than deriving it from loaded rows."""
        return Batch(self.data_version, self.published_at, self.as_of, ("en", "jp"))


def source_batches(inputs: Inputs) -> FrozenBatches:
    """Read admitted repository inputs; validation runs only during data admission."""
    if inputs.source_mode == "archive":
        return FrozenBatches()
    catalog = read_parsed(inputs.repo / "card-data")
    regions = {batch.id: batch.region for batch in catalog.batches}
    if any(regions.get(pin.card_batch) != pin.region for pin in inputs.sources):
        raise ValueError("Parsed inputs lack the requested regional card batch")
    return ParsedBatches(catalog)


def registry_provider(inputs: Inputs, batches: FrozenBatches) -> FrozenRegions:
    """Share the same verified coverage and raw evidence in text and image builds."""
    review = (
        RegistryReviewInputs(inputs.registry_review_inputs)
        if inputs.registry_review_inputs is not None
        else None
    )
    en, jp = inputs.sources
    return FrozenRegions(
        en=FrozenEN(
            inputs.archive,
            inputs.store_id,
            en.card_batch,
            parser_version=en.parser_version,
            sources=batches.batch(inputs.archive, inputs.store_id, en.card_batch),
        ),
        jp=FrozenJP(
            inputs.archive,
            inputs.store_id,
            jp.card_batch,
            parser_version=jp.parser_version,
            sources=batches.batch(inputs.archive, inputs.store_id, jp.card_batch),
        ),
        review_inputs=review,
    )


def registry_snapshot(inputs: Inputs) -> RegistrySnapshot:
    """Read the published registry and the effective values already checked on write."""
    root = authored_root(inputs.repo)
    if read_transition_files(root).shards:
        if inputs.registry_review_inputs is None:
            raise ValueError(
                "Renewal projection requires permanent registry review inputs"
            )
        sources = ReviewSources(
            inputs.repo,
            inputs.archive,
            inputs.store_id,
            inputs.registry_review_inputs.root,
        )
        return load_trusted_registry(root, sources)
    return load_registry(root)


def registry_plan(inputs: Inputs, batches: FrozenBatches) -> PreviewPlan:
    """Share verified review renewal between text and image publication paths."""
    provider = registry_provider(inputs, batches)
    return plan_preview(
        authored_root(inputs.repo),
        provider,
        regions=("en", "jp"),
        snapshot=registry_snapshot(inputs),
    )


@dataclass(frozen=True)
class Built:
    projection: Projection
    ownership: Ownership
    input_content: bytes
    report: dict[str, JsonValue]


def require_offline_coverage(
    projection: Projection, *, errata: bool, construction: Adopted | None = None
) -> None:
    """Card pages prove observations, not index completeness or rules coverage."""
    if projection.metadata["source_windows"] or (
        construction is None and projection.metadata["restriction_coverage"]
    ):
        raise ValueError("Uncovered sources must remain empty windows / unknown")
    if construction is not None:
        _require_construction_projection(projection, construction)
    disabled = (
        ("cr_version",)
        + (("rules_profile", "restriction") if construction is None else ())
        + (() if errata else ("errata",))
    )
    if any(projection.tables[table] for table in disabled):
        raise ValueError("Unrequested ancillary sources cannot become public facts")


def _require_construction_projection(projection: Projection, adopted: Adopted) -> None:
    """Reject public rows outside the exact verified adoption result."""
    profiles: list[JsonValue] = []
    restrictions: list[JsonValue] = []
    coverage: list[JsonValue] = []
    for record in adopted.records:
        if isinstance(record, ProfileRecord):
            assert record.data.value is not None
            name_id = text_values(record.data.value.name)["id"]
            assert isinstance(name_id, str)
            profiles.append(
                {
                    "id": record.data.subject.profile_id,
                    "region": record.data.value.region,
                    "format_code": "standard",
                    "name_unit_id": name_id,
                    "revisions": [],
                }
            )
        elif isinstance(record, RestrictionRecord):
            assert record.data.value is not None
            restrictions.append(
                record.data.value.model_dump(mode="json")
                | {"id": record.data.subject.restriction_id}
            )
        else:
            assert record.data.value is not None
            primary = next(item.use for item in record.evidence if item.primary)
            coverage.append(
                {
                    "profile_id": record.data.subject.profile_id,
                    "from_date": record.data.subject.from_date,
                    "until_date": record.data.value.until_date,
                    "state": record.data.value.state,
                    "source_url": primary.source.url,
                }
            )
    expected = {"rules_profile": profiles, "restriction": restrictions}
    for name, values in expected.items():
        if sorted(canonical(row) for row in projection.tables[name]) != sorted(
            canonical(row) for row in values
        ):
            raise ValueError(
                "Public construction projection differs from verified adoption"
            )
    if sorted(canonical(row) for row in coverage) != sorted(
        canonical(row) for row in array(projection.metadata["restriction_coverage"])
    ):
        raise ValueError("Public coverage differs from verified single-day adoption")


def _translation_sources(
    inputs: AdoptionInputs,
    build: BuildContext,
    stores: dict[str, Path],
    sources: TranslationSources | None = None,
) -> tuple[dict[str, str], TranslationSources]:
    """Collect exactly the current frozen terms and values, without historical decisions."""
    translation = inputs.translation_inputs()
    sources = sources or TranslationSources(stores, inputs.repository, build)
    originals: dict[str, str] = {}
    if translation is None:
        return originals, sources
    for record in translation.load().current_records():
        if isinstance(record, TermRecord):
            originals[record.data.id] = (
                sources.text(record.data.source_ref, record.data.source_span)[1]
                if record.data.source_ref is not None
                else str(record.data.authored_source_ja)
            )
        elif isinstance(record, ConceptRecord):
            sources.text(record.data.source_ref)
        elif isinstance(record, ChoiceRecord) and record.data.value is not None:
            if isinstance(record.data.value, SourceValue):
                sources.text(record.data.value.source_ref, record.data.value.span)
            for relation in record.data.concept_evidence:
                sources.text(
                    relation.jp_ref,
                    relation.jp_span if isinstance(relation, EffectTerm) else None,
                )
                sources.text(
                    relation.target_ref,
                    relation.target_span if isinstance(relation, EffectTerm) else None,
                )
    return originals, sources


def _current_names(
    inputs: AdoptionInputs,
    build: BuildContext,
    stores: dict[str, Path],
    db: Database,
    sources: TranslationSources,
) -> Names | None:
    translation = inputs.translation_inputs()
    if translation is None:
        return None
    originals, sources = _translation_sources(inputs, build, stores, sources)
    return prepare_names(translation.load(), originals, translation, sources, db)


def _templates(inputs: AdoptionInputs) -> FrameInputs | None:
    """The shared closure performs A; exact owner compilation performs B inside this build."""
    translation = inputs.translation_inputs()
    if translation is None:
        return None
    current = translation.load().four_layer
    return (
        current
        if any(
            r.kind
            in {
                "sentence_template",
                "english_exception_use",
                "english_exception_target",
            }
            for r in current.records
        )
        else None
    )


def _collab_names(repo: Path) -> dict[tuple[str, str], frozenset[str]]:
    """Declared collab name hashes are needed before the catalog sources are verified."""
    return collab_hashes(
        (load_adoptions(authored_root(repo), entry="catalog/adoptions"),)
    )


def _paired_printings(registry: RegistrySnapshot) -> dict[str, str]:
    """Reviewed EN printings keyed to the JP printing their own name is printed from."""
    printings = [
        record.data
        for record in registry.records.values()
        if isinstance(record.data, PrintingData)
    ]
    jp = {data.card_no: data.id for data in printings if data.region == "jp"}
    return {
        data.id: jp[target]
        for data in printings
        if isinstance(data, EnglishPrintingData)
        and data.cross_region_review.checked
        and (target := data.cross_region_review.target_jp_card_no) in jp
    }


def _prepare_catalog(
    inputs: AdoptionInputs,
    build: BuildContext,
    stores: dict[str, Path],
    registry: RegistrySnapshot | None = None,
    *,
    batches: FrozenBatches | None = None,
) -> Prepared:
    """Native offline builds consume current values, never receipt envelopes."""
    from sve_carddb.domains.catalog.loader import prepare  # ruff: ignore[import-outside-top-level] -- initialize the shared text interner before catalog modules

    snapshots = inputs.load()
    if any(snapshot.entry != "catalog/adoptions" for snapshot in snapshots):
        raise ValueError("Offline catalog requires catalog/adoptions inputs")
    configuration = object_value(parse(build.configuration.encode()))
    if any(
        configuration.get(key) != value for key, value in inputs.configuration().items()
    ):
        raise ValueError("Build configuration does not pin adoption inputs")
    return prepare(
        snapshots, inputs.repository, build, stores, registry, batches=batches
    )


def _populate_adoptions(
    db: Database,
    inputs: AdoptionInputs,
    *,
    build: BuildContext,
    stores: dict[str, Path],
    prepared: Prepared,
    sources: TranslationSources,
) -> InputRecord:
    """Write the current catalog and glossary under the current schema only."""
    from sve_carddb.domains.catalog.loader import populate  # ruff: ignore[import-outside-top-level] -- initialize the shared text interner before catalog modules
    from sve_carddb.domains.translations.glossary.importer import populate_glossary  # ruff: ignore[import-outside-top-level] -- glossary import shares the catalog/text boundary

    insert_raw_sources(db, (use.source for use in prepared.sources.uses))
    populate(db, prepared.snapshots, prepared, inputs.authored_revision)
    translation = inputs.translation_inputs()
    translation_uses = (
        ()
        if translation is None
        else populate_glossary(
            db, translation, build=build, stores=stores, sources=sources
        ).uses
    )
    uses = (*prepared.sources.uses, *translation_uses)
    return input_record(build, uses)


def _source_gaps(db: Database, extras: ExtrasPlan) -> list[JsonValue]:
    printing_index = {
        (row.values["region"], row.values["card_no"]): str(row.values["id"])
        for row in db.rows("printing")
    }
    face_index: dict[str, list[str]] = {}
    for row in db.rows("printing_face"):
        face_index.setdefault(str(row.values["printing_id"]), []).append(
            str(row.values["face_id"])
        )
    source_gaps: list[JsonValue] = []
    for gap in extras.gaps:
        printing_id = printing_index.get((gap.region, gap.card_no))
        gap_value = gap.report()
        gap_value["printing_id"] = printing_id
        gap_value["face_ids"] = list[JsonValue](
            sorted(face_index.get(printing_id or "", []))
        )
        source_gaps.append(gap_value)
    return source_gaps


def build(  # ruff: ignore[too-many-locals, complex-structure, too-many-statements, too-many-branches] -- one transaction combines the checked domain plans and saves its completed database
    inputs: Inputs,
    *,
    errata: tuple[ErrataPage, ...] | None = None,
    bundle_dir: Path | None = None,
    image_index: ImageIndex | None = None,
) -> Built:
    """Build both regions from sealed sources, retaining every diagnostic source use."""
    from sve_carddb.domains.catalog.adoption_importer import AdoptionInputs  # ruff: ignore[import-outside-top-level] -- load after text modules initialize the shared interner

    if errata is None:
        errata = read_errata(inputs.repo / "card-data", store_id=inputs.store_id)
    construction = (
        None
        if inputs.construction is None
        else prepare_construction(
            authored_root(inputs.repo),
            inputs.repo,
            inputs.revision,
            inputs.construction,
        )
    )
    if (
        construction is None
        and (authored_root(inputs.repo) / "construction-adoptions").exists()
    ):
        raise ValueError(
            "Enabled construction adoptions require explicit source and review stores"
        )
    construction_result = None
    if bundle_dir is not None:
        for protected in inputs.protected_inputs():
            output, source = bundle_dir.resolve(), protected.resolve()
            if output.is_relative_to(source) or source.is_relative_to(output):
                raise ValueError(
                    "Offline bundle must be disjoint from immutable inputs"
                )
    names = composer(inputs)
    mark("load names (composer)")
    batches = source_batches(inputs)
    if image_index is not None:
        image_index.validate_tables()
        if image_index.store_id != inputs.store_id or tuple(
            (pin.region, pin.batch_id) for pin in image_index.pins
        ) != tuple((pin.region, pin.image_batch) for pin in inputs.sources):
            raise ValueError(
                "Image index differs from the recipe's regional image pins"
            )
    mark("load image index metadata")
    _, jp = inputs.sources
    identity = registry_plan(inputs, batches)
    mark("plan preview identity")
    manual = load_manual_printings(
        authored_root(inputs.repo),
        registry=identity.snapshot,
    )
    mark("load manual printings")
    observations = TextObservations(
        identity,
        RegionalTexts(
            {
                pin.region: FrozenTexts(
                    inputs.archive,
                    inputs.store_id,
                    pin.card_batch,
                    region=pin.region,
                    parser_version=pin.parser_version,
                    sources=batches.batch(
                        inputs.archive, inputs.store_id, pin.card_batch
                    ),
                )
                for pin in inputs.sources
            }
        ),
        images=image_index,
        wording_decisions=load_decisions(authored_root(inputs.repo)),
        collab_names=_collab_names(inputs.repo),
    )
    texts = observations.plan
    mark("text observations (parse sources)")
    publication = texts.publication_identity()
    printings = (
        frozenset(
            record.data.id
            for record in publication.included("printing")
            if isinstance(record.data, PrintingData)
        )
        | manual.printing_ids()
    )
    catalog = load_products(authored_root(inputs.repo), registry=identity.snapshot)
    stores = {inputs.store_id: inputs.archive}
    identities = load_product_identities(
        authored_root(inputs.repo),
        authored_revision=inputs.revision,
        catalog=catalog,
        stores=stores,
        batches=batches,
    )
    official = plan_official_products(
        identities,
        tuple(
            page
            for pin in inputs.sources
            for page in FrozenProducts(
                inputs.archive,
                inputs.store_id,
                pin.card_batch,
                region=pin.region,
                sources=batches.batch(inputs.archive, inputs.store_id, pin.card_batch),
            ).pages()
        ),
        identity,
    )
    pages = tuple(
        page
        for pin in inputs.sources
        for page in FrozenCardExtras(
            inputs.archive,
            inputs.store_id,
            pin.card_batch,
            region=pin.region,
            sources=batches.batch(inputs.archive, inputs.store_id, pin.card_batch),
        ).pages()
    )
    mark("products + pages")
    adoptions = AdoptionInputs(
        authored_root(inputs.repo),
        inputs.repo,
        inputs.revision,
        ("catalog/adoptions",),
        include_translations=True,
    )
    errata_translations = load_errata_translations(authored_root(inputs.repo))
    overrides = load_overrides(authored_root(inputs.repo))
    configuration: dict[str, JsonValue] = adoptions.configuration() | {
        "reviewed_errata": dict(errata_configuration(inputs.repo / "card-data")),
        "errata_translations": errata_translations.configuration(),
        "product_identity": identities.configuration(),
        "offline_recipe": inputs.model_dump(
            mode="json",
            exclude={"repo", "archive", "registry_review_inputs"},
        ),
        "registry_review_inputs": identity.review_input_pin,
        "identity_transitions": identity.renewal_configuration(),
        "manual_printings": manual.configuration(),
        "selected_regions": ["en", "jp"],
        "published_history": "explicit-empty-no-releases",
    }
    if construction is not None:
        configuration |= construction.configuration()
    if overrides is not None:
        configuration["catalog_overrides"] = [
            [shard.path, shard.content_hash] for shard in overrides.shards
        ]
    rulings = load_rulings(inputs.repo)
    configuration["ruling_references"] = {
        "profile": RULING_PROFILE,
        "documents": [item.source.model_dump(mode="json") for item in rulings],
    }
    if names is not None:
        configuration |= names.configuration(inputs)
    if image_index is not None:
        configuration["image_index"] = digest(image_index.content())
    schemas = None
    author_inputs = None
    root = authored_root(inputs.repo)
    if any(
        (root / "rules" / area).exists() or (root / "rules" / area).is_symlink()
        for area in ("effects-index", "author-effects", "effect-bodies")
    ):
        schemas = AuthorSchemas(inputs.repo / "dsl")
        author_inputs = load_author_set(root, schemas)
        configuration["author_programs"] = {
            "files": {
                item.path: item.input_hash
                for item in (
                    *author_inputs.index_files,
                    *author_inputs.author_files,
                    *author_inputs.body_files,
                )
            },
        }
    mechanics = load_mechanics(authored_root(inputs.repo))
    configuration["mechanics"] = mechanics.configuration()
    context = BuildContext.from_inputs(inputs.revision, configuration)
    mark("adoptions + rulings + config")
    schema = compile_build(
        (
            *MINIMUM_CAPABILITIES,
            "en",
            "translation_evidence",
            "digital_art",
            "translation_names",
            "translation_templates",
            "rulings",
            "keyword",
            "dsl",
        )
    )
    mark("compile schema")
    prepared = _prepare_catalog(
        adoptions, context, stores, identity.snapshot, batches=batches
    )
    mark("prepare catalog")
    adopted_names, name_report = evaluate(prepared.names, texts)
    derived = prepared.projection
    if not {"en", "ja"} <= {language.code for language in derived.catalog.languages}:
        raise ValueError("Offline launch requires adopted EN and JA languages")
    vocabulary = derived.vocabulary
    configuration |= observations.configuration(vocabulary, ())
    context = BuildContext.from_inputs(inputs.revision, configuration)
    badges = load_badges(authored_root(inputs.repo))
    leader_frames = load_leader_frames(authored_root(inputs.repo))
    reprints = load_reprints(authored_root(inputs.repo))
    marks = load_marks(authored_root(inputs.repo))
    flavor = load_flavor(authored_root(inputs.repo))
    qa_translations = load_qa(authored_root(inputs.repo))
    configuration["qa_translations"] = digest(
        canonical([entry.model_dump(mode="json") for entry in qa_translations.values()])
    )
    templates = _templates(adoptions)
    translation_sources = TranslationSources(
        stores,
        inputs.repo,
        context,
        identity.snapshot,
        batches=batches,
        corrections=Corrections(texts),
    )
    name_result = None
    mark("flavor + template inputs")
    with create_database(schema) as db:
        with db.transaction():
            parents = populate_text_preview(
                db,
                catalog,
                observations,
                authored_revision=inputs.revision,
                build=context,
                vocabulary=vocabulary,
                published=(),
                languages=derived.catalog.languages,
                stores=stores,
                official=official,
                batches=batches,
                names=adopted_names,
            )
            mark("db: populate text preview")
            populate_manual_printings(
                db, manual, authored_revision=inputs.revision, build=context
            )
            # Provisional routes for the new unlisted printings extend the registry's.
            populate_routes(db)
            override_report = populate_overrides(db, overrides, inputs.revision)
            mark("db: manual printings")
            link_result = (
                None
                if names is None
                else names.populate_links(
                    db, context=context, stores=stores, sources=translation_sources
                )
            )
            mark("db: name links")
            art_result = (
                None
                if names is None
                else names.populate_art(
                    db,
                    revision=inputs.revision,
                    links=link_result,
                    sources=translation_sources,
                )
            )
            mark("db: digital art")
            art_uses = () if art_result is None else tuple(translation_sources.uses)
            adopted = _populate_adoptions(
                db,
                adoptions,
                build=context,
                stores=stores,
                prepared=prepared,
                sources=translation_sources,
            )
            mark("db: adoptions")
            rarity_diagnostics = populate_rarities(db)
            extras = plan_card_extras(db, pages, errata=errata)
            # The parent record is private staging; only the complete context is emitted.
            context = BuildContext.from_inputs(
                inputs.revision,
                configuration
                | {
                    "card_extras": extras.configuration(),
                },
            )
            name_sources = translation_sources.stage(context)
            added = populate_planned_card_extras(db, extras, build=context)
            errata_translation_report = apply_errata_translations(
                db, errata_translations, revision=inputs.revision
            )
            missing_badges = populate_badges(db, badges)
            populate_leader_frames(db, leader_frames)
            populate_reprints(db, reprints)
            populate_marks(db, marks)
            if names is not None and names.inputs is not None:
                replay = _current_names(adoptions, context, stores, db, name_sources)
                assert replay is not None
                if link_result is not None:
                    link_result = replace(
                        link_result,
                        record=input_record(context, link_result.record.uses),
                    )
                name_result = names.populate(
                    db,
                    texts,
                    replay=replay,
                    links=link_result,
                    sources=name_sources,
                )
            mark("db: rarities + card extras + names")
            flavor_report = apply_flavor(db, flavor)
            qa_report = apply_qa(db, qa_translations)
            translation = adoptions.translation_inputs()
            if translation is not None:
                apply_labels(db, translation.load().four_layer, sources=name_sources)
            template_report = (
                None
                if templates is None or translation is None
                else apply_templates(
                    db,
                    templates,
                    translation.load(),
                    FrameSettings(
                        name_sources,
                        vocabulary,
                        load_rules(inputs.repo),
                        jp.card_batch,
                        inputs.revision,
                        LANG,
                        {} if name_result is None else name_result.reference_names,
                    ),
                )
            )
            mark("db: flavor + templates (translations)")
            if translation is None and mechanics.registry.records:
                raise ValueError(
                    "Keyword registration requires adopted glossary inputs"
                )
            if translation is not None:
                # Label selection reads sources after the template step stored its own.
                insert_raw_sources(db, (use.source for use in name_sources.uses))
                if mechanics.registry.records:
                    register_mechanics(db, mechanics, inputs.revision)
            mark("db: keyword registration")
            link_uses = () if link_result is None else link_result.record.uses
            ruling_report = write_rulings(
                db,
                rulings,
                inputs.revision,
                rebuild=None
                if template_report is None
                else rebuild_rulings(rulings, template_report.compiled),
            )
            name_uses = () if name_result is None else name_result.record.uses
            if construction is not None:
                construction_result = construction.populate(db, context)
            mark("db: rulings")
            record = input_record(
                context,
                (
                    *parents.uses,
                    *added.uses,
                    *adopted.uses,
                    *link_uses,
                    *art_uses,
                    *name_uses,
                    *name_sources.uses,
                    *(
                        ()
                        if construction_result is None
                        else construction_result.record.uses
                    ),
                ),
                date_uses=(
                    ()
                    if construction_result is None
                    else construction_result.record.date_uses
                ),
            )
        restrictions = require_card_extras_ready(
            db,
            tuple(
                sorted(
                    {
                        (row.data.region, row.data.card_id)
                        for row in publication.included("printing")
                        if isinstance(row.data, PrintingData)
                    }
                )
            ),
        )
        mark("restrictions")
        views = observations.views(db)
        decisions = replace(
            Decisions(),
            card_name_targets={}
            if name_result is None
            else name_result.card_name_targets,
            related_regions=applicable_reskin_regions(db, texts, vocabulary=vocabulary),
            supplemental_restrictions=restrictions,
            printing_formats=texts.printing_formats(),
            display_bindings=(
                *(() if name_result is None else name_result.bindings),
                *display_bindings(
                    db,
                    names=() if name_result is None else name_result.bindings,
                    paired=_paired_printings(identity.snapshot),
                ),
            ),
            digital_links=frozenset(
                link_id(record)
                for records in (
                    () if link_result is None else link_result.by_owner.values()
                )
                for record in records
            ),
            digital_assets=False,
            digital_art_assets=True,
        ).with_text_views(views.wording, views.observed)
        mark("views + decisions")
        program_printings = None
        if author_inputs is not None and author_inputs.index.records:
            assert schemas is not None
            with db.transaction():
                program_printings = populate_programs(
                    db,
                    CurrentAuthorSources(db, english_only_cards(identity.snapshot)),
                    author_inputs,
                    schemas,
                )
            mark("db: admitted author programs")
        mechanic_report = None
        if translation is not None and mechanics.registry.records:
            # Program-derived relations need the admitted programs stored first.
            with db.transaction():
                mechanic_report = apply_mechanics(db, mechanics, inputs.revision)
            mark("db: keyword and mechanism projection")
        projection = project(
            db,
            regions=("en", "jp"),
            settings=Settings(
                inputs.feedback_url, inputs.grammar_version, inputs.normalizer_version
            ),
            decisions=decisions,
            publication_printings=printings,
        )
        scope = vanguard_printing_faces(projection.tables)
        trigger_icons: dict[str, dict[str, JsonValue]] = {}
        for key, (region, observation) in load_trigger_icons(
            authored_root(inputs.repo), archive=inputs.archive, store_id=inputs.store_id
        ).items():
            if scope.get(key) != (region, observation.card_no):
                raise ValueError(
                    f"Trigger icon is outside its Vanguard printing face: {key}"
                )
            trigger_icons.setdefault(observation.printing_id, {})[
                observation.face_id
            ] = observation.icon
        projection = replace(
            projection,
            program_printings={}
            if program_printings is None and trigger_icons
            else program_printings,
            trigger_icons=dict(trigger_icons),
        )
        if author_inputs is not None and len(projection.programs) != len(
            author_inputs.index.records
        ):
            raise ValueError("Admitted author program is missing from public snapshot")
        if projection.programs and projection.program_printings is None:
            raise ValueError("Admitted author programs require printing references")
        require_offline_coverage(
            projection, errata=bool(errata), construction=construction_result
        )
        face_report: dict[str, JsonValue] = {}
        leaders = leader_printing_faces(projection.tables)
        if leaders and image_index is None:
            raise ValueError(
                "Leader portraits require --image-index to verify source versions"
            )
        if image_index is not None:
            projection = image_index.attach(projection, texts, manual)
            portraits, face_report = leader_portraits(
                authored_root(inputs.repo), projection.tables, leaders
            )
            if portraits:
                projection = replace(
                    projection,
                    metadata=projection.metadata | {"leader_portraits": portraits},
                    program_printings=projection.program_printings or {},
                )
        mark("project public tables")
        ownership = Ownership.from_database(db, projection)
        source_gaps = _source_gaps(db, extras)
        mark("ownership + source gaps")
        content = record.content()
        report: dict[str, JsonValue] = {
            "input_sha256": digest(content),
            "adopted_vocabulary": {
                "terms": len(vocabulary.terms),
                "bindings": len(vocabulary.bindings),
                "languages": [item.code for item in derived.catalog.languages],
            },
            "regions": ["en", "jp"],
            "counts": {table: len(rows) for table, rows in projection.tables.items()},
            "card_extras": extras.report(),
            "errata_translations": errata_translation_report,
            "source_gaps": source_gaps,
            "regional_counts": {
                region: {
                    "pages": sum(page.region == region for page in pages),
                    "qa_blocks": sum(
                        len(page.qa) for page in pages if page.region == region
                    ),
                    "related_links": sum(
                        len(page.related) for page in pages if page.region == region
                    ),
                }
                for region in ("en", "jp")
            },
            "supplemental_restrictions": [
                {
                    "region": item.region,
                    "card_id": item.card_id,
                    "face_ids": list(item.face_ids),
                    "reason": item.reason,
                    "issue_id": item.issue_id,
                    "announcement_available": item.announcement_available,
                }
                for item in restrictions
            ],
            "pending_face_regions": sum(
                len(array(face["wording"])) for face in projection.tables["face"]
            ),
            "excluded_printings": [
                {
                    "region": data.region,
                    "card_no": data.card_no,
                    "reasons": list(item.reasons),
                }
                for item in publication.projections
                if isinstance(
                    data := publication.snapshot.records[item.record_key].data,
                    PrintingData,
                )
                and item.disposition != "included"
            ],
            "product_diagnostics": list(official.diagnostics),
            "rarity_diagnostics": list[JsonValue](rarity_diagnostics),
            "product_family_diagnostics": [
                {
                    "product_id": row["id"],
                    "region": row["region"],
                    "product_code": row["product_code"],
                    "reason": "no_matching_code_or_printing_family",
                }
                for row in projection.tables["product"]
                if not row["family_ids"]
            ],
            "source_coverage": dict.fromkeys(
                ("qa", "errata", "cr", "restriction", "images"), "unknown"
            ),
            "incomplete_formal_gates": [
                "errata parsing and per-card corrected-text verification (#47)",
                "complete source coverage",
                "formal release gates (#34)",
                *([] if image_index is not None else ["image publication (#35)"]),
                "Web handoff and acceptance",
            ],
        }
        report["missing_pr_badges"] = list(missing_badges)
        report["manual_printings"] = {
            "printings": len(manual.records),
            "with_image": sum(item.image is not None for item in manual.printings()),
        }
        if link_result is not None:
            report["digital_links"] = {
                "fresh": len(link_result.fresh),
                "stale": [
                    {"id": identifier, "reason": reason}
                    for identifier, reason in link_result.stale
                ],
            }
        if art_result is not None:
            report["digital_art"] = dict[str, JsonValue](art_result)
        report["registry_reviews"] = {
            "registry_review_inputs": identity.review_input_pin,
            "uncovered_jp_card_numbers": list[JsonValue](
                identity.uncovered_jp_card_numbers
            ),
            "records": [
                {
                    "record_key": item.record_key,
                    "disposition": item.disposition,
                    "reasons": list[JsonValue](item.reasons),
                }
                for item in identity.projections
                if identity.snapshot.records[item.record_key].kind
                == "region_mapping_review"
            ],
        }
        report["flavor_translations"] = dict[str, JsonValue](flavor_report.payload())
        report["qa_translations"] = dict[str, JsonValue](qa_report.payload())
        report["effect_translations"] = (
            None if template_report is None else template_report.payload()
        )
        report["ruling_references"] = ruling_report.payload()
        report["rules_name_adoptions"] = name_report.payload()
        report["default_printing_overrides"] = override_report.payload()
        report["card_name_target_gaps"] = [
            {
                "term_id": row["id"],
                "reason": "name_fragment"
                if name_result is not None
                and row["id"] in name_result.card_name_fragments
                else "no_public_card",
            }
            for row in projection.tables["annotation_concept"]
            if row["category"] == "card_name" and not row["card_ids"]
        ]
        report["mechanics"] = mechanic_report
        if name_result is not None:
            report["name_application"] = name_result.report
        if image_index is not None:
            report["image_index"] = digest(image_index.content())
            report["leader_faces"] = face_report
        if bundle_dir is not None:
            mark("build report")
            save_build(db, bundle_dir, content, report)
        mark("save bundle")
        return Built(projection, ownership, content, report)
