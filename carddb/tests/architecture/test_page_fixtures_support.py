from __future__ import annotations

from dataclasses import replace

import pytest

from ..support.page_fixtures_support import (
    Case,
    Check,
    FixtureInputs,
    PageFixtureError,
    check_projection,
    load_index,
    project,
)

TEST_HASH = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08"
EMPTY_HASH = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
CASE = Case(
    "F01",
    "fixtures/official_jp/synthetic/basic.html",
    TEST_HASH,
    "jp-card",
    "SYN01-001",
    None,
    None,
    None,
    (Check(("name",), "text", EMPTY_HASH),),
)


def test_default_index_contains_the_public_sve_fixtures() -> None:
    index = load_index()
    assert index.commit == "309b766885d49faff9db80f5b97cd56d8601c55b"
    assert len(index.cases) == 16
    assert all(
        case.path.startswith(("fixtures/official_jp/", "fixtures/official_en/"))
        for case in index.cases
    )
    assert len({case.sha256 for case in index.cases}) == 16


def test_fixture_representation_hides_source_bytes() -> None:
    inputs = FixtureInputs({"F01": b"SVE-KIT synthetic private sentinel"})
    assert repr(inputs) == "<fixture inputs>"
    assert inputs["F01"] == b"SVE-KIT synthetic private sentinel"


def test_subset_allows_new_fields_and_distinguishes_null_from_empty() -> None:
    checks = (
        Check(("record",), "mapping", None),
        Check(("record", "name"), "text", EMPTY_HASH),
        Check(("record", "note"), "null", None),
    )
    case = replace(CASE, checks=checks)
    check_projection(
        case,
        {
            "record": {
                "name": "",
                "note": None,
                "new_field": "SVE-KIT synthetic extension",
            }
        },
    )
    with pytest.raises(PageFixtureError, match=r"^F01: record\.name: text mismatch$"):
        check_projection(case, {"record": {"name": None, "note": None}})
    with pytest.raises(PageFixtureError, match=r"^F01: record\.note: null mismatch$"):
        check_projection(case, {"record": {"name": "", "note": ""}})


def test_exact_utf8_and_safe_field_failure() -> None:
    check_projection(CASE, {"name": ""})
    for actual in (" ", "\n", "SVE-KIT synthetic private sentinel"):
        with pytest.raises(PageFixtureError) as failure:
            check_projection(CASE, {"name": actual})
        assert str(failure.value) == "F01: name: text mismatch"


def test_ordered_list_and_missing_field() -> None:
    case = replace(
        CASE,
        checks=(
            Check(("items",), "length", 2),
            Check(("items", 0), "text", EMPTY_HASH),
        ),
    )
    check_projection(case, {"items": ["", "SVE-KIT synthetic second"]})
    with pytest.raises(PageFixtureError, match=r"^F01: items\.0: text mismatch$"):
        check_projection(case, {"items": ["SVE-KIT synthetic second", ""]})
    with pytest.raises(PageFixtureError, match=r"^F01: items: length mismatch$"):
        check_projection(case, {"items": [""]})
    with pytest.raises(PageFixtureError, match=r"^F01: items: missing field$"):
        check_projection(case, {})
    with pytest.raises(PageFixtureError, match=r"^F01: items\.0: missing field$"):
        check_projection(replace(case, checks=(case.checks[1],)), {"items": []})


def test_boolean_is_not_integer() -> None:
    integer = replace(CASE, checks=(Check(("count",), "integer", 1),))
    boolean = replace(CASE, checks=(Check(("flag",), "boolean", True),))
    check_projection(integer, {"count": 1})
    check_projection(boolean, {"flag": True})
    with pytest.raises(PageFixtureError, match=r"^F01: count: integer mismatch$"):
        check_projection(integer, {"count": True})
    with pytest.raises(PageFixtureError, match=r"^F01: flag: boolean mismatch$"):
        check_projection(boolean, {"flag": 1})


def test_parser_error_does_not_quote_source_input() -> None:
    case = replace(CASE, parser="jp-card", number="SYN01-001")
    with pytest.raises(PageFixtureError) as failure:
        project(case, b"<html>")
    assert str(failure.value) == "F01: parser rejected fixture"
