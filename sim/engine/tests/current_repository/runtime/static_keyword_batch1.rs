use super::*;

fn position(number: &str) -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["field"] = json!([{"id":"source","card":number}]);
    initial
}

#[test]
fn cp02_071_gains_storm_and_bane_at_ten_life_and_loses_them_after_healing() {
    let mut initial = position("CP02-071");
    initial["players"]["P1"]["leader"]["life"] = json!(10_u8);
    let mut game = with_producer(
        &initial,
        Action::Life {
            player: PlayerRef::Controller {},
            change: NumericChange::Add {
                amount: Expr::Literal(Int(1)),
            },
        },
    );
    let before = game.projection(View::Referee).unwrap();
    assert_eq!(
        before["objects"]["source"]["keywords"],
        json!(["必殺", "疾走"])
    );
    resolved(
        game.activate_internal_card("producer", AbilityId(1), PlayerId { seat: 1 })
            .unwrap(),
    );
    assert_eq!(
        game.projection(View::Referee).unwrap()["objects"]["source"]["keywords"],
        json!([])
    );
}
