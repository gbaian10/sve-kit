"""Private exhaustive SIFT runs and explicit adoption."""

from pathlib import Path  # ruff: ignore[typing-only-standard-library-import] -- Typer resolves command annotations
from typing import Annotated

import typer

from sve_carddb.ingest.archive.manifest import AlreadyRunningError, ExclusiveLock
from sve_carddb.ingest.archive.source_archive import ArchiveError
from sve_carddb.workflows.digital_art.inputs import RunInputs, Selection, prepare
from sve_carddb.workflows.digital_art.review import adopt
from sve_carddb.workflows.offline import Inputs

app = typer.Typer(
    no_args_is_help=True,
    help="Compare SVE illustrations with frozen digital card libraries.",
)


def _private(path: Path, *protected: Path) -> Path:
    if not path.is_absolute():
        raise ValueError("Private work directory must be absolute")
    resolved = path.resolve()
    if any(
        resolved.is_relative_to(root.resolve())
        or root.resolve().is_relative_to(resolved)
        for root in protected
    ):
        raise ValueError(
            "Private work directory must be disjoint from the repository and frozen inputs"
        )
    if any(
        (resolved / name).is_symlink()
        for name in (".lock", "scores", "review", "findings.json")
    ):
        raise ValueError("Private work files must stay inside the comparison directory")
    return resolved


@app.command("compare")
def compare_command(  # ruff: ignore[too-many-parameters] -- Typer exposes the frozen inputs and selectors as separate options
    *,
    inputs: Annotated[Path, typer.Option(help="Offline build recipe.")],
    bundle: Annotated[
        Path,
        typer.Option(help="Offline build bundle with inputs.json and build.sqlite."),
    ],
    image_index: Annotated[
        Path, typer.Option(help="SVE image index pinned by that build.")
    ],
    digital_images: Annotated[
        Path,
        typer.Option(help="Frozen digital images in the crawler's directory layout."),
    ],
    output: Annotated[
        Path, typer.Option(help="Private work directory, also used to resume.")
    ],
    sv1_omissions: Annotated[
        Path | None,
        typer.Option(help="Reviewed missing SV1 base image URLs mapped to reasons."),
    ] = None,
    pack: Annotated[
        list[str] | None,
        typer.Option(help="Select a product code. Repeat to select several."),
    ] = None,
    art_id: Annotated[
        list[str] | None,
        typer.Option(
            help="Select a registered illustration ID. Repeat to select several."
        ),
    ] = None,
    workers: Annotated[int, typer.Option(min=1, help="Parallel SIFT workers.")] = 4,
) -> None:
    """Compare new illustrations by default, or rerun an explicit selection."""
    try:
        from sve_carddb.workflows.digital_art.scoring import compare  # ruff: ignore[import-outside-top-level] -- OpenCV is an optional extra

        recipe = Inputs.model_validate_json(inputs.read_bytes())
        work = _private(
            output, *recipe.protected_inputs(), bundle, digital_images, image_index
        )
        work.mkdir(mode=0o700, parents=True, exist_ok=True)
        with ExclusiveLock(work / ".lock"):
            run = prepare(
                recipe,
                RunInputs(bundle, image_index, digital_images, sv1_omissions),
                Selection(tuple(pack or ()), frozenset(art_id or ())),
                workers,
            )
            if not run.queries:
                typer.echo("No new SVE illustrations to compare.")
                return
            report = compare(
                recipe.repo / "authored",
                work,
                run,
                workers=workers,
                progress=typer.echo,
            )
    except ImportError:
        typer.echo("Install the carddb art-matching extra to compare images.", err=True)
        raise typer.Exit(1) from None
    except (AlreadyRunningError, ArchiveError, OSError, ValueError, TypeError) as exc:
        typer.echo(str(exc), err=True)
        raise typer.Exit(1) from None
    typer.echo(
        f"Compared {len(run.queries)} illustrations. {sum(len(f.pending) for f in report.findings)} candidates await review."
    )


@app.command("adopt")
def adopt_command(
    repo: Annotated[
        Path, typer.Option(help="Repository receiving the new authored shards.")
    ],
    output: Annotated[Path, typer.Option(help="Private comparison directory.")],
    filing: Annotated[str, typer.Option(help="New authored filing key.")],
    decisions: Annotated[
        Path | None, typer.Option(help="Completed private decisions JSON.")
    ] = None,
) -> None:
    """Append a new filing and update the authored index."""
    try:
        work = _private(output, repo)
        with ExclusiveLock(work / ".lock"):
            written = adopt(
                repo / "authored", work / "findings.json", decisions, filing
            )
    except (AlreadyRunningError, OSError, ValueError, TypeError) as exc:
        typer.echo(str(exc), err=True)
        raise typer.Exit(1) from None
    typer.echo(f"Adopted {written} illustration comparisons.")
