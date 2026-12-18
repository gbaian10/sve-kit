use super::*;

fn position() -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["field"] = json!([]);
    initial["players"]["P1"]["zones"]["hand"] = json!([]);
    initial["players"]["P1"]["zones"]["deck"] = json!([
        {"id":"d1","card":"BP01-171"},{"id":"d2","card":"BP01-171"},
        {"id":"d3","card":"BP01-171"},{"id":"d4","card":"BP01-171"}
    ]);
    initial
}

fn finish(game: &mut Game, mut play: CardPlay, mode: usize, reroll: bool) -> Vec<DieFace> {
    let mut rolls = vec![];
    loop {
        while let CardPlay::Awaiting(q) = play {
            let answer = match &q.domain {
                InputDomain::Targets(d) => {
                    Answer::Targets(d.members.iter().take(1).map(|m| m.handle).collect())
                }
                InputDomain::CostMaterials(d) => {
                    Answer::CostMaterials(d.members.iter().take(1).map(|m| m.handle).collect())
                }
                InputDomain::WardEntry { .. } => Answer::WardEntry(false),
                InputDomain::Order(d) => Answer::Order(d.iter().map(|m| m.handle).collect()),
                InputDomain::OptionalCost => Answer::OptionalCost(true),
                InputDomain::Modes { modes, .. } => Answer::Modes(vec![modes[mode]]),
                InputDomain::DiceReroll { .. } => Answer::Integer(Nat(u64::from(reroll))),
                other => panic!("unexpected dice followup question: {other:?}"),
            };
            play = game.answer_internal_card(q.actor, q.token, answer).unwrap();
        }
        if let CardPlay::Resolved(done) = &play {
            rolls.extend(done.progress.facts.iter().filter_map(|f| match f {
                Fact::Dice(event) => Some(event.value),
                _ => None,
            }));
        }
        while game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
            game.resume_internal_card().unwrap();
        }
        let Some(q) = game.internal_pending_choice().unwrap() else {
            return rolls;
        };
        let InputDomain::Pending(options) = &q.domain else {
            panic!("pending dice observer")
        };
        play = game
            .answer_internal_card(q.actor, q.token, Answer::Pending(options[0].handle))
            .unwrap();
    }
}

fn activate(game: &mut Game, holder: &str) -> Vec<DieFace> {
    let ability = game.internal_activated_sources(holder).unwrap()[0].definition;
    let play = game
        .activate_internal_card(holder, ability, PlayerId { seat: 1 })
        .unwrap();
    finish(game, play, 0, false)
}

#[test]
fn bp21_075_its_own_fanfare_triggers_both_independent_dice_abilities() {
    for number in printings("BP21-075") {
        for (seed, face, damage, life) in [
            ("dice-3", DieFace::Six, 6_u8, 16_u8),
            ("dice-0", DieFace::Three, 3, 20),
        ] {
            let mut initial = position();
            initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":number}]);
            initial["players"]["P2"]["zones"]["field"] =
                json!([{"id":"enemy","card":"BP01-171","state":{"hp":10_u8,"max_hp":10_u8}}]);
            let mut game = seeded(&initial, seed);
            let play = game
                .play_internal_card("source", PlayerId { seat: 1 })
                .unwrap();
            assert_eq!(finish(&mut game, play, 0, false), vec![face]);
            let view = game.projection(View::Referee).unwrap();
            assert_eq!(view["objects"]["enemy"]["hp"], 10_u8 - damage);
            assert_eq!(view["P2"]["leader"]["life"], life);
        }
    }
}

#[test]
fn ecp02_065_printed_permission_replaces_a_six_before_observers() {
    for number in printings("ECP02-065") {
        let mut initial = position();
        initial["players"]["P1"]["zones"]["field"] =
            json!([{"id":"source","card":number},{"id":"roller","card":"BP21-083"}]);
        let mut game = seeded(&initial, "dice-3");
        let ability = game.internal_activated_sources("roller").unwrap()[0].definition;
        let play = game
            .activate_internal_card("roller", ability, PlayerId { seat: 1 })
            .unwrap();
        let CardPlay::Awaiting(q) = &play else {
            panic!("printed reroll permission")
        };
        assert!(matches!(
            q.domain,
            InputDomain::DiceReroll {
                value: Nat(6),
                remaining: Nat(1)
            }
        ));
        assert_eq!(finish(&mut game, play, 0, true), vec![DieFace::Four]);
        assert_eq!(
            game.projection(View::Referee).unwrap()["P2"]["leader"]["life"],
            20_u8
        );
    }
}

#[test]
fn ecp02_066_draw_life_damage_and_opponents_maximum_attack_choice() {
    for number in printings("ECP02-066") {
        for (seed, face, hand, own, enemy) in [
            ("card-seed", 1_u8, 2_usize, 20_u8, 20_u8),
            ("dice-1", 2, 0, 23, 17),
            ("dice-0", 3, 0, 20, 20),
            ("dice-3", 6, 0, 20, 20),
        ] {
            let mut initial = position();
            initial["players"]["P1"]["zones"]["field"] =
                json!([{"id":"source","card":"ECP02-065"}]);
            initial["players"]["P1"]["zones"]["evolve_deck"] = json!([{"id":"form","card":number}]);
            initial["players"]["P2"]["zones"]["field"] = json!([
                {"id":"high-a","card":"BP01-171","state":{"power":8_u8}},
                {"id":"high-b","card":"BP01-171","state":{"power":8_u8}},
                {"id":"low","card":"BP01-171","state":{"power":1_u8}}
            ]);
            let mut game = seeded(&initial, seed);
            assert_eq!(
                game.internal_rule_action(
                    &json!({"do":"evolve","source":"source","evolve_card":"form","pay":{"pp":1_u8}})
                )
                .unwrap()
                .outcome,
                "resolved"
            );
            while game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
                game.resume_internal_card().unwrap();
            }
            let pending = game.internal_pending_choice().unwrap().unwrap();
            let InputDomain::Pending(options) = &pending.domain else {
                panic!("evolution event")
            };
            let evolution = game
                .answer_internal_card(
                    pending.actor,
                    pending.token,
                    Answer::Pending(options[0].handle),
                )
                .unwrap();
            let CardPlay::Awaiting(reroll) = evolution else {
                panic!("evolved card grants its own reroll")
            };
            assert!(
                matches!(reroll.domain,InputDomain::DiceReroll{value:Nat(v),remaining:Nat(1)} if v==u64::from(face))
            );
            let mut result = game
                .answer_internal_card(reroll.actor, reroll.token, Answer::Integer(Nat(0)))
                .unwrap();
            if face == 3 {
                let CardPlay::Awaiting(choice) = result else {
                    panic!("opponent chooses a maximum attack follower")
                };
                assert_eq!(choice.actor, PlayerId { seat: 2 });
                let InputDomain::Targets(domain) = &choice.domain else {
                    panic!("opponent public choice")
                };
                assert_eq!(
                    domain.members.len(),
                    2,
                    "both tied maxima, never the weak follower"
                );
                result = game
                    .answer_internal_card(
                        choice.actor,
                        choice.token,
                        Answer::Targets(vec![domain.members[1].handle]),
                    )
                    .unwrap();
            }
            finish(&mut game, result, 0, false);
            let view = game.projection(View::Referee).unwrap();
            assert_eq!(view["P1"]["hand"].as_array().unwrap().len(), hand);
            assert_eq!(view["P1"]["leader"]["life"], own);
            assert_eq!(view["P2"]["leader"]["life"], enemy);
            assert!(
                view["P2"]["field"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("low"))
            );
            assert_eq!(
                view["P2"]["cemetery"].as_array().unwrap().len(),
                usize::from(face == 3)
            );
        }
    }
}

/// Q2730: with the dice history satisfied but no opposing follower, activation is illegal.
fn bp21_076_rejects_activation_without_an_opposing_follower(number: &str) {
    let mut initial = position();
    initial["players"]["P1"]["zones"]["field"] = json!([
        {"id":"source","card":number},{"id":"roller","card":"BP21-083"},
        {"id":"material","card":"BP01-171"}
    ]);
    let mut game = seeded(&initial, "dice-3");
    activate(&mut game, "roller");
    let ability = game.internal_activated_sources("source").unwrap()[0].definition;
    let before = format!("{game:?}");
    game.activate_internal_card("source", ability, PlayerId { seat: 1 })
        .unwrap_err();
    assert!(
        format!("{game:?}") == before,
        "Q2730: no opposing follower means no payment or draw"
    );
}

#[test]
fn bp21_076_looks_discounts_the_next_academy_and_requires_own_turn_dice_history() {
    for number in printings("BP21-076") {
        for prior in [false, true] {
            let mut initial = position();
            initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":number}]);
            initial["players"]["P1"]["zones"]["field"] =
                json!([{"id":"roller","card":"BP21-083"},{"id":"material","card":"BP01-171"}]);
            initial["players"]["P1"]["zones"]["deck"] = json!([{"id":"academy","card":"BP21-087"},{"id":"d2","card":"BP01-171"},{"id":"d3","card":"BP01-171"}]);
            initial["players"]["P2"]["zones"]["field"] =
                json!([{"id":"enemy","card":"BP01-171","state":{"hp":10_u8,"max_hp":10_u8}}]);
            let mut game = seeded(&initial, "dice-3");
            if prior {
                activate(&mut game, "roller");
            }
            let entry = game
                .play_internal_card("source", PlayerId { seat: 1 })
                .unwrap();
            finish(&mut game, entry, 0, false);
            let looked = game.projection(View::Referee).unwrap();
            assert_eq!(looked["P1"]["hand"], json!(["academy"]));
            assert_eq!(looked["P1"]["deck"], json!(["d3", "d2"]));
            let ability = game.internal_activated_sources("source").unwrap()[0].definition;
            if !prior {
                let before = format!("{game:?}");
                game.activate_internal_card("source", ability, PlayerId { seat: 1 })
                    .unwrap_err();
                assert!(
                    format!("{game:?}") == before,
                    "rejection preserves authority"
                );
                activate(&mut game, "roller");
            }
            let academy = game
                .play_internal_card("academy", PlayerId { seat: 1 })
                .unwrap();
            finish(&mut game, academy, 0, false);
            assert_eq!(
                game.projection(View::Referee).unwrap()["P1"]["pp"]["current"],
                7_u8,
                "the next Academy original cost <=2 is discounted by two"
            );
            let activation = game
                .activate_internal_card("source", ability, PlayerId { seat: 1 })
                .unwrap();
            let CardPlay::Awaiting(target) = activation else {
                panic!("formal follower target before payment")
            };
            let InputDomain::Targets(targets) = &target.domain else {
                panic!("enemy follower target")
            };
            let payment = game
                .answer_internal_card(
                    target.actor,
                    target.token,
                    Answer::Targets(vec![targets.members[0].handle]),
                )
                .unwrap();
            let CardPlay::Awaiting(cost) = payment else {
                panic!("other field card material")
            };
            let InputDomain::CostMaterials(materials) = &cost.domain else {
                panic!("field material cost")
            };
            assert!(
                !materials
                    .members
                    .iter()
                    .any(|m| m.card.as_deref() == Some(number.as_str())),
                "the source cannot pay its own other-card cost"
            );
            let material = materials
                .members
                .iter()
                .find(|m| m.card.as_deref() == Some("BP01-171"))
                .unwrap()
                .handle;
            let resolution = game
                .answer_internal_card(
                    cost.actor,
                    cost.token,
                    Answer::CostMaterials(vec![material]),
                )
                .unwrap();
            finish(&mut game, resolution, 0, false);
            let resolved = game.projection(View::Referee).unwrap();
            assert_eq!(resolved["objects"]["source"]["acted"], true);
            assert!(
                resolved["P1"]["cemetery"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("material"))
            );
            assert_eq!(resolved["objects"]["enemy"]["hp"], 7_u8);
            assert_eq!(resolved["P1"]["hand"], json!(["d3"]));
        }
        bp21_076_rejects_activation_without_an_opposing_follower(&number);
    }
}
