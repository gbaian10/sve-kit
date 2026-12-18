use super::*;

fn position(card: &str) -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["field"] = json!([]);
    initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":card}]);
    initial["players"]["P1"]["zones"]["deck"] =
        json!([{"id":"draw1","card":"BP01-171"},{"id":"draw2","card":"BP01-171"}]);
    initial["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"BP01-037"}]);
    initial
}
fn game(initial: &Value) -> Game {
    Game::from_selected_effects(
        selection().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "printed-mode-payment",
    )
    .unwrap()
}
fn answer(input: &InputDomain, modes: &[u64]) -> Answer {
    if matches!(input, InputDomain::OptionalCost) {
        Answer::OptionalCost(true)
    } else if matches!(input, InputDomain::Modes { .. }) {
        Answer::Modes(modes.iter().copied().map(ModeId).collect())
    } else if let InputDomain::Targets(domain) | InputDomain::CostMaterials(domain) = input {
        let handles = domain
            .members
            .iter()
            .take(usize::try_from(domain.cardinality.minimum.0).unwrap())
            .map(|member| member.handle)
            .collect();
        if matches!(input, InputDomain::CostMaterials(_)) {
            Answer::CostMaterials(handles)
        } else {
            Answer::Targets(handles)
        }
    } else if matches!(input, InputDomain::WardEntry { .. }) {
        Answer::WardEntry(false)
    } else if let InputDomain::Pending(options) = input {
        Answer::Pending(options[0].handle)
    } else {
        panic!("unexpected mode payment decision");
    }
}

fn finish(game: &mut Game, mut result: CardPlay, modes: &[u64]) -> Result<(), EngineFailure> {
    loop {
        while let CardPlay::Awaiting(question) = result {
            let answer = answer(&question.domain, modes);
            result = game.answer_internal_card(question.actor, question.token, answer)?;
        }
        if game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
            game.resume_internal_card()?;
        }
        let Some(question) = game.internal_pending_choice()? else {
            return Ok(());
        };
        result = game.answer_internal_card(
            question.actor,
            question.token,
            answer(&question.domain, modes),
        )?;
    }
}
fn play(game: &mut Game, modes: &[u64]) {
    let result = game
        .play_internal_card("source", PlayerId { seat: 1 })
        .unwrap();
    finish(game, result, modes).unwrap();
}

#[test]
fn bp19_090_with_one_pp_applies_only_the_first_selected_mode() {
    let mut initial = position("BP19-090");
    initial["players"]["P1"]["pp"]["current"] = json!(1_u8);
    let mut game = game(&initial);
    play(&mut game, &[1, 2]);
    let view = state(&game);
    assert_eq!(
        view["P1"]["pp"]["current"],
        0_u8,
        "the spell pays one PP for the first mode"
    );
    assert_eq!(
        view["P1"]["leader"]["life"],
        19_u8,
        "only the paid mode deals damage to the leader"
    );
    assert_eq!(
        view["objects"]["enemy"]["damage"],
        2_u8,
        "the paid first mode deals two damage to its target"
    );
    assert_eq!(
        view["P1"]["deck"],
        json!(["draw1", "draw2"]),
        "the unpaid second mode draws no card"
    );
}
