use super::event_cemetery::finish_checks;
use super::*;

fn game(initial: &Value) -> Game {
    Game::from_selected_effects(
        selection().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "printed-discard-look",
    )
    .unwrap()
}

fn position(number: &str) -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["hand"] = json!([
        {"id":"ritual","card":"BP02-062"},{"id":"source","card":number}
    ]);
    initial
}

fn pending(board: &mut Game, number: &str, line: u64) -> CardPlay {
    finish_checks(board);
    let q = board.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &q.domain else {
        panic!("printed pending ability");
    };
    let selected = options
        .iter()
        .find(|entry| entry.card == number && entry.line == line)
        .unwrap();
    board
        .answer_internal_card(q.actor, q.token, Answer::Pending(selected.handle))
        .unwrap()
}

fn discard_with_ritual(board: &mut Game, number: &str) {
    assert!(
        matches!(
            board
                .play_internal_card("ritual", PlayerId { seat: 1 })
                .unwrap(),
            CardPlay::Entered(_)
        ),
        "the complete real Ritual must enter before its Fanfare is selected"
    );
    let mut play = pending(board, "BP02-062", 2);
    while let CardPlay::Awaiting(q) = play {
        let answer = if matches!(q.domain, InputDomain::OptionalCost) {
            Answer::OptionalCost(true)
        } else {
            let InputDomain::CostMaterials(domain) = &q.domain else {
                panic!("real Ritual discard cost");
            };
            let material = domain
                .members
                .iter()
                .find(|entry| entry.card.as_deref() == Some(number))
                .unwrap();
            Answer::CostMaterials(vec![material.handle])
        };
        play = board
            .answer_internal_card(q.actor, q.token, answer)
            .unwrap();
    }
    resolved(play);
    finish_checks(board);
    let view = board.projection(View::Referee).unwrap();
    assert_eq!(
        view["P1"]["cemetery"],
        json!(["source"]),
        "the real cost must discard the requested card before its trigger resolves"
    );
    assert_eq!(
        view["P1"]["leader"]["life"], 21_u8,
        "the complete real helper finishes its heal before the discard trigger"
    );
}

fn finish_look(board: &mut Game, mut play: CardPlay, expected: Option<&str>, accept: bool) {
    while let CardPlay::Awaiting(q) = play {
        let answer = if let InputDomain::Targets(domain) = &q.domain {
            let cards = domain
                .members
                .iter()
                .map(|entry| entry.card.as_deref().unwrap())
                .collect::<Vec<_>>();
            assert_eq!(
                cards,
                expected.into_iter().collect::<Vec<_>>(),
                "the real Look exposes only the printed eligible cards"
            );
            assert!(
                board.internal_decision(View::P2).is_none(),
                "the opponent cannot inspect the private candidates"
            );
            Answer::Targets(if accept {
                domain
                    .members
                    .first()
                    .map(|entry| vec![entry.handle])
                    .unwrap_or_default()
            } else {
                vec![]
            })
        } else if let InputDomain::Order(cards) = &q.domain {
            Answer::Order(cards.iter().rev().map(|entry| entry.handle).collect())
        } else if matches!(q.domain, InputDomain::WardEntry { .. }) {
            Answer::WardEntry(false)
        } else {
            panic!("unexpected printed Look choice: {:?}", q.domain);
        };
        play = board
            .answer_internal_card(q.actor, q.token, answer)
            .unwrap();
    }
    resolved(play);
    finish_checks(board);
    assert!(
        board.internal_pending_choice().unwrap().is_none(),
        "every printed occurrence has finished without a leftover choice"
    );
}

#[test]
fn geno_discard_events_name_the_public_source_to_both_seats() {
    use sve_engine::game::player::Viewer;
    use sve_engine::game::player::events::{ActionKind, EventKind, EventSubject};

    let mut initial = position("SD07-012");
    initial["players"]["P1"]["zones"]["deck"] = json!([{"id":"seen","card":"BP13-033"}]);
    let mut board = game(&initial);
    board.advance_player_input();
    discard_with_ritual(&mut board, "SD07-012");
    let trigger = pending(&mut board, "SD07-012", 1);
    finish_look(&mut board, trigger, Some("BP13-033"), false);
    board.advance_player_input();

    for viewer in [Viewer::P1, Viewer::P2] {
        let mut moved = None;
        let mut occurrences = Vec::new();
        for event in board.events(viewer, None).unwrap() {
            match &event.kind {
                EventKind::Movement { after, .. }
                    if after
                        .card
                        .as_ref()
                        .is_some_and(|card| card.properties.card == "SD07-012") =>
                {
                    moved = after.card.as_ref().and_then(|card| card.handle.as_ref());
                }
                EventKind::Action(action)
                    if action.source.as_ref().is_some_and(|source| {
                        source.card == "SD07-012" && source.line == Some(1)
                    }) =>
                {
                    if matches!(
                        action.kind,
                        ActionKind::AbilityPlay | ActionKind::AbilityResolve
                    ) {
                        let [Some(EventSubject::Card(holder))] = action.subjects.as_slice() else {
                            panic!("the discard ability must identify the public holder");
                        };
                        assert!(moved.is_some());
                        assert_eq!(holder.handle.as_ref(), moved);
                    }
                    occurrences.push(action.kind);
                }
                _ => {}
            }
        }
        assert_eq!(
            occurrences,
            [
                ActionKind::TriggerPending,
                ActionKind::AbilityPlay,
                ActionKind::AbilityResolve
            ]
        );
    }
}
