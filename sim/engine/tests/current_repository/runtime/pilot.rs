use super::event_cemetery::finish_checks;
use super::*;

fn board(initial: &Value) -> Game {
    Game::from_selected_effects(
        selection().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "pilot-real",
    )
    .unwrap()
}

fn instance(board: &mut Game, vehicle: &str, line: u64) -> AbilityInstanceId {
    let state = board.projection(View::Referee).unwrap();
    let printing = state["objects"][vehicle]["card"].as_str().unwrap();
    let definition = selection().current[printing].program.card().abilities.iter().find(|ability| {
        matches!(&ability.node.source.origin, AbilityOrigin::Printed { line: printed, .. } if printed.0 == line)
            && ability.node.kind == AbilityKind::Activated
    }).unwrap().node.id;
    board
        .internal_activated_sources(vehicle)
        .unwrap()
        .into_iter()
        .find(|source| source.definition == definition)
        .unwrap()
        .instance
}

fn activate(board: &mut Game, vehicle: &str, line: u64, count: usize) {
    finish_checks(board);
    let ability = instance(board, vehicle, line);
    let CardPlay::Awaiting(question) = board
        .activate_internal_card_instance(vehicle, ability, actor())
        .unwrap()
    else {
        panic!("printed act materials");
    };
    let InputDomain::CostMaterials(domain) = &question.domain else {
        panic!("act material domain");
    };
    assert_eq!(
        domain.members.len(),
        count,
        "CR10.4.3 excludes all opposing materials"
    );
    assert!(
        domain.members.iter().all(|member| member.player == actor()),
        "only the controller pays act materials"
    );
    resolved(
        board
            .answer_internal_card(
                question.actor,
                question.token,
                Answer::CostMaterials(domain.members.iter().map(|member| member.handle).collect()),
            )
            .unwrap(),
    );
    finish_checks(board);
}

#[test]
fn insufficient_pilot_materials_preserve_pp_and_board_for_all_printings() {
    for printing in ["BP11-T01", "BP11-P29"] {
        let mut initial = draw_position();
        initial["players"]["P1"]["zones"]["field"] = json!([{ "id":"vehicle", "card":printing }]);
        initial["players"]["P2"]["zones"]["field"] = json!([
            {"id":"enemy-bunny","card":"BP11-019"}, {"id":"enemy","card":"BP01-037"}]);
        let mut board = board(&initial);
        for line in [1_u64, 2] {
            let ability = instance(&mut board, "vehicle", line);
            let before = board.projection(View::Referee).unwrap();
            board
                .activate_internal_card_instance("vehicle", ability, actor())
                .unwrap_err();
            assert_eq!(board.projection(View::Referee).unwrap(), before);
        }
    }
}

#[test]
fn mirror_summon_targets_a_piloted_vehicle_but_cannot_create_a_follower_from_its_amulet_name() {
    for spell in ["BP22-055", "BP22-P31"] {
        let mut initial = draw_position();
        initial["players"]["P1"]["zones"]["field"] = json!([
            {"id":"vehicle","card":"BP11-T01"}, {"id":"bunny","card":"BP11-019"}]);
        initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"spell","card":spell}]);
        let mut board = board(&initial);
        activate(&mut board, "vehicle", 1, 1);
        let before = board.projection(View::Referee).unwrap();
        let CardPlay::Awaiting(question) = board.play_internal_card("spell", actor()).unwrap()
        else {
            panic!("the piloted vehicle is a legal printed target");
        };
        let InputDomain::Targets(domain) = &question.domain else {
            panic!("printed token follower target");
        };
        assert_eq!(domain.members.len(), 1);
        resolved(
            board
                .answer_internal_card(
                    question.actor,
                    question.token,
                    Answer::Targets(vec![domain.members[0].handle]),
                )
                .unwrap(),
        );
        finish_checks(&mut board);
        let after = board.projection(View::Referee).unwrap();
        assert_eq!(
            after["P1"]["field"], before["P1"]["field"],
            "CR9.1.2.3 / 1.3.2: no follower token has this printed name"
        );
        assert_eq!(
            after["P1"]["cemetery"],
            json!(["spell"]),
            "a legal spell still resolves normally"
        );
        assert_eq!(
            after["objects"]["vehicle"]["card_type"],
            "フォロワー・トークン"
        );
        assert_eq!(after["objects"]["vehicle"]["power"], 3_u8);
        assert_eq!(after["objects"]["vehicle"]["hp"], 3_u8);
    }
}
