use super::*;

fn definition(number: &str, zone: ZoneKind) -> AbilityId {
    selection().current[number]
        .program
        .card()
        .abilities
        .iter()
        .find(|ability| {
            ability.node.kind == AbilityKind::Activated && ability.node.active_zones == [zone]
        })
        .unwrap()
        .node
        .id
}

#[test]
fn hand_activation_events_name_the_discarded_source_to_both_seats() {
    use sve_engine::game::player::Viewer;
    use sve_engine::game::player::events::{ActionKind, EventKind, EventSubject};

    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["hand"] = json!([
        {"id":"source","card":"BP21-070"}, {"id":"copy","card":"BP21-070"}
    ]);
    initial["players"]["P1"]["zones"]["deck"] = json!([{"id":"drawn","card":"BP01-037"}]);
    let mut board = game(&initial);
    board.advance_player_input();
    resolved(
        board
            .activate_internal_card(
                "source",
                definition("BP21-070", ZoneKind::Hand),
                PlayerId { seat: 1 },
            )
            .unwrap(),
    );
    board.advance_player_input();

    for viewer in [Viewer::P1, Viewer::P2] {
        let mut moved = None;
        let mut abilities = Vec::new();
        for event in board.events(viewer, None).unwrap() {
            match &event.kind {
                EventKind::Movement { after, .. }
                    if after
                        .card
                        .as_ref()
                        .is_some_and(|card| card.properties.card == "BP21-070") =>
                {
                    moved = after.card.as_ref().and_then(|card| card.handle.as_ref());
                }
                EventKind::Action(action)
                    if matches!(
                        action.kind,
                        ActionKind::AbilityPlay | ActionKind::AbilityResolve
                    ) =>
                {
                    assert_eq!(
                        action.source.as_ref().map(|source| source.card.as_str()),
                        Some("BP21-070")
                    );
                    let [Some(EventSubject::Card(holder))] = action.subjects.as_slice() else {
                        panic!("ability lacks its holder");
                    };
                    assert!(moved.is_some());
                    assert_eq!(holder.handle.as_ref(), moved);
                    abilities.push(action.kind);
                }
                _ => {}
            }
        }
        assert_eq!(
            abilities,
            [ActionKind::AbilityPlay, ActionKind::AbilityResolve]
        );
    }
}

#[test]
fn bp10_101_hand_quick_heals_and_leaves_no_reusable_window_candidate() {
    let mut initial = draw_position();
    initial["players"]["P2"]["leader"]["life"] = json!(10_u8);
    initial["players"]["P2"]["zones"]["hand"] =
        json!([{"id":"private-hand-priest","card":"BP10-101"}]);
    let mut board = game(&initial);
    board
        .internal_rule_action(&json!({"do":"end-phase"}))
        .unwrap();
    let question = board.internal_quick_choice().unwrap().unwrap();
    let opponent = board.projection(View::P1).unwrap();
    assert!(opponent["awaiting"]["domain"].is_null());
    assert!(!opponent.to_string().contains("private-hand-priest"));
    let InputDomain::Quick { options, .. } = &question.domain else {
        panic!("Quick")
    };
    assert_eq!(options.len(), 1);
    assert_eq!(options[0].zone, "hand");
    assert_eq!(options[0].card, "BP10-101");
    resolved(
        board
            .answer_internal_card(
                question.actor,
                question.token,
                Answer::Quick(Some(options[0].handle)),
            )
            .unwrap(),
    );
    let state = board.projection(View::Referee).unwrap();
    assert_eq!(state["P2"]["leader"]["life"], 12_u8);
    assert_eq!(state["P2"]["cemetery"], json!(["private-hand-priest"]));
    assert_eq!(state["P2"]["pp"]["current"], 9_u8);
    board.resume_internal_card().unwrap();
    let next = board.internal_quick_choice().unwrap().unwrap();
    assert!(
        matches!(next.domain, InputDomain::Quick { options: remaining, .. } if remaining.is_empty())
    );
}
