use super::player_opening::{decks, question, submit};
use super::*;
use sve_battle_contract::QuestionId;
use sve_engine::game::player::observation::Observation;
use sve_engine::game::player::{
    ClosingAnswer, ClosingQuestion, Command, DeckConstruction, Hypothesis, Input, MainIntentKind,
    OpeningAnswer, OpeningQuestion, QuestionShape, SpeculationError, SubmissionKind,
};
use sve_engine::policy::{BasicPolicy, Choice, Meter, Speculation, Standing, Stop, candidates};

fn end_phase(shape: &QuestionShape) -> Choice {
    candidates(shape, 64).unwrap().choices.into_iter().find(|choice|
        matches!(choice, Choice::MainAction { intent, .. } if matches!(intent.kind, MainIntentKind::EndPhase))
    ).unwrap()
}

fn next_opposing_window(
    game: &Game,
    hypothesis: &Hypothesis,
) -> (Observation, QuestionShape, Speculation, Meter) {
    let viewer = Viewer::P1;
    let seen = game.observe(viewer).unwrap();
    let own = question(game, viewer).shape;
    let wire = game
        .battle_input(
            viewer,
            &QuestionId::new("main".into()),
            repository::battle_references(),
        )
        .unwrap();
    let stop = Stop::new(&seen, &own, &wire).unwrap().over(game);
    let mut meter = Meter::new(100);
    let mut supposed = stop.speculate(hypothesis, 37, &mut meter).unwrap();
    assert_eq!(
        supposed.advance(&end_phase(&own), &mut meter),
        Some(SubmissionKind::Applied),
        "the viewer must be able to end its turn"
    );
    assert!(
        supposed.settle(&mut meter).0,
        "the intervening questions must resolve"
    );
    assert!(
        matches!(supposed.standing(),
            Standing::Asked {actor: Viewer::P2, question: QuestionShape::ActionWindow(actions)}
                if actions.intents.iter().any(|intent| matches!(intent.kind, MainIntentKind::Play { .. }))
        ),
        "the second seat must have a playable card"
    );
    (seen, own, supposed, meter)
}

#[test]
fn speculation_of_the_next_turn_hides_the_other_seats_private_opening_options() {
    let mut lists = decks();
    lists[1].construction = DeckConstruction::Title("cardfight_vanguard".into());
    lists[1].main = vec!["BP01-171".into(); 12];
    lists[1].main[0] = "CSD03a-016".into();
    let hypothesis = Hypothesis::new(selection(), &lists).unwrap();
    let inspect = |extra: bool| {
        let mut lists = lists.clone();
        if extra {
            lists[1].main[1] = "CSD03a-016".into();
        }
        let mut game =
            Game::start_player_game(selection().clone(), lists, Viewer::P1, "private-opening")
                .unwrap();
        let QuestionShape::Opening(OpeningQuestion::StartAmulet(amulets)) =
            question(&game, Viewer::P2).shape
        else {
            panic!("the other seat must choose its amulet");
        };
        assert_eq!(amulets.len(), if extra { 2 } else { 1 });
        assert_eq!(
            submit(
                &mut game,
                Viewer::P2,
                OpeningAnswer::StartAmulet(amulets[0].handle.clone())
            ),
            SubmissionKind::Applied
        );
        assert_eq!(
            submit(
                &mut game,
                Viewer::P1,
                OpeningAnswer::FirstPlayer(Viewer::P1)
            ),
            SubmissionKind::Applied
        );
        for seat in [Viewer::P1, Viewer::P2] {
            assert_eq!(
                submit(&mut game, seat, OpeningAnswer::Keep),
                SubmissionKind::Applied
            );
        }
        next_opposing_window(&game, &hypothesis)
    };
    let (seen, own, one, meter) = inspect(false);
    let (other_seen, other_own, two, other_meter) = inspect(true);
    assert!(
        seen == other_seen && own == other_own,
        "both actual stops look the same"
    );
    assert!(
        one.standing() == two.standing(),
        "the supposed hand disclosed unchosen opening options"
    );
    assert_eq!(meter, other_meter);
}

#[test]
fn speculation_of_hidden_duplicates_is_independent_of_which_copy_was_discarded() {
    let mut lists = decks();
    lists[0].main = vec!["BP01-171".into(); 20];
    lists[1].main = vec!["BP01-171".into(); 10];
    let hypothesis = Hypothesis::new(selection(), &lists).unwrap();
    let mut game =
        Game::start_player_game(selection().clone(), lists, Viewer::P1, "hidden-copies").unwrap();
    assert_eq!(
        submit(
            &mut game,
            Viewer::P1,
            OpeningAnswer::FirstPlayer(Viewer::P1)
        ),
        SubmissionKind::Applied
    );
    assert_eq!(
        submit(&mut game, Viewer::P1, OpeningAnswer::Keep),
        SubmissionKind::Applied
    );
    let QuestionShape::Opening(OpeningQuestion::Mulligan(hand)) = question(&game, Viewer::P2).shape
    else {
        panic!("the other seat can redraw its hand");
    };
    let redraw = OpeningAnswer::Mulligan(hand.into_iter().map(|card| card.handle).collect());
    assert_eq!(
        submit(&mut game, Viewer::P2, redraw),
        SubmissionKind::Applied
    );
    let (token, cards) = (0_u8..80)
        .find_map(|_| {
            let actor = if matches!(game.input(Viewer::P1), Input::Waiting(_)) {
                Viewer::P2
            } else {
                Viewer::P1
            };
            let q = question(&game, actor);
            if let QuestionShape::Closing(ClosingQuestion::Discard { cards, count: 1 }) = &q.shape
                && actor == Viewer::P2
            {
                return Some((q.token, cards.clone()));
            }
            let choice = if matches!(q.shape, QuestionShape::ActionWindow(_)) {
                end_phase(&q.shape)
            } else {
                BasicPolicy::new(actor)
                    .choose(&game.observe(actor).unwrap(), &q.shape)
                    .unwrap()
            };
            assert_eq!(
                game.submit_player(actor, choice.command(q.token)).kind,
                SubmissionKind::Applied
            );
            None
        })
        .expect("the second seat must discard one of its eight identical cards");
    assert_eq!(cards.len(), 8);
    let inspect = |card| {
        let mut game = game.clone();
        let answer = ClosingAnswer::Discard(vec![card]);
        assert_eq!(
            game.submit_player(Viewer::P2, Command::Closing { token, answer })
                .kind,
            SubmissionKind::Applied
        );
        next_opposing_window(&game, &hypothesis)
    };
    let (seen, own, early, mut meter) = inspect(cards.first().unwrap().handle.clone());
    let (other_seen, other_own, late, mut other_meter) =
        inspect(cards.last().unwrap().handle.clone());
    assert!(
        seen == other_seen && own == other_own,
        "both actual stops look the same"
    );
    let plays = early.candidates(64).unwrap().choices;
    for play in plays.iter().filter(|choice| {
        matches!(choice,
            Choice::MainAction { intent, .. } if matches!(intent.kind, MainIntentKind::Play { .. })
        )
    }) {
        assert_eq!(
            early.branch(&mut meter).advance(play, &mut meter),
            Some(SubmissionKind::Applied)
        );
        assert_eq!(
            late.branch(&mut other_meter)
                .advance(play, &mut other_meter),
            Some(SubmissionKind::Applied),
            "the same supposed action depends on which duplicate was discarded"
        );
    }
    assert!(
        plays == late.candidates(64).unwrap().choices,
        "the supposed candidates must agree"
    );
    assert_eq!(meter, other_meter);
}

#[test]
fn speculation_of_a_mismatched_main_window_returns_position_without_counting_a_copy() {
    let mut position = setup("P1", "P1", [20, 20]);
    let other = game(&position);
    position["players"]["P1"]["zones"]["hand"] = json!([{"id":"playable","card":"BP01-171"}]);
    let source = game(&position);
    let own = Viewer::P1;
    let seen = source.observe(own).unwrap();
    let asked = question(&source, own);
    let same_question = asked.shape == question(&other, own).shape;
    assert!(
        !same_question,
        "the extra playable card must change the main window"
    );
    let wire = source
        .battle_input(
            own,
            &QuestionId::new("main".into()),
            repository::battle_references(),
        )
        .unwrap();
    let stop = Stop::new(&seen, &asked.shape, &wire).unwrap();
    let mut lists = decks();
    lists[0].main.push("BP01-171".into());
    let hypothesis = Hypothesis::new(selection(), &lists).unwrap();
    let mut meter = Meter::new(1);
    assert_eq!(
        stop.over(&other)
            .speculate(&hypothesis, 37, &mut meter)
            .err(),
        Some(SpeculationError::Position)
    );
    assert_eq!(meter, Meter::new(1));
    stop.over(&source)
        .speculate(&hypothesis, 37, &mut meter)
        .unwrap();
    assert_eq!((meter.copies, meter.left()), (1, 1));
}
