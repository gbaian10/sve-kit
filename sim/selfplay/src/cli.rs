//! The tool's commands: compose inputs, run seeds, replay records, play a baseline or a
//! schedule, seal a contest and judge it from schedule reports.

use crate::arena::{sha256, sha256_of};
use crate::baseline::{Baseline, peak_kib, restart_peak};
use crate::contest::{Contest, ScheduleReport};
use crate::deck_pool::DeckPool;
use crate::lineup::Lineup;
use crate::play::{End, Limits, Record, StepCost, replay};
use crate::published::{Published, compose};
use crate::report::{Report, run_seeds_with_validation};
use crate::schedule::{Schedule, Standing};
use alloc::collections::BTreeMap;
use core::fmt::Display;
use core::num::NonZero;
use serde_json::{Value, json};
use std::fs::{File, create_dir_all, read, read_to_string, write};
use std::io::{BufWriter, Write};
use std::path::Path;
use std::thread::available_parallelism;
use std::time::Instant;

const USAGE: &str = "usage:
  sve-selfplay prepare <reader-dir> <export-root> <out-dir>
  sve-selfplay run [--decks <decks.json>] [--verify-games <count>] <inputs.json> <programs.json> <out-dir> <first-seed> <games> [jobs] [records]
  sve-selfplay replay <inputs.json> <programs.json> <records.jsonl> <timings.jsonl>
  sve-selfplay baseline <inputs.json> <programs.json> <baseline.json> <out-dir>
  sve-selfplay schedule [--replay] <inputs.json> <programs.json> <export-root> <pool.jsonl> <schedule.json> <out-dir> [jobs]
  sve-selfplay seal <contest.json>
  sve-selfplay stats [--sealed <sha256>] <contest.json> <stats.json> <schedule-out-dir>...";

/// The most threads a schedule plays on unless the command line names a number.
const JOBS_CEILING: usize = 20;

fn failed<E>(error: E) -> String
where
    E: Display,
{
    error.to_string()
}

fn load(inputs: &str, programs: &str, log: &mut dyn Write) -> Result<(Published, String), String> {
    let start = Instant::now();
    let document = read_to_string(inputs).map_err(failed)?;
    let published = Published::new(&document, &read_to_string(programs).map_err(failed)?)?;
    writeln!(
        log,
        "prepared in {:.1}s: {} eligible printings, {} excluded, {} without a program",
        start.elapsed().as_secs_f64(),
        published.arena().pools.eligible().len(),
        published.excluded().len(),
        published.unprogrammed(),
    )
    .map_err(failed)?;
    Ok((published, document))
}

fn write_line<W>(out: &mut W, value: &Value) -> Result<(), String>
where
    W: Write,
{
    serde_json::to_writer(&mut *out, value).map_err(failed)?;
    out.write_all(b"\n").map_err(failed)
}

fn number(text: Option<&String>, default: u64) -> Result<u64, String> {
    text.map_or(Ok(default), |value| value.parse().map_err(failed))
}

fn run(mut arguments: &[String], log: &mut dyn Write) -> Result<(), String> {
    let mut decks = None;
    let mut verify_games = None;
    while let [flag, value, rest @ ..] = arguments {
        match flag.as_str() {
            "--decks" if decks.is_none() => decks = Some(value),
            "--verify-games" if verify_games.is_none() => verify_games = Some(value),
            "--decks" | "--verify-games" => return Err(USAGE.into()),
            _ => break,
        }
        arguments = rest;
    }
    let [inputs, programs, out, first, games, rest @ ..] = arguments else {
        return Err(USAGE.into());
    };
    let (first, games): (u64, u64) = (
        first.parse().map_err(failed)?,
        games.parse().map_err(failed)?,
    );
    let jobs = usize::try_from(number(rest.first(), 4)?).map_err(failed)?;
    let records = number(rest.get(1), 0)?;
    let verify_games = number(verify_games, 0)?.min(games);
    let (mut published, _) = load(inputs, programs, log)?;
    let out = Path::new(out);
    create_dir_all(out).map_err(failed)?;
    if let Some(decks) = decks {
        let refused = published.list(&read_to_string(decks).map_err(failed)?)?;
        let lineup = published.arena().lineup.as_ref().map_or(0, Lineup::len);
        writeln!(log, "{lineup} listed decks, {} refused", refused.len()).map_err(failed)?;
        let refused: Vec<Value> = refused
            .iter()
            .map(|deck| json!({"label": deck.label, "reason": deck.reason}))
            .collect();
        write(out.join("refused-decks.json"), json!(refused).to_string()).map_err(failed)?;
        if lineup == 0 {
            return Err(format!(
                "deck list: no deck can be played ({} refused)",
                refused.len()
            ));
        }
    }
    let excluded: Vec<Value> = published
        .excluded()
        .iter()
        .map(|card| json!({"number": card.number, "reason": card.reason}))
        .collect();
    write(out.join("excluded.json"), json!(excluded).to_string()).map_err(failed)?;
    let mut failures = BufWriter::new(File::create(out.join("failures.jsonl")).map_err(failed)?);
    let mut kept = BufWriter::new(File::create(out.join("records.jsonl")).map_err(failed)?);
    let mut report = Report::default();
    let mut done = 0_u64;
    let mut problem = None;
    let start = Instant::now();
    let limits = Limits::default();
    let arena = published.arena();
    run_seeds_with_validation(arena, first, games, jobs, limits, verify_games, |played| {
        report.add(arena, &played);
        done = done.saturating_add(1);
        let mut write_out = || -> Result<(), String> {
            if let End::Failed(failure) = &played.end {
                let entry = json!({"seed": played.record.seed, "failure": failure, "record": played.record});
                write_line(&mut failures, &entry)?;
                // A long run can be interrupted; what was found so far must already be on disk.
                failures.flush().map_err(failed)?;
            }
            if played.record.seed.saturating_sub(first) < records {
                write_line(&mut kept, &json!(played.record))?;
            }
            if done.is_multiple_of(100) || done == games {
                writeln!(
                    log,
                    "{done}/{games} matches, {}s",
                    start.elapsed().as_secs()
                )
                .map_err(failed)?;
            }
            Ok(())
        };
        if let Err(error) = write_out() {
            problem.get_or_insert(error);
        }
    });
    kept.flush().map_err(failed)?;
    let mut summary = report.summary(arena);
    if let Some(fields) = summary.as_object_mut() {
        fields.insert("first_seed".into(), json!(first));
        fields.insert("jobs".into(), json!(jobs));
        fields.insert("verify_games".into(), json!(verify_games));
        fields.insert("wall_seconds".into(), json!(start.elapsed().as_secs()));
    }
    write(
        out.join("summary.json"),
        serde_json::to_string_pretty(&summary).map_err(failed)?,
    )
    .map_err(failed)?;
    write(out.join("cards.json"), report.cards().to_string()).map_err(failed)?;
    problem.map_or(Ok(()), Err)
}

fn replay_records(arguments: &[String], log: &mut dyn Write) -> Result<(), String> {
    let [inputs, programs, records, timings] = arguments else {
        return Err(USAGE.into());
    };
    let (published, _) = load(inputs, programs, log)?;
    let mut out = BufWriter::new(File::create(timings).map_err(failed)?);
    let mut ends = BTreeMap::<String, u64>::new();
    let mut named_divergence = false;
    for text in read_to_string(records).map_err(failed)?.lines() {
        // A line of `failures.jsonl` wraps its record; a line of `records.jsonl` is one.
        let mut entry: Value = serde_json::from_str(text).map_err(failed)?;
        let wrapped = entry.get_mut("record").map(Value::take);
        let record: Record = serde_json::from_value(wrapped.unwrap_or(entry)).map_err(failed)?;
        let played = replay(
            published.arena(),
            &record,
            record.limits.unwrap_or_default(),
        );
        let (kind, end) = match &played.end {
            End::Finished { .. } => ("finished", "finished".to_owned()),
            End::Failed(failure) => (
                failure.kind,
                format!("{}: {}", failure.kind, failure.detail),
            ),
        };
        let count = ends.entry(kind.to_owned()).or_default();
        *count = count.saturating_add(1);
        named_divergence |= kind == "replay" && record.strategies.is_some();
        let costs = |pick: fn(&StepCost) -> u64| played.costs.iter().map(pick).collect::<Vec<_>>();
        write_line(
            &mut out,
            &json!({
                "seed": record.seed,
                "end": end,
                "think_micros": costs(|cost| cost.think_micros),
                "engine_micros": costs(|cost| cost.engine_micros),
                "encode_micros": costs(|cost| cost.encode_micros),
            }),
        )?;
    }
    out.flush().map_err(failed)?;
    writeln!(log, "replayed: {}", json!(ends)).map_err(failed)?;
    // Keep the original diagnostic for a batch of command-only replays.
    ends.get("replay").map_or(Ok(()), |diverged| {
        let message = if named_divergence {
            format!("records with replay differences: {diverged}")
        } else {
            format!("{diverged} records did not replay to their receipts")
        };
        Err(message)
    })
}

fn baseline(arguments: &[String], log: &mut dyn Write) -> Result<(), String> {
    let [inputs, programs, file, out] = arguments else {
        return Err(USAGE.into());
    };
    let (mut published, document) = load(inputs, programs, log)?;
    let inputs_sha256 = sha256(&document);
    drop(document);
    let baseline: Baseline = serde_json::from_str(&read_to_string(file).map_err(failed)?)
        .map_err(|error| format!("baseline: {error}"))?;
    let fixtures = baseline.resolve(&mut published)?;
    let arena = published.arena();
    let out = Path::new(out);
    create_dir_all(out).map_err(failed)?;
    let mut failures = BufWriter::new(File::create(out.join("failures.jsonl")).map_err(failed)?);
    let mut records = BufWriter::new(File::create(out.join("records.jsonl")).map_err(failed)?);
    // Loading the inputs and admitting the decks has its own peak; the matches' is counted apart.
    let prepared = peak_kib();
    let restarted = restart_peak();
    let mut report = Report::default();
    let mut matches = Vec::new();
    let start = Instant::now();
    for fixture in &fixtures {
        let (played, checked) = fixture.play(arena, baseline.limits);
        if let Some(entry) = report.add_checked(arena, &played, checked.diverged.as_deref()) {
            write_line(&mut failures, &entry)?;
        }
        write_line(&mut records, &json!(played.record))?;
        let [first, second] = &checked.pairing.decks;
        writeln!(
            log,
            "{}/{} {first} vs {second}, seed {}: {} after {} submissions{}",
            matches.len().saturating_add(1),
            fixtures.len(),
            checked.pairing.seed,
            checked.end,
            checked.decisions,
            checked
                .diverged
                .as_ref()
                .map_or_else(String::new, |difference| format!("; {difference}")),
        )
        .map_err(failed)?;
        matches.push(checked);
    }
    failures.flush().map_err(failed)?;
    records.flush().map_err(failed)?;
    let wall_seconds = start.elapsed().as_secs();
    let matches_peak = peak_kib();
    let finished = matches
        .iter()
        .filter(|checked| checked.end == "finished")
        .count();
    let replayed = matches
        .iter()
        .filter(|checked| checked.end == "finished" && checked.diverged.is_none())
        .count();
    let mut summary = report.summary(arena);
    if let Some(fields) = summary.as_object_mut() {
        fields.insert("identity".into(), json!(baseline.identity));
        fields.insert("inputs_sha256".into(), json!(inputs_sha256));
        fields.insert("limits".into(), json!(baseline.limits));
        fields.insert("finished".into(), json!(finished));
        fields.insert("replayed".into(), json!(replayed));
        fields.insert("matches".into(), json!(matches));
        fields.insert(
            "peak_rss_kib".into(),
            json!({"prepare": prepared, "matches": matches_peak, "restarted": restarted}),
        );
        fields.insert("wall_seconds".into(), json!(wall_seconds));
    }
    write(
        out.join("summary.json"),
        serde_json::to_string_pretty(&summary).map_err(failed)?,
    )
    .map_err(failed)?;
    let agreement = if baseline
        .matches
        .iter()
        .any(|pair| pair.strategies.is_some())
    {
        "the same submissions, receipts and board"
    } else {
        "the same receipts and board"
    };
    writeln!(
        log,
        "{finished} of {} matches finished, {replayed} replayed to {agreement}",
        fixtures.len()
    )
    .map_err(failed)?;
    // The report is written either way; an unfinished or unreproduced match fails the command.
    if replayed == fixtures.len() {
        Ok(())
    } else {
        Err(format!(
            "baseline: {} of {} matches did not finish and replay to {agreement}",
            fixtures.len().saturating_sub(replayed),
            fixtures.len()
        ))
    }
}

/// Play a schedule on the installed pool and write its reports; `header` opens the summary.
fn play_schedule(
    published: &Published,
    schedule: &Schedule,
    (jobs, replays): (usize, bool),
    header: Value,
    out: &Path,
    log: &mut dyn Write,
) -> Result<(), String> {
    let arena = published.arena();
    let lineup = arena.lineup.as_ref().ok_or("schedule: no deck pool")?;
    create_dir_all(out).map_err(failed)?;
    let create = |name: &str| {
        File::create(out.join(name))
            .map(BufWriter::new)
            .map_err(failed)
    };
    let mut pairs = create("pairs.jsonl")?;
    let mut records = create("records.jsonl")?;
    let mut failures = create("failures.jsonl")?;
    // Loading the inputs and admitting the pool has its own peak; the matches' is counted apart.
    let prepared = peak_kib();
    let restarted = restart_peak();
    let mut report = Report::default();
    let mut standing = Standing::default();
    let start = Instant::now();
    schedule.run(arena, jobs, replays, |paired| {
        let line = paired.line(lineup);
        standing.add(&paired, &line);
        write_line(&mut pairs, &json!(line))?;
        for (index, (game, stated)) in paired.games.iter().zip(&line.games).enumerate() {
            let record = &game.played.record;
            write_line(&mut records, &json!(record))?;
            if let Some(mut entry) =
                report.add_checked(arena, &game.played, game.diverged.as_deref())
            {
                if let Some(fields) = entry.as_object_mut() {
                    fields.insert("pair".into(), json!(line.pair));
                    fields.insert("game".into(), json!(index));
                    fields.insert("responsible".into(), json!(stated.responsible));
                }
                write_line(&mut failures, &entry)?;
            }
        }
        // A long run can be interrupted; the pairing units played so far must be on disk.
        for written in [&mut pairs, &mut records, &mut failures] {
            written.flush().map_err(failed)?;
        }
        let done = line.pair.saturating_add(1);
        if done.is_multiple_of(100) || done == schedule.pairs {
            writeln!(
                log,
                "{done}/{} pairs, {}s",
                schedule.pairs,
                start.elapsed().as_secs()
            )
            .map_err(failed)?;
        }
        Ok(())
    })?;
    let wall = start.elapsed();
    let games = schedule.pairs.saturating_mul(2);
    let mut summary = report.summary(arena);
    if let Some(fields) = summary.as_object_mut() {
        for part in [header, standing.summary()] {
            if let Value::Object(entries) = part {
                fields.extend(entries);
            }
        }
        let millis = u64::try_from(wall.as_millis()).unwrap_or(u64::MAX);
        fields.insert(
            "games_per_hour".into(),
            json!(games.saturating_mul(3_600_000).checked_div(millis)),
        );
        fields.insert(
            "peak_rss_kib".into(),
            json!({"prepare": prepared, "matches": peak_kib(), "restarted": restarted}),
        );
        fields.insert("wall_seconds".into(), json!(wall.as_secs()));
    }
    write(
        out.join("summary.json"),
        serde_json::to_string_pretty(&summary).map_err(failed)?,
    )
    .map_err(failed)?;
    writeln!(
        log,
        "{} of {games} matches finished",
        summary.get("finished").and_then(Value::as_u64).unwrap_or(0)
    )
    .map_err(failed)?;
    // The reports are written either way; a match that does not replay fails the command.
    match standing.diverged() {
        0 => Ok(()),
        diverged => Err(format!("schedule: {diverged} matches did not replay")),
    }
}

fn schedule(arguments: &[String], log: &mut dyn Write) -> Result<(), String> {
    let (replays, arguments) = match arguments {
        [flag, rest @ ..] if flag == "--replay" => (true, rest),
        _ => (false, arguments),
    };
    let [inputs, programs, export, pool, file, out, rest @ ..] = arguments else {
        return Err(USAGE.into());
    };
    let jobs = match rest {
        [text] => text.parse::<NonZero<usize>>().map_err(failed)?.get(),
        [] => available_parallelism()
            .map_or(1, NonZero::get)
            .min(JOBS_CEILING),
        _ => return Err(USAGE.into()),
    };
    let (mut published, document) = load(inputs, programs, log)?;
    let inputs_sha256 = sha256(&document);
    drop(document);
    let schedule: Schedule = serde_json::from_str(&read_to_string(file).map_err(failed)?)
        .map_err(|error| format!("schedule: {error}"))?;
    let pool_text = read_to_string(pool).map_err(failed)?;
    let decks = DeckPool::parse(&pool_text)?;
    let admitted = decks.admit(Path::new(export), &mut published)?;
    writeln!(
        log,
        "pool {}: {} decks{}",
        decks.date,
        decks.decks.len(),
        if admitted.restrictions_covered {
            ""
        } else {
            "; the export does not state its restrictions complete on that date"
        }
    )
    .map_err(failed)?;
    // The installed path can be replaced while these engine and strategy builds are running.
    let executable =
        sha256_of(&read("/proc/self/exe").map_err(|error| format!("running executable: {error}"))?);
    let header = json!({
        "schedule": schedule,
        "pool": {"date": decks.date, "decks": decks.decks.len(), "sha256": sha256(&pool_text),
            "restrictions_covered": admitted.restrictions_covered},
        "identity": published.identity(),
        "inputs_sha256": inputs_sha256,
        "executable_sha256": executable,
        "jobs": jobs,
        "replays": replays,
    });
    play_schedule(
        &published,
        &schedule,
        (jobs, replays),
        header,
        Path::new(out),
        log,
    )
}

/// A contest file's bytes, its SHA-256 and the contest it states.
fn read_contest(file: &str) -> Result<(String, Contest), String> {
    let bytes = read(file).map_err(failed)?;
    let contest = Contest::parse(str::from_utf8(&bytes).map_err(failed)?)?;
    Ok((sha256_of(&bytes), contest))
}

fn seal(arguments: &[String], log: &mut dyn Write) -> Result<(), String> {
    let [file] = arguments else {
        return Err(USAGE.into());
    };
    let (digest, contest) = read_contest(file)?;
    writeln!(
        log,
        "contest {digest}: {} comparisons",
        contest.comparisons.len()
    )
    .map_err(failed)
}

fn stats(arguments: &[String], log: &mut dyn Write) -> Result<(), String> {
    let (sealed, arguments) = match arguments {
        [flag, digest, rest @ ..] if flag == "--sealed" => (Some(digest), rest),
        _ => (None, arguments),
    };
    let [file, out, directories @ ..] = arguments else {
        return Err(USAGE.into());
    };
    if directories.is_empty() {
        return Err(USAGE.into());
    }
    let (digest, contest) = read_contest(file)?;
    if let Some(sealed) = sealed
        && *sealed != digest
    {
        return Err(format!(
            "stats: the contest's SHA-256 is {digest}, not the sealed {sealed}"
        ));
    }
    let reports = directories
        .iter()
        .map(|directory| ScheduleReport::read(Path::new(directory)))
        .collect::<Result<Vec<_>, _>>()?;
    let judged = contest.judge(&reports)?;
    let seal = if sealed.is_some() { ", as sealed" } else { "" };
    writeln!(log, "contest {digest}{seal}").map_err(failed)?;
    let mut comparisons = Vec::new();
    for (verdict, line) in judged.verdicts {
        writeln!(log, "{line}").map_err(failed)?;
        comparisons.push(verdict);
    }
    let document = json!({
        "contest_sha256": digest,
        "sealed": sealed.is_some(),
        "split": contest.split,
        "budget": contest.budget,
        "unfinished": contest.unfinished,
        "reports": judged.reports,
        "comparisons": comparisons,
    });
    write(
        out,
        serde_json::to_string_pretty(&document).map_err(failed)?,
    )
    .map_err(failed)
}

fn prepare(arguments: &[String]) -> Result<(), String> {
    let [reader, export, out] = arguments else {
        return Err(USAGE.into());
    };
    let (inputs, programs) = compose(Path::new(reader), Path::new(export))?;
    let out = Path::new(out);
    create_dir_all(out).map_err(failed)?;
    write(out.join("inputs.json"), inputs).map_err(failed)?;
    write(out.join("programs.json"), programs).map_err(failed)
}

/// Run one command line; progress goes to `log`.
///
/// # Errors
/// Wrong usage, unreadable inputs or an unwritable output directory.
pub fn command(arguments: &[String], log: &mut dyn Write) -> Result<(), String> {
    match arguments.split_first() {
        Some((name, rest)) if name == "prepare" => prepare(rest),
        Some((name, rest)) if name == "run" => run(rest, log),
        Some((name, rest)) if name == "replay" => replay_records(rest, log),
        Some((name, rest)) if name == "baseline" => baseline(rest, log),
        Some((name, rest)) if name == "schedule" => schedule(rest, log),
        Some((name, rest)) if name == "seal" => seal(rest, log),
        Some((name, rest)) if name == "stats" => stats(rest, log),
        Some(_) | None => Err(USAGE.into()),
    }
}
