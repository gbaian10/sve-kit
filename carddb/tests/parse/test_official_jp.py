from pathlib import Path, PurePosixPath

import pytest

from sve_carddb.core.validate import ValidationError
from sve_carddb.parse.html import MissingElementError
from sve_carddb.parse.pages import official_jp as jp

FIXTURES = Path(__file__).parents[1] / "fixtures" / "synthetic_jp"
MAINTENANCE = (
    "<!DOCTYPE html><html><body><header>Shadowverse EVOLVE</header>"
    + "<p>ただいまメンテナンス中です</p>" * 50
    + "</body></html>"
).encode()


def fixture(name: str) -> bytes:
    return (FIXTURES / name).read_bytes()


def test_urls() -> None:
    assert jp.sets_url() == "https://shadowverse-evolve.com/cardlist/"
    assert jp.list_url("BP01", 1) == (
        "https://shadowverse-evolve.com/cardlist/cardsearch/?expansion_name=BP01&view=text"
    )
    assert jp.list_url("BP01", 2) == (
        "https://shadowverse-evolve.com/cardlist/cardsearch_ex"
        "?expansion_name=BP01&page=2&view=text"
    )
    assert jp.card_url("BP03-LDⓈ01") == (
        "https://shadowverse-evolve.com/cardlist/?cardno=BP03-LD%E2%93%8801"
    )


def test_image_url_and_path_keep_the_official_file_name() -> None:
    url = jp.image_url("/wordpress/wp-content/images/cardlist/ETD01/etd01-002 .png")
    assert url.endswith("/cardlist/ETD01/etd01-002%20.png")
    assert jp.image_path(url) == PurePosixPath("media/images/jp/ETD01/etd01-002 .png")


def test_paths() -> None:
    assert jp.sets_path() == PurePosixPath("raw/jp/sets.html.zst")
    assert jp.list_path("BP01", 3) == PurePosixPath("raw/jp/list/BP01/3.html.zst")
    assert jp.card_path("BP03-LDⓈ01") == PurePosixPath(
        "raw/jp/card/BP03-LDⓈ01.html.zst"
    )


@pytest.mark.parametrize(
    ("url", "expected"),
    [
        ("https://shadowverse-evolve.com/cardlist/", True),
        ("http://shadowverse-evolve.com/cardlist/", False),
        ("https://en.shadowverse-evolve.com/cards/", False),
        ("https://shadowverse-evolve.com.evil.example/", False),
    ],
)
def test_allowed(url: str, *, expected: bool) -> None:
    assert jp.allowed(url) is expected


def test_parse_sets_rejects_a_page_without_the_form() -> None:
    with pytest.raises(MissingElementError, match="expansion_name"):
        jp.parse_sets(MAINTENANCE)


def test_parse_list_first_rejects_inconsistent_counts() -> None:
    original = fixture("F13-list.html")
    for before, after, message in (
        (
            b"max_page = 19;",
            b"max_page = 20;",
            r"^273 cards do not fit 20 pages of 15$",
        ),
        (b">273<", b">270<", r"^270 cards do not fit 19 pages of 15$"),
    ):
        assert before in original
        body = original.replace(before, after)
        with pytest.raises(ValidationError, match=message):
            jp.parse_list_first(body)


def test_parse_list_first_rejects_a_page_without_max_page() -> None:
    body = fixture("F13-list.html").replace(b"var max_page = 19;", b"")
    with pytest.raises(ValidationError, match="max_page"):
        jp.parse_list_first(body)


def test_parse_list_first_rejects_a_maintenance_page() -> None:
    with pytest.raises(MissingElementError):
        jp.parse_list_first(MAINTENANCE)


def test_parse_list_more_rejects_a_short_middle_page() -> None:
    with pytest.raises(ValidationError, match="expected 15"):
        jp.parse_list_more(fixture("F15-list.html"), page=18, max_page=19, total=273)


def test_parse_list_more_rejects_an_empty_response() -> None:
    with pytest.raises(ValidationError, match="at least"):
        jp.parse_list_more(b"", page=19, max_page=19, total=273)


def test_parse_list_more_rejects_a_page_without_cards() -> None:
    with pytest.raises(ValidationError, match="has 0 cards"):
        jp.parse_list_more(b"<ul></ul>", page=19, max_page=19, total=273)


def test_card_page_must_be_the_requested_card() -> None:
    with pytest.raises(
        ValidationError, match=r"^asked for SYN01-099, page shows SYN01-009$"
    ):
        jp.parse_card(fixture("F09-card.html"), expected_number="SYN01-099")


def test_card_page_rejects_a_maintenance_page() -> None:
    with pytest.raises(MissingElementError, match="cardlist-Detail"):
        jp.parse_card(MAINTENANCE, expected_number="BP02-070")


def test_list_numbers_outside_list_items_are_ignored() -> None:
    body = fixture("F13-list.html") + b'<span class="number">SYN01-OUTSIDE</span>'
    assert jp.parse_list_first(body).card_numbers == [
        f"SYN01-{i:03}" for i in range(1, 16)
    ]


def test_duplicate_list_number_is_rejected() -> None:
    body = fixture("F13-list.html").replace(b">SYN01-002<", b">SYN01-001<")
    with pytest.raises(ValidationError, match=r"^duplicate card numbers on one page$"):
        jp.parse_list_first(body)


def test_product_code_trailing_character_is_rejected() -> None:
    body = fixture("F16-sets.html").replace(b'value="SYN01"', b'value="SYN01!"')
    with pytest.raises(ValidationError, match=r"^unexpected product code 'SYN01!'$"):
        jp.parse_sets(body)
