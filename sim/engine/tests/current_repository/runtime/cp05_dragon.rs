
use super::*;

const ACTOR: PlayerId = PlayerId { seat: 1 };

fn game_for(initial: &Value) -> Game {
    Game::from_selected_effects(
        selection().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "cp05-dragon",
    )
    .unwrap()
}

fn finish(game: &mut Game, mut play: Option<CardPlay>, picks: &[&str]) {
    loop {
        while let Some(CardPlay::Awaiting(question)) = play {
            let answer = match &question.domain {
                InputDomain::Targets(domain) => Answer::Targets(
                    domain
                        .members
                        .iter()
                        .filter(|member| {
                            member
                                .card
                                .as_deref()
                                .is_some_and(|card| picks.contains(&card))
                        })
                        .map(|member| member.handle)
                        .collect(),
                ),
                InputDomain::CostMaterials(domain) => Answer::CostMaterials(
                    domain
                        .members
                        .iter()
                        .filter(|member| {
                            member
                                .card
                                .as_deref()
                                .is_some_and(|card| picks.contains(&card))
                        })
                        .map(|member| member.handle)
                        .collect(),
                ),
                InputDomain::Search(domain) => Answer::Search(SearchAnswer::Ungrouped(
                    domain.cards.iter().map(|card| card.handle).collect(),
                )),
                InputDomain::OptionalCost => Answer::OptionalCost(true),
                InputDomain::WardEntry { .. } => Answer::WardEntry(false),
                _ => panic!("unexpected dragon effect question"),
            };
            play = Some(
                game.answer_internal_card(question.actor, question.token, answer)
                    .unwrap(),
            );
        }
        while game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
            game.resume_internal_card().unwrap();
        }
        play = next_pending(game);
        if play.is_none() {
            break;
        }
    }
}

fn next_pending(game: &mut Game) -> Option<CardPlay> {
    let question = game.internal_pending_choice().unwrap()?;
    let InputDomain::Pending(options) = &question.domain else {
        panic!("expected printed ability");
    };
    Some(
        game.answer_internal_card(
            question.actor,
            question.token,
            Answer::Pending(options[0].handle),
        )
        .unwrap(),
    )
}

fn play(game: &mut Game, picks: &[&str]) {
    let step = game.play_internal_card("source", ACTOR).unwrap();
    finish(game, Some(step), picks);
}

#[test]
fn cp05_070_searches_for_zoey_at_ten_pp_after_a_nonlight_reveal() {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":"CP05-P54"}]);
    initial["players"]["P1"]["zones"]["deck"] = json!([
        {"id":"dark","card":"CP05-065"}, {"id":"zoey","card":"CP05-055"}
    ]);
    let mut game = game_for(&initial);
    play(&mut game, &[]);
    let view = game.projection(View::Referee).unwrap();
    assert_eq!(view["P1"]["hand"], json!(["zoey"]));
    assert_eq!(view["P1"]["deck"], json!(["dark"]));
    assert_eq!(view["P1"]["ex"], json!([]));
}

#[test]
fn cp05_055_observes_both_release_stages_at_their_own_check_timing() {
    let mut initial = draw_position();
    initial["players"]["P1"]["pp"] = json!({"current":6_u8,"max":6_u8});
    initial["players"]["P1"]["zones"]["ex"] = json!([{"id":"treasure","card":"CP05-T15"}]);
    initial["players"]["P1"]["zones"]["field"] = json!([
        {"id":"source","card":"CP05-GBF35"}, {"id":"ally","card":"CP05-062"}
    ]);
    initial["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"BP01-037"}]);
    let mut game = game_for(&initial);
    let id = selection().current["CP05-T15"]
        .program
        .card()
        .abilities
        .iter()
        .find(|ability| ability.node.kind == AbilityKind::Activated)
        .unwrap()
        .node
        .id;
    let action = game.activate_internal_card("treasure", id, ACTOR).unwrap();
    finish(&mut game, Some(action), &["CP05-GBF35", "BP01-037"]);
    let view = game.projection(View::Referee).unwrap();
    assert_eq!(view["P1"]["pp"]["max"], 7_u8);
    assert_eq!(view["P1"]["pp"]["current"], 5_u8);
    assert_eq!(view["P2"]["cemetery"], json!(["enemy"]));
    assert_eq!(view["objects"]["ally"]["hp"], 7_u8);
}
