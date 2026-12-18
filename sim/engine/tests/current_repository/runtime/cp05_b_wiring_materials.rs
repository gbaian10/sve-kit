
use super::*;

fn settle(game: &mut Game, mut play: Option<CardPlay>, modes: &[ModeId]) {
    loop {
        while let Some(CardPlay::Awaiting(question)) = play {
            let answer = match &question.domain {
                InputDomain::Targets(domain) => Answer::Targets(
                    domain
                        .members
                        .iter()
                        .take(1)
                        .map(|member| member.handle)
                        .collect(),
                ),
                InputDomain::CostMaterials(domain) => Answer::CostMaterials(
                    domain.members.iter().map(|member| member.handle).collect(),
                ),
                InputDomain::Modes { .. } => Answer::Modes(modes.to_vec()),
                InputDomain::Search(domain) => Answer::Search(SearchAnswer::Ungrouped(
                    domain
                        .cards
                        .iter()
                        .take(1)
                        .map(|card| card.handle)
                        .collect(),
                )),
                InputDomain::OptionalCost => Answer::OptionalCost(true),
                InputDomain::WardEntry { .. } => Answer::WardEntry(false),
                _ => panic!("unexpected printed-card choice"),
            };
            play = Some(
                game.answer_internal_card(question.actor, question.token, answer)
                    .unwrap(),
            );
        }
        finish_checks(game);
        let Some(question) = game.internal_pending_choice().unwrap() else {
            return;
        };
        let InputDomain::Pending(options) = &question.domain else {
            panic!("pending printed ability");
        };
        play = Some(
            game.answer_internal_card(
                question.actor,
                question.token,
                Answer::Pending(options[0].handle),
            )
            .unwrap(),
        );
    }
}

fn play(game: &mut Game, modes: &[ModeId]) {
    let step = game.play_internal_card("source", actor()).unwrap();
    settle(game, Some(step), modes);
}

fn has_ex(game: &Game, card: &str) -> bool {
    let board = state(game);
    board["P1"]["ex"]
        .as_array()
        .unwrap()
        .iter()
        .any(|id| board["objects"][id.as_str().unwrap()]["card"] == card)
}

fn knights() -> Value {
    let mut initial = position_with_source("CP05-026", "hand");
    initial["players"]["P1"]["leader"]["life"] = json!(15_u8);
    initial["players"]["P1"]["zones"]["hand"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"old","card":"BP01-037"}));
    initial["players"]["P1"]["zones"]["deck"] = json!([{"id":"drawn","card":"BP01-037"}]);
    initial["players"]["P2"]["zones"]["field"] = json!([
        {"id":"enemy","card":"BP01-037","state":{"acted":true,"hp":6_u8,"max_hp":6_u8}}
    ]);
    initial
}

#[test]
fn dragon_knights_pays_two_more_to_choose_four_modes() {
    let mut game = game(&knights());
    play(&mut game, &[ModeId(1), ModeId(2), ModeId(3), ModeId(4)]);
    let board = state(&game);
    assert_eq!(board["P1"]["pp"]["current"], 3_u8);
    assert_eq!(board["P1"]["field"].as_array().unwrap().len(), 4);
}

#[test]
fn vane_creates_wind_material_and_heals_three() {
    let mut game = game(&knights());
    play(&mut game, &[ModeId(2)]);
    assert!(has_ex(&game, "CP05-T12"));
    assert_eq!(state(&game)["P1"]["leader"]["life"], 18_u8);
}

#[test]
fn siegfried_destroys_an_acted_follower_and_creates_earth_material() {
    let mut game = game(&knights());
    play(&mut game, &[ModeId(3)]);
    assert!(has_ex(&game, "CP05-T11"));
    assert_eq!(state(&game)["P2"]["cemetery"], json!(["enemy"]));
}
