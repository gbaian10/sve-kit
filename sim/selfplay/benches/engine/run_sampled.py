"""Run the sampled engine benchmark with the public printing registry."""

import os
import subprocess
import sys
from pathlib import Path
from tempfile import TemporaryDirectory
from typing import TYPE_CHECKING

from sve_carddb.core.json import canonical
from sve_carddb.domains.registry.records import AllocationData, PrintingData
from sve_carddb.domains.registry.transitions.renewal import load_identity_registry

if TYPE_CHECKING:
    from pydantic import JsonValue

ROOT = Path(__file__).resolve().parents[4]


def project(output: Path) -> None:
    """Keep only deck-code IDs, card numbers and the identity needed for reprints."""
    registry = load_identity_registry(ROOT / "authored", repository=ROOT)
    records = registry.records.values()
    printings = {
        record.data.id: record.data
        for record in records
        if isinstance(record.data, PrintingData) and record.data.region == "jp"
    }
    rows: dict[str, JsonValue] = {}
    for record in records:
        allocation = record.data
        if (
            isinstance(allocation, AllocationData)
            and (printing := printings.get(allocation.printing_id)) is not None
        ):
            rows[str(allocation.int_id)] = {
                "number": printing.card_no,
                "card": printing.card_id,
                "faces": [
                    [face.source_index, face.face_id]
                    for face in sorted(
                        printing.source_face_map, key=lambda source: source.source_index
                    )
                ],
            }
    with output.open("xb") as handle:
        handle.write(canonical(rows))


def main() -> int:
    """Keep the printing projection private and alive for the full benchmark."""
    match sys.argv[1:]:
        case ["--printings", output]:
            # The Divan subsets of the sampled sets read the projection, e.g. on CodSpeed.
            project(Path(output))
            return 0
        case ["--printings", *_]:
            sys.exit("Usage: run_sampled.py --printings OUTPUT")
        case _:
            pass
    if not os.environ.get("SVE_BENCH_SAMPLED"):
        sys.exit("Set SVE_BENCH_SAMPLED to a sampled set or action.")
    with TemporaryDirectory(prefix="sve-bench-printings-") as temporary:
        printings = Path(temporary) / "deck-printings.json"
        project(printings)
        return subprocess.run(  # ruff: ignore[subprocess-without-shell-equals-true] -- Cargo receives explicit argument boundaries
            [
                sys.executable,
                str(ROOT / ".github/ci/rust_tests.py"),
                "bench",
                "--locked",
                "-p",
                "sve-selfplay",
                "--bench",
                "engine",
                "--features",
                "bench-steps",
                *sys.argv[1:],
            ],
            cwd=ROOT,
            env={**os.environ, "SVE_BENCH_PRINTINGS": str(printings)},
            check=False,
        ).returncode


if __name__ == "__main__":
    raise SystemExit(main())
