"""Share immutable effect authoring resources for the pytest session."""

from pathlib import Path

import pytest

from sve_carddb.domains.effects.author_inputs import AuthorSchemas


@pytest.fixture(scope="session")
def schemas() -> AuthorSchemas:
    return AuthorSchemas(Path(__file__).resolve().parents[4] / "dsl")
