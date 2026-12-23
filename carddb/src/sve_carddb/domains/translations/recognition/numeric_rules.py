"""Classify numeric contexts and veto ambiguous suffixes."""

import re
from typing import TYPE_CHECKING

if TYPE_CHECKING:
    from sve_carddb.domains.translations.recognition.models import NumericRule

RECOVERY_PENDING = "numeric_recovery_amount_requires_review"
ORDINAL_PENDING = "numeric_ordinal_requires_review"
RECOVERY = re.compile(r"^\u56de\u5fa9")
ORDINAL = re.compile(r"^(?:\u679a|\u4f53|\u70b9|\u56de|\u30bf\u30fc\u30f3|PP)\u76ee")

NUMERIC_SUFFIX = re.compile(
    r"^(?:(?P<suffix_unit_cards>枚(?!目))|(?P<suffix_unit_entities>体(?!目))|"
    r"(?P<suffix_unit_points>点(?!目))|(?P<suffix_unit_times>回(?![復目]))|"
    r"(?P<suffix_unit_turns>ターン(?!目))|(?P<suffix_unit_pp>PP(?!目)))(?![A-Za-z0-9_])"
)
NUMERIC_PREFIX = re.compile(
    r"(?:(?P<prefix_field_cost>コスト)|(?P<prefix_field_attack>攻撃力)|"
    r"(?P<prefix_field_health>体力)|(?P<prefix_field_pp>PP)|"
    r"(?P<prefix_field_level>レベル))[=:：]?$"
)
NUMERIC_RULES: tuple[NumericRule, ...] = (
    "suffix_unit_cards",
    "suffix_unit_entities",
    "suffix_unit_points",
    "suffix_unit_times",
    "suffix_unit_turns",
    "suffix_unit_pp",
    "prefix_field_cost",
    "prefix_field_attack",
    "prefix_field_health",
    "prefix_field_pp",
    "prefix_field_level",
)
NUMERIC_RULE_DISABLED = "numeric_rule_disabled"

SIGNS = ("-", "+", "−", "＋", "－")
ASCII_BEFORE = r"[A-Za-z0-9_]$"
ASCII_AFTER = r"^[A-Za-z0-9_]"
RESOURCE_PREFIX_EXCEPTION = "PP"


def excluded(after: str) -> str | None:
    """Veto complete lexical collisions before a suffix rejection could fall back to a prefix."""
    if RECOVERY.match(after):
        return RECOVERY_PENDING
    if ORDINAL.match(after):
        return ORDINAL_PENDING
    return None
