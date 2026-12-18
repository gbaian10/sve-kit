use super::event_cemetery::finish_checks;
use super::event_subject_capture::prepared_program;
use super::*;

fn initial(number: &str, hand: bool) -> Value {
    let mut value = draw_position();
    value["players"]["P1"]["zones"]["field"] = json!([]);
    value["players"]["P1"]["zones"]["hand"] = json!([]);
    value["players"]["P1"]["zones"][if hand { "hand" } else { "field" }] =
        json!([{"id":"source","card":number}]);
    value["players"]["P1"]["zones"]["deck"] = json!([
        {"id":"drawn","card":"subject-draw"},{"id":"spare","card":"subject-draw"}
    ]);
    value["players"]["P2"]["zones"]["field"] = json!([
        {"id":"enemy","card":"subject-low"},{"id":"other","card":"subject-soldier"}
    ]);
    value
}

fn finish(board: &mut Game, mut play: CardPlay, accept_cost: bool) -> CardPlay {
    while let CardPlay::Awaiting(question) = play {
        let answer = if matches!(question.domain, InputDomain::OptionalCost) {
            Answer::OptionalCost(accept_cost)
        } else if matches!(question.domain, InputDomain::WardEntry { .. }) {
            Answer::WardEntry(false)
        } else {
            let (InputDomain::Targets(domain) | InputDomain::CostMaterials(domain)) =
                &question.domain
            else {
                panic!("printed target or material choice");
            };
            assert_eq!(
                domain.cardinality.minimum,
                Nat(1),
                "these printed choices require exactly one object"
            );
            let handles = vec![domain.members[0].handle];
            if matches!(question.domain, InputDomain::Targets(_)) {
                Answer::Targets(handles)
            } else {
                Answer::CostMaterials(handles)
            }
        };
        play = board
            .answer_internal_card(question.actor, question.token, answer)
            .unwrap();
    }
    play
}

fn discard(board: &mut Game) {
    let play = board
        .activate_internal_card("producer", AbilityId(1), PlayerId { seat: 1 })
        .unwrap();
    resolved(play);
    finish_checks(board);
}

fn pending(board: &mut Game, number: &str, accept_cost: bool) -> CardPlay {
    finish_checks(board);
    let question = board.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &question.domain else {
        panic!("one printed pending trigger");
    };
    assert_eq!(
        options.len(),
        1,
        "only the expected printed trigger is pending"
    );
    assert_eq!(
        options[0].card, number,
        "the complete real card supplies the trigger"
    );
    let play = board
        .answer_internal_card(
            question.actor,
            question.token,
            Answer::Pending(options[0].handle),
        )
        .unwrap();
    finish(board, play, accept_cost)
}

fn quiet(board: &mut Game) {
    finish_checks(board);
    assert!(
        board.internal_pending_choice().unwrap().is_none(),
        "all printed occurrences are consumed without an extra trigger"
    );
}

#[test]
fn unexpected_stumble_acts_after_discard_and_draws_even_if_the_spell_target_is_already_acted() {
    let mut board = prepared_program(&initial("BP07-034", true), &discard_all());
    discard(&mut board);
    resolved(pending(&mut board, "BP07-034", true));
    let discarded = board.projection(View::Referee).unwrap();
    assert_eq!(
        discarded["objects"]["enemy"]["acted"], true,
        "discarding the real spell acts its enemy target"
    );
    assert_eq!(
        discarded["P1"]["hand"],
        json!([]),
        "the discard trigger does not draw"
    );
    quiet(&mut board);

    let mut position = initial("BP07-034", true);
    position["players"]["P2"]["zones"]["field"][0]["state"]["acted"] = json!(true);
    let mut spell_board = prepared_program(&position, &discard_all());
    assert_eq!(
        spell_board.projection(View::Referee).unwrap()["objects"]["enemy"]["acted"],
        true,
        "Q1000 starts with the explicitly selected follower already acted"
    );
    let CardPlay::Awaiting(question) = spell_board
        .play_internal_card("source", PlayerId { seat: 1 })
        .unwrap()
    else {
        panic!("the spell declares its already acted target");
    };
    let InputDomain::Targets(domain) = &question.domain else {
        panic!("the spell uses formal follower targets");
    };
    let target = domain
        .members
        .iter()
        .find(|member| member.card.as_deref() == Some("subject-low"))
        .unwrap();
    let play = spell_board
        .answer_internal_card(
            question.actor,
            question.token,
            Answer::Targets(vec![target.handle]),
        )
        .unwrap();
    resolved(finish(&mut spell_board, play, true));
    let state = spell_board.projection(View::Referee).unwrap();
    assert_eq!(
        state["objects"]["enemy"]["acted"], true,
        "an already acted follower stays acted"
    );
    assert_eq!(
        state["objects"]["other"]["acted"], false,
        "the other standing follower was not selected"
    );
    assert_eq!(
        state["P1"]["hand"],
        json!(["drawn"]),
        "Q1000 still draws when acting changes nothing"
    );
    assert_eq!(
        state["P1"]["pp"]["current"], 9_u8,
        "normal play pays the printed one PP"
    );
    quiet(&mut spell_board);
}
