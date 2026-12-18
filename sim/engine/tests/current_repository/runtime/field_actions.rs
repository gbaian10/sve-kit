
use super::*;

fn position(seat: &str, number: &str) -> Value {
    let mut initial = draw_position();
    initial["turn"]["active"] = json!(seat);
    initial["players"][seat]["zones"]["hand"] = json!([{"id":"spell","card":number}]);
    initial
}

fn target(game: &mut Game, seat: &str) -> Activation {
    let CardPlay::Awaiting(question) = game
        .play_internal_card(
            "spell",
            PlayerId {
                seat: seat_number(seat),
            },
        )
        .unwrap()
    else {
        panic!("one target is required");
    };
    let before = format!("{game:?}");
    game.answer_internal_card(
        PlayerId {
            seat: seat_number(opposite(seat)),
        },
        question.token,
        Answer::Targets(vec![0]),
    )
    .unwrap_err();
    assert!(format!("{game:?}") == before, "another actor cannot answer");
    resolved(
        game.answer_internal_card(question.actor, question.token, Answer::Targets(vec![0]))
            .unwrap(),
    )
}

#[test]
fn bp01_015_returns_to_owner_then_draws_without_exposing_hidden_generation() {
    for (seat, target_card) in [
        ("P1", "BP01-037"),
        ("P2", "BP01-037"),
        ("P1", "BP19-108"),
        ("P2", "BP19-108"),
    ] {
        let opponent = opposite(seat);
        let mut initial = position(seat, "BP01-015");
        initial["players"][seat]["zones"]["field"] =
            json!([{"id":"borrowed","card":target_card,"owner":opponent}]);
        initial["players"][seat]["zones"]["deck"] = json!([{"id":"drawn","card":"CP02-068"}]);
        let mut game = game(&initial);
        target(&mut game, seat);
        let state = game.projection(View::Referee).unwrap();
        assert_eq!(state[opponent]["hand"], json!(["borrowed"]));
        assert_eq!(state[seat]["hand"], json!(["drawn"]));
        let view = if seat == "P1" { View::P1 } else { View::P2 };
        let packet = game.projection(view).unwrap();
        assert!(
            packet["objects"].get("borrowed").is_none(),
            "the caster cannot track the returned hidden object"
        );
        assert_eq!(
            packet[opponent]["hand"],
            json!([{"filler":1_u8}]),
            "the hidden destination carries only a count"
        );
        let encoded = packet.to_string();
        assert!(
            !encoded.contains("receipts"),
            "authority movement receipts remain private"
        );
    }
}
