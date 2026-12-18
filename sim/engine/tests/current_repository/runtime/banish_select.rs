use super::*;

const PLAYER: PlayerId = PlayerId { seat: 1 };

fn rules_game(initial: &Value) -> Game {
    Game::from_selected_effects(
        selection().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "banish-select",
    )
    .unwrap()
}

/// Plays `source`, recording every single-choice domain and answering with `pick`.
fn play_and_settle(game: &mut Game, pick: &dyn Fn(&[Option<String>]) -> usize) -> Vec<Vec<String>> {
    let mut offered = Vec::new();
    let mut step = Some(game.play_internal_card("source", PLAYER).unwrap());
    loop {
        while let Some(CardPlay::Awaiting(question)) = &step {
            let InputDomain::Targets(domain) = &question.domain else {
                panic!("unexpected question {:?}", question.domain)
            };
            let cards: Vec<_> = domain
                .members
                .iter()
                .map(|member| member.card.clone())
                .collect();
            let mut sorted: Vec<_> = cards.iter().flatten().cloned().collect();
            sorted.sort();
            offered.push(sorted);
            let handle = domain.members[pick(&cards)].handle;
            step = Some(
                game.answer_internal_card(
                    question.actor,
                    question.token,
                    Answer::Targets(vec![handle]),
                )
                .unwrap(),
            );
        }
        while game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
            game.resume_internal_card().unwrap();
        }
        let Some(pending) = game.internal_pending_choice().unwrap() else {
            return offered;
        };
        let InputDomain::Pending(options) = &pending.domain else {
            panic!("expected a trigger");
        };
        step = Some(
            game.answer_internal_card(
                pending.actor,
                pending.token,
                Answer::Pending(options[0].handle),
            )
            .unwrap(),
        );
    }
}

fn index_of(cards: &[Option<String>], card: &str) -> usize {
    cards
        .iter()
        .position(|item| item.as_deref() == Some(card))
        .unwrap()
}

#[test]
fn bp18_039_returns_any_banished_card_and_banishes_a_hand_card() {
    for printing in ["BP18-039", "BP18-SL09"] {
        let mut initial = draw_position();
        initial["players"]["P1"]["zones"]["hand"] = json!([
            {"id":"source","card":printing},
            {"id":"spare","card":"BP01-037"}
        ]);
        initial["players"]["P1"]["zones"]["banish"] = json!([{"id":"gone","card":"CP03-050"}]);
        let mut game = rules_game(&initial);
        let offered = play_and_settle(&mut game, &|cards| {
            cards
                .iter()
                .position(|card| card.as_deref() == Some("BP01-037"))
                .unwrap_or(0)
        });
        assert_eq!(offered[0], ["CP03-050"], "{printing}");
        let state = game.projection(View::Referee).unwrap();
        assert!(
            state["P1"]["hand"]
                .as_array()
                .unwrap()
                .contains(&json!("gone"))
        );
        assert_eq!(state["P1"]["banish"], json!(["spare"]));
        assert_eq!(state["objects"]["spare"]["face_up"], true);
    }
}

#[test]
fn cp03_049_puts_a_cheap_banished_pale_moon_follower_into_play() {
    for printing in ["CP03-049", "CP03-P32"] {
        let mut initial = draw_position();
        initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":printing}]);
        initial["players"]["P1"]["zones"]["banish"] = json!([
            {"id":"cheap","card":"CP03-052"},
            {"id":"costly","card":"CP03-050"},
            {"id":"hidden","card":"CP03-052","face_up":false}
        ]);
        initial["players"]["P2"]["zones"]["banish"] = json!([{"id":"foreign","card":"CP03-052"}]);
        let mut game = rules_game(&initial);
        let public = game.projection(View::P2).unwrap();
        assert!(public["objects"]["cheap"].is_object());
        assert!(public["objects"]["hidden"].is_null());
        assert_eq!(public["P1"]["banish_count"], 3_u8);
        let offered = play_and_settle(&mut game, &|cards| index_of(cards, "CP03-052"));
        assert_eq!(
            offered[0],
            ["CP03-052"],
            "{printing}: only original cost 2 or less"
        );
        let state = game.projection(View::Referee).unwrap();
        assert!(
            state["P1"]["field"]
                .as_array()
                .unwrap()
                .contains(&json!("cheap"))
        );
        assert_eq!(state["P1"]["banish"], json!(["costly", "hidden"]));
    }
}

fn settle_mode(game: &mut Game, mut step: Option<CardPlay>, mode: u64) {
    loop {
        while let Some(CardPlay::Awaiting(q)) = step {
            let answer = match &q.domain {
                InputDomain::Modes { .. } => Answer::Modes(vec![ModeId(mode)]),
                InputDomain::OptionalCost => Answer::OptionalCost(true),
                InputDomain::Targets(d) => {
                    Answer::Targets(d.members.iter().take(1).map(|m| m.handle).collect())
                }
                _ => panic!("unexpected banish selection decision"),
            };
            step = Some(game.answer_internal_card(q.actor, q.token, answer).unwrap());
        }
        while game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
            game.resume_internal_card().unwrap();
        }
        let Some(q) = game.internal_pending_choice().unwrap() else {
            return;
        };
        let InputDomain::Pending(options) = &q.domain else {
            panic!("pending")
        };
        step = Some(
            game.answer_internal_card(q.actor, q.token, Answer::Pending(options[0].handle))
                .unwrap(),
        );
    }
}

#[test]
fn bp18_050_paid_mode_revives_from_banish_and_pays_an_extra_pp() {
    for card in ["BP18-050", "BP18-P22"] {
        let mut initial = draw_position();
        initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":card}]);
        initial["players"]["P1"]["zones"]["banish"] = json!([
            {"id":"revived","card":"CP03-052"}, {"id":"expensive","card":"CP03-050"}
        ]);
        let mut game = rules_game(&initial);
        let step = game.play_internal_card("source", PLAYER).unwrap();
        settle_mode(&mut game, Some(step), 2);
        let state = game.projection(View::Referee).unwrap();
        assert_eq!(state["P1"]["pp"]["current"], 6_u8);
        assert_eq!(state["P1"]["field"], json!(["revived"]));
        assert_eq!(state["P1"]["banish"], json!(["expensive"]));
    }
}
