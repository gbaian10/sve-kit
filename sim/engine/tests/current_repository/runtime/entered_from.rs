use super::*;

fn initial(card: &str, zone: &str) -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["field"] = json!([]);
    initial["players"]["P1"]["zones"]["hand"] = json!([]);
    initial["players"]["P1"]["zones"][zone] =
        json!([{"id":"source","card":card,"state":{"entered_from":"cemetery"}}]);
    initial["players"]["P1"]["zones"]["evolve_deck"] = json!([{"id":"form","card":"BP19-083"}]);
    initial
}

fn enter(initial: &Value, zone: &str) -> Game {
    if zone == "hand" || zone == "ex" {
        let mut game = game(initial);
        let CardPlay::Entered(entry) = game
            .play_internal_card("source", PlayerId { seat: 1 })
            .unwrap()
        else {
            panic!("normal play")
        };
        if entry.resume == ResumeStage::CheckTiming {
            game.resume_internal_card().unwrap();
        }
        game
    } else {
        let mut game = with_producer(
            initial,
            Action::Move {
                objects: subjects_in(ZoneKind::Cemetery),
                movement: MoveSpec {
                    to: MoveDestination::Shared {
                        zone: ZoneRef {
                            player: PlayerRef::Controller {},
                            kind: ZoneKind::Field,
                        },
                    },
                    position: None,
                    order: None,
                    initial_posture: None,
                    entry_effects: vec![],
                },
                reason: MoveReason::Put,
            },
        );
        activate(&mut game, "P1");
        game.resume_internal_card().unwrap();
        game
    }
}

#[test]
fn bp19_082_free_evolution_requires_the_current_generation_to_enter_from_cemetery() {
    for zone in ["hand", "ex", "cemetery"] {
        let mut game = enter(&initial("BP19-082", zone), zone);
        let before = game.projection(View::Referee).unwrap();
        let decision = json!({"do":"evolve","source":"source","evolve_card":"form","definition":4_u64,"pay":{"pp":0_u8}});
        let result = game.internal_rule_action(&decision).unwrap();
        assert_eq!(
            result.outcome,
            if zone == "cemetery" {
                "resolved"
            } else {
                "cannot-evolve"
            }
        );
        let after = game.projection(View::Referee).unwrap();
        assert_eq!(after["P1"]["pp"], before["P1"]["pp"]);
        if zone == "cemetery" {
            assert_eq!(after["objects"]["source"]["power"], 3_u8);
        } else {
            assert_eq!(
                after, before,
                "a refused free evolution preserves the whole position"
            );
            assert_eq!(game.internal_rule_action(&json!({"do":"evolve","source":"source","evolve_card":"form","definition":1_u64,"pay":{"pp":1_u8}})).unwrap().outcome, "resolved", "the unrestricted printed alternative remains usable");
        }
    }
}
