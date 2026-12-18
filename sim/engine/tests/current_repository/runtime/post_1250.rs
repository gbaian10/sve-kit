use super::*;

fn finish(game: &mut Game, mut play: CardPlay) {
    while let CardPlay::Awaiting(question) = play {
        let answer = if let InputDomain::Targets(domain) = &question.domain {
            assert_eq!(
                domain.members.len(),
                1,
                "only the opposing follower is legal"
            );
            let handle = domain.members[0].handle;
            let before = game.projection(View::Referee).unwrap();
            let wrong = PlayerId {
                seat: if question.actor.seat == 1 { 2 } else { 1 },
            };
            game.answer_internal_card(wrong, question.token, Answer::Targets(vec![handle]))
                .unwrap_err();
            assert_eq!(
                game.projection(View::Referee).unwrap(),
                before,
                "wrong actors preserve authority"
            );
            Answer::Targets(vec![handle])
        } else if matches!(&question.domain, InputDomain::WardEntry { .. }) {
            Answer::WardEntry(false)
        } else {
            panic!("expected a formal target or Ward entry decision");
        };
        play = game
            .answer_internal_card(question.actor, question.token, answer)
            .unwrap();
    }
    assert!(
        matches!(
            play,
            CardPlay::Resolved(_) | CardPlay::Entered(_) | CardPlay::Continued(_)
        ),
        "the printed effect or entry completes"
    );
    if game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
        game.resume_internal_card().unwrap();
    }
}

fn trigger(game: &mut Game) {
    let question = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &question.domain else {
        panic!("expected one printed trigger");
    };
    assert_eq!(
        options.len(),
        1,
        "one printed trigger belongs to this event"
    );
    let play = game
        .answer_internal_card(
            question.actor,
            question.token,
            Answer::Pending(options[0].handle),
        )
        .unwrap();
    finish(game, play);
}

#[test]
fn bp16_p34_created_on_field_chooses_ward_then_fanfare_deals_six() {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["hand"] = json!([]);
    initial["players"]["P1"]["zones"]["field"] = json!([]);
    initial["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"BP01-037"}]);
    let action = Action::Token {
        tokens: vec![TokenSpec {
            template: TokenTemplate::Fixed {
                template: TokenTemplateId("辺獄の悪鬼".into()),
            },
            count: Expr::Literal(Nat(1)),
        }],
        destination: TokenDestination::Single {
            zone: Expr::Literal(ZoneRef {
                player: PlayerRef::Controller {},
                kind: ZoneKind::Field,
            }),
        },
        output: Binding::new(50, ScopeId(1)),
        initial_state: None,
        initial_posture: Posture::Standing,
        entry_effects: vec![],
    };
    let mut game = with_producer(&initial, action);
    let creation = game
        .activate_internal_card("producer", AbilityId(1), actor())
        .unwrap();
    assert!(
        matches!(&creation, CardPlay::Awaiting(question) if matches!(&question.domain, InputDomain::WardEntry { .. }))
    );
    finish(&mut game, creation);
    trigger(&mut game);
    let state = game.projection(View::Referee).unwrap();
    assert_eq!(state["P2"]["field"], json!([]));
    assert_eq!(state["P2"]["cemetery"], json!(["enemy"]));
    assert!(
        state["P1"]["field"]
            .as_array()
            .unwrap()
            .iter()
            .any(|id| state["objects"][id.as_str().unwrap()]["name"] == "辺獄の悪鬼")
    );
}
