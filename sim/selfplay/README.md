# sve-selfplay

Self-play over the local battle host. Both seats submit battle-contract commands through the
same projection, decoding and rules path as the browser Worker. By default they draw their
answers from one random stream. A [baseline](#baseline) can name a strategy for each seat,
a [schedule](#schedule) compares two strategies over paired matches on a
[deck pool](#deck-pools), and a [contest](#contest) judges schedules by tests sealed in
advance.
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

| Strategy         | Answers                                                                                                                                                                                                         |
| ---------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `random`         | At random inside the domain each question states, each seat from its own stream                                                                                                                                 |
| `basic`          | The engine's basic policy chooses deterministically from the seat's current question and strategy state                                                                                                         |
| `lookahead`      | At each main action, the engine's one-step policy tries each action on a hypothetical game up to its seat's next main action and keeps the best-valued outcome; it answers every other question as `basic` does |
| `fable-v2.1`     | Plans the rest of the turn with up to 228 new decision edges per think and 300 edges total per answer, including work kept from earlier thinks                                                                  |
| `fable-v2.1@456` | Uses the same turn planner with limits of 456 edges per think and 600 per answer                                                                                                                                |

The host consults a seat's strategy in that seat's place. The strategy is given that seat's
observation and question and nothing of the other seat, the authority or the engine seed:
a strategy that draws is seeded from a one-way digest of the match's seed.

The search strategies assume the two deck lists from the match setup. Each list gives
the number of copies of each card. The strategy samples its own hypothetical card order and
locations using the seat's stream.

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

### Contest

A contest fixes how strategies are judged before anyone develops them. One file states every
comparison's schedule and test, which pool they are played on, the compute every match may
spend and how matches that reached no rules result are scored. `seal <contest.json>` checks
the file and prints its SHA-256: publish that digest before development starts and keep the
file, its held-out pool and its seeds private until the comparisons are played. The default
contest compares candidates `x` and `y` with each other and with both baselines. Replace the
example seeds with fresh private seeds and the placeholders with the pool digests.

```json
{
  "split": {
    "held_out": "<SHA-256 of the held-out pool file>",
    "practice": ["<SHA-256 of a practice pool file>"]
  },
  "budget": { "jobs": 13, "limits": { "decisions": 3000, "events": 2000 } },
  "unfinished": { "strategy": "loss", "limit": "draw" },
  "comparisons": [
    {
      "name": "x-y",
      "strategies": ["x", "y"],
      "seed": 1,
      "pairs": 2000,
      "test": { "sequential": { "delta": 0.05, "alpha": 0.05, "beta": 0.05 } }
    },
    {
      "name": "x-random",
      "strategies": ["x", "random"],
      "seed": 2,
      "pairs": 500,
      "test": {
        "baseline": { "method": "betting", "alpha": 0.05, "family": "x" }
      }
    },
    {
      "name": "x-basic",
      "strategies": ["x", "basic"],
      "seed": 3,
      "pairs": 500,
      "test": {
        "baseline": { "method": "betting", "alpha": 0.05, "family": "x" }
      }
    },
    {
      "name": "y-random",
      "strategies": ["y", "random"],
      "seed": 4,
      "pairs": 500,
      "test": {
        "baseline": { "method": "betting", "alpha": 0.05, "family": "y" }
      }
    },
    {
      "name": "y-basic",
      "strategies": ["y", "basic"],
      "seed": 5,
      "pairs": 500,
      "test": {
        "baseline": { "method": "betting", "alpha": 0.05, "family": "y" }
      }
    }
  ]
}
```

The coordinator selects the held-out decks by family and period before sealing the files.
The digests identify the exact files chosen. The compute budget records the schedule's
thread count and match limits.

| Field                 | Content                                                                                                                   |
| --------------------- | ------------------------------------------------------------------------------------------------------------------------- |
| `split.held_out`      | SHA-256 of the pool file every comparison is played on                                                                    |
| `split.practice`      | SHA-256 of the pool files strategies may be developed and tuned on; the held-out pool is not one of them                  |
| `budget`              | `jobs` and `limits` every schedule is played with                                                                         |
| `unfinished.strategy` | A match whose strategy gave no answer or a refused one: `loss` for that strategy, or `halt`                               |
| `unfinished.limit`    | A match a count limit stopped: `draw`, or `halt`                                                                          |
| `comparisons`         | Each a schedule, `a` then `b`, and its test; names are unique and no two comparisons share both their strategies and seed |

A comparison is played as the schedule `seed`, `pairs`, `strategies` and `budget.limits`
state, on the held-out pool, with `budget.jobs` threads.
`stats [--sealed <sha256>] <contest.json> <stats.json> <schedule-out-dir>...` reads the
`summary.json` and `pairs.jsonl` of each directory and writes `stats.json`. With `--sealed`
it first checks that the contest file has the published digest. Each report must answer one
comparison, on the held-out pool and under the budget, and all of them must come from one
executable and one set of inputs. The pair file must contain the scheduled number of rows,
numbered from zero, with the corresponding engine seed and both seat assignments in order.
A truncated pair or an absent `winner` field is an error. A rules draw has an explicit
`"winner": null`. A comparison no report answers is `not_run`.

#### Scoring

A match counts for strategy `a` as 1 for a win, 1/2 for a draw and 0 for a loss. Its pair
score is the mean over the pairing unit's two matches, so 0, 1/4, 1/2, 3/4 or 1. A match
that reached no rules result is scored as `unfinished` says, by whom the
[schedule](#schedule) holds `responsible`. A match held against the `engine`, a replay that
differed included, always halts the comparison: the batch is investigated, the fault fixed
and the schedule played again from its first pair. Pairs are entered in the schedule's order
up to the first one with a halting match. A sequential decision reached before that pair
stands. The report lists every unfinished match and replay disagreement, including those
after the decision. A differing replay counts as an engine failure. An unattributed
failure of kind `decision_limit` or `event_limit` follows the limit policy. A missing or
rejected strategy answer needs an attribution. Other engine failures halt the comparison.

#### Sequential test

A `sequential` comparison uses a paired betting e-process. The schedule draws each pair
independently from the same pool with the same weights. Its score `x_i` lies in [0, 1] and
has the same conditional mean given all earlier pairs. The two games within a pair can be
dependent. The test enters pairs until it
decides, and is `inconclusive` if the schedule's pairs run out first or `halted` if a halt
comes first. For a mean `m`, it bets the share `λ_t` of its capital that the score exceeds
`m`, or falls short of it:

```text
K+_t(m) = ∏ (1 + min(λ_i, 1 / (2m))     · (x_i − m))   over i ≤ t
K-_t(m) = ∏ (1 − min(λ_i, 1 / (2(1 − m))) · (x_i − m))
λ_i     = delta / (v_(i−1) + delta²)
v_t     = (1/4 + Σ_(j ≤ t) (x_j − u_j)²) / (t + 1)
u_j     = (1/2 + x_1 + … + x_j) / (j + 1)
```

Earlier scores set the stake for a shift of `delta` using a quadratic approximation to
expected log growth. The cap keeps every factor at least 1/2. At `m = 0` the upward bet is
uncapped and at `m = 1` the downward bet is uncapped. When each conditional expected score
is at most `m`, Ville's inequality bounds the chance that `K+(m)` ever reaches `1 / p` by
`p`. The same argument applies to `K-(m)` for conditional means at least `m`. After each
pair the first applicable row decides.

| Decision        | When                                                          | Wrong with probability at most                |
| --------------- | ------------------------------------------------------------- | --------------------------------------------- |
| `a_better`      | `K+(1/2) ≥ 2 / alpha`                                         | `alpha / 2`, when `a` is not better           |
| `b_better`      | `K-(1/2) ≥ 2 / alpha`                                         | `alpha / 2`, when `b` is not better           |
| `no_difference` | `K-(1/2 + delta) ≥ 1 / beta` and `K+(1/2 − delta) ≥ 1 / beta` | `beta`, when one is better by `delta` or more |

The interval contains the means `m` with both capitals below `2 / alpha`. This confidence
sequence holds at level `1 − alpha` at the stopping pair. Sum the log factors in pair order.
For the lower endpoint, keep 0 if its upward capital is below threshold. Otherwise bisect
between rejected 0 and accepted 1, updating the endpoint with the midpoint's rejection
status. For the upper endpoint use downward capital, starting at 1 and bisecting towards
0 if necessary. Return the accepted endpoint after 60 halvings. With zero entered pairs
the interval is [0, 1] and the mean is `null`. Exchanging the strategies mirrors both
the decision and the interval. [Waudby-Smith and Ramdas](https://arxiv.org/abs/2010.09686)

With every pair scoring 1/2, the trial's plug-in normal SPRT stopped after two pairs.
At the default parameters the betting test needs 58 such pairs for `no_difference`.
Its error bounds continue to hold while the variance estimate is small. The probability
of reaching the cap without a decision depends on the pair distribution.

#### Baseline test

A `baseline` comparison uses all `n ≥ 2` scheduled pairs. For each pair count the games awarded
to `a` under the sealed policy and divide by two. These win shares have mean `w`, the win
rate. The pair scores give half credit for a draw and have mean `s`. Every baseline in the
same `family` uses one shared `alpha`. The family size `k` includes unplayed comparisons.
The required `method` value `betting` binds the estimator to the sealed contest bytes.

Each bound bets on one sequence of values `y_i` in pair order, the win shares or the
scores, like the sequential test but with stakes tuned to the fixed `n`. With `v` computed
from the same `y` as in the sequential test, and natural logarithms:

```text
c           = ln(k / alpha) for the win rate, ln(2 / alpha) for each end of the score interval
λ_i         = sqrt(2c / (n · v_(i−1)))
K+(m)       = ∏ (1 + min(λ_i, 1 / (2m))       · (y_i − m))
K-(m)       = ∏ (1 − min(λ_i, 1 / (2(1 − m))) · (y_i − m))
lower_bound = inf {m in [0, 1] : ln K+(m) < c}, over the win shares
L, U        = inf {m in [0, 1] : ln K+(m) < c}, sup {m in [0, 1] : ln K-(m) < c}, over the scores
interval    = [L, U] if L ≤ U, otherwise [0, 1]
```

Lower predicted variance permits larger stakes and can narrow the interval for consistent
scores. Earlier pairs set each stake, so changing the pair order can change the bounds for
the same observed win rate. Bisect each end as for the sequential interval. If the two score
tails have no overlap, report the full feasible range [0, 1]. This conservative interval
preserves coverage.

The schedule draws from the same pool and weights on every pair, giving each value a
common conditional mean given the past. If each conditional mean is at most `m`, the
expected terminal capital `K+(m)` is at most 1. By Markov's inequality the probability
that it meets or exceeds `e^c` at the scheduled `n` is at most `e^(−c)`. The downward
capital has the same guarantee when each conditional mean is at least `m`. Bonferroni
allocates `alpha / k` to each one-sided win-rate bound, so all bounds in a family hold
together with probability at least `1 − alpha`. Allocating `alpha / 2` per tail gives each
score interval coverage of at least `1 − alpha`. Both guarantees include small samples
and pairs in which one player wins both games.

The comparison is `pass` when both `lower_bound > 1/2` and `w > 1/2`, and `fail`
otherwise. Requiring an observed majority prevents a pass when a nonstationary pair
sequence pushes the lower bound above half while the observed win rate is at most half.
The contest digest seals only the file's bytes, so this rule belongs to the version of
`stats` that reads them. A halting match in any scheduled pair yields `halted` and the
report omits the fixed-sample bounds.

#### Judgement

`stats.json` repeats the contest's `split`, `budget` and `unfinished` and states the
`contest_sha256` of its file, whether it was checked against a `sealed` digest, and under
`reports` the pool, the identity, the inputs and the executable all reports share. Each
comparison repeats its entry in the contest and adds:

| Field                                             | Content                                                                                                                                              |
| ------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------- |
| `decision`                                        | `a_better`, `b_better`, `no_difference`, `inconclusive`, `pass`, `fail`, `halted` or `not_run`                                                       |
| `played`, `entered`                               | Pairs in the report, and pairs the test used                                                                                                         |
| `games`                                           | Matches `a` won, drew and lost over the entered pairs, and the denominator `of`                                                                      |
| `raw_games`                                       | Recorded rules wins, draws and losses over the whole schedule, and the number of finished games `of`, including finished games whose replay differed |
| `pair_scores`                                     | Entered pairs by score: `0`, `1/4`, `1/2`, `3/4`, `1`                                                                                                |
| `unfinished`                                      | Each match with no rules result or a differing replay: its pair, match, `end`, `responsible`, `detail` and `scored`                                  |
| `halt`                                            | The pair and match that halted the comparison                                                                                                        |
| `score`, `interval`                               | `a`'s mean pair score and its confidence sequence or fixed-sample betting interval                                                                   |
| `evidence`, `thresholds`                          | Sequential: the natural logarithms of the four capitals above, and of `2 / alpha`, `1 / beta`                                                        |
| `win_rate`, `lower_bound`, `level`, `family_size` | Baseline: the win rate, its bound, `1 − alpha / k` and `k`                                                                                           |

Every figure follows from `pairs.jsonl` and the contest by the rules above, so anyone can
recompute a judgement without this tool.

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

For a record that names `strategies`, the script can seat `basic` and `random` in the
WebAssembly build. The timing includes their thinking. Compare it with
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

The additional turn start and rollback cases reuse the opening and payment stops to measure
other native edges from them.

| Benchmark                                                   | Measured operation                                                                                                                           |
| ----------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------- |
| `speculation::advance_native`                               | Apply the last fixed answer on a prepared fork, through to the next native stop. Includes the rules' own copies and eager question building. |
| `speculation::fork_drop`, `speculation::fork_drop_siblings` | Fork and drop one branch while holding the parent, with zero or three other live siblings.                                                   |
| `speculation::root`                                         | Construct a new hypothetical game from the authorized stop and a prepared hypothesis.                                                        |
| `speculation::score`                                        | Build the branch's authorized observation and evaluate it with the material scorer.                                                          |

```bash
python3 .github/ci/rust_tests.py bench --locked -p sve-selfplay --bench engine -- 'speculation::'
```

For adjacent A/B runs, build the same harness and inputs against each engine revision and use
the same logical CPU. The serial entry point names one operation and fixture with
`SVE_BENCH_CASE=operation:case`. `SVE_BENCH_RUNS` controls the number of samples.
Time mode emits wall and thread CPU (`CLOCK_THREAD_CPUTIME_ID`) nanoseconds plus process peak RSS in KiB.
Compare medians and tails per edge
for `advance_native` and per submission for `full_match`. Time whole thinks with the thinking set below.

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
every hypothetical branch. The 16-slot pages are fixed logical cells that keep A/B runs
comparable, independent of the object table's storage page size. `game_clones` counts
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

### Sampled native steps

Use the **representative** set's thread CPU P50 against the **100 µs per decision edge**
target. Both seats use the ordinary `lookahead` policy. It advances each candidate and
may answer a succession of questions for either player. Each successful native advance
(apply, cancel or revert) is one eligible occurrence, including follow-ups and repeated
positions. Pool weights determine which decks are drawn for the 48 matches. A fixed
ChaCha8 shuffle samples 2,000 occurrences without replacement across at least 40 of those matches.
There is no weighting by stop kind or by choice ultimately submitted to the host.

The **diverse** set uses Random and Basic, with alternating seat assignments, to play
at least 48 matches across the playable deck pool. From each main-action stop it
shuffles the native candidate actions and takes up to two through their default
follow-ups. The driving strategies choose the actual route.
It draws 2,000 advances uniformly within groups keyed by concrete question shape, turn phase,
three-turn bands and combined field size in bands of three. It first samples at least 100 edges for each
native question purpose (main action, play parameter, Quick window, resolution choice and
rule choice). Extra matches supply missing purposes. Shuffled groups contribute one advance
per round until the sample is full. Use this set to track slow paths and regressions. Read each set's distribution separately.

Both schedules draw from the public Japanese
[2026-12-06 deck pool](../../tests/ai-pools/2026-12-06.jsonl), restricted to decks the
public engine input can open and use as a hypothesis. The sampled benchmark launcher projects
the effective public printing registry for deck-code resolution. When the pool names a reprint without
its own program, the benchmark can use a programmed Japanese printing with the same
registered card and face identities. Matches end at rules termination,
a host or engine stop, or 600 authoritative submissions. The match schedule uses seed
2824 and edge sampling uses seed 2854. Each JSONL file starts with its match seeds,
deck-pool indices, first chooser and SHA-256 proof. Each subsequent line records
the match index, authoritative submission index, advance ordinal, native question purpose and concrete shape.
The ordinal recovers the exact typed answer from the policy's search. The proof
covers that answer, question, both observations around the edge and its outcome.
The coordinates depend on the match and search paths. A rule change can change the
path even with the same seeds and deck pool. When replay skips a pinned coordinate,
the benchmark reports the first missing match, submission and advance ordinal.

Time mode checks the proof first and fails on a mismatch. It then samples each edge on the branch the AI
actually advances. The timer includes the native question read and submission
through the next stop. Hypothetical main-action and Quick stops can defer their options.
Later reads of those options and the default policy's choice before submission are
outside the timed advance, along with branch construction, scoring and proof collection.
When comparing eager and deferred stops, use the thinking set below to measure the time
the policy spends on both choosing and advancing.
Each edge contributes the median of its CPU samples.
The set and each question purpose report nearest-rank P50 and P95 with 95% percentile
bootstrap intervals from 2,000 resamples of the per-edge medians. The detailed output
includes P90, P99 and the breakdown by concrete question shape. The eight `speculation::` fixtures above remain available for diagnosis.

Run sampled benchmark commands from the repository root with Git history available
for the public printing registry's transition bases.

```bash
SVE_BENCH_SAMPLED=representative SVE_BENCH_MODE=time taskset -c 2 \
  uv run --project carddb --locked --no-default-groups --extra cli python sim/selfplay/benches/engine/run_sampled.py
SVE_BENCH_SAMPLED=diverse SVE_BENCH_MODE=time taskset -c 2 \
  uv run --project carddb --locked --no-default-groups --extra cli python sim/selfplay/benches/engine/run_sampled.py
```

Use the same CPU and build profile for both sets and any A/B comparison. The default
bench profile inherits fat LTO from release. The recorded baselines build with
`CARGO_PROFILE_BENCH_LTO=false CARGO_PROFILE_BENCH_CODEGEN_UNITS=16`, so set both when
comparing with them. Time mode replays each
representative edge twice and each diverse edge three times by default.
`SVE_BENCH_RUNS` overrides the repetitions. Use `SVE_BENCH_MODE=work` with
`--features bench-probes` for per-edge work counts. In trace mode the
existing Linux/glibc interceptor counts exact allocations and reallocations for
each timed region. The benchmark reads the totals to report both distributions,
and the raw trace is compatible with the stack profiler above.

```bash
cc -O2 -fPIC -shared sim/selfplay/benches/engine/alloc-profile.c -ldl -o /tmp/sve-alloc.so
CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER='env LD_PRELOAD=/tmp/sve-alloc.so SVE_ALLOC_LOG=/tmp/sve-sampled.raw' \
SVE_BENCH_SAMPLED=representative SVE_BENCH_MODE=trace taskset -c 2 \
  uv run --project carddb --locked --no-default-groups --extra cli python sim/selfplay/benches/engine/run_sampled.py --features bench-alloc
```

Run the local `verify` command only when changing the sampled fixtures, the deck pool
or the sampling code. It replays the representative and diverse sets, generates the thinking
set again, and compares the complete JSONL bytes of all three.
To inspect a changed workload, create an output directory, then generate into it
and compare its files with the fixtures before adopting a new baseline.
Use `generate:representative`, `generate:diverse` or `generate:thinking` to regenerate just one set.

```bash
SVE_BENCH_SAMPLED=verify \
  uv run --project carddb --locked --no-default-groups --extra cli python sim/selfplay/benches/engine/run_sampled.py
SVE_BENCH_SAMPLED=generate SVE_BENCH_SAMPLED_OUT=/tmp/sve-sampled \
  uv run --project carddb --locked --no-default-groups --extra cli python sim/selfplay/benches/engine/run_sampled.py
```

### Thinking set

Use the **thinking** set to time whole thinks. It is the main A/B measure for search work. Its
1,000 points are decision points of the representative schedule's 48 `lookahead` matches. At
each point a fresh `lookahead` seat answers once, with the default 5,000 decision edges and 64
candidates and a think seed derived from the point. The time covers the whole think: the
default answer, the hypothetical game, the candidates, each candidate's step and its value.
Building the seat and checking the proof stay outside it.

The `thinking.jsonl` header records each match's decks, seed, first-player chooser and result.
For each seat it records one character per decision point: the position of the submitted
answer in the shared candidate order, or `.` for the default answer. Every other answer is the
default policy's, and the default policy hears every result, as it did in the match. Generation
drives each match with `lookahead` seats, then replays the recorded answers. It fails unless
every consultation sends and receives the same messages and both records are used exactly.

Generation tags each decision point with its turn band and with what its seat answered in the
think's branches: payments (costs, materials, routes and evolution payments), targets,
triggers, Quick windows that offer a play besides Pass, and normal evolution. Further tags mark
a branch that ends the game and a think that valued no answer (`fallback`). Only answers the
rules took count. Each floored tag first gets its points, a match at a time. The rest are drawn
at random with seed 2861. The floors are pinned from the first census, and a generation that
cannot meet one fails. The floors change the mix, so read totals and percentiles as a fixed
workload rather than natural frequencies.

Time mode first checks the file's proof, the pinned inputs, and the count and order of the points.
It then replays each match up to its last point. At each point the think is timed on the stop
the host has just built for the seat, before the replay gives the recorded answer.
`SVE_BENCH_RUNS` replays each match that many times before the next one. The benchmark hashes
the point's coordinates, authorized observation and question, returned command or error,
complete thought and any refusal after timing and before replay advances. It reports results
after the proof matches on every repetition.

The time, trace and work reports identify the set's proof, the measurement, mode and run count.
Time mode gives `timed_cpu_ns` (every timed think), `median_cpu_ns` (per-point medians), wall time
from replay through proof checks, peak RSS and work totals.
Sums and percentiles by tag and candidate count follow, then one `point` line per point. Points
of one match are correlated, so the percentiles describe this workload without intervals.
Compare runs with the same replay timing method, proof, mode, run count and total field, using
process totals paired in blocks.

```bash
SVE_BENCH_SAMPLED=thinking SVE_BENCH_MODE=time taskset -c 2 \
  uv run --project carddb --locked --no-default-groups --extra cli python sim/selfplay/benches/engine/run_sampled.py
```

#### Deep-chain expansion

A one-step think steps each candidate once. Use the **deep-chain expansion** to time stepping
again from what a step reached: further actions of the same turn, then later turns.
`thinking:expand` times it on 300 of the 1,000 points. They are drawn from the set's points by
the same tags, with floors of 20 per tag and 10 for the end of the game, and seed 2862. At each
point it starts from the same stop and think seed as the `lookahead` think, and uses only the
public speculation API:

- One `Stop::speculate` makes the root. The frontier then gives its highest-valued node, the
  earliest added on a tie.
- Each answer a taken node lists, at most 64, is stepped in order. A step whose answer the rules
  took, and whose play settled without being returned, is observed, valued by `material` and
  added to the frontier.
- One meter with 300 answers covers the whole expansion, counted as a think's meter counts them.
  The budget is read before a node is taken and before each answer, so the expansion ends when
  the budget is spent, when no node is left, or when the stop cannot be speculated on.

CPU time includes the expansion and the release of the games it created. It frees untaken nodes
and unsettled steps' games in a second timed span, after reading their standing outside the timer.
Unsettled games are inspected on temporary copies to keep question building and cleanup outside
the timer. Allocation trace and work counters cover the expansion before those standing reads
and the release of the remaining games. The proof records:

- each taken node's list and whether it is partial, or why it listed nothing: the game ended
  (with a winner or draw), it faulted, its open question yielded no listed answer, or listing failed;
- each step's result, whether it settled or was returned, and the faults it was charged, since an
  applied answer can still fault while its play settles;
- each added node's parent, answer, value and the observation it was valued on;
- the standing of each untaken node, including a winner or draw, and the standing read for each
  unsettled step that returned a game.

After timing, the trace is hashed with the point's coordinates, authorized observation and
question into the point's expansion proof, and the observations it kept are freed. The file's
header pins the expansion separately: the thinking set's inputs, the budget, the candidate limit
and the draw. So the lookahead proofs stay as they were.

Time mode reports each expansion's end and work: nodes taken and listed, candidate answers
listed across those nodes, steps, valued nodes, leaves by reason, the deepest node, the nodes
added in their parent's turn (`same_turn`), the longest run of such steps down one path
(`chain`), and the meter's totals. The overall and per-point reports count untaken nodes,
untaken nodes at a finished game, and unsettled steps with a game, including how many show a
fault when inspected. CPU sums and percentiles are grouped by tag, end reason and
root candidate count. The report also gives distributions for depth, `same_turn` and `chain`
and a line per expanded point. Pair `thinking:expand` results with the same run settings.

```bash
SVE_BENCH_SAMPLED=thinking:expand SVE_BENCH_MODE=time taskset -c 2 \
  uv run --project carddb --locked --no-default-groups --extra cli python sim/selfplay/benches/engine/run_sampled.py
```

### CodSpeed

The `codspeed` workflow runs a subset of these benchmarks on every push to `main` and on pull
requests that change `sim/`, the Cargo manifests or the toolchain. CodSpeed's simulation mode
runs each benchmark once under Valgrind and estimates its time from instructions and cache
behaviour, so results compare across runs without a quiet machine. CodSpeed reports the change
against the base commit on the pull request. The result is informational: `ci-ok` does not wait
for it.

[`codspeed-divan-compat`](https://codspeed.io/docs/reference/codspeed-rust/divan) stands in for
Divan. Without the `codspeed` cfg it runs CodSpeed's copy of Divan, so local runs stay as above.
`cargo codspeed build` uses the bench profile, which inherits fat LTO and one codegen unit from
release; the workflow also sets both explicitly. `cargo-codspeed` adds full debug info, which
ran the fat LTO link out of memory on a hosted runner, so `.github/ci/codspeed_rustc.sh` lowers
it to line tables. Builds with more codegen units let instruction counts move about 1.6% when
an unrelated function changes how the code is split and inlined.

The simulation runs about 50 times slower, so the workflow selects:

| Benchmark                                              | Work                                                                         |
| ------------------------------------------------------ | ---------------------------------------------------------------------------- |
| `loading::{compile_schema, lower_authors, select_all}` | Loading the authored effects                                                 |
| `matches::full_match[elf-royal]`                       | One fixed whole match                                                        |
| `speculation::root[opening, trigger]`                  | Building the hypothetical game at two fixed stops                            |
| `sampled::representative_steps`                        | The first 64 edges of the representative set, advanced in one run            |
| `sampled::thinking::lookahead_think`                   | A whole `lookahead` think at the first thinking point with each of four tags |

The two sampled benchmarks need `--features bench-steps` and the public printing projection, so
the workflow builds every benchmark with that feature: each native advance also checks for a
benchmark observer. `representative_steps` replays the set's matches to each edge. It copies the
branch just before the AI advances it and times the copies' advances together after the replay.
A copy shares the branch's game, so it copies each shared part it writes, even one the branch
already owned after earlier advances. The AI's own advance has already filled the caches the
copy reads. Unlike the sampled set's time mode, this measures a warm edge. `lookahead_think`
times a fresh think first and then checks the point's proof. Its tags are `payment`,
`turns_3_4`, `quick` and `evolution`.

The speculation and both sampled benchmarks check pins taken from the public inputs or from the
matches played on them. When `authored/` or `card-data/` changes those, the benchmarks fail
until the pins are renewed: `generate:representative` or `generate:thinking` for the sets,
and the input hashes in `speculation.rs` and the proofs in `speculation.json`. The
workflow runs them as separate groups, so the others still reach CodSpeed, and then fails the
job with the failed groups and panic locations.

```bash
uv run --project carddb --locked --no-default-groups --extra cli \
  python sim/selfplay/benches/engine/run_sampled.py --printings /tmp/sve-deck-printings.json
SVE_BENCH_PRINTINGS=/tmp/sve-deck-printings.json \
  python3 .github/ci/rust_tests.py bench --locked -p sve-selfplay --bench engine --features bench-steps -- \
  'sampled::(representative_steps|thinking::lookahead_think)'
```

## Tests

`python3 .github/ci/rust_tests.py test --locked -p sve-selfplay` plays a synthetic export end
to end, baselines with and without seated strategies and a schedule on a pool of deck codes
included, judges a sealed contest from that schedule's reports, and, on the public card inputs
the wrapper generates, plays two fixed seeds for 30 submissions each. Large runs, baselines
and schedules on real cards are a local job.
