use super::ability_combinations::finish;
use super::admission_bp_cp_fixture::{actor, evolve, game, position};
use super::english_cards::state;
use super::*;

const GOBLIN: &str = "BP01-171";
const NACHT: &str = "GFE02-011EN";
const CALAMITY: &str = "GFE02-001EN";
const EVOLVED_CALAMITY: &str = "GFE02-002EN";
const BRINGER: &str = "GFE02-004EN";

fn put_on_field(number: &str) -> Value {
    let mut initial = position(number);
    let zones = &mut initial["players"]["P1"]["zones"];
    zones["field"] = zones["hand"].take();
    zones["hand"] = json!([]);
    initial
}

fn card_list(prefix: &str, count: u8, number: &str) -> Value {
    json!(
        (0..count)
            .map(|index| json!({"id":format!("{prefix}-{index}"),"card":number}))
            .collect::<Vec<_>>()
    )
}

fn reserve_form(initial: &mut Value, number: &str) {
    initial["players"]["P1"]["zones"]["evolve_deck"] = json!([{"id":"form","card":number}]);
}

fn play_with_modes(board: &mut Game, source: &str, modes: &[ModeId]) {
    let step = board.play_internal_card(source, actor()).unwrap();
    finish(board, Some(step), modes);
}

fn end_phase(board: &mut Game) {
    board
        .internal_rule_action(&json!({"do":"end-phase"}))
        .unwrap();
    finish(board, None, &[]);
}

fn pending_line(board: &mut Game, line: u64) -> CardPlay {
    let pending = board.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &pending.domain else {
        panic!("printed ability must be pending");
    };
    let handle = options
        .iter()
        .find(|option| option.line == line)
        .unwrap()
        .handle;
    board
        .answer_internal_card(pending.actor, pending.token, Answer::Pending(handle))
        .unwrap()
}

#[test]
fn slumbering_calamity_adds_the_third_counter_and_evolves_without_paying_pp() {
    let mut initial = put_on_field(CALAMITY);
    initial["players"]["P1"]["zones"]["field"][0]["state"]["counters"]["catastrophe_counter"] =
        json!(2_u8);
    reserve_form(&mut initial, EVOLVED_CALAMITY);
    let mut board = game(&initial);
    let pp = state(&board)["P1"]["pp"]["current"].clone();
    end_phase(&mut board);
    let after = state(&board);
    assert_eq!(
        after["objects"]["source"]["counters"]["catastrophe counter"],
        3_u8
    );
    assert_eq!(after["objects"]["source"]["evolved"], true);
    assert_eq!(after["P1"]["pp"]["current"], pp);
}

#[test]
fn unevolved_slumbering_calamity_returns_to_its_runecraft_owners_field() {
    let mut initial = position("GFE02-017EN");
    initial["players"]["P2"]["leader"]["class"] = json!("ウィッチ");
    initial["players"]["P2"]["zones"]["field"] = json!([{
        "id":"calamity","card":CALAMITY,"state":{"counters":{"catastrophe_counter":2_u8}}
    }]);
    let mut board = game(&initial);
    play_with_modes(&mut board, "source", &[ModeId(1)]);
    let after = state(&board);
    assert_eq!(after["P2"]["field"], json!(["calamity"]));
    assert!(after["objects"]["calamity"]["counters"]["catastrophe counter"].is_null());
}

#[test]
fn evolved_slumbering_calamity_returns_the_unevolved_card_and_turns_the_form_facedown() {
    let mut initial = position(BRINGER);
    initial["players"]["P2"]["leader"]["class"] = json!("ウィッチ");
    initial["players"]["P2"]["zones"]["field"] = json!([{
        "id":"calamity","card":CALAMITY,
        "state":{"evolved":true,"evolved_with":"spent","counters":{"catastrophe_counter":3_u8}}
    }]);
    initial["players"]["P2"]["zones"]["evolution"] =
        json!([{"id":"spent","card":EVOLVED_CALAMITY}]);
    let mut board = game(&initial);
    play_with_modes(&mut board, "source", &[]);
    let after = state(&board);
    assert_eq!(after["P2"]["field"], json!(["calamity"]));
    assert_eq!(after["objects"]["calamity"]["evolved"], false);
    assert!(after["objects"]["calamity"]["counters"]["catastrophe counter"].is_null());
    assert_eq!(after["P2"]["evolve_deck"], json!(["spent"]));
    assert_eq!(after["objects"]["spent"]["face_up"], false);
}

#[test]
fn evolved_slumbering_calamity_makes_the_opponent_bury_their_own_field_cards() {
    let mut initial = put_on_field(CALAMITY);
    reserve_form(&mut initial, EVOLVED_CALAMITY);
    initial["players"]["P2"]["leader"]["life"] = json!(20_u8);
    initial["players"]["P2"]["zones"]["field"] = json!([
        {"id":"amulet","card":"GFE02-T04EN"},{"id":"follower","card":GOBLIN},
        {"id":"left","card":NACHT}
    ]);
    let mut board = seeded(&initial, "dice-3");
    board
        .internal_rule_action(
            &json!({"do":"evolve","source":"source","evolve_card":"form","pay":{"pp":10_u8}}),
        )
        .unwrap();
    let choice = question(pending_line(&mut board, 1));
    let InputDomain::Targets(domain) = &choice.domain else {
        panic!("the opponent must choose what to bury");
    };
    assert_eq!(choice.actor, PlayerId { seat: 2 });
    assert_eq!(domain.members.len(), 3);
    let selected = domain
        .members
        .iter()
        .filter(|member| matches!(member.card.as_deref(), Some(GOBLIN | "GFE02-T04EN")))
        .map(|member| member.handle)
        .collect();
    let step = board
        .answer_internal_card(choice.actor, choice.token, Answer::Targets(selected))
        .unwrap();
    finish(&mut board, Some(step), &[]);
    let after = state(&board);
    assert_eq!(after["P2"]["field"], json!(["left"]));
    let cemetery = after["P2"]["cemetery"].as_array().unwrap();
    assert_eq!(cemetery, &[json!("follower")]);
    assert_eq!(after["P2"]["deck"], json!(["their-draw"]));
    assert_eq!(after["P2"]["leader"]["life"], 15_u8);
}

#[test]
fn evolved_calamity_bringer_deals_each_accepted_roll_to_its_roller() {
    let mut initial = put_on_field(BRINGER);
    reserve_form(&mut initial, "GFE02-005EN");
    initial["players"]["P1"]["leader"]["life"] = json!(20_u8);
    initial["players"]["P2"]["leader"]["life"] = json!(20_u8);
    let mut board = seeded(&initial, "dice-3");
    evolve(&mut board, "form", 1_u8);
    let after = state(&board);
    assert_eq!(after["P1"]["leader"]["life"], 14_u8);
    assert_eq!(after["P2"]["leader"]["life"], 16_u8);
}

#[test]
fn super_evolved_calamity_bringer_rolls_in_turn_order_twice_more() {
    let mut initial = put_on_field(BRINGER);
    reserve_form(&mut initial, "GFE02-005EN");
    initial["turn"]["elapsed_turns"] = json!({"P1":7_u8,"P2":6_u8});
    initial["players"]["P1"]["sep"] = json!(1_u8);
    let mut board = game(&initial);
    board
        .internal_rule_action(&json!({
            "do":"evolve","source":"source","evolve_card":"form","pay":{"pp":1_u8,"sep":1_u8}
        }))
        .unwrap();
    let pending = board.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &pending.domain else {
        panic!("both evolve abilities must be pending");
    };
    let lines = options
        .iter()
        .map(|option| option.line)
        .collect::<BTreeSet<_>>();
    assert_eq!(lines, BTreeSet::from([1, 2]));
    let mut rolls = Vec::new();
    for (line, expected_rollers) in [(1_u64, &[1, 2][..]), (2, &[1, 2, 1, 2][..])] {
        let done = resolved(pending_line(&mut board, line));
        let batch = done
            .progress
            .facts
            .iter()
            .filter_map(|fact| match fact {
                Fact::Dice(event) => Some((event.roller.seat, event.value)),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(
            batch.iter().map(|&(seat, _)| seat).collect::<Vec<_>>(),
            expected_rollers
        );
        rolls.extend(batch);
        while board.internal_card_stage() == Some(ResumeStage::CheckTiming) {
            board.resume_internal_card().unwrap();
        }
    }
    assert!(board.internal_pending_choice().unwrap().is_none());
    let faces = [
        DieFace::One,
        DieFace::Two,
        DieFace::Three,
        DieFace::Four,
        DieFace::Five,
        DieFace::Six,
    ];
    let after = state(&board);
    for (seat, player) in [(1, "P1"), (2, "P2")] {
        let damage = rolls
            .iter()
            .filter(|&&(roller, _)| roller == seat)
            .map(|&(_, face)| {
                faces
                    .into_iter()
                    .zip(1_u64..=6)
                    .find_map(|(value, number)| (value == face).then_some(number))
                    .unwrap()
            })
            .sum::<u64>();
        assert_eq!(
            after[player]["leader"]["life"].as_u64(),
            20_u64.checked_sub(damage)
        );
    }
}

#[test]
fn apollo_hits_enemy_leader_and_followers_at_its_own_end_phase() {
    let mut initial = put_on_field("GFE02-020EN");
    initial["players"]["P2"]["leader"]["life"] = json!(20_u8);
    initial["players"]["P2"]["zones"]["field"] =
        json!([{"id":"enemy","card":NACHT},{"id":"second","card":NACHT}]);
    let mut board = game(&initial);
    end_phase(&mut board);
    let after = state(&board);
    assert_eq!(after["P2"]["leader"]["life"], 19_u8);
    for id in ["enemy", "second"] {
        assert_eq!(after["objects"][id]["damage"], 1_u8);
    }
    assert_eq!(after["objects"]["source"]["damage"], 0_u8);
}

#[test]
fn infernal_crown_only_buries_itself_and_summons_above_cost_five_at_necrocharge_twenty() {
    for (number, spells, field) in [
        (GOBLIN, 18, json!(["source", "target"])),
        ("GFE02-010EN", 18, json!(["source"])),
        ("GFE02-010EN", 19, json!(["target"])),
        (GOBLIN, 19, json!(["target"])),
    ] {
        let mut initial = put_on_field("GFE02-T04EN");
        let mut grave = card_list("filler", spells, "GFE02-016EN");
        grave
            .as_array_mut()
            .unwrap()
            .insert(0, json!({"id":"target","card":number}));
        initial["players"]["P1"]["zones"]["cemetery"] = grave;
        let mut board = game(&initial);
        end_phase(&mut board);
        assert_eq!(
            state(&board)["P1"]["field"],
            field,
            "{number} with {spells} spells"
        );
    }
}
