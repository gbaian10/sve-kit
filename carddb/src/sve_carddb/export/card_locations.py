"""Build the on-demand projection from the actual regional basic row placement."""

from typing import TYPE_CHECKING

from pydantic import JsonValue

from sve_carddb.core.json import integer, string

if TYPE_CHECKING:
    from collections.abc import Iterable

    from sve_carddb.contracts.profiles import Profile

type Row = dict[str, JsonValue]
type RegionalBasics = tuple[str, str, str, list[Row]]


def card_locations(
    profile: Profile, regions: Iterable[str], basics: Iterable[RegionalBasics]
) -> dict[str, Row]:
    """Project each card and printing using the keys that actually contain them."""
    homes: dict[str, dict[str, str]] = {region: {} for region in regions}
    printings: dict[str, dict[str, list[tuple[int, str, int, str]]]] = {
        region: {} for region in homes
    }
    for region, key, table, rows in basics:
        if region not in homes:
            # A card can record absence in a region outside the manifest's shipping scope.
            continue
        if table == "card":
            for row in rows:
                card_id = string(row["id"])
                if card_id in homes[region]:
                    raise ValueError("Duplicate regional card home")
                homes[region][card_id] = key
        else:
            for row in rows:
                card_id = string(row["card_id"])
                printings[region].setdefault(card_id, []).append(
                    (
                        integer(row["int_id"]),
                        string(row["card_no"]),
                        profile.card_number_states.index(string(row["card_no_state"])),
                        key,
                    )
                )

    result: dict[str, Row] = {}
    for region, card_homes in homes.items():
        editions = printings[region]
        if editions.keys() - card_homes.keys():
            raise ValueError("Printing has no regional card home")
        keys = sorted(
            set(card_homes.values())
            | {key for rows in editions.values() for _, _, _, key in rows}
        )
        index = {key: position for position, key in enumerate(keys)}
        cards: list[JsonValue] = [
            [
                card_id,
                index[home],
                [
                    [number, int_id, state, index[key]]
                    for int_id, number, state, key in sorted(editions.get(card_id, []))
                ],
            ]
            for card_id, home in sorted(card_homes.items())
        ]
        result[region] = {
            "format_version": profile.payload_version("text"),
            "region": region,
            "file_keys": list[JsonValue](keys),
            "cards": cards,
        }
    return result
