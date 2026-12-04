"""Prepared inputs may be shared only when every consumer gets isolated state."""

from pathlib import Path

from sve_carddb.core.json import object_value, parse, string
from sve_carddb.domains.parsed_cards.reader import read
from sve_carddb.domains.parsed_cards.sources import ParsedBatches
from sve_carddb.domains.physical_sources import page

REPO = Path(__file__).resolve().parents[3]


def test_fixed_catalog_reuse_keeps_physical_page_caches_private(tmp_path: Path) -> None:
    catalog = read(REPO / "card-data")
    batch = string(
        object_value(parse((REPO / "tests/engine/card-input.json").read_bytes()))[
            "batch_id"
        ]
    )
    for parser in ("first-v1", "second-v2"):
        batches = ParsedBatches(catalog)
        frozen = batches.batch(tmp_path / "sources", "public-fixture", batch)
        physical = page(
            frozen,
            frozen.current_versions[0].source_version_id,
            region="jp",
            parser_version=parser,
        )
        assert physical.text.get().source.parser_version == parser
