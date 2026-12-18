use super::*;
use super::event_cemetery::finish_checks;

const fn actor() -> PlayerId { PlayerId {seat: 1} }

fn pass_quick(board: &mut Game) {
    for _ in 0_u8..4 {
        let Some(question) = board.internal_quick_choice().unwrap() else { return; };
        board.answer_internal_card(question.actor, question.token, Answer::Quick(None)).unwrap();
        finish_checks(board);
    }
    panic!("combat must finish its Quick window");
}

fn resolve_one(board: &mut Game, printing: &str) {
    finish_checks(board);
    let question = board.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &question.domain else { panic!("printed occurrence"); };
    assert_eq!(options.len(), 1, "exactly one printed event must be pending");
    assert_eq!(options[0].card, printing, "the effective printing supplies the ability");
    resolved(board.answer_internal_card(question.actor, question.token, Answer::Pending(options[0].handle)).unwrap());
    finish_checks(board);
}

fn pending(board: &mut Game, printing: &str) -> CardPlay {
    finish_checks(board);
    let question = board.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &question.domain else { panic!("printed pending choice"); };
    assert_eq!(options.len(), 1, "the intended printed ability is the only occurrence");
    assert_eq!(options[0].card, printing, "the real printing provides this ability");
    board.answer_internal_card(question.actor, question.token, Answer::Pending(options[0].handle)).unwrap()
}

#[expect(clippy::wildcard_enum_match_arm, reason = "These printed effects have only scoped selection, search and order questions.")]
fn finish_scoped(board: &mut Game, mut play: CardPlay, wanted: &str) {
    use sve_engine::game::internal::SearchAnswer;
    while let CardPlay::Awaiting(question) = play {
        let answer = match &question.domain {
            InputDomain::Targets(domain) => {
                assert_eq!(domain.members.len(), 1, "only the fully matching looked card is eligible");
                assert_eq!(domain.members[0].card.as_deref(), Some(wanted), "both printed traits are required");
                Answer::Targets(vec![domain.members[0].handle])
            }
            InputDomain::Search(domain) => {
                assert_eq!(domain.cards.len(), 1, "the named real amulet is the only search result");
                assert_eq!(domain.cards[0].card, wanted, "the fanfare searches the exact printed name");
                Answer::Search(SearchAnswer::Ungrouped(vec![domain.cards[0].handle]))
            }
            InputDomain::Order(cards) => Answer::Order(cards.iter().rev().map(|card| card.handle).collect()),
            _ => panic!("unexpected scoped printed choice"),
        };
        play = board.answer_internal_card(question.actor, question.token, answer).unwrap();
    }
    assert!(matches!(play, CardPlay::Resolved(_) | CardPlay::Entered(_)), "the printed effect must resolve");
    finish_checks(board);
}

fn accept_optional_cost(board: &mut Game, play: CardPlay) -> CardPlay {
    let CardPlay::Awaiting(question) = play else { return play; };
    if matches!(question.domain, InputDomain::OptionalCost) {
        board.answer_internal_card(question.actor, question.token, Answer::OptionalCost(true)).unwrap()
    } else {
        CardPlay::Awaiting(question)
    }
}

#[test]
fn both_mountains_search_a_real_hot_spring_pay_its_counters_and_draw_before_preventing_battle_damage() {
    for printing in ["BP14-055", "BP14-SL13"] {
        let mut initial = draw_position();
        initial["players"]["P1"]["zones"]["field"] = json!([]);
        initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"mountain","card":printing}]);
        initial["players"]["P1"]["zones"]["deck"] = json!([
            {"id":"pool","card":"BP14-059"},{"id":"drawn","card":"BP01-037"},{"id":"spare","card":"BP01-037"}
        ]);
        initial["players"]["P2"]["zones"]["field"] = json!([
            {"id":"enemy","card":"BP01-037"},
            {"id":"foreign-pool","card":"BP14-059","state":{"counters":{"神湯カウンター":99_u8}}}
        ]);
        let action = Action::Damage {
            recipients: RecipientSet::Objects {objects: damage_prevent::field_name("秘湯の山脈竜")},
            amount: DamageAmount::Uniform {amount: Expr::Literal(Int(1))},
            flags: DamageFlags::Ability, source: ObjectView::SourceInformation {}, batch: BatchPolicy::Instruction {},
        };
        let mut board = with_producer(&initial, action);
        assert!(matches!(board.play_internal_card("mountain", actor()).unwrap(), CardPlay::Entered(_)));
        let fanfare_play = pending(&mut board, printing);
        finish_scoped(&mut board, fanfare_play, "BP14-059");
        resolve_one(&mut board, "BP14-059");
        assert_eq!(board.projection(View::Referee).unwrap()["objects"]["pool"]["counters"]["神湯カウンター"], 10_u8);
        board.internal_rule_action(&json!({"do":"attack","attacker":"mountain","target":"enemy"})).unwrap();
        let attack_play = pending(&mut board, printing);
        let CardPlay::Awaiting(question) = accept_optional_cost(&mut board, attack_play) else { panic!("named counter payment"); };
        let InputDomain::CostMaterials(domain) = &question.domain else { panic!("counter holder choice"); };
        assert_eq!(domain.members.len(), 1);
        assert!(domain.members.iter().all(|member| member.player == actor()), "Q1910: only the own named pool can pay");
        resolved(board.answer_internal_card(question.actor, question.token, Answer::CostMaterials(vec![domain.members[0].handle])).unwrap());
        finish_checks(&mut board);
        pass_quick(&mut board);
        let state = board.projection(View::Referee).unwrap();
        assert_eq!(state["P1"]["pp"]["current"], 5_u8);
        assert_eq!(state["P1"]["hand"].as_array().unwrap().len(), 1);
        assert_eq!(state["objects"]["pool"]["counters"]["神湯カウンター"], 8_u8);
        assert_eq!(state["objects"]["foreign-pool"]["counters"]["神湯カウンター"], 99_u8);
        assert_eq!(state["objects"]["mountain"]["damage"], 0_u8);
        assert_eq!(state["P2"]["cemetery"], json!(["enemy"]));
        activate(&mut board, "P1");
        finish_checks(&mut board);
        assert_eq!(board.projection(View::Referee).unwrap()["objects"]["mountain"]["damage"], 1_u8);
    }
}
