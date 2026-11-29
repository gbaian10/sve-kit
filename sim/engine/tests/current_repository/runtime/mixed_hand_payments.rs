use super::event_cemetery::finish_checks;
use super::union_burst_batch1::{finish, pending};
use super::*;

const ACTOR: PlayerId = PlayerId { seat: 1 };

fn golem_squad_position() -> Value {
    let mut setup = draw_position();
    setup["players"]["P1"]["zones"]["hand"] = json!([
        {"id":"spell","card":"GFB01b-020EN"}, {"id":"discard","card":"BP01-007"}
    ]);
    setup["players"]["P1"]["zones"]["field"] = json!([
        {"id":"sacrifice","card":"BP01-031"}, {"id":"cheap","card":"BP01-171"}
    ]);
    setup["players"]["P1"]["zones"]["deck"] = json!([
        {"id":"choose","card":"BP01-006"}, {"id":"rest","card":"BP01-007"}
    ]);
    setup
}

#[test]
fn golem_squad_rejects_each_incomplete_payment_without_changing_the_board() {
    #[derive(Debug)]
    enum Missing {
        Public,
        Life,
        Hand,
    }
    for missing in [Missing::Public, Missing::Life, Missing::Hand] {
        let mut setup = golem_squad_position();
        match missing {
            Missing::Public => {
                setup["players"]["P1"]["zones"]["field"]
                    .as_array_mut()
                    .unwrap()
                    .remove(0);
            }
            Missing::Life => {
                setup["players"]["P1"]["leader"]["life"] = json!(2_u8);
            }
            Missing::Hand => {
                setup["players"]["P1"]["zones"]["hand"]
                    .as_array_mut()
                    .unwrap()
                    .pop();
            }
        }
        let mut board = game(&setup);
        let before = board.projection(View::Referee).unwrap();
        assert!(
            board.play_internal_card("spell", ACTOR).is_err(),
            "missing {missing:?} makes the card unplayable"
        );
        assert_eq!(
            board.projection(View::Referee).unwrap(),
            before,
            "an incomplete payment is atomic"
        );
    }
}

#[test]
fn golem_squad_pays_public_material_life_and_its_private_hand_material_before_looking() {
    let mut board = game(&golem_squad_position());
    let rule_play = board.play_internal_card("spell", ACTOR).unwrap();
    let mut play = rule_play;
    let mut materials = 0_usize;
    while let CardPlay::Awaiting(current) = play {
        let answer = match &current.domain {
            InputDomain::CostMaterials(domain) => {
                assert_eq!(
                    domain.members.len(),
                    1,
                    "only the proper cost material is offered"
                );
                let expected = ["BP01-031", "BP01-007"][materials];
                assert_eq!(
                    domain.members[0].card.as_deref(),
                    Some(expected),
                    "public material precedes private hand payment"
                );
                materials = materials.saturating_add(1);
                Answer::CostMaterials(vec![domain.members[0].handle])
            }
            InputDomain::Targets(domain) => {
                assert_eq!(materials, 2, "the effect starts after the entire payment");
                let paid = board.projection(View::Referee).unwrap();
                assert_eq!(paid["P1"]["leader"]["life"], 17_u8, "pay three defense");
                assert!(
                    paid["P1"]["cemetery"]
                        .as_array()
                        .unwrap()
                        .contains(&json!("sacrifice")),
                    "the selected follower has already been buried"
                );
                Answer::Targets(vec![domain.members[0].handle])
            }
            InputDomain::Order(cards) => {
                Answer::Order(cards.iter().map(|card| card.handle).collect())
            }
            InputDomain::WardEntry { .. } => Answer::WardEntry(false),
            _ => panic!("unexpected Golem Squad question"),
        };
        assert!(
            board.internal_decision(View::P2).is_none(),
            "only the controller sees material and deck decisions"
        );
        play = board
            .answer_internal_card(current.actor, current.token, answer)
            .unwrap();
    }
    let activation = resolved(play);
    let facts = &activation.progress.facts;
    let burial = facts.iter().position(|fact| matches!(fact, Fact::Movement(event) if event.card_before == "BP01-031" && event.method == MoveMethod::Put)).unwrap();
    let discard = facts
        .iter()
        .position(|fact| matches!(fact, Fact::Discard(_)))
        .unwrap();
    assert!(
        burial < discard,
        "the public burial event precedes the private hand discard"
    );
    finish_checks(&mut board);
    let pending = board.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(abilities) = pending.domain else {
        panic!("buried follower last words");
    };
    assert!(
        abilities.iter().any(|ability| ability.card == "BP01-031"),
        "burying the material still queues its Last Words"
    );
    let result = board.projection(View::Referee).unwrap();
    assert_eq!(
        result["P1"]["pp"]["current"], 7_u8,
        "the printed cost is also paid"
    );
    assert_eq!(
        result["P1"]["field"],
        json!(["cheap", "choose"]),
        "the looked follower was summoned"
    );
    assert_eq!(
        result["P1"]["deck"],
        json!(["rest"]),
        "the other looked card is at the bottom"
    );
    assert!(
        result["P1"]["cemetery"]
            .as_array()
            .unwrap()
            .contains(&json!("discard")),
        "the private material was discarded"
    );
}

fn resolve_drake_x(board: &mut Game, x: u64) {
    let mut play = pending(board, "GFE02-003EN");
    while let CardPlay::Awaiting(current) = play {
        let answer = match &current.domain {
            InputDomain::OptionalCost => Answer::OptionalCost(true),
            InputDomain::Integer(bounds) => {
                assert_eq!(
                    *bounds,
                    Cardinality {
                        minimum: Nat(0),
                        maximum: Some(Nat(2))
                    },
                    "discard X is capped by the two available hand cards"
                );
                Answer::Integer(Nat(x))
            }
            InputDomain::Targets(domain) => {
                assert_eq!(
                    domain.cardinality.maximum,
                    Some(Nat(x)),
                    "the same X caps the public targets"
                );
                Answer::Targets(
                    domain
                        .members
                        .iter()
                        .take(usize::try_from(x).unwrap())
                        .map(|member| member.handle)
                        .collect(),
                )
            }
            InputDomain::CostMaterials(domain) => {
                assert_eq!(
                    domain.cardinality.minimum,
                    Nat(x),
                    "hand payments require the exact X"
                );
                assert_eq!(
                    domain.cardinality.maximum,
                    Some(Nat(x)),
                    "hand payments cannot exceed X"
                );
                assert!(
                    board.internal_decision(View::P2).is_none(),
                    "the opponent cannot see hand payment candidates"
                );
                if x > 0 {
                    let before = board.projection(View::Referee).unwrap();
                    assert!(
                        board
                            .answer_internal_card(
                                current.actor,
                                current.token,
                                Answer::CostMaterials(vec![0, 0])
                            )
                            .is_err(),
                        "duplicate material fails validation"
                    );
                    assert_eq!(
                        board.projection(View::Referee).unwrap(),
                        before,
                        "invalid payments leave the board intact"
                    );
                }
                Answer::CostMaterials(
                    domain
                        .members
                        .iter()
                        .take(usize::try_from(x).unwrap())
                        .map(|member| member.handle)
                        .collect(),
                )
            }
            _ => panic!("unexpected X declaration question"),
        };
        play = board
            .answer_internal_card(current.actor, current.token, answer)
            .unwrap();
    }
    resolved(play);
}

#[test]
fn frenzied_drake_declares_x_once_and_can_draw_with_zero_payment() {
    for x in [0_u64, 2] {
        let mut setup = draw_position();
        setup["players"]["P1"]["zones"]["hand"] = json!([
            {"id":"source","card":"GFE02-003EN"},
            {"id":"filler1","card":"BP01-007"}, {"id":"filler2","card":"BP01-007"}
        ]);
        setup["players"]["P1"]["zones"]["deck"] = json!([{"id":"draw","card":"BP01-007"}]);
        setup["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"BP01-037"}]);
        let mut board = game(&setup);
        let play = board.play_internal_card("source", ACTOR).unwrap();
        assert!(
            matches!(finish(&mut board, play), CardPlay::Entered(_)),
            "Drake enters before its own fanfare"
        );
        resolve_drake_x(&mut board, x);
        finish_checks(&mut board);
        let result = board.projection(View::Referee).unwrap();
        assert!(
            result["P1"]["hand"]
                .as_array()
                .unwrap()
                .contains(&json!("draw")),
            "the draw occurs at either X"
        );
        assert_eq!(
            result["P1"]["cemetery"].as_array().unwrap().len(),
            usize::try_from(x).unwrap(),
            "exactly X cards were paid"
        );
        assert_eq!(
            result["P2"]["field"].as_array().unwrap().len(),
            usize::from(x == 0),
            "a real enemy takes five only if chosen"
        );
    }
}

#[test]
fn frenzied_drake_uses_each_players_actual_discard_and_skips_an_empty_hand() {
    for own_hand in [false, true] {
        let mut setup = draw_position();
        setup["players"]["P1"]["leader"]["class"] = json!("ドラゴン");
        setup["players"]["P1"]["zones"]["field"] = json!([{"id":"source","card":"GFE02-003EN"}]);
        if own_hand {
            setup["players"]["P1"]["zones"]["hand"] = json!([{"id":"six","card":"BP01-104"}]);
        }
        setup["players"]["P2"]["zones"]["hand"] = json!([{"id":"seven","card":"BP01-031"}]);
        setup["players"]["P2"]["zones"]["deck"] = json!([
            {"id":"first","card":"BP01-007"}, {"id":"second","card":"BP01-007"}
        ]);
        let mut board = game(&setup);
        board
            .internal_rule_action(&json!({"do":"end-phase"}))
            .unwrap();
        let play = pending(&mut board, "GFE02-003EN");
        resolved(play);
        finish_checks(&mut board);
        let result = board.projection(View::Referee).unwrap();
        assert_eq!(
            result["P1"]["leader"]["life"],
            if own_hand { 16_u8 } else { 20_u8 },
            "a six-cost discard deals four, while an empty hand does neither follow-up"
        );
        assert_eq!(
            result["P2"]["leader"]["life"], 20_u8,
            "discarding a seven-cost card deals no damage"
        );
        assert_eq!(
            result["P2"]["cemetery"],
            json!(["seven"]),
            "the original card is discarded before any draw"
        );
        assert_eq!(
            result["P2"]["hand"],
            json!(["first", "second"]),
            "the player who discarded seven draws both cards"
        );
    }
}
