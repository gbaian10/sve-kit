"""Project the effective Japanese printing identities needed to decode benchmark decks."""

import sys
from pathlib import Path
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


if __name__ == "__main__":
    project(Path(sys.argv[1]))
