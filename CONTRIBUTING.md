# Contributing

Thanks for your interest in sve-kit! Contributions of any size are welcome.

This project is maintained by one person in Taiwan, so most design documents are in
Traditional Chinese. **Language is not a barrier:** issues, pull request discussions and
questions can be in any language, machine translation is fine, and if a Chinese design doc
is unclear, just ask in an issue. Conventions for code and docs are listed under [Languages](#languages).

## Ways to contribute

Use the [issue forms](https://github.com/gbaian10/sve-kit/issues/new/choose) to
report card data, mapping, translation or rule problems, or suggest features.
You do not need to write code, and any language is welcome. Include the card
number, region and official source URL where relevant.

For data contribution formats, see [authored layout](docs/schema/domains/authored-layout.md).

## Contribution licenses and sources

- Material you intentionally submit for inclusion through a PR or issue uses its
  destination path's terms in [LICENSING.md](LICENSING.md). Your own translation
  contributions use CC0; rights in the official source text remain unchanged.
  You offer only rights you hold and can grant. No separate copyright assignment,
  CLA or DCO sign-off is required.
- Distinguish your own suggestions from official or community wording. Cite the
  source and its date or version where known. Official SVE Japanese and English
  card wording may be included in Git; card images and audio remain excluded.
  This decision does not extend to original inputs from other games such as SV1
  or Worlds Beyond. Link to other third-party sources instead of copying their
  contents; neither a source link nor this repository policy grants permission
  to relicense official or third-party material.

## Parsed card inputs

The reviewed Japanese and English SVE baseline is stored in `card-data/`, with
a generator and validator. Offline builds read these admitted inputs directly. Follow the
[parsed-input contract](docs/schema/ingest/parsed-card-inputs.md) for generation,
fixed card-number ranges and validation against the previous data tree. Keep raw
archives and old observations: parsing is reproducible only from preserved sources,
and updating a hash does not authorize replacing reviewed history.
Card JSON contains readable records and minimal source references. Adjacent
`.evidence.json` files hold build evidence with shared tables for repeated values;
the complete reader requires both files and separate immutable batch selections,
while reading card wording needs only the card file.
Generation and the `card-data` CI job validate schema, hashes, closure and history;
the CI job runs when card-data, carddb source/dependencies or its workflow/helpers
change and compares with the PR base tree. A missing base tree fails validation.
Ordinary builds use the trusted reader without repeating those checks. Local data
edits must pass `sve-carddb parsed-cards validate` before building. Offline text and
image-index builds default to parsed inputs; comparison runs explicitly set
`source_mode: "archive"`. Missing parsed inputs never fall back to HTML.
Publishable files contain source URLs and hashes, never archive store names, local
paths, credentials, card images or audio. A data PR must show its file count, byte
sizes, included fields and representative records for maintainer review. Runtime
consumers continue to use versioned snapshots.

## Effect author storage

Edit the format 2 main shards under `authored/rules/author-effects/` and the named
body shards under `authored/rules/effect-bodies/`. Use `admission: light` for rare effects or `shared` for a reusable body; equivalent
wordings may share a body without a source adapter. Run relevant game behaviour
tests. Three distinct game cards prompt one shared-body review; reprints do not
increase that count. Common bodies receive one review, while long-tail effects
using supported mechanisms can merge after tests and be sampled later.
Authoring no longer requires machine anchors, SHA pins, prototype baseline bytes
or a qualification database. Whole-card coverage, permanent identity, schema and
runtime support checks remain mandatory. See the
[authoring commands](docs/dsl/authoring-tools.md).

## Languages

| What                               | Language                                    |
| ---------------------------------- | ------------------------------------------- |
| Issues and pull request discussion | **Any language is welcome**                 |
| Code, identifiers, code comments   | English                                     |
| Commit messages                    | Any language (the format below is required) |
| ADRs and design docs in `docs/`    | Traditional Chinese for now                 |
| README                             | English                                     |

## Commit messages

The format is checked locally by the commitizen commit-msg hook and in CI for the pull request title
(a squash merge uses it as the commit title). CI requires the gitmoji; locally the gitmojify hook
adds it for you. Messages that start with `Merge`, `Revert`, `Pull request`, `fixup!`, `squash!` or
`amend!` are let through unchecked. The scope is optional:

```text
<gitmoji> <type>(<scope>): <description>
<gitmoji> <type>: <description>
```

```text
✨ feat(carddb): add Japanese card list crawler
🐛 fix(web): 修正長按選單
📝 docs: 新增 ADR 0001
```

Use the component as the scope, so `git log --grep '(carddb)'` shows one component's history:

| Scope                 | Component                                    |
| --------------------- | -------------------------------------------- |
| `carddb`              | Card data pipeline                           |
| `authored`            | Human-maintained data                        |
| `dsl`                 | Effect DSL schema                            |
| `sim/battle-contract` | Battle wire contract                         |
| `sim/engine`          | Rules engine                                 |
| `sim/server`          | Game server                                  |
| `web`                 | Web client                                   |
| `docs`                | ADRs and design docs                         |
| _(none)_              | CI, tools, top-level docs (`ci` issue label) |

Keep one component per commit so its scope identifies the affected component in Git history.
Write the description and body in one natural language; do not repeat the same text in two languages.
The gitmoji, type and scope are fixed tokens and do not count.

### Trailers

Credit authors and reviewers in the PR description so their contributions can be
recorded in the squash commit. Use `Acked-by` only when the maintainer personally
approved that change. See [AGENTS.md](AGENTS.md) for automated contribution and
review procedures.

## Release versions

The maintainer selects release versions independently of commit scopes. Website releases use
`web-<YY.M.D>` by the release date in `Asia/Taipei`. `sve-carddb` releases use `carddb-v<X.Y.Z>`.
The snapshot format version follows the transport contract, and each export gets its own data version.
See the [release rules](docs/operations/releases.md) for version selection, tag stability and deployment.

## Coding standards

Reviewers apply this section to every pull request and flag overengineering as a finding.
Tools enforce formatting, lint, types and the commit format.

### Design

- Prefer deep modules: a small interface over substantial behaviour. Merge modules
  that only forward calls to each other.
- Nothing has shipped yet: replace an old format or algorithm outright and regenerate
  its fixtures, without a compatibility path.
- The project has one maintainer on one machine. Add locks, ledgers, receipts, replay
  or extra verification layers only for a stated requirement the maintainer agreed to.
- When proposing validation, checks, schema fields or tests, state the time, memory, review and maintenance costs,
  the concrete failure they prevent and its likelihood. If costs are high and the failure is unlikely, check
  only what changed, check periodically or before release, or omit the check.
- Before implementing performance changes, data migrations or algorithm fixes, run a quick prototype on about 1%
  of real data without requiring lint or tests, measure time and peak memory, and extrapolate to the full dataset.
  Report the sample size and extrapolation method, and adjust course if the estimate is impractical.
- Keep one-off migration and conversion scripts out of the repository.
- Manage dependencies through package managers and lockfiles rather than assuming
  the maintainer's system library versions. Pass machine-specific paths and host
  names through configuration.
- Linux is currently supported for development, tests and builds. macOS work is
  deferred to [#315](https://github.com/gbaian10/sve-kit/issues/315); Windows is
  unsupported, with known blockers recorded in [#316](https://github.com/gbaian10/sve-kit/issues/316).
  This does not limit the platforms of Web users.

### Names and interfaces

- One name, one meaning: do not import a type under the name of a different type
  (for example `SourceRegion as Region`).
- Import only public names from another module; make a helper public before reusing it.

### Schema and contracts

Add fields to data and YAML schemas only when current code uses them.
Snapshot wire changes must pass the [format lock check](docs/schema/export/snapshot-contract.md#格式指紋鎖定): update the lock in the same PR while unfrozen, or bump the format under [transport §1.1](docs/schema/export/snapshot-transport.md#11-版本與相容判斷) once frozen.

### Tests

- Test behaviour through the public interface. A test that restates the
  implementation (copied constants, private call order or counts, source text) is a defect.
- Prioritize realistic cases and regressions that have occurred.
- Do not mock the code under test.
- Build expensive setup once. Anything that loads the real repository (author set,
  public profile, catalog, build database or real-current results) is a session-scoped
  fixture shared by every test that needs it; tests copy before they write.
- Keep one real-data end-to-end test per behaviour. Rejection paths, edge cases and
  parameter combinations use the smallest synthetic input that shows them; never
  parametrize a full-repository run.
- Do not add getters, seams or evidence files just for tests. Test each code path
  once; leave other variants of the same path untested.
- Exception: keep confidentiality negative assertions (output contains no private
  data, private state cannot be read). Coverage cannot show what makes them unique.
- CI fails any test whose setup, call and teardown together exceed 30 seconds
  (`SVE_TEST_TIME_LIMIT` overrides the limit); local runs warn instead. An exception
  requires `@pytest.mark.slow(reason="concrete reason")`. Shared preparation is
  counted only for its first consumer. For an expensive shared fixture, put
  `@slow_fixture(reason="concrete reason")` below `@pytest.fixture(scope="session")`
  (import it from `tests.support.time_budget`); its setup and finalizers are exempt
  from the consumer's budget. Empty or missing reasons are errors. Record the
  touched files' pytest time and explain remaining slow tests in the PR.
- Architecture boundary, fresh-import and isolation tests are deliberate structural
  checks. A new boundary rule comes with a negative case that proves it fails.
- Never print official card wording in test output.

### Comments

AI-generated code tends to over-comment. Keep comments few and short:

- Explain **why**, not what — the code already says what it does.
- Comment only where a reader would otherwise get it wrong.
- One or two lines at most. Longer background belongs in an ADR; reference it by number.
- Do not restate the function body or write comments like "call X here".

```python
# Evolution swaps base stats without a stat-change event; only super evolution's +1 counts (see ADR-0008).
```

### Documentation

- Use [the project glossary](GLOSSARY.md) for project-specific names. Resolve
  new or renamed terms there first: one or two sentences, rejected aliases, no
  implementation details; group related terms naturally.
- Write an ADR only for a hard-to-reverse decision with a surprising rationale and
  a real trade-off. Use one decision and a short context/decision/reason paragraph;
  optional sections must add useful information. See [the ADR index](docs/adr/README.md)
  for numbering and supersession. Put contracts in `docs/schema/` or `docs/dsl/`,
  and progress, scheduling and open questions in issues or milestones.

- For new DSL syntax, update the schema and tests. Edit `docs/dsl/` only when
  semantic rules change.
- Verify references to implemented modules, classes, files and commands; label
  planned ones explicitly.
- Keep claims about current behaviour within what the tests guarantee. Distinguish
  design requirements from implemented guarantees.

### Choosing libraries

Use the standard library or a maintained, mature package for general-purpose
parsers, schema validation, signatures, locks, queues and CLI plumbing. Keep
project-specific rules at the package boundary rather than writing a parser or
reimplementing those general-purpose facilities. Avoiding a dependency is not
itself a reason to write a replacement.

Record only the license, Linux and macOS support, required behavior, performance
and size, and maintenance status when choosing a library. If available libraries
cannot meet the requirements, document the specific gaps for review. Add a new
dependency in a small dependency-only PR before integrating it into application
code.

## Lint and types

Ruff checks Python on commit and in CI using the nearest project configuration.
The empty `[tool.ruff]` table in the root `pyproject.toml` gives other directories Ruff's defaults.
Mypy strict is the type-checking gate in CI and runs locally before push.
Type hints are required. pyright strict is an optional local check (a manual hook, not run in CI,
because it bundles a large Node.js runtime); run it when you like and fix what it reports as you go:

```bash
prek run --hook-stage manual pyright   # carddb and tools/schema-er
```

Follow the rules; if a rule is wrong for the whole project, propose changing the config
instead of silencing it everywhere.

When a rule must be silenced, use rule **names** (not codes) and give the reason:

```python
x = random.random()  # ruff: ignore[suspicious-non-cryptographic-random-usage] -- timing jitter
```

```python
# ruff: file-ignore[magic-value-comparison] -- parser tests compare literal page values
```

- One line: `# ruff: ignore[...]` at the end of that line
- A whole file (the same rule repeated many times): `# ruff: file-ignore[...]` at the top
- The old `# noqa` form is rejected by the linter

Rust: clippy runs on every commit with `-D warnings` and every group on, including
`restriction`; the few lints that contradict each other are allowed in `Cargo.toml` with
the reason. The toolchain version is pinned in `rust-toolchain.toml`. Silence a lint with `#[expect]` and a reason;
use `#[allow]` only when the lint does not fire everywhere the attribute applies:

```rust
#[expect(clippy::unnecessary_wraps, reason = "scripts mix steps with engine errors")]
```

## What goes into git

- **In:** code, shared human-written data (`authored/`), formal docs (`docs/`),
  reviewed parsed card inputs (`card-data/`, the explicit reproducible-data exception),
  and permitted official SVE Japanese/English test fixtures.
- **Out:** regenerable data outside those explicit exceptions (crawl caches, images, audio, build output),
  personal settings, secrets and local notes.
- Files larger than 1 MiB (1024 KiB) are rejected by prek. Split `authored/` data per card set.
  The generated v4 snapshot contract schema is exempt. The `snapshot-format-lock` hook checks it
  against its sources and version lock.

## Setup

Install these tools with their own installers (each is one command; see the linked pages):

| Tool                             | Used for                                                       | Install                                                           |
| -------------------------------- | -------------------------------------------------------------- | ----------------------------------------------------------------- |
| [rustup](https://rustup.rs)      | Rust; the toolchain version is pinned in `rust-toolchain.toml` | `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \| sh` |
| [uv](https://docs.astral.sh/uv/) | Python (`carddb`, `tools/schema-er`)                           | `curl -LsSf https://astral.sh/uv/install.sh \| sh`                |
| [mise](https://mise.jdx.dev)     | Bun, Node.js, prek and shared project environment variables    | `curl https://mise.run \| sh`, then `mise install` in the repo    |

`web` needs both mise and rustup: its scripts generate the battle contract's TypeScript types and
validator from the Rust types in `sim/battle-contract` with cargo, and nothing generated is committed.

mise manages Bun, Node.js and prek versions and shared project environment variables.
Rust and Python toolchains remain managed by rustup and uv; do not add them to
`mise.toml`. Machine-specific paths and secrets stay in ignored `mise.local.toml`
or a private parent-directory mise configuration. No project variable currently
has a repo-level mise default: export roots must be outside the repo, and source
history, backups and image version state need explicit persistent locations.
Do not declare unset variables as empty strings or placeholder paths.

Precedence is explicit CLI option > caller environment > `mise.local.toml` >
private parent configuration > repo default. For future approved repo defaults,
use `{{ env.X | default(value=…) }}` so values from parent mise configuration
survive. Private and local settings use `get_env`, which checks the caller's
OS environment and preserves overrides supplied by a shell or CI:

```toml
[env]
SVE_DATA_DIR = "{{ get_env(name='SVE_DATA_DIR', default='/absolute/local/data') }}"
SVE_EXPORT_DIR = "{{ get_env(name='SVE_EXPORT_DIR', default='/absolute/local/export') }}"
SVE_CARDDB_PRIVATE_DIR = "{{ get_env(name='SVE_CARDDB_PRIVATE_DIR', default='/absolute/local/carddb-private') }}"
```

These paths are examples; replace them in private configuration. An activated
shell can retain old values: restart it or explicitly export updated values after
changing configuration. Empty `SVE_EXPORT_DIR`, `SVE_CARDDB_PRIVATE_DIR` and
`SVE_PREVIEW_DIR` environment values are treated as unset.
Web uses the synthetic fixture for an empty `SVE_EXPORT_DIR` and leaves
`/cdn-preview` unconfigured for an empty `SVE_PREVIEW_DIR`. carddb still requires
an explicit CLI root when its environment value is empty; an empty CLI value is
rejected. Non-empty roots must be absolute paths. Export keeps
its existing resolved-path checks separating public output, private state and
immutable inputs; image production uses a separate persistent private root for `media-state.json` and its backups.
Missing configuration fails only commands that require it. Help, readers and
synthetic tests work without private roots. CI sets its own required values in
workflow steps and does not depend on local mise configuration.

| Variable                                           | Purpose                                                                                                     | Reader                                                                                                     | Required / default                                                                                    |
| -------------------------------------------------- | ----------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------- |
| `SVE_DATA_DIR`                                     | Latest source cache and manifest                                                                            | carddb crawler and manifest commands                                                                       | Required for live-data commands; no default; pytest replaces it with a temporary root                 |
| `SVE_EXPORT_DIR`                                   | Public export root                                                                                          | carddb `snapshot export-offline` (`--preview-dir`), publish `snapshot upload` (`--export-dir`), Web `/cdn` | Export/snapshot upload require CLI or env; no default; Web uses synthetic fixture when unset or empty |
| `SVE_CARDDB_PRIVATE_DIR`                           | Text inputs and reports                                                                                     | carddb `snapshot export-offline` (`--private-dir`)                                                         | CLI or env required; no default; recipe and `--bundle-dir` remain explicit                            |
| `SVE_PREVIEW_DIR`                                  | Optional second local snapshot root                                                                         | Web `/cdn-preview`                                                                                         | Optional; no default; unset or empty leaves the root unconfigured; exporter uses `SVE_EXPORT_DIR`     |
| `SVE_ARCHIVE_ROOT`                                 | Immutable source store                                                                                      | carddb archive operations                                                                                  | Required when using archive configuration; no default                                                 |
| `SVE_ARCHIVE_STORE_ID`                             | Archive store identity                                                                                      | carddb archive operations                                                                                  | Required by configured archive operations; no default                                                 |
| `SVE_ARCHIVE_BACKUP_ROOT`                          | Immutable source backup                                                                                     | carddb seal/backup operations                                                                              | Required as applicable; no default                                                                    |
| `SVE_ARCHIVE_RESTORE_ROOT`                         | Restore-check destination                                                                                   | carddb restore-check                                                                                       | Required as applicable; no default                                                                    |
| `SVE_EXTRA_ROOTS`                                  | Symlink target allowlist for crawler reads/writes (`os.pathsep` separated; new-only writes reject symlinks) | carddb crawl and manifest check                                                                            | Optional; Settings defaults to no extra roots                                                         |
| `SVE_INTERVAL`                                     | HTTP request interval                                                                                       | carddb `ingest.config.Settings`                                                                            | Optional; 2.5 seconds, minimum 2                                                                      |
| `SVE_JITTER`                                       | HTTP request jitter                                                                                         | carddb `ingest.config.Settings`                                                                            | Optional; 0.5 seconds, non-negative                                                                   |
| `SVE_TIMEOUT`                                      | HTTP timeout                                                                                                | carddb `ingest.config.Settings`                                                                            | Optional; 30 seconds, positive                                                                        |
| `SVE_USER_AGENT`                                   | Browser User-Agent                                                                                          | carddb `ingest.config.Settings`                                                                            | Optional; existing browser UA                                                                         |
| `SVE_BREAKER_THRESHOLD`                            | HTTP circuit breaker threshold                                                                              | carddb `ingest.config.Settings`                                                                            | Optional; 5, positive integer                                                                         |
| `SVE_TEST_SNAPSHOT`                                | Generated temporary JP test JSONL                                                                           | Rust card tests                                                                                            | Set by `.github/ci/rust_tests.py`; direct Cargo tests fail if it is missing                           |
| `SVE_R2_ACCESS_KEY_ID`, `SVE_R2_SECRET_ACCESS_KEY` | R2 credentials                                                                                              | publish upload/remote GC SDK                                                                               | Required for remote execution only; no default; keep secrets outside the repo                         |
| `R2_ACCOUNT_ID`, `R2_DEV_BUCKET`                   | R2 account and target bucket                                                                                | publish upload/remote GC                                                                                   | Execution requires CLI or env; no default                                                             |
| `SVE_PREVIEW_CONFIGURED`                           | Browser preview-root flag                                                                                   | Vite → Web UI                                                                                              | Derived by Vite; do not configure manually                                                            |
| `SVE_VOICE_ORIGIN`                                 | Planned voice source selection                                                                              | No implemented reader (build-db design only)                                                               | Unimplemented; no default                                                                             |

`SVE_CDN_DIR` has been replaced by `SVE_EXPORT_DIR`. HTTP tuning defaults and
validation stay in carddb `ingest.config.Settings`, rather than being duplicated in mise.
Local paths and R2 credentials must never be injected into browser code.

Then:

```bash
uv sync --all-packages --all-groups
cargo install --locked cargo-deny cargo-machete cargo-llvm-cov cargo-mutants
```

The carddb member defaults include the `cli` group. Standalone installs that
run `sve-carddb` commands use the `sve-carddb[cli]` extra. The base package
supports the [Python snapshot reader](docs/schema/export/read-api.md).

To install prek separately from mise, use `uv tool install prek`.
Run `prek install` if Git does not already run prek through global hooks.

The Git hooks run the quick checks on every commit and push. `pytest`, `cargo-test` and `web-test`
are manual hooks, because a full run takes minutes; CI runs each of them when a pull request changes
that component or a shared input. The Python manual hook enforces 90% combined line and branch
coverage; Rust tests enforce 90% line coverage for both project and fork PRs.
Python project and fork PRs use the same complete test scope and 90% combined line and branch threshold.
publish has its own 92% combined line and branch coverage gate, including fork PRs,
and requires no private test data.
Direct `pytest` runs do not enable coverage, so you can run selected files or tests without the
full-suite gate; use the Python manual hook for the complete coverage check.
Web tests enforce 85% branch coverage (`coverage.thresholds` in `web/vite.config.ts`) when CI runs
Vitest with `--coverage`; local `vitest` runs do not enable it.

carddb and publish tests each use their own session-wide isolation guard. It supplies a temporary
`SVE_DATA_DIR` and requires file-backed SQLite databases and source writes to stay
under the pytest temporary root, including resolved symlink targets. An unset or
non-temporary `SVE_DATA_DIR` is rejected before data I/O. Each xdist worker permits
the shared pytest run root for immutable fixture templates. Standard-library
temporary directories also use this isolated root, rather than the ambient system
temporary directory. SQLite in-memory
databases, coverage data files and Python bytecode caches remain available;
these artifact exceptions do not permit arbitrary manifest files outside the
temporary root. Bytecode caches under any `__pycache__` directory are allowed,
including importlib's temporary `.pyc.<id>` files, so a first import of a standard
library or dependency module can populate its cache.

Use `httpx.MockTransport` or a localhost fake server. Default HTTP transports
reject external URLs before DNS, and a Python audit hook also rejects external
DNS, TCP and UDP operations. The audit hook and HTTP patches belong to the test
session, so an individual test's `monkeypatch.undo()` cannot remove them. The
guard checks both UDP `sendto` and `sendmsg`; filesystem Unix sockets are allowed
only under the pytest temporary root, including at bind time. Abstract Unix
socket addresses are outside the supported scope. Do not modify the session
guard's private state or remove its session patches.

Known limits: SQLite `ATTACH` and `VACUUM INTO` bypass the connection audit;
`os.mkfifo` has no covered audit event; and an `open` audit event omits `dir_fd`,
so relative open paths are checked against the current working directory.
Tests must not use these operations to access paths outside the temporary root.
Already-open file descriptors are not revalidated for each write. The
guard covers Python I/O in each pytest worker; it is not an operating-system
sandbox for subprocesses. Existing Git fixture subprocesses operate offline on
synthetic repositories. Do not add tests that invoke external network tools.

carddb tests follow the source layers under `carddb/tests/`: `core`, `contracts`,
`ingest`, `parse`, `build`, `domains/<domain>`, `images`, `export` and `workflows`.
Cross-layer boundary and isolation checks live in `architecture`; shared fixtures,
fake sites and pytest plugins live in `support`. The root `conftest.py` registers
session fixtures and plugins for all layers. Pinned and synthetic fixture files stay
in `fixtures`.

Layer directions in carddb and publish are enforced by
`carddb/tests/architecture/test_core_boundary.py`,
`carddb/tests/architecture/test_contracts_boundary.py`,
`carddb/tests/architecture/test_pipeline_boundaries.py`,
`carddb/tests/architecture/test_module_imports.py` and
`publish/tests/test_import_boundary.py`; those tests are the authority.

Run them yourself when you change the code they cover:

```bash
prek run --hook-stage manual pytest-publish # publish tests with a separate 92% gate
prek run --hook-stage manual pytest       # carddb tests with the 90% combined line/branch gate
prek run --hook-stage manual cargo-test   # engine tests with the 90% line-coverage gate
prek run --hook-stage manual web-test     # web Vitest (CI runs test:prepared after generation)
```

### CI tests and summaries

CI keeps the existing component jobs and the required `ci-ok` gate. The `python` and `rust`
jobs run the component's hooks (and the publish tests). The single `python-tests` job runs
carddb pytest with its 90% combined line and branch coverage gate, `--durations=30` and JUnit.
Grouping tests by file lets each worker reuse expensive fixtures, and independent
fresh-interpreter imports can run across workers.

`rust-tests` uses three parallel shards. `.github/ci/rust_tests.py --shard=I/N` lists the
whole workspace, picks names by hash and passes them to libtest with `--exact`.
The Rust shards compile dependencies with `opt-level = 2` (`profile.dev.package."*"`,
which excludes workspace members) to speed up parsing the large public inputs.
Every workspace crate stays unoptimised and instrumented, and the report excludes
dependency sources. Each shard records how many tests it collected and selected.
Its summary fails if any selected test did not report a result. `rust-coverage` checks
that the shards together ran every collected test exactly once. LLVM counts lines per
function, so each shard ships its merged profile, the coverage sections of its test
objects and the exact `llvm-cov export` filter cargo-llvm-cov used
(`.github/ci/rust_coverage.py`). `rust-coverage` requires identical objects and verifies
that llvm-cov reproduces each shard's totals before merging the profiles and applying
the 90% line gate to llvm-cov's own total.

Web CI generates and verifies the battle contract, then restores or builds the WebAssembly
engine for formatting, lint, types, Vitest, dependency checks and the Vite build. The
engine cache holds the generated engine and bindings from a build with no card export.
An exact key covers the Rust and schema inputs, toolchain and wasm-bindgen versions, and
Bun build inputs. A miss saves the build before the later checks run: a PR's save stays in
that PR's scope, and PRs also restore what `main` saved. The separate `engine-wasm` job builds and measures WASM on Rust changes that skip Web CI.
Local manual test hooks run the whole suite at once. The hook ownership table marks direct
steps so prek skips them.

CI uploads carddb, Web and Rust coverage (file names and line hits, no card text) and the
Web bundle size to Codecov. `python-tests` uploads its own coverage report and
`rust-coverage` uploads the merged Rust report. Codecov statuses are informational.
The gates run in the test and coverage steps; a failed or slow upload never fails the job,
and each upload step has its own timeout.
The carddb pytest results go to Codecov Test Analytics only after `.github/ci/junit_public.py` rewrites them:
parameters become a short hash, failure messages and captured output are dropped, because the raw JUnit
can hold card wording. The Web results come from `web/scripts/ci/public-junit-reporter.ts`, which names
a case by a hash of its title and records each Vitest retry as a failed attempt, so tests that pass only on
retry show up as flaky (`--retry=2` hides them from the built-in reports).

Changes to DSL author files, named bodies and their index run `author-data` and the Rust
suite. The focused Python job covers cases that read the checked-in author files. The Rust
input generator also validates the complete author inventory. Changes that also select
the full Python suite get those cases through `python-tests`. The fresh-interpreter
import matrix runs for Python code, dependency, toolchain and CI changes.

Draft pull requests run only the quick checks (repository hooks and the title). Component
jobs are skipped and `ci-ok` fails with a note that tests
were not run. Marking the PR ready for review starts the full run, which decides `ci-ok`.

Repository-wide hooks normally check changed files on pull requests and pushes to `main`.
The gitleaks scan still covers the whole commit range. Changes to shared
hook configuration, workflow/action metadata or Python lock inputs trigger a full scan, as do
schema input deletions or renames. The `full_scan_inputs` list in `.github/workflows/ci.yml`
includes mise, Markdown, EditorConfig, Git attributes, gitleaks, Ruff, Taplo and uv settings.
Other deletions and renames run the link check over all Markdown files.
Python changes run `ruff-check` over all Python files because module changes can affect untouched imports.

Open **Actions → a workflow run → Summary** for test totals, passed/skipped/failed counts,
elapsed time and coverage. Python and Web include the slowest 30 cases and counts/time per
source file. Case times include setup/teardown and overlap under parallel execution; they
are not wall time. Rust reports aggregate test-binary counts/time and build/coverage wall time.
Each Rust shard has its own test summary. `rust-coverage` adds the shard totals and merged coverage.
Rust per-case timings are not collected by the stable libtest reporter.
The **Failed tests** section lists all reported failures regardless of duration. It shows
the repository path and line from the traceback or panic when available, plus a fixed
failure description. The test function, Web case ordinal or Rust libtest path identifies
the case.

Raw test output and JUnit may contain official card wording. They stay in runner temporary
files, are removed after the job and are never uploaded or cached. Each passing Rust shard
passes its coverage profile, the objects' coverage sections (function names, source paths
and counters) and test counts to `rust-coverage` as a one-day workflow artifact. Summaries omit raw failure
messages, assertion operands, captured output, parameter values and arbitrary Web case
descriptions. A missing report is reported explicitly and cannot make a failing test step pass.

Every job uses GitHub-hosted `ubuntu-latest`. **Before merging, the PR must be rebased onto
the latest `main` and its CI must be green**; the ruleset does not enforce this prerequisite,
so the maintainer and merge coordinator must check it.

`CI_PYTEST_WORKERS` is an optional repository variable, default `4`, accepted range `1`–`4`.
CI uses at most four workers for pytest, Cargo and Vitest. Each Rust shard builds the same
binaries because a shared build would add a sequential job and a large artifact to the
critical path. Concurrency cancels older PR runs. Dependency caches are written on `main`
and read by PRs. Each hook cache is restored,
prepared and saved separately to keep prek environments separate by job. Existing mypy data
is carried forward; PR mypy still validates source hashes and checks changed modules,
so a retained cache is never proof that current types passed. Rust target caching remains
enabled: official test data is read at runtime and is not embedded in the compiled tests.
Official test content, raw reports and output are never cached. Checkout explicitly cleans
the workspace so test execution does not depend on a previous job's outputs.

### Official fixtures and fork PRs

The 16 SVE JP/EN parser fixtures are public under `carddb/tests/fixtures/official_jp/`
and `official_en/`. `official-pages.json` retains their original file and field hashes;
`OFFICIAL-SOURCES.md` records provenance and the limits of the curated source pages.
All project and fork runs execute these cases alongside the synthetic boundary tests.

Rust uses a temporary JSONL generated by carddb from the admitted `card-data/` and
the regional batches in `tests/engine/card-input.json`. It contains all current JP
printings and the EN printings of cards with a reviewed absence of JP printings.
The engine applies authored effects, rule names and token selection to the test
catalogue. Update the batch pin explicitly when changing
the test baseline. `.github/ci/rust_tests.py` writes the inputs to a private temporary
folder, replaces any inherited `SVE_TEST_SNAPSHOT`, runs Cargo, and removes the
temporary data. CI always generates them fresh. Locally it first hashes the generator
inputs, including file paths and bytes, directory paths and node kinds (`INPUTS` in
the script: `card-data/`, `authored/`, `dsl/`, the batch pin, `carddb/src/`, the
`carddb/tests/` package with `support/`, `carddb/pyproject.toml`,
`publish/pyproject.toml`, and the workspace `pyproject.toml` and `uv.lock`) and copies a pair generated from identical files and directory
layout instead of generating again. A pair is kept under
`${XDG_CACHE_HOME:-~/.cache}/sve-kit/engine-inputs` (newest 8), only when the inputs
hashed the same before and after generation. A missing
input, unreadable directory, symlink or other nonregular input still fails. Bytecode
cache directories and the hatch-vcs `carddb/src/sve_carddb/_version.py` (written when
uv installs carddb; its version is exposed by the package but not used in the
generated inputs) are ignored. Cache copies, publication and pruning share a local
lock so concurrent worktrees cannot delete a pair while it is copied; generation
and staging copies run outside that lock. Delete that folder to force a fresh
generation when no wrapper is running. Both the manual `cargo-test` hook and the CI
shards use the script. Project and fork PRs run the same complete
workspace with the 90% line coverage gate, without private credentials. Direct
Cargo snapshot tests fail if the generated input is missing; they never skip.

The permanently private repository keeps its old JSONL, 19 original files and full
history; do not delete, publish or rewrite it. Python does not read that repository.
The 16 public SVE fixtures retain their field-level hashes, and synthetic SV1/SVWB
pages exercise the other parser shapes without copying third-party wording.
Project and fork Python runs execute the same public fixtures and synthetic tests
with the complete 90% combined line and branch coverage gate. Generated JSONL,
official test content and raw test logs are not stored in Actions caches or uploaded
as artifacts.

Now and then, and before a release, run the mutation test. Every surviving mutant
is a bug the tests would not notice; add a test, or explain why it cannot change behaviour:

```bash
prek run --hook-stage manual cargo-mutants
```

Run `mise run vulture` for Python dead-code checks, or `mise run vulture:dev`
(tests only) and `mise run vulture:prod` (production only) separately. The pre-push
hook and Python CI job run the combined task. Vulture is a carddb dev dependency managed by its lockfile and Dependabot;
scan settings and whitelist paths live in `carddb/pyproject.toml` under
`[tool.vulture]`. Production scans deliberately exclude
tests so tests cannot keep unused production code alive. Only callables, classes
and imports are reported; data model fields are excluded. Retained candidates live
in `carddb/vulture_whitelist.py`, each with a reason. Vulture matches whitelist
names across modules, so a retained name also hides unrelated definitions with
the same name. Calls from other projects or languages need a whitelist entry
that identifies the caller.

## Keeping tools up to date

| What                                                                | How it is updated                                                                                   |
| ------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------- |
| GitHub Actions (pinned by commit SHA)                               | Dependabot, weekly (`.github/dependabot.yml`)                                                       |
| Rust and Python (`carddb`, `publish`) dependencies                  | Dependabot, weekly, one grouped pull request per ecosystem (version updates)                        |
| Python dependencies of `scan/` except PyTorch                       | Dependabot, weekly, one grouped pull request                                                        |
| PyTorch and torchvision in `scan/`                                  | By hand, with a training run that checks the new version                                            |
| Bun dependencies (`web`)                                            | `bun update` and `bun audit` by hand, monthly (Dependabot cannot read `bun.lock` version 2 yet)     |
| Remote prek hook versions (`rev:`)                                  | Dependabot, weekly, one grouped pull request                                                        |
| `cz-conventional-gitmoji` in the commitizen hook                    | Pinned in `.pre-commit-config.yaml`; bump it with its hook's `rev:` and the `carddb` dev dependency |
| Node for the markdownlint hook                                      | `language_version` in `.pre-commit-config.yaml`; keep it equal to `node` in `mise.toml`             |
| Image for the lychee link-check hook                                | Tag and digest in `.pre-commit-config.yaml`, by hand                                                |
| Bun, Node and prek                                                  | `mise.toml`, by hand                                                                                |
| Rust toolchain                                                      | `rust-toolchain.toml`, by hand, together with `rust-version` in `Cargo.toml`                        |
| cargo tools in CI (`cargo-llvm-cov`, `cargo-deny`, `cargo-machete`) | The `tool:` versions in `.github/workflows/ci.yml`, by hand                                         |

carddb and publish share the root `uv.lock` and `.venv` through a uv workspace.
After changing either member's dependencies (including Dependabot updates), run
`uv lock` from the repository root. Existing `uv --directory carddb ...` and
`uv --directory publish ...` commands select that member's project settings and
working directory; both install its `dev` and `test` groups by default. `uv run`
only adds missing packages, but `uv sync` is exact: syncing one member removes the
other member's tools from the shared `.venv`. Use `uv sync --all-packages --all-groups`
to install both members' development tools together. Python must satisfy
both members' Python 3.14.10 minimum; CI selects that patch explicitly.
`scan/` remains an independent uv project outside this workspace.

For version updates Dependabot waits 7 days after a release before proposing it; security updates
are proposed at once, one pull request each. Workflow files are also checked by
actionlint (syntax and expressions) and zizmor (security) on every commit and in CI.
GitHub secret scanning with push protection, Dependabot alerts and malware alerts are enabled
for the repository; gitleaks still checks commits locally and in CI.

## Crawling etiquette

If you run the crawler, keep at least 2 seconds between requests and only fetch
content that is new or changed. Please do not put load on the official sites
or on community-run databases.
