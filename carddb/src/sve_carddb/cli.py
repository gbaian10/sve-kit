"""Command line entry point: `sve-carddb`."""

import asyncio
import shutil
import tempfile
import uuid
from contextlib import contextmanager
from dataclasses import dataclass
from enum import StrEnum
from itertools import starmap
from pathlib import Path
from typing import TYPE_CHECKING, Annotated

import httpx
import typer
from pydantic import ValidationError as SettingsError
from rich.console import Console

from sve_carddb.core.paths import UnsafePathError
from sve_carddb.core.regions import SourceRegion
from sve_carddb.domains.digital.links.commands import app as digital_links_app
from sve_carddb.domains.digital.name_policies.commands import (
    app as digital_name_policies_app,
)
from sve_carddb.domains.parsed_cards.commands import app as parsed_cards_app
from sve_carddb.domains.registry.renew_commands import app as registry_app
from sve_carddb.domains.rulings.commands import app as rulings_app
from sve_carddb.domains.translations.qa_commands import app as qa_translations_app
from sve_carddb.ingest.archive.manifest import (
    AlreadyRunningError,
    ExclusiveLock,
    Manifest,
    ManifestError,
)
from sve_carddb.ingest.archive.source_archive import (
    ArchiveError,
    ArchiveReader,
    ArchiveStore,
    IncompleteBatchError,
    Scope,
    backup_batch,
    capacity_report,
    has_restore_check,
    record_restore_check,
    restore_backup,
    seal_batch,
    verify_batch,
)
from sve_carddb.ingest.archive.source_import.commands import app as source_import_app
from sve_carddb.ingest.config import Settings
from sve_carddb.ingest.crawl.crawl import (
    EN_CATALOG,
    JP_CATALOG,
    Catalog,
    Crawler,
    LimitReachedError,
    ListInconsistentError,
    Mode,
    Site,
    image_urls,
)
from sve_carddb.ingest.crawl.crawl_sv1 import (
    SV1_SITE,
    ImageResult,
    Sv1Crawler,
    image_jobs,
    stored_cards,
    stored_image,
)
from sve_carddb.ingest.crawl.crawl_svwb import SVWB_SITE
from sve_carddb.ingest.crawl.crawl_svwb import cards as svwb_cards
from sve_carddb.ingest.crawl.crawl_svwb import stored_image_urls as svwb_image_urls
from sve_carddb.ingest.crawl.errata_fetch import (
    ErrataResult,
    fetch_new,
    load_urls,
    pending_urls,
    require_quiet,
)
from sve_carddb.ingest.http.client import (
    BudgetExhaustedError,
    Client,
    ClientPolicy,
    FetchError,
    StopCrawlError,
)
from sve_carddb.ingest.http.refresh import RefreshWriter
from sve_carddb.ingest.http.throttle import CircuitBreaker, CircuitOpenError, Throttle
from sve_carddb.ingest.http.writer import (
    DiskFullError,
    LocalState,
    PathConflictError,
    RefreshProtectionError,
    Writer,
    remove_temp_files,
)
from sve_carddb.ingest.queries import card_numbers, current_sets
from sve_carddb.parse.pages import official_sv1 as sv1
from sve_carddb.parse.pages import official_svwb as svwb
from sve_carddb.parse.pages.official_jp import parse_list_first
from sve_carddb.workflows.authoring_commands import app as author_app
from sve_carddb.workflows.digital_art.commands import app as digital_art_matches_app
from sve_carddb.workflows.export import app as snapshot_app
from sve_carddb.workflows.extract import extract_cards
from sve_carddb.workflows.image_index import app as images_app
from sve_carddb.workflows.manual_printings_commands import app as manual_printings_app

if TYPE_CHECKING:
    from collections.abc import Awaitable, Callable, Generator

app = typer.Typer(no_args_is_help=True, help="Crawl and build the SVE card database.")
app.add_typer(digital_links_app, name="digital-links")
app.add_typer(digital_art_matches_app, name="digital-art-matches")
app.add_typer(digital_name_policies_app, name="digital-name-policies")
app.add_typer(parsed_cards_app, name="parsed-cards")
app.add_typer(registry_app, name="registry")
app.add_typer(author_app, name="author")
app.add_typer(rulings_app, name="rulings")
app.add_typer(qa_translations_app, name="qa-translations")
crawl_app = typer.Typer(
    no_args_is_help=True, help="Fetch official pages into SVE_DATA_DIR."
)
manifest_app = typer.Typer(
    no_args_is_help=True, help="Inspect and back up the manifest."
)
app.add_typer(crawl_app, name="crawl")
app.add_typer(manifest_app, name="manifest")
extract_app = typer.Typer(
    no_args_is_help=True, help="Turn stored pages into structured files."
)
app.add_typer(extract_app, name="extract")
archive_app = typer.Typer(
    no_args_is_help=True, help="Seal and verify immutable raw sources."
)
app.add_typer(archive_app, name="archive")
app.add_typer(snapshot_app, name="snapshot")
app.add_typer(images_app, name="images")
app.add_typer(manual_printings_app, name="manual-printings")
app.add_typer(source_import_app, name="source-import")

console = Console(soft_wrap=True)

# Card images run to about 1.5 MB; keep room for this much per image to fetch.
_IMAGE_RESERVE_BYTES = 3 * 1024 * 1024

# Runs that stop on purpose (--limit, --max-requests) exit 0; these exit 1.
_FATAL = (
    AlreadyRunningError,
    ManifestError,
    StopCrawlError,
    CircuitOpenError,
    DiskFullError,
    PathConflictError,
    RefreshProtectionError,
    ArchiveError,
    UnsafePathError,
    OSError,
)


class Stage(StrEnum):
    P0 = "p0"
    P1 = "p1"
    P2 = "p2"
    P5 = "p5"
    EN_P0 = "en-p0"
    EN_P1 = "en-p1"
    EN_P2 = "en-p2"
    EN_P5 = "en-p5"
    SV1_CARDS = "sv1-cards"
    SV1_IMAGES = "sv1-images"
    SVWB_CARDS = "svwb-cards"
    SVWB_IMAGES = "svwb-images"


_SV1_STAGES = frozenset({Stage.SV1_CARDS, Stage.SV1_IMAGES})
_SVWB_STAGES = frozenset({Stage.SVWB_CARDS, Stage.SVWB_IMAGES})
# The English site runs the same stages as the Japanese one, on its own catalog.
_EN_STAGES = {
    Stage.EN_P0: Stage.P0,
    Stage.EN_P1: Stage.P1,
    Stage.EN_P2: Stage.P2,
    Stage.EN_P5: Stage.P5,
}


@dataclass(frozen=True, slots=True)
class Job:
    """One `crawl` invocation, as given on the command line."""

    stage: Stage
    mode: Mode = Mode.RESUME
    sets: list[str] | None = None
    limit: int | None = None
    max_requests: int | None = None
    dry_run: bool = False


def make_http(settings: Settings) -> httpx.AsyncClient:
    """Build the HTTP client used for crawling."""
    return httpx.AsyncClient(
        headers={"User-Agent": settings.user_agent}, timeout=settings.timeout
    )


# Tests replace this to serve a fake site.
http_factory: Callable[[Settings], httpx.AsyncClient] = make_http

ModeOption = Annotated[
    Mode,
    typer.Option(
        help="resume: skip trusted copies; refresh: preserve source history using "
        "the configured archive and backup; repair: fetch only damaged copies."
    ),
]
SetOption = Annotated[
    list[str] | None,
    typer.Option("--set", help="Only this product code (repeatable)."),
]
LimitOption = Annotated[
    int | None, typer.Option(help="Stop after fetching this many URLs.")
]
BudgetOption = Annotated[
    int | None,
    typer.Option(help="Hard cap on HTTP requests, retries and redirects included."),
]
DryRunOption = Annotated[
    bool,
    typer.Option(
        help="List URLs without fetching. Requires the manifest lock; "
        "unavailable while a crawler runs."
    ),
]


@crawl_app.command("errata-new")
def crawl_errata_new(
    urls: Annotated[
        Path, typer.Option(help="Reviewed JSON array of exact JP/EN errata URLs.")
    ],
    dry_run: DryRunOption = False,
) -> None:
    """Add JP/EN errata bodies; no overwrites, redirects, recovery, or archive changes."""
    try:
        selection = load_urls(urls)
        settings = _settings()
        archive_settings = (
            settings.archive_root,
            settings.archive_store_id,
            settings.archive_backup_root,
            settings.archive_restore_root,
        )
        if any(archive_settings) and not all(archive_settings) and not dry_run:
            raise StopCrawlError("incomplete archive configuration")
        with ExclusiveLock(settings.lock_path):
            source = (
                Manifest.open_live(settings.manifest_path)
                if dry_run and settings.manifest_path.exists()
                else Manifest.open_empty()
                if dry_run
                else Manifest.open(settings.manifest_path)
            )
            with source as manifest:
                require_quiet(settings, manifest)
                writer = Writer(settings.data_dir, manifest, create_only=True)
                pending = pending_urls(writer, selection)
                if dry_run:
                    for url in selection:
                        console.print(
                            f"{'new' if url in pending else 'existing-trusted'}: {url}"
                        )
                    return
                failures = asyncio.run(_errata_fetch(settings, selection, writer))
    except (*_FATAL, ValueError) as exc:
        console.print(f"[red]stopped:[/red] {exc}")
        raise typer.Exit(1) from exc
    if failures:
        raise typer.Exit(1)


async def _errata_fetch(
    settings: Settings, selection: tuple[str, ...], writer: Writer
) -> int:
    async with http_factory(settings) as http:
        client = Client(
            http,
            Throttle(settings.interval, settings.jitter),
            writer.manifest,
            run_id=uuid.uuid4().hex,
            policy=ClientPolicy(
                attempts=3, max_requests=3 * len(selection), stop_on_redirect=True
            ),
        )
        try:
            return await fetch_new(
                selection,
                client,
                writer,
                CircuitBreaker(settings.breaker_threshold),
                _report_errata,
            )
        finally:
            console.print(f"HTTP requests sent: {client.requests_sent}")


def _report_errata(result: ErrataResult) -> None:
    metadata = (
        f" sha256:{result.raw_sha256} {result.raw_bytes} bytes"
        if result.raw_sha256 is not None
        else ""
    )
    console.print(f"{result.outcome}: {result.url}{metadata}")


@crawl_app.command("p0")
def crawl_p0(
    limit: LimitOption = None,
    max_requests: BudgetOption = None,
    dry_run: DryRunOption = False,
) -> None:
    """Discover products and fetch page 1 of every product list."""
    _run(Job(Stage.P0, limit=limit, max_requests=max_requests, dry_run=dry_run))


@crawl_app.command("p1")
def crawl_p1(
    mode: ModeOption = Mode.RESUME,
    sets: SetOption = None,
    limit: LimitOption = None,
    max_requests: BudgetOption = None,
    dry_run: DryRunOption = False,
) -> None:
    """Read every page of the product lists, one validated generation per product."""
    _run(Job(Stage.P1, mode, sets, limit, max_requests, dry_run))


@crawl_app.command("p2")
def crawl_p2(
    mode: ModeOption = Mode.RESUME,
    sets: SetOption = None,
    limit: LimitOption = None,
    max_requests: BudgetOption = None,
    dry_run: DryRunOption = False,
) -> None:
    """Fetch the card pages listed by the validated product lists."""
    _run(Job(Stage.P2, mode, sets, limit, max_requests, dry_run))


@crawl_app.command("p5")
def crawl_p5(
    mode: ModeOption = Mode.RESUME,
    sets: SetOption = None,
    limit: LimitOption = None,
    max_requests: BudgetOption = None,
    dry_run: DryRunOption = False,
) -> None:
    """Fetch the card images linked from the stored card pages."""
    _run(Job(Stage.P5, mode, sets, limit, max_requests, dry_run))


@crawl_app.command("en-p0")
def crawl_en_p0(
    limit: LimitOption = None,
    max_requests: BudgetOption = None,
    dry_run: DryRunOption = False,
) -> None:
    """P0 on the English site: products and page 1 of every product list."""
    _run(Job(Stage.EN_P0, limit=limit, max_requests=max_requests, dry_run=dry_run))


@crawl_app.command("en-p1")
def crawl_en_p1(
    mode: ModeOption = Mode.RESUME,
    sets: SetOption = None,
    limit: LimitOption = None,
    max_requests: BudgetOption = None,
    dry_run: DryRunOption = False,
) -> None:
    """P1 on the English site: every page of the product lists."""
    _run(Job(Stage.EN_P1, mode, sets, limit, max_requests, dry_run))


@crawl_app.command("en-p2")
def crawl_en_p2(
    mode: ModeOption = Mode.RESUME,
    sets: SetOption = None,
    limit: LimitOption = None,
    max_requests: BudgetOption = None,
    dry_run: DryRunOption = False,
) -> None:
    """P2 on the English site: the card pages; their images are fetched by en-p5."""
    _run(Job(Stage.EN_P2, mode, sets, limit, max_requests, dry_run))


@crawl_app.command("en-p5")
def crawl_en_p5(
    mode: ModeOption = Mode.RESUME,
    sets: SetOption = None,
    limit: LimitOption = None,
    max_requests: BudgetOption = None,
    dry_run: DryRunOption = False,
) -> None:
    """P5 on the English site: the card images linked from the stored English card pages."""
    _run(Job(Stage.EN_P5, mode, sets, limit, max_requests, dry_run))


@crawl_app.command("sv1-cards")
def crawl_sv1_cards(
    max_requests: BudgetOption = None, dry_run: DryRunOption = False
) -> None:
    """Fetch the shadowverse-portal.com card API in ja, en and zh-tw."""
    _run(Job(Stage.SV1_CARDS, max_requests=max_requests, dry_run=dry_run))


@crawl_app.command("sv1-images")
def crawl_sv1_images(
    limit: LimitOption = None,
    max_requests: BudgetOption = None,
    dry_run: DryRunOption = False,
) -> None:
    """Fetch the shadowverse-portal.com card images not stored yet."""
    _run(Job(Stage.SV1_IMAGES, limit=limit, max_requests=max_requests, dry_run=dry_run))


@crawl_app.command("svwb-cards")
def crawl_svwb_cards(
    max_requests: BudgetOption = None, dry_run: DryRunOption = False
) -> None:
    """Fetch the shadowverse-wb.com card list in ja, en and cht, text only."""
    _run(Job(Stage.SVWB_CARDS, max_requests=max_requests, dry_run=dry_run))


@crawl_app.command("svwb-images")
def crawl_svwb_images(
    limit: LimitOption = None,
    max_requests: BudgetOption = None,
    dry_run: DryRunOption = False,
) -> None:
    """Fetch the shadowverse-wb.com card images (Japanese art) not stored yet."""
    _run(
        Job(Stage.SVWB_IMAGES, limit=limit, max_requests=max_requests, dry_run=dry_run)
    )


AllowRootOption = Annotated[
    list[Path] | None,
    typer.Option(
        "--allow-root",
        resolve_path=True,
        help="Also accept symlinks that land inside this directory (repeatable); "
        "adds to SVE_EXTRA_ROOTS.",
    ),
]


@manifest_app.command("check")
def manifest_check(allow_root: AllowRootOption = None) -> None:
    """Verify every stored file against the manifest; exit 1 if any is damaged or unsafe."""
    settings = _settings()
    roots = (*settings.extra_roots, *(allow_root or ()))
    with _locked_read_manifest(settings) as manifest:
        writer = Writer(settings.data_dir, manifest, read_roots=roots)
        counts = dict.fromkeys(LocalState, 0)
        damaged: list[str] = []
        unsafe: list[str] = []
        for resource in manifest.resources.all():
            try:
                state = writer.local_state(resource.url)
            except UnsafePathError as exc:
                unsafe.append(f"{resource.url}: {exc}")
                continue
            counts[state] += 1
            if state in {LocalState.UNTRUSTED, LocalState.MISSING}:
                damaged.append(resource.url)
    for state, count in counts.items():
        console.print(f"{state:>10}: {count}")
    console.print(f"{'unsafe':>10}: {len(unsafe)}")
    _print_sample("damaged", damaged)
    _print_sample("unsafe", unsafe)
    if damaged or unsafe:
        raise typer.Exit(1)


@manifest_app.command("backup")
def manifest_backup(dest: Path) -> None:
    """Write a verified snapshot of the manifest to DEST, which must not exist."""
    settings = _settings()
    with _locked_read_manifest(settings) as manifest:
        info = manifest.backup(dest)
    console.print(f"backup: {info.path}\nsha256: {info.sha256}")


@extract_app.command("cards")
def extract_cards_command() -> None:
    """Transcribe the stored card pages into `derived/jp/cards.jsonl`."""
    settings = _settings()
    dest = settings.data_dir / "derived" / "jp" / "cards.jsonl"
    with _locked_read_manifest(settings) as manifest:
        report = extract_cards(manifest, Writer(settings.data_dir, manifest), dest)
    console.print(f"{report.written} cards written to {dest}")
    for number in report.missing:
        console.print(f"  not stored: {number}")
    for number, reason in report.failed.items():
        console.print(f"  [red]failed[/red] {number}: {reason}")
    if report.missing or report.failed:
        raise typer.Exit(1)


@archive_app.command("acknowledge-gap")
def archive_acknowledge_gap(
    url: Annotated[
        str,
        typer.Argument(help="URL whose pre-archive raw is permanently unavailable."),
    ],
    expected_hash: Annotated[
        str, typer.Option(help="Exact sha256: hash of the missing committed raw.")
    ],
    reason: Annotated[
        str,
        typer.Option(help="Operator explanation after checking independent backups."),
    ],
) -> None:
    """Record a missing-history exception before continuing a protected crawl."""
    settings = _settings()
    try:
        with (
            ExclusiveLock(settings.lock_path) as lock,
            _open_existing_manifest(settings) as manifest,
        ):
            writer = _refresh_writer(settings, manifest, lock)
            writer.acknowledge_gap(url, expected_hash, reason)
    except (
        ArchiveError,
        AlreadyRunningError,
        ManifestError,
        RefreshProtectionError,
    ) as exc:
        console.print(f"[red]stopped:[/red] {exc}")
        raise typer.Exit(1) from exc
    console.print(
        f"recorded missing_history: {url} ({expected_hash}); history remains incomplete"
    )


@archive_app.command("seal")
def archive_seal(
    store: Annotated[Path, typer.Argument(help="Archive store outside SVE_DATA_DIR.")],
    backup: Annotated[Path, typer.Argument(help="Backup root on another device.")],
    store_id: Annotated[str, typer.Option(help="Stable archive store name.")],
    allow_root: AllowRootOption = None,
    scope: Annotated[
        list[str] | None, typer.Option(help="Only provider:kind (repeatable).")
    ] = None,
    restore_check: Annotated[
        bool,
        typer.Option(
            help="Run a full restore check; prior success skips auto checks but does not prove current backup health."
        ),
    ] = False,
) -> None:
    """Seal and back up sources; restore-check until one succeeds on this backup root."""
    settings = _settings()
    try:
        archive = ArchiveStore(
            settings.data_dir,
            settings.manifest_path,
            settings.lock_path,
            store,
            store_id,
            (*settings.extra_roots, *(allow_root or ())),
        )
        scopes = [_parse_archive_scope(value) for value in scope] if scope else None
        result = seal_batch(archive, scope=scopes)
        backup_batch(archive, backup, result.batch_id)
        needs_restore = restore_check or not has_restore_check(backup, store_id)
        if needs_restore:
            with tempfile.TemporaryDirectory(
                dir=backup, prefix="restore-check-"
            ) as temporary:
                destination = Path(temporary)
                restore_backup(backup, destination, store_id, result.batch_id)
                record_restore_check(backup, destination, store_id, result.batch_id)
    except IncompleteBatchError as exc:
        console.print(f"[red]stopped:[/red] {exc}")
        _print_sample(
            "missing raw",
            [
                f"{item.url}: {item.reason} ({item.expected_raw_sha256})"
                for item in exc.missing
            ],
        )
        raise typer.Exit(1) from exc
    except (ArchiveError, AlreadyRunningError, ManifestError) as exc:
        console.print(f"[red]stopped:[/red] {exc}")
        raise typer.Exit(1) from exc
    console.print(
        f"sealed and backed up {result.batch_id}: {len(result.inventory.current)} current sources; "
        f"{result.hardlinks} hardlinks, {result.reflinks} reflinks, "
        f"{result.copied_bytes} fallback bytes"
    )
    if needs_restore:
        console.print("restore check: passed")
    if result.inventory.history_gaps:
        console.print(f"history gaps: {len(result.inventory.history_gaps)}")
        _print_sample(
            "missing history",
            [
                f"{item.url}: {item.expected_raw_sha256}"
                for item in result.inventory.history_gaps
            ],
        )


@archive_app.command("backup")
def archive_backup(
    store: Path,
    backup: Path,
    batch_id: str,
    store_id: Annotated[str, typer.Option(help="Stable archive store name.")],
) -> None:
    """Back up an existing sealed batch without creating a new batch ID."""
    settings = _settings()
    try:
        archive = ArchiveStore(
            settings.data_dir,
            settings.manifest_path,
            settings.lock_path,
            store,
            store_id,
        )
        backup_batch(archive, backup, batch_id)
    except (ArchiveError, ManifestError) as exc:
        console.print(f"[red]stopped:[/red] {exc}")
        raise typer.Exit(1) from exc
    console.print(f"backed up {batch_id}")


@archive_app.command("restore-check")
def archive_restore_check(
    backup: Path,
    destination: Path,
    batch_id: str,
    store_id: Annotated[str, typer.Option(help="Stable archive store name.")],
) -> None:
    """Restore and verify; any receipt records a past check, not current health."""
    try:
        inventory = restore_backup(backup, destination, store_id, batch_id)
    except (ArchiveError, ManifestError) as exc:
        console.print(f"[red]stopped:[/red] {exc}")
        raise typer.Exit(1) from exc
    try:
        record_restore_check(backup, destination, store_id, batch_id)
    except ArchiveError as exc:
        console.print(
            f"[yellow]restore verified; check receipt not recorded:[/yellow] {exc}"
        )
    console.print(
        f"restored and verified {batch_id}: {len(inventory.current)} current sources"
    )


@archive_app.command("verify")
def archive_verify(
    store: Path,
    store_id: Annotated[str, typer.Option(help="Stable archive store name.")],
    batch_id: str,
) -> None:
    """Verify the sealed manifest and its full metadata/raw closure."""
    try:
        inventory = verify_batch(store, store_id, batch_id)
    except (ArchiveError, ManifestError) as exc:
        console.print(f"[red]stopped:[/red] {exc}")
        raise typer.Exit(1) from exc
    console.print(f"verified {batch_id}: {len(inventory.current)} current sources")


@archive_app.command("capacity")
def archive_capacity(
    store: Path,
    store_id: Annotated[str, typer.Option(help="Stable archive store name.")],
    batch_id: str,
    webp_root: Annotated[
        Path | None, typer.Option(help="Measure local WebP files here.")
    ] = None,
    backup_root: Annotated[
        Path | None, typer.Option(help="Measure free space on the backup device.")
    ] = None,
) -> None:
    """Report measured raw, PNG, latest, staging and backup sizes."""
    settings = _settings()
    try:
        archive = ArchiveStore(
            settings.data_dir,
            settings.manifest_path,
            settings.lock_path,
            store,
            store_id,
            settings.extra_roots,
        )
        report = capacity_report(
            archive, batch_id, webp_root=webp_root, backup_root=backup_root
        )
    except (ArchiveError, ManifestError) as exc:
        console.print(f"[red]stopped:[/red] {exc}")
        raise typer.Exit(1) from exc
    typer.echo(report.model_dump_json(indent=2))


@archive_app.command("extract-cards")
def archive_extract_cards(
    store: Path,
    store_id: Annotated[str, typer.Option(help="Stable archive store name.")],
    batch_id: str,
    dest: Path,
    region: SourceRegion = SourceRegion.JP,
) -> None:
    """Extract JP or EN cards solely from one verified sealed input batch."""
    if region not in {SourceRegion.JP, SourceRegion.EN}:
        console.print("[red]stopped:[/red] Card extraction supports only JP and EN")
        raise typer.Exit(1)
    try:
        _require_derived_outside_store(store, dest)
        reader = ArchiveReader(store, store_id, batch_id)
        with Manifest.open_snapshot(
            store / "batches" / batch_id.removeprefix("sha256:") / "manifest.sqlite"
        ) as snapshot:
            report = extract_cards(snapshot, reader, dest, region=region)
    except (ArchiveError, ManifestError) as exc:
        console.print(f"[red]stopped:[/red] {exc}")
        raise typer.Exit(1) from exc
    console.print(f"{report.written} cards written to {dest}")
    if report.missing or report.failed:
        console.print(
            f"[red]{len(report.missing)} missing, {len(report.failed)} failed[/red]"
        )
        raise typer.Exit(1)


def _require_derived_outside_store(store: Path, dest: Path) -> None:
    if dest.resolve().is_relative_to(store.resolve()):
        msg = "derived output must be outside the archive store"
        raise ArchiveError(msg)


def _parse_archive_scope(value: str) -> Scope:
    provider, separator, kind = value.partition(":")
    if not separator or not provider or not kind:
        msg = f"invalid scope {value}; use provider:kind"
        raise ArchiveError(msg)
    return Scope(provider=provider, kind=kind)


def main() -> None:
    """Run the CLI."""
    app()


# --- implementation ---------------------------------------------------------


def _print_sample(label: str, items: list[str], limit: int = 20) -> None:
    for item in items[:limit]:
        console.print(f"  {label}: {item}", highlight=False, soft_wrap=True)
    if len(items) > limit:
        console.print(f"  ... and {len(items) - limit} more {label}")


def _settings() -> Settings:
    try:
        return Settings()  # pyright: ignore[reportCallIssue] -- read from the environment
    except SettingsError as exc:
        console.print(f"[red]configuration error[/red] (is SVE_DATA_DIR set?)\n{exc}")
        raise typer.Exit(2) from exc


@contextmanager
def _locked_read_manifest(settings: Settings) -> Generator[Manifest]:
    try:
        with ExclusiveLock(settings.lock_path):
            with _open_existing_manifest(settings) as manifest:
                yield manifest
    except (AlreadyRunningError, ManifestError) as exc:
        console.print(f"[red]stopped:[/red] {exc}")
        raise typer.Exit(1) from exc


def _open_existing_manifest(settings: Settings) -> Manifest:
    if not settings.manifest_path.exists():
        msg = "manifest does not exist; run crawl p0 first"
        raise ManifestError(msg)
    return Manifest.open_live(settings.manifest_path)


def _run(job: Job) -> None:
    if job.mode is Mode.REFRESH and not job.sets:
        console.print("[red]--mode refresh needs --set[/red]")
        raise typer.Exit(2)
    settings = _settings()
    configured = (
        settings.archive_root is not None
        and settings.archive_store_id is not None
        and settings.archive_backup_root is not None
        and settings.archive_restore_root is not None
    )
    if (
        (
            job.mode is Mode.REFRESH
            or any(
                (
                    settings.archive_root,
                    settings.archive_store_id,
                    settings.archive_backup_root,
                    settings.archive_restore_root,
                )
            )
        )
        and not configured
        and not job.dry_run
    ):
        console.print(
            "[red]stopped:[/red] refresh requires the source archive replacement protocol"
        )
        raise typer.Exit(1)
    try:
        failures, archive_writer = _execute_crawl(job, settings, configured=configured)
        if archive_writer is not None:
            _finish_refresh(archive_writer)
    except _FATAL as exc:
        console.print(f"[red]stopped:[/red] {exc}")
        if isinstance(exc, IncompleteBatchError):
            for missing in exc.missing:
                console.print(
                    f"  {missing.reason}: {missing.url} ({missing.expected_raw_sha256})"
                )
        raise typer.Exit(1) from exc
    if failures:
        console.print(f"[red]{failures} failed[/red]")
        raise typer.Exit(1)


def _execute_crawl(
    job: Job, settings: Settings, *, configured: bool
) -> tuple[int, RefreshWriter | None]:
    archive_writer: RefreshWriter | None = None
    with ExclusiveLock(settings.lock_path) as lock:
        if job.dry_run:
            source = (
                Manifest.open_live(settings.manifest_path)
                if settings.manifest_path.exists()
                else Manifest.open_empty()
            )
        else:
            source = Manifest.open(settings.manifest_path)
        with source as manifest:
            writer = Writer(
                settings.data_dir,
                manifest,
                read_roots=settings.extra_roots,
                protect_history=True,
            )
            if job.dry_run:
                _dry_run(job, writer, manifest)
                return 0, None
            if configured:
                archive_writer = _refresh_writer(settings, manifest, lock)
                writer = archive_writer
                recovered = archive_writer.recover()
                if recovered:
                    console.print(f"recovered: {recovered} source replacements")
            _recover(settings, manifest)
            try:
                failures = asyncio.run(_crawl(job, settings, manifest, writer))
            except (LimitReachedError, BudgetExhaustedError) as exc:
                console.print(f"[yellow]stopped:[/yellow] {exc}")
                failures = 0
    return failures, archive_writer


def _refresh_writer(
    settings: Settings, manifest: Manifest, lock: ExclusiveLock
) -> RefreshWriter:
    if (
        settings.archive_root is None
        or settings.archive_store_id is None
        or settings.archive_backup_root is None
        or settings.archive_restore_root is None
    ):
        raise RefreshProtectionError(
            "source archive replacement protocol is not configured"
        )
    store = ArchiveStore(
        settings.data_dir,
        settings.manifest_path,
        settings.lock_path,
        settings.archive_root,
        settings.archive_store_id,
        settings.extra_roots,
    )
    return RefreshWriter(
        store,
        manifest,
        lock,
        settings.archive_backup_root,
        restore_root=settings.archive_restore_root,
    )


def _finish_refresh(writer: RefreshWriter) -> None:
    if not writer.touched:
        return
    root = writer.restore_root
    if root is None or not root.is_absolute():
        raise ArchiveError("configure an absolute SVE_ARCHIVE_RESTORE_ROOT")
    for protected in (writer.store.root, writer.store.data_root, writer.backup_root):
        if root.resolve().is_relative_to(
            protected.resolve()
        ) or protected.resolve().is_relative_to(root.resolve()):
            raise ArchiveError(
                "restore root must be separate from latest, archive and backup"
            )
    if root.is_symlink():
        raise ArchiveError("restore root must not be a symlink")
    root.mkdir(parents=True, exist_ok=True)
    result = seal_batch(
        writer.store,
        scope=[
            Scope(provider=provider, kind=kind)
            for provider, kind in sorted(writer.touched)
        ],
    )
    backup_batch(writer.store, writer.backup_root, result.batch_id)
    report = capacity_report(
        writer.store, result.batch_id, backup_root=writer.backup_root
    )
    required = report.backup_closure_bytes + max(
        report.backup_closure_bytes // 10, 1024 * 1024
    )
    if shutil.disk_usage(root).free < required:
        raise ArchiveError(f"restore check needs {required} free bytes at {root}")
    console.print(f"restore check destination: {root}; required bytes: {required}")
    with tempfile.TemporaryDirectory(
        dir=root, prefix="sve-refresh-restore-"
    ) as temporary:
        restored = Path(temporary)
        restore_backup(
            writer.backup_root, restored, writer.store.store_id, result.batch_id
        )
        record_restore_check(
            writer.backup_root, restored, writer.store.store_id, result.batch_id
        )
    writer.finish_batch(result)
    console.print(f"source archive batch: {result.batch_id}")
    typer.echo(report.model_dump_json(indent=2))


def _recover(settings: Settings, manifest: Manifest) -> None:
    """Clean up after a crashed run before fetching anything."""
    removed = remove_temp_files(settings.data_dir)
    interrupted = manifest.requests.mark_interrupted()
    if removed or interrupted:
        console.print(
            f"recovered: {len(removed)} temp files removed, "
            f"{interrupted} interrupted requests marked"
        )


async def _crawl(
    job: Job, settings: Settings, manifest: Manifest, writer: Writer
) -> int:
    async with http_factory(settings) as http:
        client = Client(
            http,
            Throttle(settings.interval, settings.jitter),
            manifest,
            run_id=uuid.uuid4().hex,
            policy=ClientPolicy(max_requests=job.max_requests),
        )
        crawler = Crawler(
            client=client,
            writer=writer,
            manifest=manifest,
            breaker=CircuitBreaker(settings.breaker_threshold),
            mode=job.mode,
            limit=job.limit,
            site=_site(job.stage),
            catalog=_catalog(job.stage),
        )
        prefix = _prefix(job.stage)
        sv1_crawler = Sv1Crawler(crawler, CircuitBreaker(settings.breaker_threshold))
        stages: dict[Stage, Callable[[], Awaitable[int]]] = {
            Stage.P0: lambda: _p0(crawler),
            Stage.P1: lambda: _p1(crawler, job.sets, prefix),
            Stage.P2: lambda: _p2(crawler, job.sets, prefix),
            Stage.P5: lambda: _p5(crawler, job, settings, prefix),
            Stage.SV1_CARDS: lambda: _sv1_cards(sv1_crawler),
            Stage.SV1_IMAGES: lambda: _sv1_images(sv1_crawler, job, settings),
            Stage.SVWB_CARDS: lambda: _svwb_cards(crawler),
            Stage.SVWB_IMAGES: lambda: _svwb_images(crawler, job, settings),
        }
        try:
            return await stages[_EN_STAGES.get(job.stage, job.stage)]()
        finally:
            console.print(f"HTTP requests sent: {client.requests_sent}")


async def _p0(crawler: Crawler) -> int:
    sets = await crawler.discover_sets()
    console.print(f"{len(sets)} products")
    pages = cards = 0
    # One line per product, so a run stopped by --limit still shows what it read.
    for card_set in sets:
        summary = await crawler.first_page(card_set.code)
        console.print(
            f"{card_set.code:>8}: {summary.total:>4} cards, {summary.max_page:>3} pages"
        )
        pages += summary.max_page
        cards += summary.total
    console.print(
        f"P1 needs about {pages + len(sets)} requests; "
        f"P2 at most {cards} (fewer, as products share cards)."
    )
    return 0


async def _p1(crawler: Crawler, sets: list[str] | None, prefix: str) -> int:
    codes = sets or crawler.current_sets()
    if not codes:
        console.print(f"[red]no products known; run `crawl {prefix}p0` first[/red]")
        return 1
    failures = 0
    for code in codes:
        try:
            summary = await crawler.discover_list(code)
        except (ListInconsistentError, FetchError) as exc:
            failures += 1
            console.print(f"[red]{code}:[/red] {exc}")
            continue
        console.print(f"{code}: {summary.total} cards on {summary.max_page} pages")
    return failures


async def _p2(crawler: Crawler, sets: list[str] | None, prefix: str) -> int:
    numbers = crawler.card_numbers(sets)
    if not numbers:
        console.print(
            f"[red]no validated product lists; run `crawl {prefix}p1` first[/red]"
        )
        return 1
    failures = 0
    for index, number in enumerate(numbers, start=1):
        # One bad card page is recorded and skipped; the circuit breaker still
        # stops the run if failures pile up.
        try:
            await crawler.card(number)
        except FetchError as exc:
            failures += 1
            console.print(f"[red]{number}:[/red] {exc}")
        if index % 100 == 0:
            console.print(f"{index}/{len(numbers)} cards")
    return failures


async def _p5(crawler: Crawler, job: Job, settings: Settings, prefix: str) -> int:
    urls = image_urls(crawler.manifest, job.sets, crawler.catalog)
    if not urls:
        console.print(f"[red]no stored card pages; run `crawl {prefix}p2` first[/red]")
        return 1
    writer = crawler.writer
    pending = sum(_would_fetch(job, u, writer.local_state(u)) for u in urls)
    _check_space(settings, job, len(urls), pending)
    failures = 0
    for index, url in enumerate(urls, start=1):
        try:
            await crawler.image(url)
        except FetchError as exc:
            failures += 1
            console.print(f"[red]{url}:[/red] {exc}")
        if index % 200 == 0:
            console.print(f"{index}/{len(urls)} images")
    return failures


def _check_space(
    settings: Settings,
    job: Job,
    total: int,
    pending: int,
    reserve: int = _IMAGE_RESERVE_BYTES,
) -> None:
    if job.limit is not None:
        pending = min(pending, job.limit)
    free = shutil.disk_usage(settings.data_dir).free
    if free < pending * reserve:
        msg = (
            f"{pending} images to fetch need about {pending * reserve >> 20} MiB,"
            f" only {free >> 20} MiB free"
        )
        raise DiskFullError(msg)
    console.print(f"{total} images, {pending} to fetch; {free >> 30} GiB free")


def _site(stage: Stage) -> Site:
    if stage in _SV1_STAGES:
        return SV1_SITE
    if stage in _SVWB_STAGES:
        return SVWB_SITE
    return _catalog(stage).site


def _catalog(stage: Stage) -> Catalog:
    return EN_CATALOG if stage in _EN_STAGES else JP_CATALOG


def _prefix(stage: Stage) -> str:
    return "en-" if stage in _EN_STAGES else ""


async def _svwb_cards(crawler: Crawler) -> int:
    failures = 0
    for lang in svwb.LANGUAGES:
        try:
            count = await svwb_cards(crawler, lang)
        except FetchError as exc:
            failures += 1
            console.print(f"[red]{lang}:[/red] {exc}")
            continue
        console.print(f"{lang:>6}: {count} cards")
    return failures


async def _svwb_images(crawler: Crawler, job: Job, settings: Settings) -> int:
    urls = svwb_image_urls(crawler.writer)
    if urls is None:
        console.print("[red]no stored card list; run `crawl svwb-cards` first[/red]")
        return 1
    writer = crawler.writer
    pending = sum(writer.local_state(u) is not LocalState.TRUSTED for u in urls)
    _check_space(settings, job, len(urls), pending, svwb.IMAGE_RESERVE_BYTES)
    failures = 0
    for index, url in enumerate(urls, start=1):
        try:
            await crawler.image(url)
        except FetchError as exc:
            failures += 1
            console.print(f"[red]{url}:[/red] {exc}")
        if index % 200 == 0:
            console.print(f"{index}/{len(urls)} images")
    return failures


async def _sv1_cards(crawler: Sv1Crawler) -> int:
    failures = 0
    for lang in sv1.LANGUAGES:
        try:
            count = await crawler.cards(lang)
        except FetchError as exc:
            failures += 1
            console.print(f"[red]{lang}:[/red] {exc}")
            continue
        console.print(f"{lang:>6}: {count} cards")
    return failures


async def _sv1_images(crawler: Sv1Crawler, job: Job, settings: Settings) -> int:
    manifest, writer = crawler.crawler.manifest, crawler.crawler.writer
    cards = stored_cards(writer)
    if cards is None:
        console.print("[red]no stored card API; run `crawl sv1-cards` first[/red]")
        return 1
    jobs = image_jobs(cards)
    pending = sum(not stored_image(manifest, writer, i, f) for i, f in jobs)
    _check_space(settings, job, len(jobs), pending, sv1.IMAGE_RESERVE_BYTES)
    failures = no_image = shared = 0
    for index, (card_id, face) in enumerate(jobs, start=1):
        try:
            result = await crawler.image(card_id, face)
        except FetchError as exc:
            failures += 1
            console.print(f"[red]{card_id} {face.name.lower()}:[/red] {exc}")
        else:
            if result is ImageResult.NO_IMAGE:
                no_image += 1
                console.print(f"{card_id} {face.name.lower()}: no image on the site")
            elif result is ImageResult.SHARED:
                shared += 1
        if index % 200 == 0:
            console.print(f"{index}/{len(jobs)} images")
    console.print(f"{no_image} images do not exist on the site")
    console.print(f"{shared} images reuse another card's stored image")
    return failures


def _dry_run(job: Job, writer: Writer, manifest: Manifest) -> None:
    if job.stage in _SV1_STAGES:
        _dry_run_sv1(job, writer, manifest)
        return
    if job.stage is Stage.SVWB_CARDS:
        _dry_run_svwb(writer)
        return
    if job.stage is Stage.SVWB_IMAGES:
        _dry_run_svwb_images(writer)
        return
    catalog = _catalog(job.stage)
    known = current_sets(manifest, catalog.region)
    urls: list[str] = []
    match _EN_STAGES.get(job.stage, job.stage):
        case Stage.P0:
            urls = [catalog.sets_url(), *(catalog.list_url(c, 1) for c in known)]
            if not known:
                console.print("products not discovered yet: page 1 URLs unknown")
        case Stage.P1:
            for code in job.sets or known:
                urls += _list_urls(code, writer, catalog, _prefix(job.stage))
        case Stage.P2:
            numbers = card_numbers(manifest, job.sets, catalog.region)
            urls = [catalog.card_url(n) for n in numbers]
        case _:
            urls = image_urls(manifest, job.sets, catalog)
    fetch = [u for u in urls if _would_fetch(job, u, writer.local_state(u))]
    for url in fetch:
        console.print(url)
    console.print(f"{len(fetch)} of {len(urls)} URLs would be requested")


def _dry_run_sv1(job: Job, writer: Writer, manifest: Manifest) -> None:
    if job.stage is Stage.SV1_CARDS:
        # The API is always re-checked, with the stored ETag when there is one.
        urls = [sv1.api_url(lang) for lang in sv1.LANGUAGES]
        fetch = urls
    else:
        cards = stored_cards(writer)
        if cards is None:
            console.print("no stored card API; run `crawl sv1-cards` first")
            return
        jobs = image_jobs(cards)
        urls = list(starmap(sv1.image_url, jobs))
        fetch = [
            sv1.image_url(i, f)
            for i, f in jobs
            if not stored_image(manifest, writer, i, f)
        ]
    for url in fetch:
        console.print(url)
    console.print(f"{len(fetch)} of {len(urls)} URLs would be requested")


def _dry_run_svwb(writer: Writer) -> None:
    # Every page is re-checked; the stored first page tells how many there are.
    urls: list[str] = []
    for lang in svwb.LANGUAGES:
        first = svwb.list_url(lang, 0)
        count = 1
        if writer.local_state(first) is LocalState.TRUSTED:
            count = svwb.parse_list(writer.read(first)).count
        urls += [svwb.list_url(lang, o) for o in range(0, count, svwb.PAGE_SIZE)]
    for url in urls:
        console.print(url)
    console.print(f"{len(urls)} URLs would be requested (more if the list grew)")


def _dry_run_svwb_images(writer: Writer) -> None:
    urls = svwb_image_urls(writer)
    if urls is None:
        console.print("no stored card list; run `crawl svwb-cards` first")
        return
    fetch = [u for u in urls if writer.local_state(u) is not LocalState.TRUSTED]
    for url in fetch:
        console.print(url)
    console.print(f"{len(fetch)} of {len(urls)} URLs would be requested")


def _list_urls(code: str, writer: Writer, catalog: Catalog, prefix: str) -> list[str]:
    first = catalog.list_url(code, 1)
    if writer.local_state(first) is not LocalState.TRUSTED:
        console.print(f"{code}: page 1 not stored yet; run `crawl {prefix}p0` first")
        return []
    max_page = parse_list_first(writer.read(first)).max_page or 1
    return [catalog.list_url(code, n) for n in range(1, max_page + 1)]


def _would_fetch(job: Job, url: str, state: LocalState) -> bool:
    # The product page and P1's list pages are always re-read to build a new
    # generation; everything else follows the mode.
    if url == _catalog(job.stage).sets_url() or job.stage in {Stage.P1, Stage.EN_P1}:
        return True
    if state is not LocalState.TRUSTED:
        return True
    return job.mode is Mode.REFRESH
