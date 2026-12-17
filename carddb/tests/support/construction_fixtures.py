"""Frozen-source metadata for synthetic construction evidence."""

from sve_carddb.core.provenance import SourceUse

from .card_extras_fixtures import source


def evidence(locator: str = "synthetic:rules", *, hour: int = 0) -> SourceUse:
    return SourceUse(
        source=source(hour=hour).model_copy(
            update={"url": "https://example.invalid/rules"}
        ),
        usage="synthetic_construction",
        locator=locator,
    )
