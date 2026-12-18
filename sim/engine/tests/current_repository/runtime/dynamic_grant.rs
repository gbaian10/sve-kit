use super::*;

fn position() -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["leader"]["life"] = json!(10_u8);
    initial["players"]["P1"]["zones"]["field"] = json!([]);
    initial
}

fn declaration(game: &mut Game, card: &str) -> CardPlay {
    while game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
        game.resume_internal_card().unwrap();
    }
    let q = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &q.domain else {
        panic!("pending")
    };
    let option = options.iter().find(|option| option.card == card).unwrap();
    game.answer_internal_card(q.actor, q.token, Answer::Pending(option.handle))
        .unwrap()
}

fn target(game: &mut Game, play: CardPlay, number: &str) -> CardPlay {
    let CardPlay::Awaiting(q) = play else {
        panic!("target question")
    };
    let InputDomain::Targets(domain) = &q.domain else {
        panic!("targets")
    };
    let handle = domain
        .members
        .iter()
        .find(|member| member.card.as_deref() == Some(number))
        .unwrap()
        .handle;
    game.answer_internal_card(q.actor, q.token, Answer::Targets(vec![handle]))
        .unwrap()
}

fn attack(game: &mut Game, holder: &str, recipient: &str) {
    assert_eq!(
        game.internal_rule_action(&json!({"do":"attack","attacker":holder,"target":recipient}))
            .unwrap()
            .outcome,
        "resolved",
        "the recipient reaches a real attack window"
    );
    let q = game.internal_quick_choice().unwrap().unwrap();
    game.answer_internal_card(q.actor, q.token, Answer::Quick(None))
        .unwrap();
}

fn heal(game: &mut Game, provider: &str, before: u8, damage: u8) -> Activation {
    assert_eq!(
        game.projection(View::Referee).unwrap()["P1"]["leader"]["life"],
        before,
        "Drain waits for its own resolution"
    );
    let q = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &q.domain else {
        panic!("Drain pending")
    };
    assert_eq!(
        options.len(),
        1,
        "CR 12.13.3 merges multiple Drain abilities"
    );
    assert_eq!(
        options[0].card, provider,
        "the grant keeps its text provider"
    );
    let activation = resolved(
        game.answer_internal_card(q.actor, q.token, Answer::Pending(options[0].handle))
            .unwrap(),
    );
    assert_eq!(
        game.projection(View::Referee).unwrap()["P1"]["leader"]["life"],
        before.checked_add(damage).unwrap(),
        "Drain recovers the actual attack damage"
    );
    game.resume_internal_card().unwrap();
    activation
}

fn ability(number: &str, line: u32) -> AbilityId {
    selection().current[number]
        .program
        .card()
        .abilities
        .iter()
        .find(|ability| ability.source.line == line)
        .unwrap()
        .node
        .id
}

#[test]
fn bp16_089_creates_bats_and_grants_one_bat_rush_stats_and_drain() {
    for lethal in [false, true] {
        let mut initial = position();
        initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":"BP16-089"}]);
        initial["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"BP01-037","state":{"acted":true,"power":if lethal {10_u8} else {0_u8},"hp":8_u8,"max_hp":8_u8}}]);
        let mut game = game(&initial);
        assert!(matches!(
            game.play_internal_card("source", PlayerId { seat: 1 })
                .unwrap(),
            CardPlay::Entered(_)
        ));
        let fanfare = declaration(&mut game, "BP16-089");
        resolved(fanfare);
        game.resume_internal_card().unwrap();
        let created = game.projection(View::Referee).unwrap();
        let bats = created["P1"]["field"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .filter(|id| *id != "source")
            .map(str::to_owned)
            .collect::<Vec<_>>();
        assert_eq!(bats.len(), 2);
        let play = game
            .activate_internal_card("source", ability("BP16-089", 2), PlayerId { seat: 1 })
            .unwrap();
        let CardPlay::Awaiting(q) = play else {
            panic!("token target")
        };
        let InputDomain::Targets(domain) = &q.domain else {
            panic!("targets")
        };
        assert_eq!(
            domain.members.len(),
            2,
            "ordinary Vampire provider is excluded"
        );
        resolved(
            game.answer_internal_card(
                q.actor,
                q.token,
                Answer::Targets(vec![domain.members[0].handle]),
            )
            .unwrap(),
        );
        game.resume_internal_card().unwrap();
        let view = game.projection(View::Referee).unwrap();
        let bat = bats
            .iter()
            .find(|id| view["objects"][*id]["power"] == 2_u8)
            .unwrap();
        assert_eq!(view["objects"][bat]["hp"], 2_u8);
        assert_eq!(view["objects"]["source"]["acted"], true);
        assert_eq!(view["objects"]["source"]["keywords"], json!([]));
        attack(&mut game, bat, "enemy");
        if lethal {
            let after = game.projection(View::Referee).unwrap();
            assert!(
                !after["P1"]["field"]
                    .as_array()
                    .unwrap()
                    .contains(&json!(bat))
            );
            assert!(
                !after["P1"]["cemetery"]
                    .as_array()
                    .unwrap()
                    .contains(&json!(bat))
            );
        }
        heal(&mut game, "BP16-089", 10, 2);
    }
}

#[test]
fn cp02_107_all_printings_choose_between_bane_and_drain_for_another_idol() {
    for printing in ["CP02-107", "CP02-P87"] {
        for drain in [false, true] {
            let mut initial = position();
            initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":printing}]);
            initial["players"]["P1"]["zones"]["field"] =
                json!([{"id":"ally","card":"CP02-014"},{"id":"other","card":"BP01-037"}]);
            let mut game = Game::from_selected_effects(
                selection().clone(),
                &initial,
                &Value::Null,
                &Value::Null,
                "grant-title",
            )
            .unwrap();
            assert!(matches!(
                game.play_internal_card("source", PlayerId { seat: 1 })
                    .unwrap(),
                CardPlay::Entered(_)
            ));
            let play = declaration(&mut game, printing);
            let CardPlay::Awaiting(target_question) = &play else {
                panic!("idol target")
            };
            let InputDomain::Targets(domain) = &target_question.domain else {
                panic!("targets")
            };
            assert_eq!(domain.members.len(), 1);
            let play = target(&mut game, play, "CP02-014");
            let CardPlay::Awaiting(q) = play else {
                panic!("keyword choice")
            };
            resolved(
                game.answer_internal_card(
                    q.actor,
                    q.token,
                    Answer::Modes(vec![ModeId(if drain { 2 } else { 1 })]),
                )
                .unwrap(),
            );
            game.resume_internal_card().unwrap();
            attack(&mut game, "other", "P2.leader");
            assert!(
                game.internal_pending_choice().unwrap().is_none(),
                "an ungranted follower has no Drain"
            );
            attack(&mut game, "ally", "P2.leader");
            if drain {
                heal(&mut game, printing, 10, 2);
            } else {
                assert!(game.internal_pending_choice().unwrap().is_none());
                assert_eq!(
                    game.projection(View::Referee).unwrap()["P1"]["leader"]["life"],
                    10_u8
                );
            }
        }
    }
}

#[test]
fn printed_drain_and_a_granted_copy_recover_only_once() {
    let mut initial = position();
    initial["players"]["P1"]["zones"]["field"] = json!([{"id":"source","card":"CP02-030"}]);
    let mut game = with_producer(
        &initial,
        Action::Grant {
            subjects: subjects(),
            abilities: vec![GrantedAbility::Keyword {
                keyword: KeywordId::Drain,
            }],
            duration: Duration {
                end: DurationEnd::NoTemporalExpiry {},
                anchor: TimeAnchor::Installation {},
                usage: None,
                intervals: vec![],
            },
            provider: TextProvider {
                provider: ObjectView::Current {
                    object: Box::new(ObjectOperand::SourceHolder {}),
                },
                face: FaceId("0".into()),
                ability: AbilityId(1),
            },
        },
    );
    resolved(
        game.activate_internal_card("producer", AbilityId(1), PlayerId { seat: 1 })
            .unwrap(),
    );
    game.resume_internal_card().unwrap();
    attack(&mut game, "source", "P2.leader");
    heal(&mut game, "CP02-030", 10, 3);
}

#[test]
#[expect(
    clippy::wildcard_enum_match_arm,
    reason = "Any unrelated question fails this fixed EX-payment scenario."
)]
fn bp19_056_all_printings_pay_two_ex_cards_for_storm_and_drain_and_cannot_replay_from_ex() {
    for printing in ["BP19-056", "BP19-SL14", "BP19-U04"] {
        let mut initial = position();
        initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":printing}]);
        initial["players"]["P1"]["zones"]["ex"] = json!([
            {"id":"cost-1","card":"BP19-064"}, {"id":"cost-2","card":"BP19-066"}
        ]);
        let mut game = with_producer(
            &initial,
            Action::Destroy {
                objects: subjects(),
            },
        );
        assert!(matches!(
            game.play_internal_card("source", PlayerId { seat: 1 })
                .unwrap(),
            CardPlay::Entered(_)
        ));
        let mut play = declaration(&mut game, printing);
        while let CardPlay::Awaiting(q) = &play {
            let answer = match &q.domain {
                InputDomain::OptionalCost => Answer::OptionalCost(true),
                InputDomain::CostMaterials(domain) => Answer::CostMaterials(
                    domain.members.iter().map(|member| member.handle).collect(),
                ),
                _ => panic!("two EX materials"),
            };
            play = game.answer_internal_card(q.actor, q.token, answer).unwrap();
        }
        resolved(play);
        game.resume_internal_card().unwrap();
        assert_eq!(
            game.projection(View::Referee).unwrap()["P1"]["cemetery"],
            json!(["cost-1", "cost-2"])
        );
        attack(&mut game, "source", "P2.leader");
        heal(&mut game, printing, 10, 6);
        resolved(
            game.activate_internal_card("producer", AbilityId(1), PlayerId { seat: 1 })
                .unwrap(),
        );
        let lastword = declaration(&mut game, printing);
        resolved(lastword);
        game.resume_internal_card().unwrap();
        assert_eq!(
            game.projection(View::Referee).unwrap()["P1"]["ex"],
            json!(["source"])
        );
        let error = game
            .play_internal_card("source", PlayerId { seat: 1 })
            .unwrap_err();
        assert!(
            matches!(&error, EngineFailure::Unsupported(reason) if reason == "internal D1 does not support card play holder, permission or timing"),
            "EX play must be rejected by its printed restriction: {error:?}"
        );
    }
}
