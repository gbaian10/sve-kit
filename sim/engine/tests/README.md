# Engine integration tests

Run the public-input wrapper from the repository root:

```sh
python3 .github/ci/rust_tests.py
```

The wrapper also supplies `SVE_TEST_BATTLE_PROJECTION`: ephemeral native bytes
from a complete synthetic public export and the verified battle input reader.
The compatibility test loads these bytes into `Catalog` and exercises `Game`
observation and departure characteristics. This fixture does not represent a
real full-catalogue host start.

New current-card scenarios belong under `current_repository/runtime/`. Use its
`game(&initial)` helper so every test in the binary shares the immutable public
inputs and accepted selection. Build a fresh initial position for each game.
Games share the immutable runtime definitions prepared for that accepted selection; their positions, decisions and
ability uses remain independent. Additional `load_internal_card()` calls affect
only that game.
Use `selection()` for full-repository scenarios; it includes engine rule
bindings. Clone the returned selection when constructing a game.

Tests that change source evidence or catalog contents must clone `inputs()` before
editing. Build related variants with `repository::select()` or
`repository::selection_with_rules_from()` so identical, fully checked author inputs share
immutable candidates and exact snapshot records across variants. Every variant still validates its own
snapshot, prototype documents, token closure and rule bindings. Only cache lookup and insertion hold a lock;
variant preparation and game positions can run in parallel.
Keep pointer-identity
rejection tests independent too: a fresh equivalent catalog is intentionally a
different accepted selection. Never put mutable game state in a shared fixture.

A helper with unchanged custom inputs should keep its `SelectedEffects` in a
`OnceLock` and clone that selection for each initial position. Different source
mutations require independent selections. Do not build a complete selection
inside a parameter loop when only the position changes.

Pure lowering tests reuse `lowerer()` in their test module. The current-selection
and historical-regression catalogs remain separate fixtures: restoring historical
prototype programs must never change the current-card selection.

For games built from an accepted current selection, `Game` debug output includes
mutable authority state and the addresses of shared immutable definitions. This
keeps rollback comparisons small as the repository selection grows. Ordinary
games retain full definitions so save round trips remain comparable. Inspect an
individual catalog or candidate directly when its full definition is needed.
