use super::damage_prevent::pass_quick;
use super::event_cemetery::finish_checks;
use super::union_burst_batch1::question;
use super::*;
use sve_engine::game::player::events::{ActionDetails, EventKind};

fn attack(board: &mut Game, target: &str) {
    let action = board
        .internal_rule_action(&json!({"do":"attack","attacker":"attacker","target":target}))
        .unwrap();
    assert_eq!(
        action.outcome, "resolved",
        "the first selection follows normal attack legality"
    );
    finish_checks(board);
}

#[test]
fn relinquish_reason_opens_only_for_a_live_attack_on_the_casters_leader() {
    for leader in [false, true] {
        let mut setup = draw_position();
        setup["players"]["P1"]["zones"]["field"] = json!([{"id":"attacker","card":"BP01-037"}]);
        setup["players"]["P2"]["zones"]["field"] = json!([
            {"id":"reserved","card":"BP01-171"},
            {"id":"engaged","card":"BP01-171","state":{"acted":true}}
        ]);
        setup["players"]["P2"]["zones"]["hand"] = json!([{"id":"quick","card":"GFB01c-023EN"}]);
        let mut board = game(&setup);
        attack(&mut board, if leader { "P2.leader" } else { "engaged" });
        let window = board.internal_quick_choice().unwrap().unwrap();
        let InputDomain::Quick { options, .. } = &window.domain else {
            panic!("Quick window");
        };
        assert_eq!(
            options.iter().any(|choice| choice.card == "GFB01c-023EN"),
            leader,
            "only an attack on the defender's leader makes the card playable"
        );
    }
}

fn play_quick(board: &mut Game, card: &str) -> DecisionView {
    let window = board.internal_quick_choice().unwrap().unwrap();
    let InputDomain::Quick { options, .. } = &window.domain else {
        panic!("Quick window");
    };
    let option = options.iter().find(|choice| choice.card == card).unwrap();
    question(
        board
            .answer_internal_card(
                window.actor,
                window.token,
                Answer::Quick(Some(option.handle)),
            )
            .unwrap(),
    )
}

fn use_single_target(board: &mut Game, question: &DecisionView, card: &str) -> CardPlay {
    let InputDomain::Targets(domain) = &question.domain else {
        panic!("target choice");
    };
    let target = domain
        .members
        .iter()
        .find(|member| member.card.as_deref() == Some(card))
        .unwrap();
    board
        .answer_internal_card(
            question.actor,
            question.token,
            Answer::Targets(vec![target.handle]),
        )
        .unwrap()
}

#[test]
fn relinquish_reason_redirects_to_a_reserved_follower_or_allows_the_player_to_decline() {
    for redirect in [false, true] {
        let mut setup = draw_position();
        setup["players"]["P1"]["zones"]["field"] = json!([{"id":"attacker","card":"BP01-037"}]);
        setup["players"]["P2"]["zones"]["field"] = json!([{"id":"reserved","card":"BP01-171"}]);
        setup["players"]["P2"]["zones"]["hand"] = json!([{"id":"quick","card":"GFB01c-023EN"}]);
        let mut board = game(&setup);
        attack(&mut board, "P2.leader");
        let formal = play_quick(&mut board, "GFB01c-023EN");
        let InputDomain::Targets(domain) = &formal.domain else {
            panic!("formal attacker");
        };
        assert_eq!(
            domain.members.len(),
            1,
            "there is exactly one eligible attacker"
        );
        let choice = question(
            board
                .answer_internal_card(
                    formal.actor,
                    formal.token,
                    Answer::Targets(vec![domain.members[0].handle]),
                )
                .unwrap(),
        );
        let InputDomain::Targets(candidates) = &choice.domain else {
            panic!("redirect choice");
        };
        assert_eq!(
            candidates.members.len(),
            2,
            "a reserved follower and the attacker’s leader are alternatives"
        );
        let targets = if redirect {
            vec![
                candidates
                    .members
                    .iter()
                    .find(|member| member.card.as_deref() == Some("BP01-171"))
                    .unwrap()
                    .handle,
            ]
        } else {
            vec![]
        };
        resolved(
            board
                .answer_internal_card(choice.actor, choice.token, Answer::Targets(targets))
                .unwrap(),
        );
        finish_checks(&mut board);
        pass_quick(&mut board);
        finish_checks(&mut board);
        let final_state = board.projection(View::Referee).unwrap();
        assert_eq!(
            final_state["P2"]["leader"]["life"],
            if redirect { 20_u8 } else { 15_u8 },
            "only the chosen combat target receives the attack"
        );
        assert_eq!(
            final_state["objects"]["attacker"]["damage"],
            if redirect { 2_u8 } else { 0_u8 },
            "follower combat uses the redirected opponent’s reciprocal attack"
        );
        assert_eq!(
            final_state["P1"]["field"],
            json!(["attacker"]),
            "the attack is still the same attack"
        );
    }
}

fn athena_position(multiple: bool, acted: bool) -> Value {
    let mut setup = draw_position();
    setup["players"]["P1"]["zones"]["field"] = json!([{"id":"attacker","card":"BP01-037"}]);
    setup["players"]["P2"]["zones"]["field"] =
        json!([{"id":"athena","card":"GFB01c-024EN","state":{"acted":acted}}]);
    if multiple {
        setup["players"]["P2"]["zones"]["field"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"second","card":"GFB01d-025EN"}));
    }
    setup
}

#[test]
fn reserved_athena_replaces_the_recipient_without_initiating_follower_combat() {
    for acted in [false, true] {
        let mut board = game(&athena_position(false, acted));
        board.advance_player_input();
        attack(&mut board, "P2.leader");
        pass_quick(&mut board);
        finish_checks(&mut board);
        let state = board.projection(View::Referee).unwrap();
        assert_eq!(
            state["P2"]["leader"]["life"],
            if acted { 15_u8 } else { 20_u8 },
            "only a reserved Athena can take the damage"
        );
        assert_eq!(
            state["objects"]["athena"]["hp"],
            if acted { 6_u8 } else { 1_u8 },
            "Athena takes the original attack amount"
        );
        assert_eq!(
            state["objects"]["attacker"]["hp"], 5_u8,
            "replaced damage never starts reciprocal combat"
        );
        board.advance_player_input();
        let flags = board
            .events(Viewer::P2, None)
            .unwrap()
            .filter_map(|event| {
                if let EventKind::Action(action) = &event.kind
                    && let Some(ActionDetails::Damage(flags)) = &action.details
                {
                    Some(*flags)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        assert_eq!(
            flags,
            [DamageFlags::Attack],
            "redirection preserves the declared attack category"
        );
    }
}

#[test]
fn the_affected_player_orders_two_athena_and_only_the_first_takes_damage() {
    use sve_engine::game::player::{Command, DecisionShape, Input, QuestionShape, SubmissionKind};

    let mut board = game(&athena_position(true, false));
    attack(&mut board, "P2.leader");
    board.advance_player_input();
    let Input::Question(window) = board.input(Viewer::P2) else {
        panic!("the leader’s controller has the Quick question");
    };
    let passed = board.submit_player(
        Viewer::P2,
        Command::Answer {
            token: window.token,
            answer: Answer::Quick(None),
        },
    );
    assert_eq!(passed.kind, SubmissionKind::Applied);
    let Input::Question(replacements) = passed.input else {
        panic!("the affected leader’s controller orders replacements");
    };
    let QuestionShape::Decision(DecisionShape::DamageReplacements(options)) = replacements.shape
    else {
        panic!("two competing replacements");
    };
    assert_eq!(options.len(), 2);
    let handle = |card| {
        options
            .iter()
            .find(|option| option.card == card)
            .unwrap()
            .handle
    };
    let first = handle("GFB01c-024EN");
    let second = handle("GFB01d-025EN");
    let resumed = board.submit_player(
        Viewer::P2,
        Command::Answer {
            token: replacements.token,
            answer: Answer::Order(vec![second, first]),
        },
    );
    assert_eq!(resumed.kind, SubmissionKind::Applied);
    let state = board.projection(View::Referee).unwrap();
    assert_eq!(
        state["P2"]["leader"]["life"], 20_u8,
        "the replacement keeps the leader safe"
    );
    assert_eq!(
        state["objects"]["athena"]["hp"], 6_u8,
        "further Athena no longer match the replaced recipient"
    );
    assert_eq!(
        state["objects"]["second"]["hp"], 1_u8,
        "the selected Athena takes the hit"
    );
}

#[test]
fn athena_still_replaces_damage_at_zero_defense_until_it_leaves_the_field() {
    for (spell, destroys_first, leader_defense) in
        [("BP05-050", false, 20_u8), ("BP01-073", true, 17_u8)]
    {
        let mut setup = athena_position(false, false);
        setup["players"]["P1"]["zones"]["hand"] = json!([{"id":"spell","card":spell}]);
        setup["players"]["P1"]["zones"]["field"] = json!([{"id":"raio","card":"BP05-035"}]);
        setup["players"]["P1"]["zones"]["cemetery"] = json!(
            (0_u8..10)
                .map(|i| json!({"id":format!("spell-{i}"),"card":"BP01-065"}))
                .collect::<Vec<_>>()
        );
        let mut board = game(&setup);
        let played = board.play_internal_card("spell", actor()).unwrap();
        assert!(
            matches!(&played, CardPlay::Awaiting(targets)
                if matches!(&targets.domain, InputDomain::Targets(domain)
                    if domain.members.len() == 1)),
            "Athena is the only eligible formal target"
        );
        ability_combinations::finish(&mut board, Some(played), &[]);
        let state = board.projection(View::Referee).unwrap();
        assert_eq!(state["P2"]["cemetery"], json!(["athena"]));
        assert_eq!(
            state["P2"]["leader"]["life"], leader_defense,
            "Q778 and Q779 distinguish lethal damage from immediate destruction (destroys first: {destroys_first})"
        );
    }
}

#[test]
fn redirected_damage_reaches_athena_even_when_yggdrasil_protects_the_leader() {
    use super::ability_combinations::{activate_card, finish as settle};

    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["field"] = json!([
        {"id":"source","card":"BP01-091"},
        {"id":"yggdrasil","card":"GFD01-002EN"},
        {"id":"athena","card":"GFB01c-024EN"}
    ]);
    initial["players"]["P1"]["zones"]["evolve_deck"] = json!([{"id":"form","card":"GFD01-003EN"}]);
    initial["players"]["P2"]["zones"]["field"] = json!([{"id":"attacker","card":"BP01-037"}]);
    initial["players"]["P2"]["zones"]["deck"] = json!([{"id":"next","card":"BP01-037"}]);
    let mut board = game(&initial);
    let evolved = board
        .internal_rule_action(&json!({
            "do":"evolve","source":"yggdrasil","evolve_card":"form","pay":{"pp":1_u8}
        }))
        .unwrap();
    assert_eq!(evolved.outcome, "resolved");
    settle(&mut board, None, &[]);
    activate_card(&mut board, "BP01-091", 2, &[]);
    board
        .internal_rule_action(&json!({"do":"end-phase"}))
        .unwrap();
    settle(&mut board, None, &[]);
    attack(&mut board, "P1.leader");
    settle(&mut board, None, &[]);
    let after = board.projection(View::Referee).unwrap();
    assert_eq!(after["P1"]["leader"]["life"], 20_u8);
    assert_eq!(after["objects"]["athena"]["hp"], 1_u8, "Q1351");
}

#[test]
fn athena_takes_bane_attack_damage_without_fighting_the_attacker() {
    let mut setup = athena_position(false, false);
    setup["players"]["P1"]["zones"]["field"] = json!([{"id":"attacker","card":"BP07-080"}]);
    let mut board = game(&setup);
    let before = board.projection(View::Referee).unwrap();
    attack(&mut board, "P2.leader");
    pass_quick(&mut board);
    finish_checks(&mut board);
    let state = board.projection(View::Referee).unwrap();
    assert_eq!(state["P2"]["leader"]["life"], 20_u8);
    assert_eq!(
        state["P2"]["field"],
        json!(["athena"]),
        "Bane requires two followers to have fought"
    );
    assert_eq!(
        state["objects"]["athena"]["damage"], before["objects"]["attacker"]["power"],
        "Athena still takes the original attack damage"
    );
}

#[test]
fn redirected_combat_checks_the_new_follower_and_uses_its_bane_only_if_it_remains() {
    for destroy_first in [false, true] {
        let mut setup = draw_position();
        setup["players"]["P1"]["zones"]["field"] = json!([
            {"id":"attacker","card":"BP01-037"},
            {"id":"bane","card":"BP07-080"}
        ]);
        setup["players"]["P2"]["zones"]["hand"] = json!([
            {"id":"quick","card":"GFB01c-023EN"},
            {"id":"embrace","card":"BP01-073"}
        ]);
        let mut board = game(&setup);
        attack(&mut board, "P2.leader");
        let original = play_quick(&mut board, "GFB01c-023EN");
        let redirect = question(use_single_target(&mut board, &original, "BP01-037"));
        resolved(use_single_target(&mut board, &redirect, "BP07-080"));
        finish_checks(&mut board);
        if destroy_first {
            let destroy = play_quick(&mut board, "BP01-073");
            resolved(use_single_target(&mut board, &destroy, "BP07-080"));
            finish_checks(&mut board);
        }
        pass_quick(&mut board);
        finish_checks(&mut board);
        let after = board.projection(View::Referee).unwrap();
        assert_eq!(
            after["P2"]["leader"]["life"], 20_u8,
            "no fallback hit goes to the original leader"
        );
        assert_eq!(
            after["P1"]["cemetery"]
                .as_array()
                .unwrap()
                .contains(&json!("attacker")),
            !destroy_first,
            "only a follower still in the redirected combat can destroy the attacker with Bane"
        );
    }
}

#[test]
fn relinquish_reason_can_redirect_past_ward_that_engaged_during_quick() {
    let mut setup = draw_position();
    setup["players"]["P1"]["zones"]["field"] = json!([{"id":"attacker","card":"BP01-037"}]);
    setup["players"]["P2"]["zones"]["field"] = json!([
        {"id":"ward","card":"CP05-089"},
        {"id":"target","card":"BP01-171"}
    ]);
    setup["players"]["P2"]["zones"]["hand"] = json!([{"id":"redirect","card":"GFB01c-023EN"}]);
    let mut board = game(&setup);
    attack(&mut board, "P2.leader");
    let quick = board.internal_quick_choice().unwrap().unwrap();
    let InputDomain::Quick { options, .. } = &quick.domain else {
        panic!("Quick window");
    };
    let ward = options
        .iter()
        .find(|option| option.card == "CP05-089")
        .unwrap();
    resolved(
        board
            .answer_internal_card(quick.actor, quick.token, Answer::Quick(Some(ward.handle)))
            .unwrap(),
    );
    finish_checks(&mut board);
    let engaged = board.projection(View::Referee).unwrap();
    assert_eq!(engaged["objects"]["ward"]["acted"], true);
    let original = play_quick(&mut board, "GFB01c-023EN");
    let redirect = question(use_single_target(&mut board, &original, "BP01-037"));
    resolved(use_single_target(&mut board, &redirect, "BP01-171"));
    finish_checks(&mut board);
    pass_quick(&mut board);
    finish_checks(&mut board);
    let after = board.projection(View::Referee).unwrap();
    assert_eq!(after["objects"]["ward"]["damage"], 0_u8);
    assert_eq!(after["P2"]["cemetery"], json!(["redirect", "target"]));
}
