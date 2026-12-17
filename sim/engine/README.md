# Rules engine

Card facts come from the versioned card database snapshot. The engine uses one
`Game` and authority state for typed effects and shared rules.

- The typed path reads the complete accepted author selection from
  `authored/rules/author-effects/` and named `effect-bodies/`. DSL Schemas, the
  Python reader, Rust `ExpandedLowerer`, typed IR and runtime admission exist;
  syntax validation alone does not establish execution support.
  `Catalog::from_current_selection` and `Game::from_selected_effects` admit current
  whole cards. See [the author contract](../../docs/dsl/author-contract-1.0.md).

The shared rule exam runs on the typed path: `TypedAdapter` plays both seats
through the player interface only, and `sim/engine/tests/typed_exam.rs` compares the
result with [tests/engine/typed-known-results.yaml](../../tests/engine/typed-known-results.yaml).
See [engine status](../../docs/sim/engine-status.md#驗證方式) for the list rules.

The player match interface, replay and assist use the typed path. Draw, movement,
combat, turn and terminal primitives called by typed execution remain maintained.
AI players act only through the player interface. Enduring boundaries are in
[engine status](../../docs/sim/engine-status.md).

`ir/wellformed.rs` checks lowered programs before execution admission. Scope,
instruction, decision and receipt IDs are unique; a binding is identified by its
scope and slot and is never redeclared with another type. Every use must be
dominated by its declaration, including in branches that do not run. `sequence`
and `if` children export no bindings or receipts, and sibling branches cannot read
each other. Each-object elements stay inside their body; each-player stage outputs
flow only to later stages for the same player. Simultaneous members share the
environment after the batch's choices but not each other's results. Repeat exports
name receipts local to the body, and instructions guarded by a precondition export
no new bindings.

Tests use synthetic cards for boundaries and a fresh projection of the pinned JP
batch for the shared suites. The wrapper generates that input, replaces any inherited
`SVE_TEST_SNAPSHOT`, runs the complete workspace, and deletes the temporary file.
Project and fork CI run the same tests with the same 90% line coverage gate;
no private checkout is required. Direct Cargo card tests fail when generated input
is missing or has the wrong pin; they never return early or skip.

```bash
cargo clippy --locked --workspace --all-targets -- -D warnings
python3 .github/ci/rust_tests.py
```

Mutation tests use the same wrapper through the manual `cargo-mutants` hook.

Pending choices include each legal parameter combination, and resolution events
follow effect completion and removal from the resolution zone. Remaining engine
errors and open questions are tracked in
[the engine tracking issue](https://github.com/gbaian10/sve-kit/issues/478).

The [keyword registry](../../authored/rules/keyword-registry.yaml) supplies
battle rule names, including counter names and aliases. The engine verifies
resolved face and rules-name IDs against the SHA-256 of the exact snapshot.
See [engine rule identities](../../docs/dsl/engine-rules-1.md).

Player setup may provide `title_code`. Frozen runner title labels resolve through
the validated anchor index derived from the same generated JP input; a supplied code and label must agree. Empty
capabilities are registered explicitly; unknown titles fail closed. Capabilities
apply only to title construction. Resource costs match current effective names,
including valid aliases, against resolved roles. The EX-to-banish counter uses
only the single rules name after movement, without aliases.

`Catalog::from_fixture_documents` loads synthetic cards from snapshot facts and
fixture metadata. `Catalog::from_fixture_documents_with_rules` also binds rules. A rule that requires an unbound role returns
`Unsupported`. Bound loaders reject missing roles/templates and inconsistent
references before execution. The resolved input background and required player
codes are saved with the serialized `Game`; missing fields fail
rather than restoring empty defaults. Restore uses that saved background. This
does not provide cross-version migration, `save/2`, or server input authorization.

`Catalog::from_current_selection` consumes the complete accepted author selection.
`Game::from_selected_effects` resolves its permanent face identities against the
snapshot's source text hashes and admits every current whole card before returning
a game. Replacing the catalogue or any candidate after selection
rejects the whole construction. Missing, ambiguous or unsupported cards reject the entire construction. Source proof stays inside the
authority, including after departure. Loaded internal cards still reject saves;
this entry does not publish capabilities or grant use qualification.

The default `runner` feature enables the evaluation adapters and test
drivers including `internal_rule_action` and the seat
packets `View::P1`/`View::P2`. Hosts build without it and use the player interface;
referee reads (`projection(View::Referee)`, `query`) stay available. The
browser host builds for `wasm32-unknown-unknown` with `--no-default-features` and
loads the snapshot's published programs.

New games use `chacha12-sha256-rand09-v1`:
`ChaCha12Rng` from rand_chacha 0.10.0, with rand 0.10.3's unbiased range sampler
and slice shuffle. These versions are pinned because sampling is part of the
authoritative sequence. The seed is SHA-256 of the bytes
`sve-engine/chacha12-sha256-rand09-v1\0` followed by the exact UTF-8 seed string;
the stream and word position start at zero. Future sequence changes need a new
algorithm name and must retain readers for previous algorithms.

Trusted saves retain the algorithm, seed, stream and complete word position.
The 68-bit word position is encoded as `[low_u64, high_u64]` so JSON round trips
do not truncate it. Player packets contain none of this private RNG state.
Scripted random outcomes still take precedence and do not consume that stream.

RNG objects must include the known algorithm name; numeric states and objects
without an algorithm are rejected. No legacy RNG or seed reconstruction path is
retained: the handwritten generator was never deployed and has no real saves.
Trusted `Game` serialization is unchanged; this does not add
general save migration or untrusted-input authorization.
