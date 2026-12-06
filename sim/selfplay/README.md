# sve-selfplay

Self-play over the local battle host. Both seats submit battle-contract commands through the
same projection, decoding and rules path as the browser Worker. By default they draw their
answers from one random stream. A [baseline](#baseline) can name a strategy for each seat,
and a [schedule](#schedule) compares two strategies over paired matches on a
[deck pool](#deck-pools).
The run reports matches that stop without a rules result, broken invariants and slow submissions.

A seed names the two decks, the first chooser and every answer. Decks follow base
construction only (40 to 50 main cards and up to 10 evolve cards of one class plus neutral,
or of one title; at most three cards per rules name); formats and ban lists are ignored so
restricted cards stay exercised. Only the decks of a deck pool are also held to the
restrictions of the pool's date. Tokens enter through the cards that create them.

## Running

The tool reads the battle inputs of a verified public export, the same ones the Worker loads.
From the repository root:

```bash
uv --directory carddb run --locked sve-carddb snapshot battle-inputs \
  --export-dir <export>/public --region jp \
  --engine-rules "$PWD/authored/rules/engine/index.yaml" --output <work>/reader --published
cargo run --locked --release -p sve-selfplay -- prepare <work>/reader <export>/public <work>
cargo run --locked --release -p sve-selfplay -- \
  run <work>/inputs.json <work>/programs.json <work>/run-1 0 3000 6 40
```

`run` takes the first seed, the number of matches, the worker threads (default 4) and how
many of the first seeds also keep their record (default 0). `--decks <decks.json>` before the
other arguments plays listed decks instead of random ones (see below).

By default, `run` uses the host's typed updates and receipts directly. Add
`--verify-games <count>` before the positional arguments to round-trip all host messages and
check the board and event invariants for the first `count` scheduled matches, up to the total
number of matches. This sample is independent of the number of workers and which matches keep
their records. `summary.json` records the sample size as `verify_games`. Serialization timing
is zero for matches outside the sample. Both modes enforce the submission and event limits.
`baseline`, `schedule` and `replay` always use full validation.

`run` writes these files.

| File                 | Content                                                                                                                                       |
| -------------------- | --------------------------------------------------------------------------------------------------------------------------------------------- |
| `summary.json`       | Outcomes, failure groups with seeds and cards, receipt counts, cost percentiles, the 20 slowest submissions, cards never built or never seen  |
| `failures.jsonl`     | One line per failed match: the failure, both seats' last updates and the record                                                               |
| `records.jsonl`      | Records of the first seeds, for timing replays                                                                                                |
| `excluded.json`      | Printings with a program excluded from random construction, or from random construction for their title                                       |
| `cards.json`         | Per card number: matches where it was in either deck or publicly visible at an update, event counts and failed matches with it in either deck |
| `refused-decks.json` | With `--decks`: listed decks left out, with the reason                                                                                        |

### Deck lists

A deck list names each deck by card number and count, with a relative integer weight:

```json
{
  "decks": [
    {
      "label": "a",
      "weight": 3,
      "construction": { "kind": "class", "value": "ロイヤル" },
      "main": { "BP01-001": 3, "…": 1 },
      "evolve": { "BP01-003": 2 }
    }
  ]
}
```

`construction` is a printed class or a registered title code; `label` and `evolve` are
optional. Each match draws both seats' decks independently by weight, so a heavy deck also
meets itself. The tool checks base construction, whole-deck admission and host startup
in a mirror. In a mixed list it also checks each class deck against an admitted title deck
because control transfers can require additional Drive icon facts. It writes skipped decks
and their reasons to `refused-decks.json` before returning an error for an all-refused list.
The summary's `lineup` gives each admitted deck's seats, results and mirror matches.
Its coverage baseline is the set of card numbers in the admitted list. Random runs
use card numbers from the random construction pools.

`cards.json` counts, per card number, the played cards, the ability plays and the ability
resolutions from its text, the moves onto a field or into a cemetery, and the evolutions that
placed it. Counts use identities the host disclosed in committed events. The tool takes the
larger count from the two feeds for each printing, event kind and playing or destination seat
where available. Both triggered and activated abilities count in `abilities` when their
play is established and in `resolved` when they finish. `triggered` counts occurrences
admitted to the pending queue, including ones later cancelled. `built` and `failed` count a
card at most once per match.

`replay <inputs.json> <programs.json> <records.jsonl> <timings.jsonl>` writes the cost of
every submission. A record holds the host's setup and every command. For a record without
`strategies`, replay submits those commands to the host again. Lines of `failures.jsonl` are
accepted as they are. A receipt that differs from the record, or a match that ends while the
record still has commands, is a `replay` failure and fails the command. A record that stops
before the match does replays to `record_end`: the `no_answer` matches stop that way,
because the question that had no answer was never submitted.

A record that names `strategies` replays by seating the same strategies again. Replay checks
the answering seat, every command and every receipt: a strategy that sends another command
than the record states fails at that step, even where the receipt would be the same.
Without its `strategies` the same record replays as its commands alone.

The standalone `replay` command uses the submission and event limits in a schedule record,
or the defaults when the record omits them. To repeat
the verification of a baseline with custom limits, run `baseline` with the same definition.

### Baseline

`baseline <inputs.json> <programs.json> <baseline.json> <out-dir>` plays a pinned set of
matches one after another and replays every one that finished. Later engine, bot and schedule
work is measured on the same matches. The file states everything that names them:

```json
{
  "identity": {
    "snapshot": "<sha256>",
    "programs": "<sha256>",
    "rules": "<sha256>"
  },
  "limits": { "decisions": 3000, "events": 2000 },
  "decks": [
    {
      "label": "a",
      "weight": 1,
      "construction": { "kind": "class", "value": "ロイヤル" },
      "main": { "BP01-001": 3, "…": 1 }
    }
  ],
  "matches": [
    { "decks": ["a", "a"], "first_chooser": "p1", "seed": 1 },
    {
      "decks": ["a", "a"],
      "first_chooser": "p1",
      "seed": 1,
      "strategies": ["basic", "random"]
    }
  ]
}
```

`identity` repeats the three digests under `identity` in `inputs.json`: the snapshot manifest,
the program package and the bound rules. A change to any of these digests fails admission.
The report also records the SHA-256 of the exact `inputs.json` bytes that the host loaded.
Use that digest to identify the keyword registry and reader projections used by a run.
Use the same inputs and executable to reproduce its records and terminal boards.
`limits` sets the two count-based stops. `run` uses 3,000 submissions and 2,000 events.
Each entry in `decks` must be admitted under a unique label and have a positive weight.
A match names its decks by label in seat order, the seat that chooses who goes first,
and one seed for the engine and every answer.

`strategies` seats one strategy per seat, in seat order. Without it both seats draw their
answers from one random stream, as in `run`.

| Strategy    | Answers                                                                                                                                                                                                         |
| ----------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `random`    | At random inside the domain each question states, each seat from its own stream                                                                                                                                 |
| `basic`     | The engine's basic policy chooses deterministically from the seat's current question and strategy state                                                                                                         |
| `lookahead` | At each main action, the engine's one-step policy tries each action on a hypothetical game up to its seat's next main action and keeps the best-valued outcome; it answers every other question as `basic` does |

The host consults a seat's strategy in that seat's place. The strategy is given that seat's
observation and question and nothing of the other seat, the authority or the engine seed:
a strategy that draws is seeded from a one-way digest of the match's seed.

A `lookahead` seat supposes the cards it cannot see. It assumes the two deck lists of the
match's setup, as in a room where both lists are public: how many copies of each card, never
their order or where they are. Its hypothetical games draw from the seat's own stream. The
native tool seats it; `replay-wasm.mjs` does not.

The command writes every original record to `records.jsonl`. Each unfinished match or
divergent replay also has an entry in `failures.jsonl` and a failure group in `summary.json`.
A divergent replay uses the failure kind `replay` and keeps the original result in
`outcomes`. The baseline summary includes the following fields in addition to the shared
match statistics from `run`.

| Field                | Content                                                                                                                     |
| -------------------- | --------------------------------------------------------------------------------------------------------------------------- |
| `identity`, `limits` | As the file states them                                                                                                     |
| `inputs_sha256`      | Digest of the full battle inputs document used for this run                                                                 |
| `finished`           | Matches the rules ended                                                                                                     |
| `replayed`           | Finished matches whose replay was the same match                                                                            |
| `matches`            | Per match: its end, winner, turns, submissions, wall, thinking, host and serialization time, board digest and replay result |
| `peak_rss_kib`       | Peak resident memory: `prepare` while loading the inputs and admitting the decks, `matches` from then on                    |
| `wall_seconds`       | Elapsed whole seconds for all matches, replays and writing their JSONL records                                              |

The baseline checks every receipt, the way the match ended and both seats' last updates.
For named strategies it also checks who answered and the full command at each step.
`board_sha256` is the SHA-256 of those two updates, or an empty string if the match never
opened. `diverged` names the first difference. The baseline replays each finished match
and fails after writing the files if any match stopped short or any replay differed.

`wall_micros` covers the first play from opening the match, the harness included. The peaks
come from `/proc/self/status` and are `null` where it does not exist. Where the system cannot
restart the count after preparation (`restarted` is `false`), both readings use the process
high-water mark. Timings, the slowest submissions selected by timing, and memory peaks may
vary between runs.

### Deck pools

A deck pool is a dated set of decks for schedules. Its file is JSON Lines: the pool's date,
then one line per deck with a label unique in the pool, a positive integer weight and the
deck as a deck code of the web client (`SVEK-…`, written by
`web/src/domain/deck/code.ts`):

```text
{"date":"2026-12-06"}
{"label":"a","weight":3,"code":"SVEK-…"}
```

The pools kept in this repository are in [`tests/ai-pools`](../../tests/ai-pools), each
named by its date. A deck code names printings by the snapshot's permanent printing integers,
so a pool is read against the public export root the inputs were composed from. The inputs'
identity names the manifest. The region's card-number locator must match the printing rows
in that region's catalog and print files, including each printing's file, card number and
number state. The construction index must belong to the same snapshot. A deck is admitted
when all of these hold:

- its code is a Standard deck of the export's edition
- every printing is one of that region that decks may use (`decklog_available` of the
  printing itself, not of another printing of its card) and has a card number
- it breaks none of the restrictions in force on the pool's date: the bans, copy limits and
  choice groups of the construction index
- it passes the admission of a [listed deck](#deck-lists), startup included

A deck's leader and the cards under consideration that a code may carry are not read. One
refused deck refuses the pool: the command names every refused deck with its reason and plays
nothing. The summary's `restrictions_covered` is `false` when the pool's date is outside the
dates on which the export states its restriction list complete; the restrictions it knows
are applied either way.

### Schedule

`schedule [--replay] <inputs.json> <programs.json> <export-root> <pool.jsonl> <schedule.json>
<out-dir> [jobs]` compares two strategies over paired matches. `<export-root>` is the one
`prepare` read. The schedule file states the rest:

```json
{
  "seed": 1,
  "pairs": 100,
  "strategies": ["basic", "random"],
  "limits": { "decisions": 3000, "events": 2000 }
}
```

`strategies` names the two [strategies](#baseline) compared, `a` then `b`. A pairing unit
draws the deck of each seat by weight, independently, then the seat that plays first and an
engine seed. It is played twice on that one setup: with `a` at the first seat, then with `b`
there. Each strategy so plays each deck and each turn order once.

A referee answers the opening's first-player question with the scheduled seat. The answer is
a step of the record like any other, but the strategy of the seat asked is neither asked nor
told of it, so no strategy chooses the turn order. A record keeps the scheduled seat as
`first_player`, plus `limits` when the schedule changes the default stops. Replay seats the
referee again.

Everything a pairing unit plays is drawn from the schedule's seed and the unit's number
through separate digests: one for the decks and the first player, one for the engine seed and
one for each match's seed, which seeds a strategy that draws. `jobs` caps the threads
playing and writing reports together. It defaults to the number of available cores, up to 20.
The reports list the units in the
schedule's order, and `pairs.jsonl`, `records.jsonl` and `failures.jsonl` hold no time: the
same inputs, pool, schedule and executable write the same three files on any number of
threads.

`--replay` replays every match that finished and compares the submissions, the receipts,
the result and both seats' last updates. The command fails after writing its reports when a
replay differs. A match that stopped short is not replayed: its record is in
`failures.jsonl`, and `replay` shows where it stops.

| File             | Content                                                                                                                          |
| ---------------- | -------------------------------------------------------------------------------------------------------------------------------- |
| `pairs.jsonl`    | One line per pairing unit: the deck labels in seat order, the scheduled first player, the engine seed and both matches           |
| `records.jsonl`  | The record of every match, two per pairing unit in the same order; `replay` plays them again                                     |
| `failures.jsonl` | One line per match that did not finish or did not replay: its pair and game, the failure, who it is attributed to and the record |
| `summary.json`   | The fields below and the shared match statistics from `run`; its `lineup` counts each deck's seats and results                   |

A match in `pairs.jsonl` states its `seed`, the strategies in seat order as `seats`, its `end`
and `winner` (`a`, `b`, or `null` for a draw or a failure), the `first_player` the opening
seated, its `turns`, its submissions as `decisions` and by receipt as `receipts`, and
`board_sha256`. `end` is `finished` or a [failure kind](#what-counts-as-a-failure). A failure
adds its `detail` and whom the rule below holds `responsible`. A finished match whose replay
differs keeps its result, adds `diverged` and is held against the `engine`; its line in
`failures.jsonl` is of kind `replay`.

| Responsible | Ends                                                                       | Meaning                                                      |
| ----------- | -------------------------------------------------------------------------- | ------------------------------------------------------------ |
| `engine`    | `engine_fault`, `host_error`, `invariant`, `load`, `panic`, `first_player` | The authority, the host or this tool                         |
| `engine`    | `strategy`                                                                 | The arena could not supply a strategy's assumed decks        |
| `engine`    | `no_answer`, `rejected` at the first-player question                       | The referee answers that question, not a strategy            |
| `engine`    | `replay`                                                                   | The replay differed from the recorded match                  |
| `a` or `b`  | Any other `no_answer`, `rejected`                                          | The strategy of the seat whose answer was missing or refused |
| absent      | `decision_limit`, `event_limit`                                            | Nobody: a count limit stopped the match                      |

The rule is mechanical. A strategy that answered inside the stated domain and was still
refused points at the authority; only reading the failure tells.

| Field                          | Content                                                                                                                              |
| ------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------ |
| `schedule`                     | As the file states it                                                                                                                |
| `pool`                         | The pool's date, its number of decks, the SHA-256 of its file and `restrictions_covered`                                             |
| `identity`                     | The content identity `inputs.json` states: snapshot manifest, program package, engine, bound rules, region                           |
| `inputs_sha256`                | As in a baseline's summary                                                                                                           |
| `executable_sha256`            | SHA-256 of the running executable: the build of the engine, the strategies and this tool                                             |
| `jobs`, `replays`              | The threads used and whether matches were replayed                                                                                   |
| `finished`, `pairs_finished`   | Matches that ended `finished`, and pairing units whose two matches both did                                                          |
| `results`                      | Wins, losses and draws of `a` over finished matches: all of them, and those where `a` played first or second                         |
| `failed`                       | Unfinished matches counted by `end` and `responsible`                                                                                |
| `diverged`                     | Matches whose replay differed                                                                                                        |
| `think_micros`                 | Per strategy, the time to answer each submission of its seat, the referee's ruling included: count, total, p50, p95, p99 and maximum |
| `play_micros`                  | The same figures for the wall time of each match, its replay excluded                                                                |
| `games_per_hour`               | Matches per hour of elapsed time, replays and writing included                                                                       |
| `peak_rss_kib`, `wall_seconds` | As in a baseline's summary                                                                                                           |

## What counts as a failure

| Kind             | Meaning                                                                                                                    |
| ---------------- | -------------------------------------------------------------------------------------------------------------------------- |
| `engine_fault`   | The authority faulted; the detail is its own diagnostic                                                                    |
| `host_error`     | The host stopped, usually a stop it could not project; the detail names the native question                                |
| `invariant`      | A check below failed                                                                                                       |
| `no_answer`      | No answer satisfies the question's stated domain (`proven` when the whole domain was tried), or a seated strategy has none |
| `rejected`       | The host refused four answers in a row that the stated domain allows                                                       |
| `first_player`   | A match reached a rules result with a different first player than its schedule specified                                   |
| `decision_limit` | The match reached the submission limit before a rules result (default 3,000)                                               |
| `event_limit`    | One submission exceeded the event limit for a seat (default 2,000)                                                         |
| `strategy`       | The arena could not supply the assumed decks a strategy needs before play                                                  |
| `load`           | The decks did not open                                                                                                     |
| `panic`          | The host panicked while preparing decks, opening or running the match                                                      |
| `replay`         | Only in a replay: the match or a seated strategy no longer follows the record                                              |
| `record_end`     | Only in a replay: the record has no command for the open question                                                          |

Both limits count; neither is a wall-clock limit. A submission that never returns cannot be
counted from outside the engine and shows as a run that stops making progress. A `no_answer`
or `rejected` failure names the `seat` whose answer was missing or refused and the `use` of
its question.

Invariants, read from the two seats' updates alone:

- every update survives the contract's strict decoder unchanged, and its sequence always grows
- zone members exist in the object table exactly once; no zone exceeds its capacity
- exactly one seat is asked, or both see the same result
- both seats see the same turn, resources, zone sizes and public cards, except while a seat
  is declaring, targeting, allocating or paying for a play: the host shows a play to the
  other seat only once it is played
- deck cards never increase: zone sizes minus generated objects stay at or below the last count
- a seat is told a printing only the other deck contains only after it was shown: public in
  the owner's view, moved through a public zone by an event of the owner's own feed, or in
  the seat's own notices. A movement between hidden zones shows nothing

## Costs

Every submission, the one that ended the match included, records the time the seat took to
answer, the host time to the next stable stop, the time to serialize the resulting messages
and the committed events it produced. For a seated strategy the host time includes showing it
its stop. The summary gives p50, p95, p99 and the maximum, and the slowest submissions with
their question, cards and board size. A submission that panics inside the host is the
exception: it has no cost and its recorded receipt is a placeholder.

To time the WebAssembly build on the same records:

```bash
cargo build --locked --profile wasm --target wasm32-unknown-unknown -p sve-battle-host
wasm-bindgen --target nodejs --out-dir <work>/wasm \
  target/wasm32-unknown-unknown/wasm/sve_battle_host.wasm
node sim/selfplay/replay-wasm.mjs <work>/wasm/sve_battle_host.js \
  <work>/inputs.json <work>/programs.json <work>/run-1/records.jsonl <work>/wasm-timings.jsonl
```

The WebAssembly call includes decoding the command and encoding the messages, so compare it
with `engine_micros + encode_micros` of the native replay. Its `end` is `finished`,
`engine_fault`, `host_error: <reason>`, `load: <stage>`, `replay: …` when the match
diverges from the record (the script then exits with 1), `panic: …` for a trap (it stops there), or
`unfinished` for every other way a recorded match stopped short.

For a record that names `strategies` the script seats the same strategies in the WebAssembly
build and consults them, so a call also includes their thinking. Compare it with
`think_micros + engine_micros + encode_micros`. A different answering seat or command ends
the replay with `replay`, as does a missing answer to a recorded step. A named strategy
must be known and its match seed must be an integer from 0 through 2^53 − 1 for the
script to read it exactly. A record outside those limits ends with `replay`. For a record
of a [schedule](#schedule) the script checks the referee's command against the open
question and the scheduled seat before submitting it.

## Benchmarks

`benches/engine` measures engine performance with [Divan](https://docs.rs/divan). Run it from
the repository root so the test wrapper supplies the same public inputs as CI.

```bash
python3 .github/ci/rust_tests.py bench --locked -p sve-selfplay --bench engine
```

| Benchmark                 | One iteration                                                                                          | Checked first                                                                                                              |
| ------------------------- | ------------------------------------------------------------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------- |
| `matches::full_match`     | Open a fixed match and play it through the typed host path                                             | Full validation and replay pass. The timed path produces the same record, outcome and final board.                         |
| `matches::open_match`     | Select and admit the cards reachable from both decks and start the game                                | The match opens                                                                                                            |
| `scenarios::typed_suite`  | Run all scenarios of one question kind in the shared rule exam on the typed path                       | The count matches the question files. Each scenario passes or matches its entry in `tests/engine/typed-known-results.yaml` |
| `loading::compile_schema` | Compile the bundled expanded schema into a lowerer                                                     | The schema compiles                                                                                                        |
| `loading::lower_authors`  | Validate and lower every accepted author input with a prepared lowerer                                 | Every input lowers                                                                                                         |
| `loading::select_all`     | Process snapshot records, register authors, bind rules, lower and admit candidates with a fresh loader | The selected printing count matches the author inputs                                                                      |

A check runs before each benchmark's samples. File reads and arena construction happen
outside the timer. Divan prepares the full match's setup, the scenario adapter and the fresh
selection loader before their respective iterations. It drops each return value after timing.

`benches/engine/matches.json` records synthetic decks drawn once from the public pool, with up
to three copies per card. Each named pairing fixes both decks, the first chooser and the seed
for the engine and the answers. Changes to the cards or engine can change how a match plays out.
Both match benchmarks use the test inputs' author path. The check warms the shared loader's
snapshot and candidate caches for those decks and binds the snapshot's printing references.
Timed openings reuse these preparations when they select and admit the cards and start a
fresh session.

The scenario groups follow the question ID prefixes in `tests/rules-scenarios/questions`.
They share one selection. The first run prepares its runtime cards before sampling.
After Divan's table, the run prints deck sizes, turns, submissions and events for matches,
and question, scenario and verdict counts for each kind. The loading benchmarks report
schema bytes, accepted author inputs, snapshot records and bytes, and printings with a
program. Compare these sizes when interpreting a timing change.

Arguments after `--` go to Divan. Filters are regular expressions matched against each path.
`--list` lists benchmark functions. `--test` performs the checks and exercises each selected
case once. `compile_schema` uses Divan's default sampling. The other benchmarks take 10 samples
of one iteration each. `--sample-count` overrides the sample count for either setting.

With a release build and generated inputs ready, the full suite takes a few minutes locally.
The pull-request subset takes about a quarter of that time. It covers all three loading
operations, the `flow` questions and both opening and playing the `elf-royal` match.

```bash
python3 .github/ci/rust_tests.py bench --locked -p sve-selfplay --bench engine -- \
  '::loading::(compile_schema|lower_authors|select_all)$' \
  '::scenarios::typed_suite(::flow|\[flow\])$' \
  '::matches::(full_match|open_match)(::elf-royal|\[elf-royal\])$'
```

### Native branches

`speculation.json` fixes the authoritative match prefix and the sequence of native candidate
indices. The branch workload uses equal weights, hypothesis seed 2825, 64 candidates and
5,000 decision edges. The benchmark checks the loaded snapshot, selection, resolved rules and
keywords, and the fingerprint of each prefix, authorized stop, candidate sequence, outcome and complete decision.
It reopens the stop before sampling. The opening case also changes the opponent's hidden hand
while keeping the same authorized stop and hypothesis. Treat fixture or weight changes as a
new baseline.

The decision suite samples each distinct authority stop once. The additional turn start and
rollback cases reuse the opening and payment stops to measure other native edges from them.

| Benchmark                                                   | Measured operation                                                                                                                                  |
| ----------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------- |
| `speculation::advance_native`                               | Apply the last fixed answer on a prepared fork, through to the next native stop. Includes the rules' own copies and question building.              |
| `speculation::fork_drop`, `speculation::fork_drop_siblings` | Fork and drop one branch while holding the parent, with zero or three other live siblings.                                                          |
| `speculation::root`                                         | Construct a new hypothetical game from the authorized stop and a prepared hypothesis.                                                               |
| `speculation::score`                                        | Build the branch's authorized observation and evaluate it with the material scorer.                                                                 |
| `speculation::decision`                                     | Ask a fresh one-step strategy for a command. Includes root creation, candidate enumeration, the rules' advances, scoring and dropping the branches. |

```bash
python3 .github/ci/rust_tests.py bench --locked -p sve-selfplay --bench engine -- 'speculation::'
```

For adjacent A/B runs, build the same harness and inputs against each engine revision and use
the same logical CPU. The serial entry point names one operation and fixture with
`SVE_BENCH_CASE=operation:case`. `SVE_BENCH_RUNS` controls the number of samples.
Time mode emits wall and thread CPU (`CLOCK_THREAD_CPUTIME_ID`) nanoseconds plus process peak RSS in KiB.
Compare medians and tails per edge
for `advance_native` and per submission for `full_match`. For `decision`, retain the
per-decision total and report candidate and successful edge counts alongside it.

```bash
SVE_BENCH_CASE=full_match:elf-royal SVE_BENCH_RUNS=10 \
  taskset -c 2 python3 .github/ci/rust_tests.py bench --locked -p sve-selfplay --bench engine
```

Measure allocations separately with `--features bench-alloc` and the Divan entry point.
Its counts distinguish new allocations from reallocations. A separate serial work run
uses `SVE_BENCH_MODE=work` and `--features bench-probes`. It counts whole-game clones,
mutable object accesses and insertions, distinct slot indices and logical pages of 16 slots.
`writes`, `slots` and `pages` include temporary probes, rollback targets and hypothetical
deals, and deduplicate by slot number across tables. The `live_` counts keep only the table
of the game a hosted submission is applied to, during that submission, in the host and in
every hypothetical branch. These are logical pages over the flat table. `game_clones` counts
copies of the whole game, not the separate state copy each rule decision makes. Sibling
preparations stay outside the sample.

On Linux/glibc, the allocation trace counts allocations exactly and samples stacks independently.
Use a build with line tables, compile the interceptor and apply it to the benchmark executable.
The Cargo runner keeps the interceptor scoped to that executable. Run the summary against
the exact executable reported by Cargo.

```bash
cc -O2 -fPIC -shared sim/selfplay/benches/engine/alloc-profile.c -ldl -o /tmp/sve-alloc.so
CARGO_PROFILE_RELEASE_DEBUG=line-tables-only \
CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER='env LD_PRELOAD=/tmp/sve-alloc.so SVE_ALLOC_LOG=/tmp/sve-alloc.raw' \
SVE_BENCH_CASE=full_match:elf-royal SVE_BENCH_MODE=trace SVE_BENCH_RUNS=4 \
  taskset -c 2 python3 .github/ci/rust_tests.py bench --locked -p sve-selfplay --bench engine
python3 sim/selfplay/benches/engine/profile.py target/release/deps/engine-REPLACE_WITH_HASH /tmp/sve-alloc.raw
```

The report lists alloc/realloc counts and requested bytes by sample, plus stack groups and
ranked call paths. The groups count each sampled allocation once. Whole-game and state copy
calls take precedence over the data structures they copy. `SVE_BENCH_EVIDENCE` takes an
existing directory and writes the three full-match records, ordered length-framed deliveries
with their destination seats, and the SHA-256 of the terminal referee projection for byte
comparison.

## Tests

`python3 .github/ci/rust_tests.py test --locked -p sve-selfplay` plays a synthetic export end
to end, baselines with and without seated strategies and a schedule on a pool of deck codes
included, and, on the public card inputs the wrapper generates, two fixed seeds for 30
submissions each. Large runs, baselines and schedules on real cards are a local job.
