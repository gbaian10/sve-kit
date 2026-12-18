use super::*;

const PLAYER: PlayerId = PlayerId { seat: 1 };

fn rules_game(initial: &Value) -> Game {
    Game::from_selected_effects(
        selection().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "material-sum",
    )
    .unwrap()
}

fn train(card: &str, crew: &Value) -> Game {
    let mut initial = draw_position();
    let mut field = vec![json!({"id":"train","card":card})];
    field.extend(crew.as_array().unwrap().iter().cloned());
    initial["players"]["P1"]["zones"]["field"] = json!(field);
    rules_game(&initial)
}

#[test]
fn player_question_real_train_cost_floor_uses_frozen_printed_costs() {
    use sve_engine::game::player::{
        Command, DecisionShape, Input, QuestionShape, SubmissionKind, Viewer,
    };
    let mut game = train(
        "BP11-P30",
        &json!([
            {"id":"one","card":"BP01-171","state":{"cost":9_i64}},
            {"id":"two","card":"BP17-077","state":{"cost":0_i64}},
            {"id":"three","card":"BP07-076","state":{"cost":0_i64}}
        ]),
    );
    game.activate_internal_card("train", ability("BP11-P30", 0), PLAYER)
        .unwrap();
    let Input::Question(public) = game.input(Viewer::P1) else {
        panic!("player crew question");
    };
    let QuestionShape::Decision(DecisionShape::CostMaterials(materials)) = &public.shape else {
        panic!("player crew materials");
    };
    assert_eq!(materials.minimum_original_cost, Some(5));
    assert_eq!(materials.maximum_original_cost, None);
    assert!(!materials.distinct_original_costs);
    assert!(
        materials
            .members
            .iter()
            .all(|member| member.object.is_some())
    );
    assert_eq!(
        materials
            .members
            .iter()
            .map(|member| member.original_cost.unwrap())
            .collect::<Vec<_>>(),
        vec![1, 2, 3]
    );
    let selected = materials
        .members
        .iter()
        .filter(|member| member.original_cost.unwrap() >= 2)
        .map(|member| member.handle)
        .collect();
    assert!(matches!(game.input(Viewer::P2), Input::Waiting(_)));
    assert_eq!(
        game.submit_player(
            Viewer::P1,
            Command::Answer {
                token: public.token,
                answer: Answer::CostMaterials(selected)
            }
        )
        .kind,
        SubmissionKind::Applied
    );
    let state = game.projection(View::Referee).unwrap();
    assert_eq!(state["objects"]["one"]["acted"], false);
    assert_eq!(state["objects"]["two"]["acted"], true);
    assert_eq!(state["objects"]["three"]["acted"], true);
    assert_eq!(state["objects"]["train"]["power"], 4_u8);
}

#[test]
fn policy_real_train_selects_complete_crew_from_public_question() {
    use sve_engine::game::player::{
        Command, DecisionShape, Input, QuestionShape, SubmissionKind, Viewer,
    };
    use sve_engine::ir::Posture;
    use sve_engine::policy;

    let mut game = train(
        "BP11-P30",
        &json!([
            {"id":"one","card":"BP01-171","state":{"cost":9_i64}},
            {"id":"two","card":"BP17-077","state":{"cost":0_i64}},
            {"id":"three","card":"BP07-076","state":{"cost":0_i64}}
        ]),
    );
    game.activate_internal_card("train", ability("BP11-P30", 0), PLAYER)
        .unwrap();
    let Input::Question(public) = game.input(Viewer::P1) else {
        panic!("player crew question");
    };
    let QuestionShape::Decision(DecisionShape::CostMaterials(materials)) = &public.shape else {
        panic!("player crew materials");
    };
    let selected = policy::select(materials).unwrap();
    assert_eq!(selected.roles.len(), 0);
    assert_eq!(selected.targets.len(), 2);
    assert_eq!(
        materials
            .members
            .iter()
            .filter(|member| selected.targets.contains(&member.handle))
            .map(|member| member.original_cost)
            .collect::<Vec<_>>(),
        vec![Some(2), Some(3)]
    );
    assert_eq!(
        game.submit_player(
            Viewer::P1,
            Command::Answer {
                token: public.token,
                answer: Answer::CostMaterials(selected.targets),
            },
        )
        .kind,
        SubmissionKind::Applied,
    );
    let observation = game.observe(Viewer::P1).unwrap();
    let acted = observation.players[0]
        .zones
        .iter()
        .flat_map(|zone| &zone.cards)
        .filter(|card| {
            card.card
                .properties
                .state
                .as_ref()
                .is_some_and(|state| state.posture == Posture::Acted)
        })
        .count();
    assert_eq!(acted, 2);
}
