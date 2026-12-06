"""Resolve isolated benchmark stack samples and aggregate allocation counts by call path."""

import argparse
import json
import subprocess
from collections import Counter
from pathlib import Path


def resolve(binary: Path, addresses: set[str]) -> dict[str, list[str]]:
    """Resolve a unique set of PCs from the executable, retaining inlined functions."""
    result = subprocess.run(
        ["addr2line", "-a", "-C", "-f", "-i", "-e", str(binary)],
        input="".join(f"{address}\n" for address in sorted(addresses)),
        text=True,
        capture_output=True,
        check=True,
    )
    symbols: dict[str, list[str]] = {}
    lines = iter(result.stdout.splitlines())
    for line in lines:
        if line.startswith("0x"):
            frames: list[str] = []
            symbols[f"{int(line, 16):x}"] = frames
        else:
            frames.extend((line, next(lines)))
    return symbols


def category(stack: str) -> str:
    """Use prioritized stack matches so a sample counts once."""
    groups = (
        (
            "whole_game_copy",
            (
                "game::Game as core::clone::Clone",
                "drop_in_place<sve_engine::game::Game",
                "drop_glue::<sve_engine::game::Game",
            ),
        ),
        (
            "event_journal",
            (
                "::player::events::",
                "::game::events::",
                "::battle::events::",
                "EventFeed::",
                "Game::emit",
                "publish_player_events",
            ),
        ),
        (
            "knowledge",
            ("::game::knowledge::", "PublishedKnowledge", "card_state_visible"),
        ),
        (
            "candidate_generation",
            ("player_main_actions", "main_question", "::policy::candidates::"),
        ),
        (
            "dsl_continuation",
            (
                "::game::internal::card::",
                "::Execution::",
                "resume_internal",
                "internal_run",
            ),
        ),
        (
            "seat_observation",
            ("::player::observation::", "Game::observe", "::battle::observation::"),
        ),
        ("host_publication", ("::battle_host::", "LocalSession::")),
        (
            "hypothetical_root",
            ("Game::hypothetical", "Stop::speculate", "::player::speculation::"),
        ),
        ("driver_or_other_rules", ("sve_engine::", "sve_selfplay::", "engine::")),
    )
    return next(
        (
            name
            for name, patterns in groups
            if any(pattern in stack for pattern in patterns)
        ),
        "unresolved",
    )


def allocation_report(binary: Path, log: Path) -> dict[str, object]:
    """Report exact totals and sampled inclusive paths for one isolated operation."""
    rows = [line.split() for line in log.read_text(encoding="utf-8").splitlines()]
    stacks = [
        row[3:]
        for row in rows
        if row[:2]
        in (["sample", "malloc"], ["sample", "calloc"], ["sample", "aligned"])
    ]
    totals = [
        dict(field.split("=") for field in row[1:])
        for row in rows
        if row[:1] == ["total"]
    ]
    if not totals:
        message = "the trace has no completed measurement regions"
        raise ValueError(message)
    symbols = resolve(binary, {address for stack in stacks for address in stack})
    groups: Counter[str] = Counter()
    paths: Counter[str] = Counter()
    for stack in stacks:
        frames = [symbol for address in stack for symbol in symbols.get(address, [])]
        groups[category("\n".join(frames))] += 1
        callers = tuple(
            name
            for name in frames[::2]
            if any(
                part in name
                for part in (
                    "sve_engine",
                    "sve_battle_host",
                    "sve_selfplay",
                    "engine::",
                )
            )
        )
        paths[" <- ".join(dict.fromkeys(callers[:8])) or "(unresolved)"] += 1
    return {
        "regions": len(totals),
        "new_allocations": [
            sum(int(row[kind]) for kind in ("malloc", "calloc", "aligned"))
            for row in totals
        ],
        "reallocations": [int(row["realloc"]) for row in totals],
        "new_bytes": [
            sum(int(row[f"{kind}_bytes"]) for kind in ("malloc", "calloc", "aligned"))
            for row in totals
        ],
        "realloc_bytes": [int(row["realloc_bytes"]) for row in totals],
        "sampled_new_allocations": len(stacks),
        "samples_by_category": groups.most_common(),
        "top_sampled_paths": paths.most_common(20),
    }


def main() -> None:
    """Run the profiler's symbolization and aggregation step."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("log", type=Path)
    args = parser.parse_args()
    print(json.dumps(allocation_report(args.binary, args.log), indent=2))


if __name__ == "__main__":
    main()
