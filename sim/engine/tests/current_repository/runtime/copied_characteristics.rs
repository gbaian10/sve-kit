use super::event_cemetery::finish_checks;
use super::union_burst_batch1::{finish, pending, question};
use super::*;
use sve_engine::game::player::observation::ObservedZone;

fn copy_position(enemy: Value) -> Value {
    let mut setup = draw_position();
    setup["players"]["P1"]["zones"]["field"] = json!([{"id":"hamsa","card":"GFE02-018EN"}]);
    setup["players"]["P1"]["zones"]["evolve_deck"] =
        json!([{"id":"hamsa-form","card":"GFE02-019EN"}]);
    setup["players"]["P2"]["zones"]["field"] = Value::Array(vec![enemy]);
    setup
}

fn choose_copy(board: &mut Game) -> CardPlay {
    let result = board
        .internal_rule_action(
            &json!({"do":"evolve","source":"hamsa","evolve_card":"hamsa-form","pay":{"pp":1_u8}}),
        )
        .unwrap();
    assert_eq!(
        result.outcome, "resolved",
        "the ordinary Hamsa evolves first"
    );
    let choice = question(pending(board, "GFE02-019EN"));
    let InputDomain::Targets(domain) = &choice.domain else {
        panic!("formal enemy follower target");
    };
    assert_eq!(
        domain.members.len(),
        1,
        "the enemy is the only legal print to copy"
    );
    board
        .answer_internal_card(
            choice.actor,
            choice.token,
            Answer::Targets(vec![domain.members[0].handle]),
        )
        .unwrap()
}

#[test]
fn hypothesis_without_a_copied_definition_cannot_build_the_root_question() {
    use sve_battle_contract::QuestionId;
    use sve_engine::game::player::{HostedGame, Hypothesis, Input, SpeculationError};
    use sve_engine::policy::{Meter, Stop};

    let mut board = game(&copy_position(json!({
        "id": "enemy", "card": "ECP01-052",
        "state": {"hp": 1_u8, "power": 0_u8, "acted": true}
    })));
    resolved(choose_copy(&mut board));
    finish_checks(&mut board);
    let attack = board
        .internal_rule_action(&json!({"do":"attack","attacker":"hamsa","target":"enemy"}))
        .unwrap();
    assert_eq!(attack.outcome, "resolved");
    ability_combinations::finish(&mut board, None, &[]);
    assert_eq!(
        board.projection(View::Referee).unwrap()["P2"]["deck"],
        json!(["enemy"])
    );

    let hosted = HostedGame::new(board);
    let perspective = Viewer::P1;
    let seen = hosted.game().observe(perspective).unwrap();
    let projected = hosted
        .game()
        .battle_input(
            perspective,
            &QuestionId::new("copied-root".into()),
            battle_references(),
        )
        .unwrap();
    let Input::Question(asked) = hosted.game().input(perspective) else {
        panic!("the live copy must have a question");
    };
    let stop = Stop::new(&seen, &asked.shape, &projected)
        .unwrap()
        .over(hosted.game());
    let mut lists = player_opening::decks();
    lists[0].main.push("GFE02-018EN".into());
    lists[0].evolve.push("GFE02-019EN".into());
    lists[1].main.push("ECP01-052".into());
    let mut meter = Meter::new(1);
    let complete = Hypothesis::new(selection(), &lists).unwrap();
    stop.speculate(&complete, 37, &mut meter).unwrap();
    lists[1].main.pop();
    let missing = Hypothesis::new(selection(), &lists).unwrap();
    let copies = meter.copies;
    assert_eq!(
        stop.speculate(&missing, 37, &mut meter).err(),
        Some(SpeculationError::Position)
    );
    assert_eq!(meter.copies, copies);
}

#[test]
fn hamsa_replaces_printed_characteristics_without_copying_effects_on_the_target() {
    let mut board = game(&copy_position(
        json!({"id":"enemy","card":"BP01-037","state":{"power":9_u8,"hp":2_u8,"max_hp":10_u8}}),
    ));
    resolved(choose_copy(&mut board));
    finish_checks(&mut board);
    let view = board.projection(View::Referee).unwrap();
    let hamsa = &view["objects"]["hamsa"];
    assert_eq!(
        hamsa["card"], "GFE02-018EN",
        "physical card identity is retained"
    );
    assert_eq!(
        hamsa["evolved_with"], "hamsa-form",
        "copying leaves the original evolution resource attached"
    );
    assert_eq!(
        hamsa["name"], view["objects"]["enemy"]["name"],
        "printed name is replaced"
    );
    assert_eq!(hamsa["power"], 5_u8, "temporary attack does not copy");
    assert_eq!(hamsa["hp"], 5_u8, "opposing boosts and damage do not copy");
    for viewer in [Viewer::P1, Viewer::P2] {
        let observation = board.observe(viewer).unwrap();
        let field = observation.players[0]
            .zones
            .iter()
            .find(|zone| zone.kind == ObservedZone::Field)
            .unwrap();
        let observed = &field.cards[0].card;
        assert_eq!(observed.physical.card, "GFE02-018EN");
        assert_eq!(observed.properties.card, "BP01-037");
        assert_eq!(observed.properties.face, 0);
    }
    assert!(
        board.internal_pending_choice().unwrap().is_none(),
        "there is no On Evolve ability to choose"
    );
}

#[test]
fn hamsa_can_decline_or_play_one_copied_on_evolve_ability() {
    for play in [false, true] {
        let mut setup = copy_position(
            json!({"id":"enemy","card":"BP05-094","state":{"evolved":true,"evolved_with":"enemy-form","power":3_u8,"hp":7_u8,"max_hp":7_u8}}),
        );
        setup["players"]["P2"]["zones"]["evolution"] =
            json!([{"id":"enemy-form","card":"BP05-095"}]);
        setup["players"]["P1"]["zones"]["deck"] = json!([
            {"id":"first","card":"BP01-007"}, {"id":"second","card":"BP01-007"}
        ]);
        let mut board = game(&setup);
        let optional = question(choose_copy(&mut board));
        assert!(
            matches!(optional.domain, InputDomain::Integer(_)),
            "it is optional to play a copied ability"
        );
        let played = board
            .answer_internal_card(
                optional.actor,
                optional.token,
                Answer::Integer(Nat(u64::from(play))),
            )
            .unwrap();
        let activation = if play {
            let choice = question(played);
            let InputDomain::Abilities(domain) = &choice.domain else {
                panic!("copied abilities");
            };
            assert_eq!(
                domain.len(),
                1,
                "only the copied printed On Evolve can be played"
            );
            assert_eq!(
                domain[0].source_card, "BP05-095",
                "the ability source uses the copied definition"
            );
            let body = board
                .answer_internal_card(
                    choice.actor,
                    choice.token,
                    Answer::Ability(domain[0].handle),
                )
                .unwrap();
            resolved(finish(&mut board, body))
        } else {
            resolved(played)
        };
        assert!(
            !activation
                .progress
                .facts
                .iter()
                .any(|fact| matches!(fact, Fact::Evolved(_))),
            "play an ability without triggering another evolution"
        );
        let view = board.projection(View::Referee).unwrap();
        assert_eq!(
            view["P1"]["hand"].as_array().unwrap().len(),
            if play { 2 } else { 0 },
            "the nested effect draws only if chosen"
        );
    }
}

#[test]
fn hamsa_copied_evolution_exchanges_physical_forms_and_keeps_copied_information() {
    let mut setup = copy_position(json!({"id":"enemy","card":"BP05-094"}));
    setup["players"]["P1"]["zones"]["field"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"unlimited","card":"BP18-001"}));
    setup["players"]["P1"]["zones"]["evolve_deck"]
        .as_array_mut()
        .unwrap()
        .extend([
            json!({"id":"experiment-form","card":"BP05-095"}),
            json!({"id":"spare","card":"BP05-095"}),
        ]);
    let mut board = game(&setup);
    resolved(choose_copy(&mut board));
    finish_checks(&mut board);
    let before = board.projection(View::Referee).unwrap();
    let result = board.internal_rule_action(&json!({"do":"evolve","source":"hamsa","evolve_card":"experiment-form","pay":{"pp":2_u8}})).unwrap();
    assert_eq!(
        result.outcome, "resolved",
        "Q2465 allows the copied ordinary evolution"
    );
    finish_checks(&mut board);
    let view = board.projection(View::Referee).unwrap();
    let hamsa = &view["objects"]["hamsa"];
    assert_eq!(
        view["P1"]["evolution"],
        json!(["experiment-form"]),
        "the matching evolution resource becomes physically attached"
    );
    assert_eq!(
        view["P1"]["evolve_deck"],
        json!(["hamsa-form", "spare"]),
        "Hamsa’s original form is returned to the top"
    );
    assert_eq!(
        view["objects"]["hamsa-form"]["face_up"], true,
        "the returned form is face up"
    );
    assert_eq!(
        hamsa["power"], before["objects"]["hamsa"]["power"],
        "the new resource does not override copied attack"
    );
    assert_eq!(
        hamsa["hp"], before["objects"]["hamsa"]["hp"],
        "the new resource does not override copied defense"
    );
    assert!(
        board.internal_pending_choice().unwrap().is_none(),
        "the new resource's On Evolve is not gained"
    );
}

#[test]
fn hamsa_offers_both_copied_effects_and_declares_only_the_selected_ones_targets() {
    let mut setup = copy_position(
        json!({"id":"enemy","card":"BP02-035","state":{"evolved":true,"evolved_with":"enemy-form"}}),
    );
    setup["players"]["P2"]["zones"]["evolution"] = json!([{"id":"enemy-form","card":"BP02-036"}]);
    setup["players"]["P1"]["zones"]["ex"] =
        json!([{"id":"follower","card":"BP01-171"},{"id":"spell","card":"BP01-065"}]);
    let mut board = game(&setup);
    let optional = question(choose_copy(&mut board));
    let ability_choice = question(
        board
            .answer_internal_card(optional.actor, optional.token, Answer::Integer(Nat(1)))
            .unwrap(),
    );
    let InputDomain::Abilities(abilities) = &ability_choice.domain else {
        panic!("two copied printed On Evolve abilities");
    };
    assert_eq!(abilities.len(), 2);
    let spell_discount = abilities
        .iter()
        .find(|ability| ability.source_line == 3)
        .unwrap();
    let targets = question(
        board
            .answer_internal_card(
                ability_choice.actor,
                ability_choice.token,
                Answer::Ability(spell_discount.handle),
            )
            .unwrap(),
    );
    let InputDomain::Targets(domain) = &targets.domain else {
        panic!("the selected effect declares its normal targets");
    };
    assert_eq!(domain.members.len(), 1);
    assert_eq!(domain.members[0].card.as_deref(), Some("BP01-065"));
    let completed = board
        .answer_internal_card(
            targets.actor,
            targets.token,
            Answer::Targets(vec![domain.members[0].handle]),
        )
        .unwrap();
    resolved(finish(&mut board, completed));
    finish_checks(&mut board);
    assert!(board.internal_pending_choice().unwrap().is_none());
}

#[test]
fn hamsa_recovers_the_physical_cards_information_when_it_leaves_the_field() {
    let mut setup = copy_position(json!({"id":"enemy","card":"BP01-037"}));
    setup["players"]["P1"]["zones"]["field"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"source","card":"BP01-091"}));
    let mut board = game(&setup);
    let original = board.projection(View::Referee).unwrap()["objects"]["hamsa"]["name"].clone();
    resolved(choose_copy(&mut board));
    finish_checks(&mut board);
    ability_combinations::activate_card(&mut board, "BP01-091", 2, &[]);
    let after = board.projection(View::Referee).unwrap();
    assert!(
        after["P1"]["cemetery"]
            .as_array()
            .unwrap()
            .contains(&json!("hamsa")),
        "the copied field generation ended"
    );
    assert_eq!(after["objects"]["hamsa"]["name"], original);
}

#[test]
fn copied_athena_redirects_damage_to_hamsas_current_field_generation() {
    let mut setup = copy_position(json!({"id":"athena","card":"GFB01c-024EN"}));
    setup["players"]["P2"]["zones"]["field"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"attacker","card":"BP01-037"}));
    setup["players"]["P2"]["zones"]["deck"] = json!([{"id":"next","card":"BP01-037"}]);
    let mut board = game(&setup);
    let evolved = board
        .internal_rule_action(
            &json!({"do":"evolve","source":"hamsa","evolve_card":"hamsa-form","pay":{"pp":1_u8}}),
        )
        .unwrap();
    assert_eq!(evolved.outcome, "resolved");
    let targets = question(pending(&mut board, "GFE02-019EN"));
    let InputDomain::Targets(domain) = &targets.domain else {
        panic!("printed enemy target");
    };
    let athena = domain
        .members
        .iter()
        .find(|member| member.card.as_deref() == Some("GFB01c-024EN"))
        .unwrap();
    resolved(
        board
            .answer_internal_card(
                targets.actor,
                targets.token,
                Answer::Targets(vec![athena.handle]),
            )
            .unwrap(),
    );
    finish_checks(&mut board);
    board
        .internal_rule_action(&json!({"do":"end-phase"}))
        .unwrap();
    ability_combinations::finish(&mut board, None, &[]);
    let attack = board
        .internal_rule_action(&json!({"do":"attack","attacker":"attacker","target":"P1.leader"}))
        .unwrap();
    assert_eq!(attack.outcome, "resolved");
    ability_combinations::finish(&mut board, None, &[]);
    let state = board.projection(View::Referee).unwrap();
    assert_eq!(state["P1"]["leader"]["life"], 20_u8);
    assert_eq!(state["objects"]["hamsa"]["hp"], 1_u8);
    assert_eq!(state["objects"]["athena"]["hp"], 6_u8);
}
