//! The whole tool on a synthetic public export: compose the inputs, run seeds, replay records,
//! play a baseline or a schedule.

#![expect(
    clippy::unwrap_used,
    reason = "A malformed synthetic export or an unwritable temporary folder invalidates these tests."
)]
#![expect(
    clippy::default_numeric_fallback,
    reason = "test fixtures are literal JSON"
)]

#[path = "../../battle-host/tests/support/fixture.rs"]
mod fixture;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use core::slice::from_ref;
use serde_json::{Value, json};
use std::env::temp_dir;
use std::fs::{create_dir_all, read_dir, read_to_string, remove_dir_all, write};
use std::path::{Path, PathBuf};
use std::process::id;
use sve_battle_contract::Seat;
use sve_selfplay::baseline::Baseline;
use sve_selfplay::cli::command;
use sve_selfplay::play::{End, Limits, Record, diverged, play, play_seats, play_setup, replay};
use sve_selfplay::published::Published;
use sve_selfplay::strategy::Kind;

const CARDS: usize = 60;

fn number(index: usize) -> String {
    format!("t-{index:03}")
}

fn identifier(prefix: &str, index: usize) -> String {
    format!("{prefix}:{index:032x}")
}

/// Sixty vanilla neutral followers, each with an empty program: enough names for any deck.
/// One attack on a leader ends the match, which keeps these debug-build matches short.
fn export() -> (Value, String) {
    export_with(CARDS, &[], None)
}

fn export_with(
    size: usize,
    abilities: &[Value],
    reprint: Option<(usize, &str)>,
) -> (Value, String) {
    let text = (!abilities.is_empty()).then_some("Synthetic fanfare.");
    let fields = if abilities.is_empty() {
        json!([])
    } else {
        json!([{"kind": "effect"}])
    };
    let printings: Vec<_> = (0..size)
        .map(|index| (index, number(index)))
        .chain(reprint.map(|(card, printed)| (card, printed.to_owned())))
        .collect();
    let snapshot = printings
        .iter()
        .map(|(card, printed)| {
            json!({"number":printed,"faces":[{"name":number(*card),
                "card_class":"ニュートラル","card_type":"フォロワー","cost":"1","power":"20",
                "hp":"1","traits":[],"text":text,"sections":[],"title":"synthetic"}]})
            .to_string()
        })
        .collect::<Vec<_>>()
        .join("\n");
    let mut rules: Value = serde_json::from_str(&fixture::rules(&snapshot, &number(0))).unwrap();
    *rules.pointer_mut("/input/kind").unwrap() = json!("resolved");
    *rules.pointer_mut("/titles/0/anchor").unwrap() =
        json!({"kind":"face-id","region":"jp","face_id":identifier("f", 0)});
    let mut references = fixture::references(&snapshot);
    references.wording = Some(
        serde_json::from_value(json!({
            "manifest_sha256": format!("sha256:{}", fixture::MANIFEST),
            "faces": printings.iter().map(|(card, printed)| json!({"card_no":printed,"native_face":0_u8,
                "face_id":identifier("f", *card),
                "revisions":[{"revision_id":format!("revision-{card}"),"fields":fields}]}))
                .collect::<Vec<_>>(),
        }))
        .unwrap(),
    );
    let programs = json!({
        "format_version":"4.2.0",
        "trigger_icons": {},
        "entries": (0..size).map(|index| json!({"id":number(index),"dsl_version":"1.0",
            "ast":{"card_id":identifier("c", index),"scope":"shared",
                "faces":{(identifier("f", index)):{"abilities":abilities}}}})).collect::<Vec<_>>(),
        "printings": (0..size).map(|index| (identifier("c", index),
            json!({"representative":format!("test-{}", number(index)),"tokens":[]})))
            .collect::<serde_json::Map<_, _>>(),
    })
    .to_string();
    let projection = json!({
        "descriptor":{"key":"programs","path":"blobs/programs.json",
            "sha256":format!("sha256:{}", fixture::hex(programs.as_bytes()))},
        "engine_identity":{"Resolved":{"region":"jp","snapshot_sha256":references.snapshot_sha256,
            "faces":[{"card_no":number(0),"face_ordinal":0_u8,"face_id":identifier("f", 0),
                "rules_name_id":"synthetic-name","title_code":"synthetic_empty"}]}},
        "printings": printings.iter().map(|(card, printed)| json!({"printing_id":format!("test-{printed}"),
            "card_no":printed,"card_id":identifier("c", *card),
            "faces":[{"face_id":identifier("f", *card),"revision_id":format!("revision-{card}"),
                "cost":1_u8,"rules_name":number(*card)}]})).collect::<Vec<_>>(),
    });
    let reader = json!({"snapshot":snapshot,"rules":rules.to_string(),
        "references":references,"projection":projection});
    (reader, programs)
}

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = temp_dir().join(format!("sve-selfplay-{}-{name}", id()));
        create_dir_all(&path).unwrap();
        Self(path)
    }

    fn text(&self, name: &str) -> String {
        self.0.join(name).to_str().unwrap().to_owned()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        drop(remove_dir_all(&self.0));
    }
}

/// The reader's output folder and the export root holding the program blob.
fn written(folder: &Folder) {
    let (reader, programs) = export();
    write_export(folder, &reader, &programs);
}

fn write_export(folder: &Folder, reader: &Value, programs: &str) {
    let text = |name: &str| reader.get(name).and_then(Value::as_str).unwrap().to_owned();
    let root = folder.0.join("reader");
    create_dir_all(&root).unwrap();
    write(root.join("snapshot.jsonl"), text("snapshot")).unwrap();
    write(root.join("rules.json"), text("rules")).unwrap();
    write(
        root.join("references.json"),
        reader["references"].to_string(),
    )
    .unwrap();
    write(
        root.join("program-projection.json"),
        reader["projection"].to_string(),
    )
    .unwrap();
    create_dir_all(folder.0.join("export/blobs")).unwrap();
    write(folder.0.join("export/blobs/programs.json"), programs).unwrap();
}

fn run(arguments: &[&str]) -> Result<String, String> {
    let mut log = Vec::new();
    let owned: Vec<String> = arguments.iter().map(|&text| text.to_owned()).collect();
    command(&owned, &mut log).map(|()| String::from_utf8(log).unwrap())
}

fn json_lines(path: &Path) -> Vec<Value> {
    read_to_string(path)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[test]
fn seeds_run_from_a_composed_export_and_their_records_replay() {
    let folder = Folder::new("run");
    written(&folder);
    run(&[
        "prepare",
        &folder.text("reader"),
        &folder.text("export"),
        &folder.text("inputs"),
    ])
    .unwrap();
    let (inputs, programs) = (
        folder.text("inputs/inputs.json"),
        folder.text("inputs/programs.json"),
    );
    let log = run(&[
        "run",
        &inputs,
        &programs,
        &folder.text("out"),
        "7",
        "3",
        "2",
        "2",
    ])
    .unwrap();
    assert!(log.contains("60 eligible printings"), "{log}");
    assert!(log.contains("3/3 matches"), "{log}");

    let summary: Value =
        serde_json::from_str(&read_to_string(folder.0.join("out/summary.json")).unwrap()).unwrap();
    assert_eq!(summary["games"], 3);
    assert_eq!(summary["first_seed"], 7);
    assert_eq!(summary["verify_games"], 0);
    assert_eq!(summary["step_encode_micros"]["total"], 0);
    assert_eq!(summary["failures"], json!([]), "{summary}");
    // Vanilla followers can only be played and attack: every match ends by the rules.
    let finished: u64 = ["p1", "p2", "draw"]
        .iter()
        .filter_map(|outcome| summary["outcomes"][outcome].as_u64())
        .sum();
    assert_eq!(finished, 3, "{summary}");
    assert_eq!(
        summary["step_engine_micros"]["count"],
        summary["match_decisions"]["total"]
    );
    assert_eq!(
        json_lines(&folder.0.join("out/failures.jsonl")),
        Vec::<Value>::new()
    );

    let records = folder.text("out/records.jsonl");
    assert_eq!(json_lines(Path::new(&records)).len(), 2);
    let timings = folder.text("out/timings.jsonl");
    let replay_log = run(&["replay", &inputs, &programs, &records, &timings]).unwrap();
    assert!(
        replay_log.contains(r#"replayed: {"finished":2}"#),
        "{replay_log}"
    );
    let replayed = json_lines(Path::new(&timings));
    assert_eq!(replayed.len(), 2);
    for (line, record) in replayed.iter().zip(json_lines(Path::new(&records))) {
        assert_eq!(line["end"], "finished");
        assert_eq!(line["seed"], record["seed"]);
        assert_eq!(
            line["engine_micros"].as_array().unwrap().len(),
            record["steps"].as_array().unwrap().len()
        );
    }

    // A failure line wraps its record; one whose receipts no longer hold fails the command.
    let mut kept = json_lines(Path::new(&records));
    let wrapped = json!({"seed": kept[0]["seed"], "failure": {}, "record": kept[0]});
    kept[1]["steps"].as_array_mut().unwrap().remove(0);
    let mixed = folder.text("out/mixed.jsonl");
    write(&mixed, format!("{wrapped}\n{}\n", kept[1])).unwrap();
    let diverged = run(&["replay", &inputs, &programs, &mixed, &timings]).unwrap_err();
    assert_eq!(diverged, "1 records did not replay to their receipts");
    let ends: Vec<String> = json_lines(Path::new(&timings))
        .iter()
        .map(|line| line["end"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(ends[0], "finished");
    assert!(
        ends[1].starts_with("replay: step 0 got rejected"),
        "{ends:?}"
    );
}

/// A listed deck of `size` cards, one copy each from `first` on.
fn listed(label: &str, weight: u64, first: usize, size: usize) -> Value {
    let main: serde_json::Map<String, Value> = (first..first.saturating_add(size))
        .map(|index| (number(index), json!(1)))
        .collect();
    json!({"label": label, "weight": weight,
        "construction": {"kind": "title", "value": "synthetic_empty"}, "main": main})
}

#[test]
fn listed_decks_are_drawn_by_weight_and_their_cards_counted() {
    let folder = composed("listed");
    let mut unknown = listed("unknown", 5, 0, 40);
    unknown["main"]["t-999"] = json!(1);
    unknown["main"].as_object_mut().unwrap().remove("t-000");
    let mut wrong_section = listed("wrong section", 5, 0, 41);
    wrong_section["main"]
        .as_object_mut()
        .unwrap()
        .remove("t-040");
    wrong_section["evolve"] = json!({"t-040": 1});
    let mut unknown_class = listed("unknown class", 5, 0, 40);
    unknown_class["construction"] = json!({"kind": "class", "value": "invalid-class"});
    let list = json!({"decks": [
        listed("low", 1, 0, 40),
        listed("high", 3, 20, 40),
        listed("short", 5, 0, 39),
        unknown,
        listed("idle", 0, 0, 40),
        wrong_section,
        unknown_class,
    ]});
    write(folder.0.join("decks.json"), list.to_string()).unwrap();
    let log = run(&[
        "run",
        "--verify-games",
        "2",
        "--decks",
        &folder.text("decks.json"),
        &folder.text("inputs/inputs.json"),
        &folder.text("inputs/programs.json"),
        &folder.text("out"),
        "0",
        "8",
        "2",
    ])
    .unwrap();
    assert!(log.contains("2 listed decks, 5 refused"), "{log}");
    let refused: Value =
        serde_json::from_str(&read_to_string(folder.0.join("out/refused-decks.json")).unwrap())
            .unwrap();
    assert_eq!(
        refused,
        json!([
            {"label": "short", "reason": "main deck has 39 cards"},
            {"label": "unknown", "reason": "admission: MissingSnapshot"},
            {"label": "idle", "reason": "weight is zero"},
            {"label": "wrong section", "reason": "t-040 is in the wrong deck section"},
            {"label": "unknown class", "reason": "invalid-class is not a snapshot class"}
        ])
    );

    let summary: Value =
        serde_json::from_str(&read_to_string(folder.0.join("out/summary.json")).unwrap()).unwrap();
    assert_eq!(summary["verify_games"], 2);
    assert!(summary["step_encode_micros"]["total"].as_u64().unwrap() > 0);
    assert_eq!(summary["failures"], json!([]), "{summary}");
    let lineup = summary["lineup"].as_array().unwrap();
    let seats = |label: &str| {
        lineup
            .iter()
            .find(|deck| deck["label"] == label)
            .map_or(0, |deck| deck["seats"].as_u64().unwrap())
    };
    assert_eq!(seats("low").saturating_add(seats("high")), 16, "{summary}");
    assert!(seats("low") > 0 && seats("high") > 0, "{summary}");
    let mirrors: u64 = lineup
        .iter()
        .map(|deck| deck["mirrors"].as_u64().unwrap())
        .sum();
    assert!(mirrors > 0, "{summary}");
    for deck in lineup {
        let results: u64 = ["wins", "losses", "draws", "failures"]
            .iter()
            .map(|field| deck[field].as_u64().unwrap())
            .sum();
        assert_eq!(results, deck["seats"].as_u64().unwrap(), "{deck}");
    }

    let cards: Value =
        serde_json::from_str(&read_to_string(folder.0.join("out/cards.json")).unwrap()).unwrap();
    // Either deck contains t-020, including in a mirror.
    assert_eq!(cards["t-020"]["built"], 8);
    assert!(cards.get("t-060").is_none());
    let total = |field: &str| -> u64 {
        cards
            .as_object()
            .unwrap()
            .values()
            .map(|card| card[field].as_u64().unwrap())
            .sum()
    };
    // Vanilla followers are played onto the field; nothing evolves and no ability exists.
    assert!(total("played") > 0, "{cards}");
    assert_eq!(total("played"), total("entered"), "{cards}");
    for field in ["abilities", "resolved", "evolved", "failed"] {
        assert_eq!(total(field), 0, "{field}");
    }
}

#[test]
fn a_deck_list_that_plays_nothing_is_refused() {
    let folder = Folder::new("unlisted");
    written(&folder);
    run(&[
        "prepare",
        &folder.text("reader"),
        &folder.text("export"),
        &folder.text("inputs"),
    ])
    .unwrap();
    let inputs = [
        folder.text("inputs/inputs.json"),
        folder.text("inputs/programs.json"),
    ];
    let attempt = |list: &str| {
        write(folder.0.join("decks.json"), list).unwrap();
        run(&[
            "run",
            "--decks",
            &folder.text("decks.json"),
            &inputs[0],
            &inputs[1],
            &folder.text("out"),
            "0",
            "1",
        ])
        .unwrap_err()
    };
    let none = json!({"decks": [listed("short", 1, 0, 39)]}).to_string();
    assert_eq!(
        attempt(&none),
        "deck list: no deck can be played (1 refused)"
    );
    let refused: Value =
        serde_json::from_str(&read_to_string(folder.0.join("out/refused-decks.json")).unwrap())
            .unwrap();
    assert_eq!(
        refused,
        json!([{"label": "short", "reason": "main deck has 39 cards"}])
    );
    assert!(attempt("{}").starts_with("deck list: missing field"));
}

#[test]
fn a_legal_listed_deck_can_play_and_count_fanfares_without_a_random_pool() {
    let folder = Folder::new("small-pool");
    let (reader, programs) = export_with(
        40,
        &[json!({
            "fanfare": {"do": [{"buff": {"on": "this", "power": 1}}]},
            "line": 1,
            "ports": {"exports": {}, "imports": {}}
        })],
        None,
    );
    write_export(&folder, &reader, &programs);
    run(&[
        "prepare",
        &folder.text("reader"),
        &folder.text("export"),
        &folder.text("inputs"),
    ])
    .unwrap();
    let list = json!({"decks": [listed("small", 1, 0, 40)]});
    write(folder.0.join("decks.json"), list.to_string()).unwrap();
    run(&[
        "run",
        "--decks",
        &folder.text("decks.json"),
        &folder.text("inputs/inputs.json"),
        &folder.text("inputs/programs.json"),
        &folder.text("out"),
        "0",
        "1",
    ])
    .unwrap_or_else(|error| {
        let refused = read_to_string(folder.0.join("out/refused-decks.json"));
        panic!("{error}: {refused:?}");
    });
    let summary: Value =
        serde_json::from_str(&read_to_string(folder.0.join("out/summary.json")).unwrap()).unwrap();
    assert_eq!(summary["failures"], json!([]), "{summary}");
    assert_eq!(summary["lineup"][0]["mirrors"], 1);
    assert_eq!(summary["cards"]["eligible"], 40);
    assert_eq!(summary["cards"]["never_built"], json!([]));

    let cards: Value =
        serde_json::from_str(&read_to_string(folder.0.join("out/cards.json")).unwrap()).unwrap();
    let mut played_any = false;
    for card in cards.as_object().unwrap().values() {
        let plays = card["played"].as_u64().unwrap();
        played_any |= plays > 0;
        // Each follower has one mandatory, non-terminal fanfare and no activated ability.
        assert_eq!(card["abilities"], plays, "{card}");
        assert_eq!(card["resolved"], plays, "{card}");
    }
    assert!(played_any, "{cards}");
}

/// The synthetic export prepared without the files in between.
fn published() -> Published {
    let (reader, programs) = export();
    let part = |pointer: &str| reader.pointer(pointer).unwrap();
    let inputs = json!({
        "snapshot": part("/snapshot"), "rules": part("/rules"),
        "keywords": r#"{"format":1,"kind":"keyword_registry","rule_names":{}}"#,
        "references": part("/references"),
        "printings": part("/projection/printings"),
        "engine_identity": part("/projection/engine_identity"),
        "identity": fixture::identity(&programs, part("/rules").as_str().unwrap()),
    });
    Published::new(&inputs.to_string(), &programs).unwrap()
}

#[test]
fn a_seed_names_one_match_and_a_changed_record_fails_its_replay() {
    let published = published();
    assert_eq!(published.excluded(), []);
    assert_eq!(published.unprogrammed(), 0);

    let limits = Limits::default();
    let first = play(published.arena(), 11, limits);
    let again = play(published.arena(), 11, limits);
    assert!(matches!(first.end, End::Finished { .. }), "{:?}", first.end);
    assert_eq!(first.record, again.record);
    assert_ne!(first.record, play(published.arena(), 12, limits).record);
    assert_eq!(first.costs.len(), first.record.steps.len());
    for deck in &first.record.setup.decks {
        assert!((40..=50).contains(&deck.main.len()), "{deck:?}");
    }

    let replayed = replay(published.arena(), &first.record, limits);
    assert_eq!(replayed.end, first.end);
    assert_eq!(replayed.record, first.record);

    let failure_of = |record: &Record| match replay(published.arena(), record, limits).end {
        End::Failed(failure) => (failure.kind, failure.detail),
        End::Finished { .. } => panic!("a changed record must not replay to a result"),
    };
    // Dropping the first answer makes every later command name a question that no longer exists.
    let mut changed = first.record.clone();
    changed.steps.remove(0);
    assert_eq!(failure_of(&changed).0, "replay");
    // A match that ends while the record still has commands diverged just as much.
    let mut longer = first.record.clone();
    longer.steps.push(longer.steps[0].clone());
    assert_eq!(
        failure_of(&longer),
        ("replay", "the match ends before the record does".into())
    );
    // A record that stops early is not a divergence: it replays as far as it goes.
    let mut shorter = first.record;
    shorter.steps.pop();
    assert_eq!(failure_of(&shorter).0, "record_end");

    let short = Limits {
        decisions: 5,
        ..limits
    };
    let mut stopped = play(published.arena(), 11, short);
    let End::Failed(limit) = &stopped.end else {
        panic!("five submissions cannot finish a match");
    };
    assert_eq!(limit.kind, "decision_limit");
    assert_eq!(stopped.record.steps.len(), 5);
    assert_eq!(limit.board.as_array().map(Vec::len), Some(2));
    stopped.record.steps.push(stopped.record.steps[0].clone());
    assert!(
        diverged(published.arena(), &stopped, short).is_some(),
        "the sixth submission was never replayed"
    );
}

#[test]
fn a_stated_setup_plays_one_match_and_a_replay_that_differs_is_named() {
    let published = published();
    let (arena, limits) = (published.arena(), Limits::default());
    let drawn = play(arena, 11, limits);
    let setup = &drawn.record.setup;

    // The caller's decks, first chooser and engine seed are kept; the seed draws the answers.
    let first = play_setup(arena, 5, setup.clone(), limits);
    assert!(matches!(first.end, End::Finished { .. }), "{:?}", first.end);
    assert_eq!(first.record.setup, *setup);
    assert_eq!(
        first.record,
        play_setup(arena, 5, setup.clone(), limits).record
    );
    assert_ne!(
        first.record.steps,
        play_setup(arena, 6, setup.clone(), limits).record.steps
    );

    assert_eq!(first.board_sha256.len(), 64);
    assert_eq!(diverged(arena, &first, limits), None);
    let mut other_board = first.clone();
    other_board.board_sha256 = drawn.board_sha256;
    assert_eq!(
        diverged(arena, &other_board, limits).as_deref(),
        Some("the replay stops on another board")
    );
    let mut other_result = first.clone();
    other_result.end = End::Finished {
        winner: match first.end {
            End::Finished {
                winner: Some(Seat::P1),
            } => Some(Seat::P2),
            End::Finished { .. } | End::Failed(_) => Some(Seat::P1),
        },
    };
    assert_eq!(
        diverged(arena, &other_result, limits).as_deref(),
        Some("the replay has another result")
    );
    let mut other_record = first;
    other_record.record.steps.remove(0);
    let named = diverged(arena, &other_record, limits).unwrap();
    assert!(named.starts_with("replay: step 0 got rejected"), "{named}");
}

#[test]
fn seated_strategies_play_a_stated_setup_and_answer_again_in_its_replay() {
    let published = published();
    let (arena, limits) = (published.arena(), Limits::default());
    let setup = play(arena, 11, limits).record.setup;
    let seats = [Kind::Basic, Kind::Random];

    let first = play_seats(arena, 5, setup.clone(), seats, limits);
    assert!(matches!(first.end, End::Finished { .. }), "{:?}", first.end);
    assert_eq!(first.record.setup, setup);
    assert_eq!(first.record.strategies, Some(seats));
    assert_eq!(first.costs.len(), first.record.steps.len());
    let again = |seed: u64, kinds: [Kind; 2]| play_seats(arena, seed, setup.clone(), kinds, limits);
    assert_eq!(first.record, again(5, seats).record);
    // The seed feeds only a strategy that draws.
    assert_ne!(first.record.steps, again(6, seats).record.steps);
    let basic = [Kind::Basic; 2];
    assert_eq!(again(5, basic).record.steps, again(6, basic).record.steps);
    // Each seat draws from its own stream: the other seat's strategy does not move it.
    let random = again(5, [Kind::Random; 2]);
    assert!(
        matches!(random.end, End::Finished { .. }),
        "{:?}",
        random.end
    );
    let opening =
        |record: &Record, seat: Seat| record.steps.iter().find(|step| step.seat == seat).cloned();
    assert_eq!(
        opening(&first.record, Seat::P2),
        opening(&random.record, Seat::P2)
    );

    assert_eq!(diverged(arena, &first, limits), None);
    let failure_of = |record: &Record| match replay(arena, record, limits).end {
        End::Failed(failure) => (failure.kind, failure.detail),
        End::Finished { .. } => panic!("a changed record must not replay to a result"),
    };
    // Other strategies do not give the recorded submissions.
    let mut reseated = first.record.clone();
    reseated.strategies = Some([Kind::Basic, Kind::Basic]);
    let (kind, detail) = failure_of(&reseated);
    assert_eq!(kind, "replay");
    assert!(
        detail.ends_with("is not the submission the record states"),
        "{detail}"
    );
    // Without its strategies a record is its commands, and they are the whole match.
    let mut unseated = first.clone();
    unseated.record.strategies = None;
    assert_eq!(diverged(arena, &unseated, limits), None);
    let mut longer = first.record.clone();
    longer.steps.push(longer.steps[0].clone());
    assert_eq!(
        failure_of(&longer),
        ("replay", "the match ends before the record does".into())
    );
    let mut shorter = first.record;
    shorter.steps.pop();
    assert_eq!(failure_of(&shorter).0, "record_end");
}

/// A folder holding the synthetic export composed into battle inputs.
fn composed(name: &str) -> Folder {
    let folder = Folder::new(name);
    written(&folder);
    run(&[
        "prepare",
        &folder.text("reader"),
        &folder.text("export"),
        &folder.text("inputs"),
    ])
    .unwrap();
    folder
}

/// A baseline on the composed inputs: their identity, two decks and three matches.
fn baseline(folder: &Folder) -> Value {
    let inputs = read_to_string(folder.0.join("inputs/inputs.json")).unwrap();
    let document: Value = serde_json::from_str(&inputs).unwrap();
    let pin = |name: &str| {
        document
            .pointer(&format!("/identity/{name}/sha256"))
            .unwrap()
            .clone()
    };
    json!({
        "identity": {"snapshot": pin("snapshot"), "programs": pin("programs"), "rules": pin("rules")},
        "limits": {"decisions": 3000, "events": 2000},
        "decks": [listed("low", 1, 0, 40), listed("high", 1, 20, 40)],
        "matches": [
            {"decks": ["low", "high"], "first_chooser": "p1", "seed": 3},
            {"decks": ["high", "low"], "first_chooser": "p2", "seed": 3},
            {"decks": ["high", "high"], "first_chooser": "p1", "seed": 4},
        ],
    })
}

/// Run `baseline` on a file with these contents, writing under `out`.
fn run_baseline(folder: &Folder, file: &Value, out: &str) -> Result<String, String> {
    write(folder.0.join("baseline.json"), file.to_string()).map_err(|error| error.to_string())?;
    run(&[
        "baseline",
        &folder.text("inputs/inputs.json"),
        &folder.text("inputs/programs.json"),
        &folder.text("baseline.json"),
        &folder.text(out),
    ])
}

fn summary(folder: &Folder, out: &str) -> Value {
    serde_json::from_str(&read_to_string(folder.0.join(out).join("summary.json")).unwrap()).unwrap()
}

#[test]
fn a_baseline_plays_its_pinned_matches_to_the_end_and_replays_them() {
    let folder = composed("baseline");
    let file = baseline(&folder);
    let log = run_baseline(&folder, &file, "out").unwrap();
    assert!(
        log.contains("3 of 3 matches finished, 3 replayed to the same receipts and board"),
        "{log}"
    );

    let report = summary(&folder, "out");
    assert_eq!(report["identity"], file["identity"]);
    assert_eq!(report["limits"], file["limits"]);
    let inputs = read_to_string(folder.0.join("inputs/inputs.json")).unwrap();
    assert_eq!(report["inputs_sha256"], fixture::hex(inputs.as_bytes()));
    let counts = ["games", "finished", "replayed"].map(|field| report[field].as_u64());
    assert_eq!(counts, [Some(3); 3], "{report}");
    assert_eq!(report["failures"], json!([]), "{report}");
    let matches = report["matches"].as_array().unwrap();
    let named: Vec<Value> = matches
        .iter()
        .map(|played| {
            json!({"decks": played["decks"], "first_chooser": played["first_chooser"],
                "seed": played["seed"], "end": played["end"], "diverged": played["diverged"]})
        })
        .collect();
    let expected: Vec<Value> = file["matches"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pairing| {
            json!({"decks": pairing["decks"], "first_chooser": pairing["first_chooser"],
                "seed": pairing["seed"], "end": "finished", "diverged": null})
        })
        .collect();
    assert_eq!(named, expected);
    for played in matches {
        assert!(played["decisions"].as_u64() > Some(0), "{played}");
        let wall = played["wall_micros"].as_u64().unwrap();
        let engine = played["engine_micros"].as_u64().unwrap();
        let encode = played["encode_micros"].as_u64().unwrap();
        assert!(wall >= engine.saturating_add(encode));
        assert_eq!(played["board_sha256"].as_str().map(str::len), Some(64));
    }
    // Each match seats the decks it names: `high` sits four times, once against itself.
    let lineup: Vec<Value> = report["lineup"]
        .as_array()
        .unwrap()
        .iter()
        .map(|deck| json!([deck["label"], deck["seats"], deck["mirrors"]]))
        .collect();
    assert_eq!(lineup, [json!(["low", 2, 0]), json!(["high", 4, 1])]);
    let reports_rss = read_to_string("/proc/self/status")
        .is_ok_and(|status| status.lines().any(|line| line.starts_with("VmHWM:")));
    let peaks = &report["peak_rss_kib"];
    for phase in ["prepare", "matches"] {
        let reading = peaks.get(phase).unwrap();
        if reports_rss {
            assert!(reading.as_u64().is_some_and(|kib| kib > 0));
        } else {
            assert!(reading.is_null());
        }
    }
    assert!(peaks["restarted"].is_boolean());
}

#[test]
fn a_baseline_keeps_its_records_and_names_the_same_matches_again() {
    let folder = composed("baseline-again");
    let file = baseline(&folder);
    run_baseline(&folder, &file, "out").unwrap();
    let records = json_lines(&folder.0.join("out/records.jsonl"));
    let setups: Vec<Value> = records
        .iter()
        .map(|record| {
            let setup = &record["setup"];
            json!([
                setup["decks"][0]["main"][0],
                setup["decks"][1]["main"][0],
                setup["first_chooser"],
                setup["seed"]
            ])
        })
        .collect();
    assert_eq!(
        setups,
        [
            json!(["test-t-000", "test-t-020", "p1", "3"]),
            json!(["test-t-020", "test-t-000", "p2", "3"]),
            json!(["test-t-020", "test-t-020", "p1", "4"]),
        ]
    );
    assert_eq!(
        json_lines(&folder.0.join("out/failures.jsonl")),
        Vec::<Value>::new()
    );

    run_baseline(&folder, &file, "again").unwrap();
    let record_digest = |out: &str| {
        let text = read_to_string(folder.0.join(out).join("records.jsonl")).unwrap();
        fixture::hex(text.as_bytes())
    };
    assert_eq!(record_digest("again"), record_digest("out"));
    let played = |out: &str| -> Vec<Value> {
        summary(&folder, out)["matches"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| {
                json!([
                    entry["end"],
                    entry["winner"],
                    entry["turns"],
                    entry["decisions"],
                    entry["board_sha256"]
                ])
            })
            .collect()
    };
    assert_eq!(played("out"), played("again"));
}

#[test]
fn a_baseline_seats_the_strategies_its_matches_name() {
    let folder = composed("baseline-strategies");
    let mut file = baseline(&folder);
    let seats = [["random", "basic"], ["basic", "random"], ["basic", "basic"]];
    for (pairing, strategies) in file["matches"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .zip(seats)
    {
        pairing["strategies"] = json!(strategies);
    }
    let log = run_baseline(&folder, &file, "out").unwrap();
    assert!(
        log.contains(
            "3 of 3 matches finished, 3 replayed to the same submissions, receipts and board"
        ),
        "{log}"
    );

    let report = summary(&folder, "out");
    assert_eq!(report["failures"], json!([]), "{report}");
    let matches = report["matches"].as_array().unwrap();
    let records = json_lines(&folder.0.join("out/records.jsonl"));
    assert_eq!(matches.len(), 3);
    for ((played, record), strategies) in matches.iter().zip(&records).zip(seats) {
        assert_eq!(played["strategies"], json!(strategies));
        assert_eq!(record["strategies"], json!(strategies));
        assert_eq!(played["diverged"], Value::Null);
        let wall = played["wall_micros"].as_u64().unwrap();
        let spent = ["think_micros", "engine_micros", "encode_micros"]
            .map(|field| played[field].as_u64().unwrap());
        assert!(wall >= spent.iter().sum::<u64>(), "{played}");
    }

    // The records replay on their own: the strategies they name answer again.
    let replayed = run(&[
        "replay",
        &folder.text("inputs/inputs.json"),
        &folder.text("inputs/programs.json"),
        &folder.text("out/records.jsonl"),
        &folder.text("out/timings.jsonl"),
    ])
    .unwrap();
    assert!(
        replayed.contains(r#"replayed: {"finished":3}"#),
        "{replayed}"
    );
    for (timing, record) in json_lines(&folder.0.join("out/timings.jsonl"))
        .iter()
        .zip(&records)
    {
        assert_eq!(
            timing["think_micros"].as_array().map(Vec::len),
            record["steps"].as_array().map(Vec::len)
        );
    }

    let mut wrong_seat = records[0].clone();
    let step = &mut wrong_seat["steps"][0];
    step["seat"] = if step["seat"] == "p1" { "p2" } else { "p1" }.into();
    let changed = folder.text("out/other.jsonl");
    write(&changed, wrong_seat.to_string()).unwrap();
    let error = run(&[
        "replay",
        &folder.text("inputs/inputs.json"),
        &folder.text("inputs/programs.json"),
        &changed,
        &folder.text("out/other-timings.jsonl"),
    ])
    .unwrap_err();
    assert_eq!(error, "records with replay differences: 1");

    let unknown = |change: fn(&mut Value)| {
        let mut other = file.clone();
        change(&mut other);
        run_baseline(&folder, &other, "refused").unwrap_err()
    };
    let named = unknown(|other| other["matches"][0]["strategies"] = json!(["random", "expert"]));
    assert!(
        named.starts_with("baseline: unknown variant `expert`"),
        "{named}"
    );
    let one = unknown(|other| other["matches"][0]["strategies"] = json!(["random"]));
    assert!(one.starts_with("baseline: invalid length 1"), "{one}");
    assert!(!folder.0.join("refused").exists(), "nothing was played");
}

#[test]
fn a_baseline_that_cannot_be_played_as_pinned_is_refused() {
    let folder = composed("baseline-refused");
    let refused = |change: fn(&mut Value)| {
        let mut file = baseline(&folder);
        change(&mut file);
        run_baseline(&folder, &file, "out").unwrap_err()
    };
    let other = refused(|file| file["identity"]["rules"] = json!("0".repeat(64)));
    assert!(
        other.starts_with("baseline: the inputs' rules is ")
            && other.ends_with(&format!(", not the pinned {}", "0".repeat(64))),
        "{other}"
    );
    let mut published = published();
    published
        .list(&json!({"decks": [listed("previous", 1, 0, 40)]}).to_string())
        .unwrap();
    let previous = published.arena().lineup.clone();
    let mut short_deck = baseline(&folder);
    short_deck["decks"][1] = listed("short", 1, 0, 39);
    let invalid: Baseline = serde_json::from_value(short_deck).unwrap();
    assert_eq!(
        invalid.resolve(&mut published).unwrap_err(),
        "baseline: refused decks: short (main deck has 39 cards)"
    );
    assert!(
        published.arena().lineup == previous,
        "the rejected file replaced the installed decks"
    );
    assert_eq!(
        refused(|file| file["decks"][1]["label"] = json!("low")),
        "baseline: two decks are labelled low"
    );
    assert_eq!(
        refused(|file| file["matches"][0]["decks"][1] = json!("missing")),
        "baseline: a match names the unlisted deck missing"
    );
    assert_eq!(
        refused(|file| file["matches"] = json!([])),
        "baseline: the file names no match"
    );
    let malformed = refused(|file| *file = json!({}));
    assert!(
        malformed.starts_with("baseline: missing field"),
        "{malformed}"
    );
    assert!(!folder.0.join("out").exists(), "nothing was played");
}

#[test]
fn a_baseline_match_that_does_not_finish_fails_the_command_after_the_report() {
    let folder = composed("baseline-unfinished");
    let mut file = baseline(&folder);
    file["limits"]["decisions"] = json!(5);
    assert_eq!(
        run_baseline(&folder, &file, "out").unwrap_err(),
        "baseline: 3 of 3 matches did not finish and replay to the same receipts and board"
    );
    let report = summary(&folder, "out");
    assert_eq!(report["finished"], 0);
    assert_eq!(report["replayed"], 0);
    assert_eq!(report["outcomes"], json!({"decision_limit": 3}));
    let ends: Vec<Value> = report["matches"]
        .as_array()
        .unwrap()
        .iter()
        .map(|played| json!([played["end"], played["winner"], played["decisions"]]))
        .collect();
    assert_eq!(ends, vec![json!(["decision_limit", null, 5]); 3]);
    let failures = json_lines(&folder.0.join("out/failures.jsonl"));
    assert_eq!(failures.len(), 3);
    assert_eq!(failures[0]["failure"]["kind"], "decision_limit");
    assert_eq!(
        failures[0]["record"]["steps"].as_array().map(Vec::len),
        Some(5)
    );
}

/// Putting the reprint just before the first 39 cards lets two 40-card codes differ by it alone.
const PRINTINGS: usize = 1000;

/// A composed export whose root also holds what a deck pool is read against: the manifest
/// the inputs name, its card-number locator, the file with the printing rows that locator
/// names, and a construction index that bans the last card.
fn pooled(name: &str) -> Folder {
    pooled_with_reprint(name, &[false])
}

fn printing_row(card: usize, printed: &str, int: usize, available: bool) -> Value {
    json!([
        format!("test-{printed}"),
        identifier("c", card),
        "jp",
        printed,
        "official",
        "official",
        null,
        "confirmed",
        [],
        "",
        null,
        null,
        "",
        null,
        null,
        int,
        available,
        "verified",
        "https://example.invalid/verification",
        "2026-12-06",
        [[
            identifier("f", card),
            null,
            null,
            null,
            "confirmed",
            [],
            null,
            []
        ]],
        null,
        null,
        null,
        null,
        null,
        null,
        null,
        null,
        null,
        null
    ])
}

fn pooled_with_reprint(name: &str, available: &[bool]) -> Folder {
    let folder = Folder::new(name);
    let reprinted_card = 39;
    let reprint_number = "t-039P";
    let reprint_int = PRINTINGS.saturating_sub(1);
    let (mut reader, programs) = export_with(CARDS, &[], Some((reprinted_card, reprint_number)));
    let mut rows: Vec<_> = (0..CARDS)
        .map(|index| printing_row(index, &number(index), PRINTINGS.saturating_add(index), true))
        .collect();
    rows.extend(
        available
            .iter()
            .map(|&legal| printing_row(reprinted_card, reprint_number, reprint_int, legal)),
    );
    let catalog = json!({"format_version": "4.1.0", "types": {}, "tables": {"printing": [
        [["home_set", "T"], "bootstrap", "family-T", null, rows]]}})
    .to_string();
    let cards: Vec<Value> = (0..CARDS)
        .map(|index| {
            let mut printings = vec![json!([
                number(index),
                PRINTINGS.saturating_add(index),
                0,
                0
            ])];
            if index == reprinted_card {
                printings.insert(0, json!([reprint_number, reprint_int, 0, 0]));
            }
            json!([identifier("c", index), 0, printings])
        })
        .collect();
    let locator = json!({"format_version": "4.1.0", "region": "jp", "file_keys": ["catalog"],
        "cards": cards})
    .to_string();
    let version = "20261206T000000Z-0001";
    let described = |key: &str, path: &str, text: &str| {
        json!({"key": key, "path": path, "purpose": key.split('/').next(), "region": "jp",
            "sha256": format!("sha256:{}", fixture::hex(text.as_bytes()))})
    };
    let manifest = json!({"format_version": "4.3.0", "leader_portraits": {}, "data_version": version, "files": [
        described("card-location/jp", "blobs/locator.json", &locator),
        described("catalog", "blobs/catalog.json", &catalog)]})
    .to_string();
    let snapshot = fixture::hex(manifest.as_bytes());
    // The references name the manifest they were read from, once per part.
    for part in ["wording", "rules"] {
        let pointer = format!("/references/{part}/manifest_sha256");
        *reader.pointer_mut(&pointer).unwrap() = json!(format!("sha256:{snapshot}"));
    }
    write_export(&folder, &reader, &programs);
    let index = json!({"construction_index_format": 1, "region": "jp",
        "snapshot": {"data_version": version, "manifest_sha256": format!("sha256:{snapshot}")},
        "classes": ["neutral"],
        "cards": {"id": (0..CARDS).map(|index| identifier("c", index)).collect::<Vec<_>>(),
            "name": (0..CARDS).collect::<Vec<_>>(), "class": vec![0; CARDS]},
        "formats": {"standard": {"coverage": [["2026-01-01", null]], "restrictions": [
            {"id": "ban", "kind": "copy_limit", "from": "2026-06-01", "until": null, "max": 0,
                "max_groups": null, "members": [[CARDS.saturating_sub(1), "main", 0]]}]}}});
    let export = folder.0.join("export");
    write(export.join("blobs/locator.json"), locator).unwrap();
    write(export.join("blobs/catalog.json"), catalog).unwrap();
    for (directory, file, text) in [
        (
            "snapshots/manifests".to_owned(),
            format!("{snapshot}.json"),
            manifest,
        ),
        (
            format!("construction/{snapshot}"),
            "jp.json".to_owned(),
            index.to_string(),
        ),
    ] {
        create_dir_all(export.join(&directory)).unwrap();
        write(export.join(directory).join(file), text).unwrap();
    }
    run(&[
        "prepare",
        &folder.text("reader"),
        &folder.text("export"),
        &folder.text("inputs"),
    ])
    .unwrap();
    folder
}

/// A deck code as the web client writes it: a title deck of one copy of each of `size`
/// printings from card `first` on.
fn deck_code(edition: u8, format: u8, first: isize, size: u8) -> String {
    let title = "synthetic_empty";
    let mut bytes = vec![2, edition, format, 1, u8::try_from(title.len()).unwrap()];
    bytes.extend(title.bytes());
    // No leader; then the main deck, whose first printing takes two bytes.
    let printing = PRINTINGS.saturating_add_signed(first);
    let (low, high) = (printing & 127, printing >> 7_u8);
    bytes.extend([
        0,
        size,
        u8::try_from(low).unwrap() | 0x80,
        u8::try_from(high).unwrap(),
        1,
    ]);
    for _ in 1..size {
        bytes.extend([1, 1]);
    }
    // No evolve deck and nothing under consideration.
    bytes.extend([0, 0]);
    format!("SVEK-{}", URL_SAFE_NO_PAD.encode(bytes))
}

/// Write a pool of these decks and a schedule, then run it into `out`.
fn run_schedule(
    folder: &Folder,
    decks: &[(&str, String)],
    schedule: &Value,
    (flags, out, jobs): (&[&str], &str, &str),
) -> Result<String, String> {
    let mut pool = json!({"date": "2026-12-06"}).to_string();
    for (label, code) in decks {
        pool = format!(
            "{pool}\n{}",
            json!({"label": label, "weight": 1, "code": code})
        );
    }
    for (name, text) in [
        ("pool.jsonl", pool),
        ("schedule.json", schedule.to_string()),
    ] {
        write(folder.0.join(name), text).map_err(|error| error.to_string())?;
    }
    let paths = [
        "inputs/inputs.json",
        "inputs/programs.json",
        "export",
        "pool.jsonl",
        "schedule.json",
        out,
    ]
    .map(|name| folder.text(name));
    let mut arguments = vec!["schedule"];
    arguments.extend(flags);
    arguments.extend(paths.iter().map(String::as_str));
    arguments.push(jobs);
    run(&arguments)
}

fn schedule(pairs: u64, decisions: u64) -> Value {
    json!({"seed": 7, "pairs": pairs, "strategies": ["basic", "random"],
        "limits": {"decisions": decisions, "events": 2000}})
}

/// A pool of two decks that share half their cards.
fn two_decks() -> [(&'static str, String); 2] {
    [
        ("low", deck_code(0, 0, 0, 40)),
        ("high", deck_code(0, 0, 10, 40)),
    ]
}

#[test]
fn a_schedule_plays_exchanged_pairs_the_same_on_any_number_of_threads() {
    let folder = pooled("schedule");
    let file = schedule(6, 3000);
    run_schedule(&folder, &two_decks(), &file, (&[], "one", "1")).unwrap();
    run_schedule(&folder, &two_decks(), &file, (&["--replay"], "three", "3")).unwrap();
    for name in ["pairs.jsonl", "records.jsonl", "failures.jsonl"] {
        let report = |out: &str| read_to_string(folder.0.join(out).join(name)).unwrap();
        assert_eq!(report("one"), report("three"), "{name}");
    }

    let pairs = json_lines(&folder.0.join("one/pairs.jsonl"));
    let records = json_lines(&folder.0.join("one/records.jsonl"));
    assert_eq!((pairs.len(), records.len()), (6, 12));
    for (pair, [first, second]) in pairs.iter().zip(records.as_chunks::<2>().0) {
        // One setup for both matches; only the strategies change seats.
        assert_eq!(first["setup"], second["setup"]);
        assert_eq!(first["setup"]["seed"], pair["engine_seed"]);
        assert_eq!(first["strategies"], json!(["basic", "random"]));
        assert_eq!(second["strategies"], json!(["random", "basic"]));
        assert_eq!(pair["games"][0]["seats"], json!(["a", "b"]));
        assert_eq!(pair["games"][1]["seats"], json!(["b", "a"]));
        let games = pair["games"].as_array().unwrap();
        for (game, record) in games.iter().zip([first, second]) {
            assert_eq!(game["end"], "finished", "{game}");
            assert_eq!(game["seed"], record["seed"]);
            // The referee's ruling is on record and the opening seated that player first.
            assert_eq!(record["first_player"], pair["first_player"]);
            assert_eq!(game["first_player"], pair["first_player"]);
            assert_eq!(
                game["decisions"],
                json!(record["steps"].as_array().unwrap().len())
            );
        }
    }
    let drawn = |field: &str| pairs.iter().any(|pair| pair[field] != pairs[0][field]);
    assert!(drawn("decks") && drawn("engine_seed"), "{pairs:?}");
}

#[test]
fn a_schedule_reports_what_it_played_and_its_records_replay() {
    let folder = pooled("schedule-report");
    let file = schedule(6, 3000);
    let log = run_schedule(&folder, &two_decks(), &file, (&["--replay"], "out", "2")).unwrap();
    assert!(log.contains("pool 2026-12-06: 2 decks\n"), "{log}");
    assert!(log.contains("12 of 12 matches finished"), "{log}");

    let report = summary(&folder, "out");
    let counts = ["games", "finished", "pairs_finished", "diverged"].map(|field| &report[field]);
    assert_eq!(
        counts,
        [&json!(12), &json!(12), &json!(6), &json!(0)],
        "{report}"
    );
    assert_eq!(report["schedule"], file);
    assert_eq!(report["jobs"], 2);
    assert_eq!(report["replays"], true);
    let pool = read_to_string(folder.0.join("pool.jsonl")).unwrap();
    assert_eq!(
        report["pool"],
        json!({"date": "2026-12-06", "decks": 2, "sha256": fixture::hex(pool.as_bytes()),
            "restrictions_covered": true})
    );
    // Each strategy plays first once in every pair.
    for turn in ["a_first", "a_second"] {
        let played: u64 = ["wins", "losses", "draws"]
            .iter()
            .map(|result| report["results"][turn][result].as_u64().unwrap())
            .sum();
        assert_eq!(played, 6, "{report}");
    }

    // The records are records like any other: the replay command plays them again.
    let replayed = run(&[
        "replay",
        &folder.text("inputs/inputs.json"),
        &folder.text("inputs/programs.json"),
        &folder.text("out/records.jsonl"),
        &folder.text("out/timings.jsonl"),
    ])
    .unwrap();
    assert!(
        replayed.contains(r#"replayed: {"finished":12}"#),
        "{replayed}"
    );
}

#[test]
fn a_sealed_contest_judges_the_schedule_it_names_from_its_reports() {
    let folder = pooled("contest");
    run_schedule(&folder, &two_decks(), &schedule(6, 3000), (&[], "out", "2")).unwrap();
    let report = summary(&folder, "out");
    let sequential = json!({"sequential": {"delta": 0.05, "alpha": 0.05, "beta": 0.05}});
    let contest = json!({
        "split": {"held_out": report["pool"]["sha256"], "practice": []},
        "budget": {"jobs": 2, "limits": {"decisions": 3000, "events": 2000}},
        "unfinished": {"strategy": "loss", "limit": "draw"},
        "comparisons": [
            {"name": "played", "strategies": ["basic", "random"], "seed": 7, "pairs": 6,
                "test": sequential},
            {"name": "later", "strategies": ["basic", "random"], "seed": 8, "pairs": 6,
                "test": sequential}
        ]
    })
    .to_string();
    write(folder.0.join("contest.json"), &contest).unwrap();
    let digest = fixture::hex(contest.as_bytes());
    let sealed = run(&["seal", &folder.text("contest.json")]).unwrap();
    assert!(sealed.contains(&digest), "{sealed}");
    let stats = |seal: &str| {
        run(&[
            "stats",
            "--sealed",
            seal,
            &folder.text("contest.json"),
            &folder.text("stats.json"),
            &folder.text("out"),
        ])
    };
    stats(&"0".repeat(64)).unwrap_err();
    let log = stats(&digest).unwrap();
    assert!(
        log.contains("played: inconclusive after 6 of 6 pairs"),
        "{log}"
    );

    let judged: Value =
        serde_json::from_str(&read_to_string(folder.0.join("stats.json")).unwrap()).unwrap();
    assert_eq!(judged["contest_sha256"], digest);
    assert_eq!(judged["reports"]["pool"], report["pool"]);
    let [played, later] = [&judged["comparisons"][0], &judged["comparisons"][1]];
    // Six pairs settle nothing, so every match counts and the tally is the schedule's own.
    let results = &report["results"]["a"];
    assert_eq!(
        played["games"],
        json!({"wins": results["wins"], "draws": results["draws"],
            "losses": results["losses"], "of": 12})
    );
    assert_eq!(later["decision"], "not_run");
}

#[test]
fn a_match_the_limits_stop_is_a_failure_attributed_to_nobody() {
    let folder = pooled("schedule-limit");
    let decks = [("only", deck_code(0, 0, 0, 40))];
    let log = run_schedule(&folder, &decks, &schedule(1, 5), (&[], "out", "2")).unwrap();
    assert!(log.contains("0 of 2 matches finished"), "{log}");
    let pairs = json_lines(&folder.0.join("out/pairs.jsonl"));
    let failures = json_lines(&folder.0.join("out/failures.jsonl"));
    let records = json_lines(&folder.0.join("out/records.jsonl"));
    assert_eq!((failures.len(), records.len()), (2, 2));
    for (game, failure) in failures.iter().enumerate() {
        let stated = &pairs[0]["games"][game];
        assert_eq!(stated["end"], "decision_limit");
        assert_eq!(stated["detail"], "no result after 5 submissions");
        assert!(stated.get("responsible").is_none(), "{stated}");
        assert_eq!(failure["pair"], 0);
        assert_eq!(failure["game"], json!(game));
        assert_eq!(failure["failure"]["kind"], "decision_limit");
        assert_eq!(failure["responsible"], Value::Null);
        assert_eq!(failure["record"], records[game]);
    }
    let report = summary(&folder, "out");
    assert_eq!(report["finished"], 0);
    assert_eq!(report["pairs_finished"], 0);
    assert_eq!(
        report["failed"],
        json!([{"end": "decision_limit", "responsible": null, "count": 2}])
    );
    let replayed = run(&[
        "replay",
        &folder.text("inputs/inputs.json"),
        &folder.text("inputs/programs.json"),
        &folder.text("out/records.jsonl"),
        &folder.text("timings.jsonl"),
    ])
    .unwrap();
    assert!(
        replayed.contains(r#"replayed: {"decision_limit":2}"#),
        "{replayed}"
    );
}

#[test]
fn a_pool_with_a_deck_that_is_not_admitted_is_refused_whole() {
    let folder = pooled("pool-refused");
    let attempt = |decks: &[(&str, String)]| {
        run_schedule(&folder, decks, &schedule(1, 3000), (&[], "out", "1")).unwrap_err()
    };
    let fine = ("fine", deck_code(0, 0, 0, 40));
    assert_eq!(
        attempt(&[
            fine.clone(),
            ("banned", deck_code(0, 0, 20, 40)),
            ("reprint", deck_code(0, 0, -1, 40)),
            ("unknown", deck_code(0, 0, 61, 40)),
            ("english", deck_code(1, 0, 0, 40)),
            ("crossover", deck_code(0, 1, 0, 40)),
            ("short", deck_code(0, 0, 0, 39)),
        ]),
        "deck pool: refused decks: \
         banned (banned t-059: 1 where 0 allowed since 2026-06-01); \
         reprint (printing 999 may not be used in a deck); \
         unknown (1061 is not a jp printing of the export); \
         english (edition en on a jp export); \
         crossover (not a standard deck); \
         short (main deck has 39 cards)"
    );
    assert!(!folder.0.join("out").exists(), "nothing is played");

    // A file the locator names must be the content the manifest states.
    let catalog = folder.0.join("export/blobs/catalog.json");
    let catalog_text = read_to_string(&catalog).unwrap();
    write(&catalog, format!("{catalog_text} ")).unwrap();
    let changed = attempt(from_ref(&fine));
    assert!(
        changed.ends_with("not the file the manifest names"),
        "{changed}"
    );
    write(&catalog, catalog_text).unwrap();

    let manifests = folder.0.join("export/snapshots/manifests");
    let manifest = read_dir(manifests).unwrap().next().unwrap().unwrap().path();
    let index = folder
        .0
        .join("export/construction")
        .join(manifest.file_stem().unwrap())
        .join("jp.json");
    let index_text = read_to_string(&index).unwrap();
    let mut wrong: Value = serde_json::from_str(&index_text).unwrap();
    wrong["snapshot"]["data_version"] = json!("20261205T000000Z-0001");
    write(&index, wrong.to_string()).unwrap();
    assert!(attempt(from_ref(&fine)).contains("not of the inputs' snapshot and region"));
    write(&index, index_text).unwrap();

    // The manifest itself must still be the one the inputs name.
    write(
        &manifest,
        format!("{} ", read_to_string(&manifest).unwrap()),
    )
    .unwrap();
    let other = attempt(&[fine]);
    assert!(other.ends_with("not the snapshot of the inputs"), "{other}");
}

#[test]
fn a_playable_reprint_needs_one_bootstrap_row() {
    let decks = [("reprint", deck_code(0, 0, -1, 40))];
    let play =
        |folder: &Folder| run_schedule(folder, &decks, &schedule(1, 3000), (&[], "out", "1"));
    let allowed = pooled_with_reprint("reprint-allowed", &[true]);
    play(&allowed).unwrap();
    assert_eq!(summary(&allowed, "out")["finished"], 2);

    let conflicting = pooled_with_reprint("reprint-conflict", &[false, true]);
    let error = play(&conflicting).unwrap_err();
    assert!(
        error.contains("printing 999 has a duplicate or unlisted bootstrap row"),
        "{error}"
    );
    assert!(!conflicting.0.join("out").exists());
}

#[test]
fn wrong_usage_and_missing_inputs_are_reported() {
    assert!(run(&[]).unwrap_err().starts_with("usage:"));
    assert!(
        run(&["schedule", "--replay"])
            .unwrap_err()
            .starts_with("usage:")
    );
    assert!(run(&["run", "only-one"]).unwrap_err().starts_with("usage:"));
    assert!(run(&["replay"]).unwrap_err().starts_with("usage:"));
    assert!(run(&["baseline"]).unwrap_err().starts_with("usage:"));
    let folder = Folder::new("missing");
    let missing = run(&[
        "prepare",
        &folder.text("reader"),
        &folder.text("export"),
        &folder.text("inputs"),
    ])
    .unwrap_err();
    assert!(missing.contains("references.json"), "{missing}");
}
