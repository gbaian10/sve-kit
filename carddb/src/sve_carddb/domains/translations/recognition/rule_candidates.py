"""Closed, opt-in recognition rules with finite lexical conditions."""

from dataclasses import dataclass

from sve_carddb.domains.translations.recognition.explicit_rules import EXPLICIT
from sve_carddb.domains.translations.recognition.keyword_aliases import KEYWORD_ALIASES
from sve_carddb.domains.translations.recognition.signed_contexts import SIGNED_CONTEXTS

VERSION = "parameter-rule-candidates-v1"
SUFFIXES = {
    "suffix_damage_amount": r"^ダメージ(?![A-Za-z0-9_])",
    "suffix_recovery_amount": r"^回復(?![A-Za-z0-9_])",
    "suffix_ordinal_cards": r"^枚目(?![A-Za-z0-9_])",
    "suffix_ordinal_times": r"^回目(?![A-Za-z0-9_])",
    "suffix_ordinal_turns": r"^ターン目(?![A-Za-z0-9_])",
    "suffix_unit_items": r"^つ(?:チョイス|まで|を|持つ|裏向き|[）)]|以上|につ|の|。)",
}
SIGNED = {
    "prefix_attack_delta": r"\{攻撃力\}[+-]$",
    "prefix_health_delta": r"\{体力\}[+-]$",
    "prefix_cost_delta": r"コストを[+-]$",
}
INTRO_PATTERN = r"(?<![A-Za-z0-9_０-９])[0-9０-９]+つ(?:まで)?チョイス"
LABEL_PATTERN = r"【([0-9０-９]+)】"
KEYWORD_PATTERN = r"【([^【】]+)_$"
MIN_OPTIONS = 2
STAT_CATEGORIES = {"term:stat.attack": "rule_term", "term:stat.health": "rule_term"}


@dataclass(frozen=True)
class Rule:
    id: str
    role: str
    reason: str
    targets: tuple[str, ...] = ()


RULES: tuple[Rule, ...] = (
    Rule(
        "bracket_keyword_reference",
        "keyword_reference",
        "keyword_role_requires_review",
    ),
    Rule(
        "suffix_damage_amount",
        "damage_amount",
        "numeric_role_requires_review",
    ),
    Rule(
        "suffix_recovery_amount",
        "recovery_amount",
        "numeric_recovery_amount_requires_review",
    ),
    Rule(
        "suffix_ordinal_cards",
        "card_ordinal",
        "numeric_ordinal_requires_review",
    ),
    Rule(
        "suffix_ordinal_times",
        "repetition_ordinal",
        "numeric_ordinal_requires_review",
    ),
    Rule(
        "suffix_ordinal_turns",
        "turn_ordinal",
        "numeric_ordinal_requires_review",
    ),
    Rule(
        "suffix_unit_items",
        "item_quantity",
        "numeric_role_requires_review",
    ),
    Rule(
        "bracket_choice_index",
        "choice_ordinal",
        "numeric_role_requires_review",
    ),
    Rule(
        "prefix_attack_delta",
        "attack_delta_magnitude",
        "signed_numeric_requires_review",
        ("term:stat.attack",),
    ),
    Rule(
        "prefix_health_delta",
        "health_delta_magnitude",
        "signed_numeric_requires_review",
        ("term:stat.health",),
    ),
    Rule(
        "prefix_cost_delta",
        "cost_delta_magnitude",
        "signed_numeric_requires_review",
    ),
    Rule(
        "keyword_threshold_combo",
        "combo_threshold",
        "numeric_identifier_requires_review",
        ("term:ability.combo",),
    ),
    Rule(
        "keyword_threshold_lesson",
        "lesson_threshold",
        "numeric_identifier_requires_review",
        ("term:ability.lesson",),
    ),
    Rule(
        "keyword_threshold_necrocharge",
        "necrocharge_threshold",
        "numeric_identifier_requires_review",
        ("term:ability.necrocharge",),
    ),
    Rule(
        "keyword_threshold_spell_chain",
        "spell_chain_threshold",
        "numeric_identifier_requires_review",
        ("term:ability.spell_chain",),
    ),
    Rule(
        "braced_stat_reference",
        "stat_marker_reference",
        "term_role_requires_review",
        ("term:stat.attack", "term:stat.health"),
    ),
    Rule(
        "braced_ability_reference",
        "ability_marker_reference",
        "term_role_requires_review",
        (
            "term:ability.fanfare",
            "term:ability.activation",
            "term:ability.last_words",
            "term:ability.feed",
            "term:ability.union_burst",
            "term:ability.quick",
            "term:ability.possession",
            "term:ability.advance_activation",
        ),
    ),
    Rule(
        "braced_action_engage_reference",
        "action_marker_reference",
        "term_role_requires_review",
        ("term:action.engage",),
    ),
)
RULES += tuple(
    Rule(
        identifier,
        spec.role,
        "numeric_role_requires_review",
    )
    for identifier, spec in EXPLICIT.items()
)
RULES += tuple(
    Rule(
        identifier,
        spec.role,
        "signed_numeric_requires_review",
        (spec.target,) if spec.target else (),
    )
    for identifier, spec in SIGNED_CONTEXTS.items()
)
RULES += tuple(
    Rule(
        identifier,
        alias.role,
        "numeric_identifier_requires_review",
        (alias.target,),
    )
    for identifier, alias in KEYWORD_ALIASES.items()
)
BY_ID = {rule.id: rule for rule in RULES}


def selection(enabled: tuple[str, ...]) -> tuple[str, ...]:
    """An explicit switch selects only the named rules."""
    if len(enabled) != len(set(enabled)):
        raise ValueError("Candidate rule selection must be unique")
    if any(rule not in BY_ID for rule in enabled):
        raise ValueError("Candidate rule selection contains an unknown rule")
    return tuple(sorted(enabled))
