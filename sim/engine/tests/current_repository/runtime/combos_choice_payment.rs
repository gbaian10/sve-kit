use super::*;
use sve_engine::game::internal::DistributionMember;
use sve_engine::game::player::{DecisionShape, QuestionShape, SubmissionKind};

const PLAYER: PlayerId = PlayerId { seat: 1 };

fn loaded(initial: &Value) -> Game {
    Game::from_selected_effects(
        selection().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "combos-choice-payment",
    )
    .unwrap()
}

fn position() -> Value {
    let mut initial = draw_position();
    initial["turn"]["elapsed_turns"] = json!({"P1":7_u8,"P2":6_u8});
    initial["players"]["P1"]["zones"]["deck"] = json!([{"id":"drawn","card":"BP01-037"}]);
    initial
}

/// Plays `source`, choosing `modes`, accepting mode fees and picking candidates by card number.
fn play(game: &mut Game, modes: &[u64], picks: &[&str]) {
    let pick = |members: &[DistributionMember], count: usize| {
        members
            .iter()
            .filter(|m| m.card.as_deref().is_some_and(|c| picks.contains(&c)))
            .take(count)
            .map(|m| m.handle)
            .collect::<Vec<_>>()
    };
    let mut step = Some(game.play_internal_card("source", PLAYER).unwrap());
    for _ in 0_u8..64_u8 {
        if let Some(CardPlay::Awaiting(q)) = step.take() {
            let answer = match &q.domain {
                InputDomain::Targets(d) => Answer::Targets(pick(
                    &d.members,
                    usize::try_from(d.cardinality.minimum.0.max(1)).unwrap(),
                )),
                InputDomain::CostMaterials(d) => Answer::CostMaterials(pick(
                    &d.members,
                    usize::try_from(d.cardinality.minimum.0).unwrap(),
                )),
                InputDomain::Modes { .. } => {
                    Answer::Modes(modes.iter().copied().map(ModeId).collect())
                }
                InputDomain::OptionalCost => Answer::OptionalCost(true),
                InputDomain::Pending(options) => Answer::Pending(options[0].handle),
                InputDomain::WardEntry { .. } => Answer::WardEntry(false),
                InputDomain::Quick { .. } => Answer::Quick(None),
                _ => panic!("unexpected decision: {:?}", q.domain),
            };
            step = Some(game.answer_internal_card(q.actor, q.token, answer).unwrap());
            continue;
        }
        if game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
            game.resume_internal_card().unwrap();
            continue;
        }
        let Some(q) = game.internal_pending_choice().unwrap() else {
            return;
        };
        let InputDomain::Pending(options) = &q.domain else {
            panic!("expected a pending ability");
        };
        step = Some(
            game.answer_internal_card(q.actor, q.token, Answer::Pending(options[0].handle))
                .unwrap(),
        );
    }
    panic!("scenario did not settle");
}

#[test]
fn bp22_062_pays_five_for_the_second_mode_and_grants_assail() {
    let mut initial = position();
    initial["players"]["P1"]["pp"]["current"] = json!(6_u8);
    initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":"BP22-062"}]);
    initial["players"]["P1"]["zones"]["cemetery"] = json!([
        {"id":"roar","card":"BP22-067"},
        {"id":"ignis","card":"BP22-056"}
    ]);
    let mut game = loaded(&initial);
    play(&mut game, &[1, 2], &["BP22-067", "BP22-056"]);
    let view = state(&game);
    assert_eq!(
        view["P1"]["ex"],
        json!(["roar"]),
        "the first mode puts Piercing Roar in the EX area"
    );
    assert!(
        view["P1"]["field"]
            .as_array()
            .unwrap()
            .contains(&json!("ignis")),
        "the paid second mode puts Ignis Dragon on the field"
    );
    assert_eq!(
        view["P1"]["pp"]["current"],
        0_u8,
        "the second mode spends exactly the five PP left after entry"
    );
    assert!(
        view["objects"]["ignis"]["keywords"]
            .as_array()
            .unwrap()
            .contains(&json!("指定攻撃")),
        "Bejeweled Dragon grants Assail to the summoned Ignis Dragon"
    );
}

fn bejeweled_dragon_fanfare(pp: u8, cemetery: Value) -> Game {
    let mut initial = position();
    initial["players"]["P1"]["pp"]["current"] = json!(pp);
    initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":"BP22-062"}]);
    initial["players"]["P1"]["zones"]["cemetery"] = cemetery;
    let mut game = loaded(&initial);
    game.advance_player_input();
    player_presentation::declare(&mut game, "BP22-062");
    let QuestionShape::Decision(DecisionShape::Pending(pending)) =
        player_presentation::question(&game).shape
    else {
        panic!("Bejeweled Dragon's Fanfare");
    };
    assert_eq!(
        player_presentation::answer(&mut game, Answer::Pending(pending[0].handle)),
        SubmissionKind::Applied,
        "choosing the pending Fanfare starts its mode selection"
    );
    game
}

#[test]
fn bp22_062_finishes_the_second_mode_when_five_pp_cannot_be_paid() {
    let mut game = bejeweled_dragon_fanfare(5, json!([{"id":"ignis","card":"BP22-056"}]));
    assert_eq!(
        player_presentation::answer(&mut game, Answer::Modes(vec![ModeId(2)])),
        SubmissionKind::Applied,
        "the second mode can be declared when its optional fee is declined"
    );
    let QuestionShape::Decision(DecisionShape::Targets(targets)) =
        player_presentation::question(&game).shape
    else {
        panic!("an unaffordable confirmation would let the Fanfare roll back");
    };
    assert_eq!(
        player_presentation::answer(&mut game, Answer::Targets(vec![targets.members[0].handle])),
        SubmissionKind::Applied,
        "choosing Ignis Dragon settles the mode without a payment rollback"
    );
    assert!(
        matches!(
            player_presentation::question(&game).shape,
            QuestionShape::ActionWindow(_)
        ),
        "the Fanfare returns to the main phase after the target answer"
    );
    let view = state(&game);
    assert_eq!(
        view["P1"]["field"],
        json!(["source"]),
        "the unpaid mode adds no follower to the field"
    );
    assert_eq!(
        view["P1"]["cemetery"],
        json!(["ignis"]),
        "the unpaid mode leaves Ignis Dragon in the cemetery"
    );
    assert_eq!(
        view["P1"]["pp"]["current"],
        4_u8,
        "declining the fee preserves the four PP left after entry"
    );
}

#[test]
fn bp22_062_offers_only_the_mode_with_a_legal_target() {
    let mut game = bejeweled_dragon_fanfare(10, json!([{"id":"roar","card":"BP22-067"}]));
    let QuestionShape::Decision(DecisionShape::Modes { modes, .. }) =
        player_presentation::question(&game).shape
    else {
        panic!("Bejeweled Dragon's modes");
    };
    assert_eq!(
        modes,
        [ModeId(1)],
        "only the first mode has a legal cemetery target"
    );
    assert_eq!(
        player_presentation::answer(&mut game, Answer::Modes(modes)),
        SubmissionKind::Applied,
        "the mode with a legal target can be declared"
    );
    let QuestionShape::Decision(DecisionShape::Targets(targets)) =
        player_presentation::question(&game).shape
    else {
        panic!("Piercing Roar target");
    };
    assert_eq!(
        player_presentation::answer(&mut game, Answer::Targets(vec![targets.members[0].handle])),
        SubmissionKind::Applied,
        "the Piercing Roar target settles the first mode"
    );
    assert_eq!(
        state(&game)["P1"]["ex"],
        json!(["roar"]),
        "the selected Piercing Roar reaches the EX area"
    );
}

fn naginata(number: &str, modes: &[u64]) -> Value {
    let mut initial = position();
    initial["players"]["P1"]["zones"]["hand"] = json!([
        {"id":"source","card":number},
        {"id":"spare","card":"BP01-048"}
    ]);
    initial["players"]["P1"]["zones"]["cemetery"] = json!([
        {"id":"one","card":"BP01-146"},
        {"id":"two","card":"BP03-033"},
        {"id":"three","card":"BP01-048"}
    ]);
    initial["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"BP01-037"}]);
    let mut game = loaded(&initial);
    play(
        &mut game,
        modes,
        &["BP01-146", "BP03-033", "BP01-037", "BP01-048"],
    );
    state(&game)
}

#[test]
fn cp02_020_banishes_two_cost_one_cards_then_resolves_two_modes() {
    let view = naginata("CP02-020", &[1, 2]);
    let mut banished: Vec<String> = serde_json::from_value(view["P1"]["banish"].clone()).unwrap();
    banished.sort();
    assert_eq!(banished, ["one", "two"]);
    assert_eq!(view["P2"]["cemetery"], json!(["enemy"]));
    assert_eq!(view["P2"]["leader"]["life"], 18_u8);
}

#[test]
fn cp02_sp04a_draws_and_discards_beside_leader_damage() {
    let view = naginata("CP02-SP04a", &[2, 3]);
    assert_eq!(view["P2"]["leader"]["life"], 18_u8);
    assert_eq!(view["P2"]["field"], json!(["enemy"]));
    assert_eq!(view["P1"]["deck"], json!([]));
    assert_eq!(view["P1"]["hand"].as_array().unwrap().len(), 1);
}
