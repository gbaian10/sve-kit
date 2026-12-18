use super::*;

fn target(game: &mut Game, play: CardPlay, card: &str) -> CardPlay {
    let CardPlay::Awaiting(q) = play else {
        panic!("target")
    };
    let InputDomain::Targets(domain) = &q.domain else {
        panic!("targets")
    };
    let handle = domain
        .members
        .iter()
        .find(|member| member.card.as_deref() == Some(card))
        .unwrap()
        .handle;
    game.answer_internal_card(q.actor, q.token, Answer::Targets(vec![handle]))
        .unwrap()
}

fn pending(game: &mut Game, provider: &str) -> CardPlay {
    let q = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &q.domain else {
        panic!("pending")
    };
    assert_eq!(options.len(), 1, "exactly the granted ability is pending");
    assert_eq!(
        options[0].card, provider,
        "the ability keeps its text provider"
    );
    game.answer_internal_card(q.actor, q.token, Answer::Pending(options[0].handle))
        .unwrap()
}

fn attack(game: &mut Game, holder: &str) {
    game.internal_rule_action(&json!({"do":"attack","attacker":holder,"target":"P2.leader"}))
        .unwrap();
}

#[test]
fn bp03_083_grants_a_targeted_attack_using_the_recipient_power_after_the_spell_leaves() {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"spell","card":"BP03-083"}]);
    initial["players"]["P1"]["zones"]["field"] = json!([{"id":"ally","card":"BP01-037","state":{"power":2_u8}}, {"id":"other","card":"BP01-037"}]);
    initial["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"BP01-037"}]);
    let mut game = game(&initial);
    let play = game
        .play_internal_card("spell", PlayerId { seat: 1 })
        .unwrap();
    resolved(target(&mut game, play, "BP01-037"));
    game.resume_internal_card().unwrap();
    assert_eq!(
        game.projection(View::Referee).unwrap()["P1"]["cemetery"],
        json!(["spell"])
    );
    attack(&mut game, "ally");
    let triggered = pending(&mut game, "BP03-083");
    let activation = resolved(target(&mut game, triggered, "BP01-037"));
    assert_eq!(activation.source.controller, PlayerId { seat: 1 });
    let view = game.projection(View::Referee).unwrap();
    assert_eq!(view["objects"]["enemy"]["hp"], 3_u8);
    assert_eq!(view["objects"]["ally"]["power"], 2_u8);
    game.resume_internal_card().unwrap();
    let q = game.internal_quick_choice().unwrap().unwrap();
    game.answer_internal_card(q.actor, q.token, Answer::Quick(None))
        .unwrap();
    attack(&mut game, "other");
    assert!(
        game.internal_pending_choice().unwrap().is_none(),
        "a different follower did not receive the ability"
    );
}
