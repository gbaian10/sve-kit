use super::*;

fn cards(prefix: &str, card: &str, count: usize) -> Vec<Value> {
    (0..count)
        .map(|n| json!({"id":format!("{prefix}{n}"),"card":card}))
        .collect()
}

fn finish(game: &mut Game, mut play: CardPlay) -> Vec<u64> {
    loop {
        match play {
            CardPlay::Awaiting(question) => {
                let answer = if matches!(&question.domain, InputDomain::WardEntry { .. }) {
                    Answer::WardEntry(false)
                } else if let InputDomain::Targets(domain) = &question.domain {
                    Answer::Targets(vec![domain.members[0].handle])
                } else {
                    panic!("unexpected decision")
                };
                play = game
                    .answer_internal_card(question.actor, question.token, answer)
                    .unwrap();
            }
            CardPlay::Resolved(activation) => {
                let mut hits = damage_hits(&activation);
                hits.extend(triggers(game));
                return hits;
            }
            CardPlay::Entered(_)
            | CardPlay::ResolvedCard(_)
            | CardPlay::Cancelled
            | CardPlay::Continued(_) => {
                return triggers(game);
            }
            CardPlay::GameEnded(_) => panic!("unexpected arithmetic scenario termination"),
        }
    }
}

fn triggers(game: &mut Game) -> Vec<u64> {
    let mut hits = vec![];
    loop {
        while game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
            game.resume_internal_card().unwrap();
        }
        let Some(question) = game.internal_pending_choice().unwrap() else {
            return hits;
        };
        let InputDomain::Pending(options) = &question.domain else {
            panic!("pending ability expected")
        };
        let step = game
            .answer_internal_card(
                question.actor,
                question.token,
                Answer::Pending(options[0].handle),
            )
            .unwrap();
        hits.extend(finish(game, step));
    }
}

fn damage_hits(activation: &Activation) -> Vec<u64> {
    activation
        .progress
        .facts
        .iter()
        .filter_map(|fact| {
            if let Fact::Damage(hit) = fact {
                Some(hit.amount.0.get())
            } else {
                None
            }
        })
        .collect()
}

/// Collaboration titles (ウマ娘, ヴァンガード) need the repository's rule bindings.
fn game(initial: &Value) -> Game {
    Game::from_selected_effects(
        selection().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "number-arith",
    )
    .unwrap()
}

fn enemy_position() -> Value {
    let mut initial = draw_position();
    initial["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"BP01-080"}]);
    initial
}

#[test]
fn cp03_087_adds_a_separate_hit_per_five_shadow_paladins_rounding_down() {
    let (paladins, hits) = (10_usize, vec![3_u64, 2]);
    let mut initial = enemy_position();
    initial["players"]["P1"]["zones"]["field"] = json!([{"id":"source","card":"CP03-086"}]);
    initial["players"]["P1"]["zones"]["evolve_deck"] = json!([{"id":"form","card":"CP03-087"}]);
    let mut grave = cards("paladin", "CP03-100", paladins);
    // Other traits in the cemetery are not counted.
    grave.extend(cards("other", "BP01-171", 3));
    initial["players"]["P1"]["zones"]["cemetery"] = json!(grave);
    let mut game = game(&initial);
    assert_eq!(
        game.internal_rule_action(
            &json!({"do":"evolve","source":"source","evolve_card":"form","pay":{"pp":1_u8}})
        )
        .unwrap()
        .outcome,
        "resolved"
    );
    assert_eq!(
        triggers(&mut game),
        hits,
        "Q1428: {paladins} Shadow Paladins add their whole fives as a second hit"
    );
    let total: u64 = hits.iter().sum();
    assert_eq!(
        game.projection(View::Referee).unwrap()["objects"]["enemy"]["damage"],
        total
    );
}

#[test]
fn cp02_052_raises_max_pp_only_when_one_hit_deals_at_least_five() {
    let (attacker, max) = ("BP02-022", 8_u8);
    let mut initial = draw_position();
    initial["turn"]["active"] = json!("P2");
    initial["players"]["P1"]["pp"] = json!({"current":7_u8,"max":7_u8});
    initial["players"]["P1"]["zones"]["field"] =
        json!([{"id":"akari","card":"CP02-052","state":{"acted":true}}]);
    initial["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":attacker}]);
    let mut game = game(&initial);
    assert_eq!(
        game.internal_rule_action(&json!({"do":"attack","attacker":"enemy","target":"akari"}))
            .unwrap()
            .outcome,
        "resolved"
    );
    triggers(&mut game);
    let quick = game.internal_quick_choice().unwrap().unwrap();
    game.answer_internal_card(quick.actor, quick.token, Answer::Quick(None))
        .unwrap();
    triggers(&mut game);
    let state = game.projection(View::Referee).unwrap();
    assert_eq!(
        state["P1"]["pp"]["max"], max,
        "{attacker}'s combat hit is compared with 5"
    );
}
