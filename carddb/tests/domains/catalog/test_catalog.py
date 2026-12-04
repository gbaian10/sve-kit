"""Native alias constraints and current language registration."""

# ruff: file-ignore[pytest-raises-with-multiple-statements] -- setup mutations must be in the same rollback transaction as the failing projection

from typing import TYPE_CHECKING

import pytest

from sve_carddb.build import create_database
from sve_carddb.build.t1 import compile_build
from sve_carddb.domains.catalog.languages import register_languages
from sve_carddb.domains.products.models import Language

if TYPE_CHECKING:
    from ...support.database_template import DatabaseTemplate


def test_native_alias_validation_rejects_reserved_kind_spoofing(
    t0_database_template: DatabaseTemplate,
) -> None:
    with (
        t0_database_template.copy() as db,
        pytest.raises(ValueError, match="target"),
        db.transaction(),
    ):
        db.insert(
            "vocabulary",
            {
                "kind": "keyword",
                "code": "spoof",
                "label_unit_id": "text",
                "active": True,
            },
        )
        db.insert(
            "search_alias",
            {
                "kind": "keyword",
                "code": "spoof",
                "lang": "ja",
                "text": "Alias",
                "normalized": "alias",
                "normalizer_version": "synthetic",
            },
        )


@pytest.mark.parametrize("column", ["display_name", "fallback_order"])
def test_current_language_registration_preserves_provenance_and_rejects_conflicts(
    column: str,
) -> None:
    with create_database(compile_build()) as db:
        languages = (Language(code="ja", display_name="Japanese", fallback_order=()),)
        with db.transaction():
            register_languages(db, languages)
            register_languages(db, languages)
            db.update(
                "language",
                {"code": "ja"},
                {"origin": "project", "low_confidence": True},
            )
            register_languages(db, languages)
        before = db.rows("language")
        assert before[0].values["origin"] == "project"
        assert before[0].values["low_confidence"] is True
        changed = languages[0].model_copy(
            update={column: "Different" if column == "display_name" else ("en",)}
        )
        with (
            pytest.raises(ValueError, match=r"^Conflicting language configuration$"),
            db.transaction(),
        ):
            register_languages(db, (changed,))
        assert db.rows("language") == before


def language(code: str, *fallback: str) -> Language:
    return Language(code=code, fallback_order=fallback, display_name="Synthetic")


@pytest.mark.parametrize(
    ("languages", "message"),
    [
        ((language("en", "en"),), "Invalid language fallback closure"),
        ((language("en", "fr"),), "Invalid language fallback closure"),
        ((language("en"), language("en")), "Duplicate language configuration"),
        (
            (language("zh-Hant", "en"), language("en", "zh-Hant")),
            "Japanese/English UI cannot fall back to Traditional Chinese",
        ),
    ],
)
def test_language_registration_rejects_invalid_closure_and_duplicates(
    languages: tuple[Language, ...], message: str
) -> None:
    with create_database(compile_build()) as db:
        with pytest.raises(ValueError, match=f"^{message}$"), db.transaction():
            register_languages(db, languages)
        assert not db.rows("language")
