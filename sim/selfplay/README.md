# sve-selfplay

Random self-play over the local battle host. Both seats are wire players: every decision is a
battle-contract answer drawn at random from the domain the question states, so a match takes
the same projection, decoding and rules path as the browser Worker. It looks for matches
that stop without a rules result, for broken invariants and for slow submissions.

A seed names the two decks, the first chooser and every answer. Decks follow base
construction only (40 to 50 main cards and up to 10 evolve cards of one class plus neutral,
or of one title; at most three cards per rules name); formats and ban lists are ignored so
restricted cards stay exercised. Tokens enter through the cards that create them.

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
other arguments plays listed decks instead of random ones (see below). It writes:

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

`replay <inputs.json> <programs.json> <records.jsonl> <timings.jsonl>` submits each record's
commands again and writes the cost of every submission. A record holds the host's setup and
every command, so it replays without this crate's generators. Lines of `failures.jsonl` are
accepted as they are. A receipt that differs from the record, or a match that ends while the
record still has commands, is a `replay` failure and fails the command. A record that stops
before the match does replays to `record_end`: the `no_answer` matches stop that way,
because the question that had no answer was never submitted.

The standalone `replay` command uses the default submission and event limits. To repeat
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
  "matches": [{ "decks": ["a", "a"], "first_chooser": "p1", "seed": 1 }]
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

The command writes every original record to `records.jsonl`. Each unfinished match or
divergent replay also has an entry in `failures.jsonl` and a failure group in `summary.json`.
A divergent replay uses the failure kind `replay` and keeps the original result in
`outcomes`. The baseline summary includes the following fields in addition to the shared
match statistics from `run`.

| Field                | Content                                                                                                           |
| -------------------- | ----------------------------------------------------------------------------------------------------------------- |
| `identity`, `limits` | As the file states them                                                                                           |
| `inputs_sha256`      | Digest of the full battle inputs document used for this run                                                       |
| `finished`           | Matches the rules ended                                                                                           |
| `replayed`           | Finished matches whose replay was the same match                                                                  |
| `matches`            | Per match: its end, winner, turns, submissions, wall, host and serialization time, board digest and replay result |
| `peak_rss_kib`       | Peak resident memory: `prepare` while loading the inputs and admitting the decks, `matches` from then on          |
| `wall_seconds`       | Elapsed whole seconds for all matches, replays and writing their JSONL records                                    |

A replay is the same match when every receipt, the way the match ended and both seats' last
updates are the same. `board_sha256` is the SHA-256 of those two updates, or an empty string
if the match never opened. `diverged` names the first difference. Only finished matches are
replayed. The command fails, after writing the files, unless every match finished and
replayed to the same result and board.

`wall_micros` covers the first play from opening the match, the harness included. The peaks
come from `/proc/self/status` and are `null` where it does not exist. Where the system cannot
restart the count after preparation (`restarted` is `false`), both readings use the process
high-water mark. Timings, the slowest submissions selected by timing, and memory peaks may
vary between runs.

## What counts as a failure

| Kind             | Meaning                                                                                     |
| ---------------- | ------------------------------------------------------------------------------------------- |
| `engine_fault`   | The authority faulted; the detail is its own diagnostic                                     |
| `host_error`     | The host stopped, usually a stop it could not project; the detail names the native question |
| `invariant`      | A check below failed                                                                        |
| `no_answer`      | No answer satisfies the question's stated domain (`proven` when the whole domain was tried) |
| `rejected`       | The host refused four answers in a row that the stated domain allows                        |
| `decision_limit` | The match reached the submission limit before a rules result (default 3,000)                |
| `event_limit`    | One submission exceeded the event limit for a seat (default 2,000)                          |
| `load`           | The decks did not open                                                                      |
| `panic`          | The host panicked                                                                           |
| `replay`         | Only in a replay: the match no longer follows the record                                    |
| `record_end`     | Only in a replay: the record has no command for the open question                           |

Both limits count; neither is a wall-clock limit. A submission that never returns cannot be
counted from outside the engine and shows as a run that stops making progress.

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

Every submission, the one that ended the match included, records the host time to the next
stable stop, the time to serialize the resulting messages and the committed events it produced.
The summary gives p50, p95, p99 and the maximum, and the slowest submissions with their
question, cards and board size. A submission that panics inside the host is the exception:
it has no cost and its recorded receipt is a placeholder.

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
`engine_fault`, `host_error: <reason>`, `load: <stage>`, `replay: …` for a receipt that
differs (the script then exits with 1), `panic: …` for a trap (it stops there), or
`unfinished` for every other way a recorded match stopped short.

## Benchmarks

`benches/engine` times the engine with [Divan](https://docs.rs/divan) on the public card inputs
the test wrapper generates, so every number can be measured again from a checkout. From the
repository root:

```bash
python3 .github/ci/rust_tests.py bench --locked -p sve-selfplay --bench engine
```

| Benchmark                 | One iteration                                                                                                                    | Checked first                                                          |
| ------------------------- | -------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------- |
| `matches::full_match`     | One fixed match: opening it, then every decision drawn, submitted and checked until the rules end the game                       | It ends by the rules and its replay gives the same receipts and board  |
| `matches::open_match`     | Opening alone: selecting and admitting what the two decks reach and starting the game                                            | The match opens                                                        |
| `scenarios::typed_suite`  | Every scenario of one kind of question (`card`, `flow` or `rule`) in the shared rule exam, on the typed path                     | Every verdict is the one `tests/engine/typed-known-results.yaml` lists |
| `loading::compile_schema` | Compiling the bundled expanded schema into a lowerer                                                                             | The schema compiles                                                    |
| `loading::lower_authors`  | Validating and lowering every accepted author input with a prepared lowerer                                                      | Every input lowers                                                     |
| `loading::select_all`     | The whole selection through a new loader: snapshot records, author registration, rule bindings, lowering and candidate admission | The selection is accepted                                              |

A check runs once before the samples of its benchmark and is not timed. Neither are reading
the inputs, building the arena, loading the selection the scenarios share and preparing its
runtime cards, which their first run does, making the setup, loader or adapter of an
iteration, and dropping what an iteration returns.

`benches/engine/matches.json` names the fixed matches. Its `decks` are six synthetic decks, one
per class, in the shape of a deck list: random piles of up to three copies a card, drawn once
from the public pool, not played lists. Its `matches` are three named matches between them,
each in the shape of a baseline match. They open through the author path of the test inputs,
which selects what the two decks reach out of the whole selection, not from a prepared
export; `open_match` times that part alone so it can be told apart from play. The decks stay
the same while the pool grows, but a match is only as fixed as its cards and the rules: a
changed effect or engine behaviour can change the decisions drawn, and then it is another
match. The three kinds of question are the prefixes of the identifiers in
`tests/rules-scenarios/questions`; together they are the whole bank.

After Divan's table the run lists the size of the data each benchmark ran on: a match's
turns, submissions, events and deck sizes, a kind's questions, scenarios and verdicts, the
author inputs, the snapshot records and the printings with a program. Compare those before
reading a time difference as a speed difference.

Arguments after `--` go to Divan. A regular expression runs the benchmarks whose path it
matches anywhere, `--list` only names them and `--test` runs each one once. Every benchmark
takes 10 samples of one iteration, except `compile_schema`, which keeps Divan's defaults;
`--sample-count` overrides both.

The whole suite runs for a few minutes after a release build. The subset for a pull request
takes about a quarter of that and keeps one of each kind: loading, the smallest kind of
question and one match.

```bash
python3 .github/ci/rust_tests.py bench --locked -p sve-selfplay --bench engine -- \
  'loading|typed_suite.*flow|_match.*elf-royal'
```

## Tests

`python3 .github/ci/rust_tests.py test --locked -p sve-selfplay` plays a synthetic export end
to end, a baseline included, and, on the public card inputs the wrapper generates, two fixed
seeds for 30 submissions each. Large runs and baselines on real cards are a local job.
