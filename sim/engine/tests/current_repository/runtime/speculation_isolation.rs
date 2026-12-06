use super::player_opening::{decks, question};
use super::*;
use sve_battle_contract::QuestionId;
use sve_engine::game::player::{
    DecisionShape, Hypothesis, MainIntentKind, QuestionShape, SubmissionKind,
};
use sve_engine::policy::{
    Candidates, Choice, Lookahead, Meter, Speculation, Standing, Stop, Strategy as _,
};

fn position(own_hand: &str, opposing_zones: Value) -> Value {
    let mut initial = setup("P1", "P1", [20, 20]);
    initial["players"]["P1"]["zones"] = json!({
        "hand":[{"id":"own","card":own_hand}],
        "deck":[{"id":"first","card":"BP01-171"},{"id":"second","card":"BP01-171"}]
    });
    initial["players"]["P2"]["pp"] = json!({"current":4_u8,"max":4_u8});
    initial["players"]["P2"]["zones"] = opposing_zones;
    initial
}

fn assume(own: &[&str], opposing: &[&str]) -> Hypothesis {
    let mut lists = decks();
    for (deck, cards) in lists.iter_mut().zip([own, opposing]) {
        deck.main = cards.iter().copied().map(str::to_owned).collect();
    }
    Hypothesis::new(selection(), &lists).unwrap()
}

fn compare_stops<T>(positions: [Value; 2], inspect: impl Fn(&Stop<'_>) -> T)
where
    T: PartialEq,
{
    let [left, right] = positions.map(|initial| {
        let game = game(&initial);
        let actor = Viewer::P1;
        let board = game.observe(actor).unwrap();
        let asked = question(&game, actor);
        let wire = game
            .battle_input(
                actor,
                &QuestionId::new("main".into()),
                repository::battle_references(),
            )
            .unwrap();
        let result = inspect(&Stop::new(&board, &asked.shape, &wire).unwrap().over(&game));
        let visible = (
            board,
            asked.shape,
            wire.observation().clone(),
            wire.input().clone(),
        );
        (visible, result)
    });
    assert!(
        left.0 == right.0,
        "P1 must be shown the same board and main action"
    );
    assert!(
        left.1 == right.1,
        "P1 could distinguish the private positions"
    );
}

const fn main_action(choice: &Choice) -> Option<&MainIntentKind> {
    if let Choice::MainAction { intent, .. } = choice {
        Some(&intent.kind)
    } else {
        None
    }
}

fn opposing_turn(branch: &mut Speculation, meter: &mut Meter) -> Candidates {
    let choices = branch.candidates(64).unwrap();
    let end = choices
        .choices
        .iter()
        .find(|choice| matches!(main_action(choice), Some(MainIntentKind::EndPhase)))
        .unwrap();
    assert_eq!(
        branch.advance(end, meter),
        Some(SubmissionKind::Applied),
        "P1 must end its turn"
    );
    assert!(branch.settle(meter).0, "P2 must receive a main action");
    let Standing::Asked { actor, .. } = branch.standing() else {
        panic!("a seat must be asked")
    };
    assert_eq!(actor, Viewer::P2, "P2 must be choosing a main action");
    branch.candidates(64).unwrap()
}

#[test]
fn the_opposing_deck_order_cannot_choose_p1s_lookahead_command() {
    // With these two followers across the table, which card P2 searches for can change P1's best score.
    let left = position(
        "BP09-025",
        json!({
            "field":[{"id":"gift1","card":"GFD02-007EN","owner":"P1"},
                     {"id":"gift2","card":"GFD02-007EN","owner":"P1"}],
            "deck":[{"id":"a","card":"BP09-024"},{"id":"b","card":"BP09-027"},{"id":"c","card":"BP09-028"}]
        }),
    );
    let mut right = left.clone();
    right["players"]["P2"]["zones"]["deck"]
        .as_array_mut()
        .unwrap()
        .swap(1, 2);
    let assumed = assume(
        &[
            "BP09-025",
            "BP01-171",
            "BP01-171",
            "GFD02-007EN",
            "GFD02-007EN",
        ],
        &["BP09-024", "BP09-027", "BP09-028"],
    );
    compare_stops([left, right], |stop| {
        let mut strategy = Lookahead::new(Viewer::P1, Some(assumed.clone()), 1);
        let command = strategy.answer(stop).unwrap();
        let thought = strategy.thought().unwrap().clone();
        assert_eq!(
            thought.scores.iter().flatten().count(),
            2,
            "play and end must both be scored"
        );

        let mut meter = Meter::new(100);
        let mut branch = stop.speculate(&assumed, 1, &mut meter).unwrap();
        let actions = opposing_turn(&mut branch, &mut meter);
        let spell = actions
            .choices
            .iter()
            .find(|choice| {
                matches!(main_action(choice), Some(MainIntentKind::Play { card }) if card.physical.card == "BP09-024")
            })
            .unwrap();
        assert_eq!(
            branch.advance(spell, &mut meter),
            Some(SubmissionKind::Applied)
        );
        loop {
            if let Standing::Asked {
                actor: Viewer::P2,
                question: QuestionShape::Decision(DecisionShape::Search(search)),
            } = branch.standing()
            {
                assert_eq!(search.cards.len(), 2, "both named cards must be searchable");
                let candidates = branch.candidates(64).unwrap();
                assert!(
                    branch.settle(&mut meter).0,
                    "the default search answer must resolve"
                );
                let board = branch.observation().unwrap();
                return (command, thought, search, candidates, board, meter);
            }
            let choices = branch.candidates(1).unwrap();
            assert_eq!(
                branch.advance(choices.choices.first().unwrap(), &mut meter),
                Some(SubmissionKind::Applied)
            );
        }
    });
}

#[test]
fn a_card_that_has_left_play_cannot_change_a_deal() {
    let positions = ["BP01-171", "BP09-027"].map(|retired| {
        position(
            "BP01-171",
            json!({
                "deck":[{"id":"next","card":"BP01-171"},{"id":"bottom","card":"BP01-171"}],
                "void":[{"id":"gone","card":retired}]
            }),
        )
    });
    let assumed = assume(&["BP01-171"; 3], &["BP01-171"; 2]);
    compare_stops(positions, |stop| {
        let mut strategy = Lookahead::new(Viewer::P1, Some(assumed.clone()), 1);
        let command = strategy.answer(stop).unwrap();
        let thought = strategy.thought().unwrap().clone();
        assert_eq!(thought.scores.len(), 2);
        assert!(thought.scores.iter().all(Option::is_some));
        (command, thought)
    });
}

#[test]
fn a_hidden_banished_cards_old_face_cannot_prevent_a_single_face_deal() {
    let positions = [0_u8, 1].map(|face| {
        position(
            "BP01-171",
            json!({
                "banish":[{"id":"hidden","card":"BP08-003","state":{"face_up":false,"face":face}}]
            }),
        )
    });
    let assumed = assume(&["BP01-171"; 3], &["BP01-171"]);
    compare_stops(positions, |stop| {
        let mut meter = Meter::new(1);
        let branch = stop.speculate(&assumed, 37, &mut meter).unwrap();
        (branch.standing(), branch.observation().unwrap(), meter)
    });
}

#[test]
fn a_redealt_hand_card_starts_standing_whatever_its_private_posture() {
    let positions = [false, true].map(|acted| {
        position(
            "BP01-171",
            json!({
                "hand":[{"id":"hand","card":"BP01-171","state":{"acted":acted}}],
                "deck":[{"id":"a","card":"BP01-171"},{"id":"b","card":"BP01-171"}]
            }),
        )
    });
    let assumed = assume(&["BP01-171"; 3], &["BP01-171"; 3]);
    compare_stops(positions, |stop| {
        let mut meter = Meter::new(100);
        let mut branch = stop.speculate(&assumed, 37, &mut meter).unwrap();
        let actions = opposing_turn(&mut branch, &mut meter);
        let postures = actions
            .choices
            .iter()
            .filter_map(main_action)
            .filter_map(|action| match action {
                MainIntentKind::Play { card } => {
                    Some(card.properties.state.as_ref().unwrap().posture)
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(
            postures,
            [Posture::Standing; 2],
            "the held and drawn cards must both start standing"
        );
        (actions, meter)
    });
}
