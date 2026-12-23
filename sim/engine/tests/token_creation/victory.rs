use super::*;
use core::iter::once;

#[expect(
    clippy::indexing_slicing,
    reason = "Fixed synthetic positions must fail when their shape changes."
)]
fn discard_setup() -> Value {
    let mut setup = initial(0);
    setup["players"]["P1"]["zones"]["hand"] = json!(
        once(json!({"id":"creator","card":"creator"}))
            .chain((0_u8..3).map(|n| json!({"id":format!("h-{n}"),"card":"member"})))
            .collect::<Vec<_>>()
    );
    setup["players"]["P1"]["zones"]["deck"] = json!(
        (0_u8..6)
            .map(|n| json!({"id":format!("d-{n}"),"card":"member"}))
            .collect::<Vec<_>>()
    );
    setup
}

#[test]
fn arbitrary_discard_reads_actual_count_and_keeps_the_question_private() {
    let (snapshot, keywords, input) = spell_inputs(&json!([
        {"discard":{"any":true,"who":"self","result":"discarded"}},
        {"draw":{"n":{"plus":[{"count_of":"discarded"},1_u8]}}}
    ]));
    let selected = Catalog::from_current_selection(&snapshot, &keywords, &input).unwrap();
    let setup = discard_setup();
    for count in [0_usize, 1, 3] {
        let mut game = Game::from_selected_effects(
            selected.clone(),
            &setup,
            &Value::Null,
            &Value::Null,
            "effect-victory",
        )
        .unwrap();
        let CardPlay::Awaiting(question) = game
            .play_internal_card("creator", PlayerId { seat: 1 })
            .unwrap()
        else {
            panic!("discard choice")
        };
        let InputDomain::Targets(domain) = &question.domain else {
            panic!("discard domain")
        };
        assert_eq!(domain.cardinality.minimum.0, 0);
        assert_eq!(domain.cardinality.maximum.unwrap().0, 3);
        assert!(game.internal_decision(View::P2).is_none());
        assert!(game.projection(View::P2).unwrap()["objects"]["h-0"].is_null());
        let before = format!("{game:?}");
        game.answer_internal_card(question.actor, question.token, Answer::Targets(vec![0, 0]))
            .unwrap_err();
        assert_eq!(format!("{game:?}"), before);
        let answer = (0..u64::try_from(count).unwrap()).collect();
        let result = game
            .answer_internal_card(question.actor, question.token, Answer::Targets(answer))
            .unwrap();
        assert!(matches!(result, CardPlay::Resolved(_)));
        let view = game.projection(View::Referee).unwrap();
        assert_eq!(view["P1"]["hand"].as_array().unwrap().len(), 4);
        assert_eq!(view["P1"]["deck"].as_array().unwrap().len(), 5 - count);
        assert_eq!(view["P1"]["cemetery"].as_array().unwrap().len(), count + 1);
    }
}

#[test]
fn victory_and_any_discard_keep_unsupported_author_variants_closed() {
    for step in [
        json!({"win":{"who":"opp"}}),
        json!({"win":{"who":"self","result":"won"}}),
        json!({"discard":{"any":true,"who":"opp"}}),
        json!({"discard":{"any":true,"n":1_u8}}),
        json!({"discard":{"any":true,"random":true}}),
    ] {
        let (snapshot, keywords, input) = spell_inputs(&json!([step]));
        Catalog::from_current_selection(&snapshot, &keywords, &input).unwrap_err();
    }
    let (snapshot, keywords, input) = spell_inputs(&json!([
        {"discard":{"any":true,"result":"discarded"}},
        {"move":{"ref":{"in":{"objects_of":"discarded","view":"before"}},"to":"deck","position":"bottom","order":"chooser"}}
    ]));
    Catalog::from_current_selection(&snapshot, &keywords, &input).unwrap_err();
}
