//! Synthetic allocation programs; CP03-SL07's `NameContains` filter remains unadmitted.

use super::*;

#[expect(
    clippy::panic,
    reason = "Literal fixture shape failures must stop the test."
)]
pub(crate) fn partition(first: Cardinality, second: Cardinality) -> Located<Node> {
    let mut step = search(conditional(), cardinality(0, 2), hand());
    if let Node::Instruction { instruction } = &mut step.node
        && let Action::Search { destination, .. } = &mut instruction.action
    {
        *destination = Some(SearchDestination::Partition {
            destinations: vec![
                SearchPartition {
                    decision: DecisionId(11),
                    zone: hand(),
                    cardinality: first,
                },
                SearchPartition {
                    decision: DecisionId(12),
                    zone: MoveDestination::Owners {
                        zone: OwnerZone::Cemetery,
                    },
                    cardinality: second,
                },
            ],
        });
    } else {
        panic!("literal search fixture");
    }
    step
}
#[expect(clippy::panic, reason = "A missing typed domain is a test failure.")]
fn question(game: &Game, seat: u32) -> (DecisionToken, Vec<u64>, Cardinality) {
    let question = game.internal_decision(view(seat)).unwrap();
    let InputDomain::SearchPartition(domain) = question.domain else {
        panic!("partition domain");
    };
    (
        question.token,
        domain.cards.iter().map(|card| card.handle).collect(),
        domain.cardinality,
    )
}
fn rejected(game: &mut Game, seat: u32, token: DecisionToken, answer: Answer) {
    let before = exact_authority(game);
    game.answer_internal(PlayerId { seat }, token, answer)
        .unwrap_err();
    assert_eq!(
        exact_authority(game),
        before,
        "a rejected answer keeps the pending authority"
    );
}
fn allocate(game: &mut Game, seat: u32, handles: Vec<u64>) -> Progress {
    let token = game.internal_decision(view(seat)).unwrap().token;
    game.answer_internal(PlayerId { seat }, token, Answer::SearchPartition(handles))
        .unwrap()
}

#[test]
fn every_stage_rejects_wrong_actor_variant_bounds_and_previous_handles_atomically() {
    for seat in [1, 2] {
        let mut game = game(seat, 3);
        execute(
            &mut game,
            seat,
            partition(cardinality(1, 1), cardinality(1, 1)),
        );
        let initial = game.internal_decision(view(seat)).unwrap().token;
        answer(&mut game, seat, SearchAnswer::Ungrouped(vec![0, 1]));
        let (first, handles, _) = question(&game, seat);
        for stage in 0..2 {
            let (token, current, _) = question(&game, seat);
            if current.len() > 1 {
                let before = exact_authority(&game);
                game.answer_internal(
                    PlayerId { seat },
                    token,
                    Answer::SearchPartition(current.clone()),
                )
                .unwrap_err();
                assert_eq!(exact_authority(&game), before);
            }
            let wrong = vec![
                (
                    PlayerId { seat: 3 - seat },
                    token,
                    Answer::SearchPartition(vec![current[0]]),
                ),
                (
                    PlayerId { seat },
                    DecisionToken {
                        epoch: token.epoch + 1,
                        ..token
                    },
                    Answer::SearchPartition(vec![current[0]]),
                ),
                (
                    PlayerId { seat },
                    initial,
                    Answer::SearchPartition(vec![current[0]]),
                ),
                (
                    PlayerId { seat },
                    token,
                    Answer::Search(SearchAnswer::Ungrouped(vec![current[0]])),
                ),
                (PlayerId { seat }, token, Answer::Order(vec![current[0]])),
                (PlayerId { seat }, token, Answer::SearchPartition(vec![])),
                (
                    PlayerId { seat },
                    token,
                    Answer::SearchPartition(vec![current[0], current[0]]),
                ),
                (PlayerId { seat }, token, Answer::SearchPartition(vec![0])),
                (
                    PlayerId { seat },
                    token,
                    Answer::SearchPartition(vec![u64::MAX]),
                ),
            ];
            for (actor, token, answer) in wrong {
                let before = exact_authority(&game);
                game.answer_internal(actor, token, answer).unwrap_err();
                assert_eq!(exact_authority(&game), before);
            }
            if stage == 1 {
                // handles[1] still names the unallocated card, but only in the previous question.
                for (old, answer) in [
                    (first, vec![handles[0]]),
                    (token, vec![handles[0]]),
                    (token, vec![handles[1]]),
                ] {
                    let before = exact_authority(&game);
                    game.answer_internal(PlayerId { seat }, old, Answer::SearchPartition(answer))
                        .unwrap_err();
                    assert_eq!(exact_authority(&game), before);
                }
            }
            let progress = allocate(&mut game, seat, vec![current[0]]);
            assert_eq!(progress.complete, stage == 1);
            if stage == 1 {
                let before = exact_authority(&game);
                game.answer_internal(
                    PlayerId { seat },
                    token,
                    Answer::SearchPartition(vec![current[0]]),
                )
                .unwrap_err();
                assert_eq!(exact_authority(&game), before);
            }
        }
    }
}

#[test]
fn count_only_partition_keeps_search_minimum_and_does_not_reveal_hidden_faces() {
    for seat in [1, 2] {
        for count in 0..=2 {
            let mut game = game(seat, count);
            let mut step = partition(cardinality(1, 1), cardinality(1, 1));
            if let Node::Instruction { instruction } = &mut step.node
                && let Action::Search {
                    filter,
                    cardinality: bounds,
                    ..
                } = &mut instruction.action
            {
                *filter = Expr::Literal(Bool(true));
                *bounds = cardinality(2, 2);
            }
            execute(&mut game, seat, step);
            if count > 0 {
                // Allocation does not relax the count-only minimum to the conditional zero.
                let token = game.internal_decision(view(seat)).unwrap().token;
                let short = (1..u64::try_from(count).unwrap()).collect();
                rejected(
                    &mut game,
                    seat,
                    token,
                    Answer::Search(SearchAnswer::Ungrouped(short)),
                );
            }
            let mut progress = answer(
                &mut game,
                seat,
                SearchAnswer::Ungrouped((0..u64::try_from(count).unwrap()).collect()),
            );
            if !progress.complete {
                let opponent = game.projection(view(3 - seat)).unwrap();
                for index in 0..count {
                    assert!(!opponent.to_string().contains(&format!("d{index}")));
                }
            }
            while !progress.complete {
                let (_, handles, _) = question(&game, seat);
                progress = allocate(&mut game, seat, vec![handles[0]]);
            }
            assert_eq!(outcome(&progress).revealed.len(), 0);
            assert_eq!(outcome(&progress).found.len(), count);
            assert_eq!(outcome(&progress).moved.len(), count);
            assert_eq!(shuffles(&progress), 1);
        }
    }
}

#[test]
fn selection_and_allocation_vectors_do_not_define_destination_order() {
    for seat in [1, 2] {
        let mut games = [game(seat, 3), game(seat, 3)];
        let mut results = Vec::new();
        for (index, game) in games.iter_mut().enumerate() {
            execute(game, seat, partition(cardinality(2, 2), cardinality(1, 1)));
            let found = if index == 0 { vec![0, 1] } else { vec![1, 0] };
            answer(game, seat, SearchAnswer::Ungrouped(found));
            let (_, mut handles, _) = question(game, seat);
            if index == 1 {
                handles.reverse();
            }
            results.push(allocate(game, seat, handles));
        }
        assert!(results[0].complete);
        assert_eq!(results[0], results[1]);
        assert_eq!(exact_authority(&games[0]), exact_authority(&games[1]));
    }
}
