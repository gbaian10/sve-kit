use super::admission_fixture::{position, settle};
use super::*;

fn finish(game: &mut Game, mut play: CardPlay, modes: &[u64], accept: bool) -> Vec<&'static str> {
    let mut trace = Vec::new();
    for _ in 0_u8..32_u8 {
        let CardPlay::Awaiting(question) = play else {
            assert!(
                !matches!(play, CardPlay::Cancelled),
                "the complete printed ability resolves"
            );
            return trace;
        };
        let answer = match &question.domain {
            InputDomain::Modes { modes: offered, .. } => {
                trace.push("modes");
                let selected = modes.iter().copied().map(ModeId).collect::<Vec<_>>();
                assert!(
                    selected.iter().all(|mode| offered.contains(mode)),
                    "the requested printed modes are available"
                );
                Answer::Modes(selected)
            }
            InputDomain::Targets(domain) => {
                trace.push("targets");
                assert_eq!(
                    domain.members.len(),
                    1,
                    "the scenario leaves exactly one legal candidate"
                );
                Answer::Targets(vec![domain.members[0].handle])
            }
            InputDomain::OptionalCost => {
                trace.push("optional_cost");
                Answer::OptionalCost(accept)
            }
            InputDomain::CostMaterials(domain) => {
                trace.push("materials");
                assert!(accept, "declined payment never requests materials");
                assert_eq!(
                    domain.members.len(),
                    1,
                    "the scenario leaves exactly one legal candidate"
                );
                Answer::CostMaterials(vec![domain.members[0].handle])
            }
            InputDomain::WardEntry { .. } => Answer::WardEntry(false),
            InputDomain::Quick { .. } => Answer::Quick(None),
            _ => panic!("unexpected printed choice: {:?}", question.domain),
        };
        play = game
            .answer_internal_card(question.actor, question.token, answer)
            .unwrap();
    }
    panic!("unbounded printed choice loop");
}

fn enter(game: &mut Game) {
    let play = game
        .play_internal_card("source", PlayerId { seat: 1 })
        .unwrap();
    finish(game, play, &[], false);
}

fn trigger(game: &mut Game, number: &str) -> CardPlay {
    while game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
        game.resume_internal_card().unwrap();
    }
    let question = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &question.domain else {
        panic!("printed trigger must be pending");
    };
    let option = options.iter().find(|option| option.card == number).unwrap();
    game.answer_internal_card(
        question.actor,
        question.token,
        Answer::Pending(option.handle),
    )
    .unwrap()
}

#[test]
fn bp16_052_mode_two_targets_before_its_optional_stack_payment() {
    for accept in [false, true] {
        let mut initial = position("BP16-052");
        initial["players"]["P1"]["zones"]["field"] =
            json!([{"id":"soil","card":"BP03-T02","state":{"counters":{"stack_counter":1_i32}}}]);
        let mut game = game(&initial);
        enter(&mut game);
        let fanfare = trigger(&mut game, "BP16-052");
        let mut play = fanfare;
        let mut target_seen = false;
        let mut materials_seen = false;
        while let CardPlay::Awaiting(question) = play {
            let answer = match &question.domain {
                InputDomain::Modes { .. } => Answer::Modes(vec![ModeId(2)]),
                InputDomain::OptionalCost => Answer::OptionalCost(accept),
                InputDomain::Targets(domain) => {
                    target_seen = true;
                    let before_target = game.projection(View::Referee).unwrap();
                    assert_eq!(
                        before_target["objects"]["soil"]["counters"]["スタックカウンター"], 1_i32,
                        "the formal target is selected before the Stack payment commits"
                    );
                    assert_eq!(
                        domain.members.len(),
                        1,
                        "the scenario leaves exactly one legal candidate"
                    );
                    Answer::Targets(vec![domain.members[0].handle])
                }
                InputDomain::CostMaterials(domain) => {
                    materials_seen = true;
                    assert!(accept, "declined payment never requests materials");
                    assert_eq!(
                        domain.members.len(),
                        1,
                        "the scenario leaves exactly one legal candidate"
                    );
                    assert_eq!(domain.members[0].card.as_deref(), Some("BP03-T02"));
                    Answer::CostMaterials(vec![domain.members[0].handle])
                }
                _ => panic!("unexpected mode payment question: {:?}", question.domain),
            };
            play = game
                .answer_internal_card(question.actor, question.token, answer)
                .unwrap();
        }
        assert!(
            !matches!(play, CardPlay::Cancelled),
            "the complete printed ability resolves"
        );
        assert!(
            target_seen,
            "declining payment does not remove the formal target requirement"
        );
        assert_eq!(materials_seen, accept);
        settle(&mut game);
        let state = game.projection(View::Referee).unwrap();
        assert_eq!(
            state["objects"]["enemy"]["damage"],
            if accept { 3_i32 } else { 0_i32 }
        );
        assert_eq!(
            state["P1"]["field"]
                .as_array()
                .unwrap()
                .contains(&json!("soil")),
            !accept
        );
        assert_eq!(state["P1"]["pp"]["current"], 8_i32);
        if !accept {
            assert_eq!(
                state["objects"]["soil"]["counters"]["スタックカウンター"],
                1_i32
            );
        }
    }
}
