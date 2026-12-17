use super::*;
use crate::player_pipeline::question;
use sve_engine::game::player::observation::{ObservedZone, Relationship, RelationshipKind};
use sve_engine::game::player::{
    Command, EvolutionAnswer, EvolutionQuestion, MainActionAnswer, MainIntentKind, QuestionShape,
    SubmissionKind, Viewer,
};

pub(super) fn start(game: &mut Game, actor: Viewer) {
    game.advance_player_input();
    let main = question(game, actor);
    let QuestionShape::ActionWindow(actions) = main.shape else {
        panic!("main evolution intents");
    };
    let intent = actions
        .intents
        .iter()
        .find(|intent| matches!(intent.kind, MainIntentKind::Evolve { .. }))
        .unwrap();
    assert_eq!(
        game.submit_player(
            actor,
            Command::MainAction {
                token: main.token,
                intent: intent.id.clone(),
                answer: MainActionAnswer::None
            }
        )
        .kind,
        SubmissionKind::Applied,
        "The selected evolution intent begins its declaration"
    );
}

pub(super) fn form(game: &mut Game, actor: Viewer) {
    let first = question(game, actor);
    let QuestionShape::Evolution(EvolutionQuestion::Form(forms)) = first.shape else {
        panic!("evolution forms");
    };
    assert_eq!(
        forms.len(),
        1,
        "The fixture has one eligible evolution resource"
    );
    assert_eq!(
        game.submit_player(
            actor,
            Command::Evolution {
                token: first.token,
                answer: EvolutionAnswer::Form(forms[0].id)
            }
        )
        .kind,
        SubmissionKind::Applied,
        "The selected form advances to the existing payment stages"
    );
}

fn remembered_form_faces(game: &Game, viewer: Viewer) -> Vec<(u64, Viewer)> {
    game.observe(viewer)
        .unwrap()
        .remembered
        .into_iter()
        .filter(|face| face.card == "unit-form")
        .map(|face| (face.face, face.owner))
        .collect()
}

fn assert_evolution_relationship(game: &Game, actor: Viewer) {
    for viewer in [Viewer::P1, Viewer::P2] {
        let observation = game.observe(viewer).unwrap();
        let player = observation
            .players
            .iter()
            .find(|player| player.player == actor)
            .unwrap();
        let handle = |kind| {
            player
                .zones
                .iter()
                .find(|zone| zone.kind == kind)
                .unwrap()
                .cards[0]
                .card
                .handle
                .clone()
        };
        assert_eq!(
            observation.relationships,
            vec![Relationship {
                kind: RelationshipKind::Evolution,
                from: handle(ObservedZone::Evolution),
                to: handle(ObservedZone::Field),
            }],
            "An attached evolution form must point at its current field follower"
        );
    }
}

#[test]
fn choosing_a_later_evolution_face_does_not_publish_the_default_face_memory() {
    let (base, _) = evolution::programs();
    for (actor, opponent, super_evolution) in [
        (Viewer::P1, Viewer::P2, false),
        (Viewer::P2, Viewer::P1, true),
    ] {
        let mut game = evolution::position_with_form_faces(
            actor.player().seat,
            base,
            &card(vec![]),
            &["unit-follower", "unit-follower"],
        );
        assert_eq!(remembered_form_faces(&game, opponent).len(), 0);
        start(&mut game, actor);
        assert_eq!(
            remembered_form_faces(&game, opponent).len(),
            0,
            "declaring evolution must not disclose its private resource"
        );
        let first = question(&game, actor);
        let QuestionShape::Evolution(EvolutionQuestion::Form(forms)) = first.shape else {
            panic!("evolution forms");
        };
        let later = forms.iter().find(|form| form.face == 1).unwrap();
        assert_eq!(
            game.submit_player(
                actor,
                Command::Evolution {
                    token: first.token,
                    answer: EvolutionAnswer::Form(later.id),
                },
            )
            .kind,
            SubmissionKind::Applied
        );
        assert_eq!(
            remembered_form_faces(&game, opponent).len(),
            0,
            "selecting a destination face must not disclose the current private resource"
        );
        let payment = question(&game, actor);
        assert_eq!(
            game.submit_player(
                actor,
                Command::Evolution {
                    token: payment.token,
                    answer: EvolutionAnswer::Payment {
                        pp: 1,
                        ep: false,
                        super_evolution,
                    },
                },
            )
            .kind,
            SubmissionKind::Applied
        );
        assert_eq!(remembered_form_faces(&game, opponent), vec![(1, actor)]);
        assert_evolution_relationship(&game, actor);
        resolved(
            game.activate_internal_card("u", AbilityId(8), actor.player())
                .unwrap(),
        );
        while game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
            game.resume_internal_card().unwrap();
        }
        let returned = game.observe(opponent).unwrap();
        assert_eq!(returned.relationships, Vec::<Relationship>::new());
        let form = returned
            .players
            .iter()
            .find(|player| player.player == actor)
            .unwrap()
            .zones
            .iter()
            .find(|zone| zone.kind == ObservedZone::EvolveDeck)
            .unwrap()
            .cards
            .iter()
            .find(|entry| entry.card.physical.card == "unit-form")
            .unwrap();
        assert_eq!(form.card.physical.face, 0);
        assert!(form.card.face_up);
        assert_eq!(
            remembered_form_faces(&game, opponent),
            vec![(0, actor), (1, actor)]
        );
    }
}

#[test]
fn player_evolution_wrong_actor_shape_payment_and_stale_token_preserve_questions() {
    let (base, evolved) = evolution::programs();
    let mut game = evolution::position(1, base, evolved);
    start(&mut game, Viewer::P1);
    let first = question(&game, Viewer::P1);
    let QuestionShape::Evolution(EvolutionQuestion::Form(forms)) = &first.shape else {
        panic!("forms");
    };
    let answer = Command::Evolution {
        token: first.token,
        answer: EvolutionAnswer::Form(forms[0].id),
    };
    let before = exact_authority(&game);
    assert_eq!(
        game.submit_player(Viewer::P2, answer.clone()).kind,
        SubmissionKind::Rejected
    );
    assert_eq!(
        game.submit_player(
            Viewer::P1,
            Command::Evolution {
                token: first.token,
                answer: EvolutionAnswer::Materials(vec![])
            }
        )
        .kind,
        SubmissionKind::Rejected
    );
    assert_eq!(exact_authority(&game), before);
    assert_eq!(
        game.submit_player(Viewer::P1, answer.clone()).kind,
        SubmissionKind::Applied
    );
    let payment = question(&game, Viewer::P1);
    let before = exact_authority(&game);
    for invalid in [
        answer,
        Command::Evolution {
            token: payment.token,
            answer: EvolutionAnswer::Payment {
                pp: 1,
                ep: true,
                super_evolution: false,
            },
        },
        Command::Evolution {
            token: payment.token,
            answer: EvolutionAnswer::Payment {
                pp: -1,
                ep: false,
                super_evolution: false,
            },
        },
    ] {
        assert_eq!(
            game.submit_player(Viewer::P1, invalid).kind,
            SubmissionKind::Rejected
        );
        assert_eq!(question(&game, Viewer::P1), payment);
        assert_eq!(exact_authority(&game), before);
    }
}

pub(super) fn material_program() -> WellFormedCardProgram {
    let mut tree = fanfare::expanded::tree().clone();
    let mut base = tree["cards"]["synthetic-evolution"].clone();
    base["abilities"][0]["evolve"]["cost"] = json!({"steps":[
        {"banish":{"sel":{"who":"self","zone":"cemetery"},"n":1}},
        {"discard":{"sel":{"who":"self","zone":"hand"},"n":1}}
    ]});
    tree["cards"] = json!({"unit-follower":base});
    lowerer()
        .lower(&tree)
        .unwrap()
        .remove("unit-follower")
        .unwrap()
}

#[test]
fn player_evolution_quote_uses_native_installed_cost_adjustments() {
    for set in [false, true] {
        let program = evolution_cost_mod::program(set);
        let definition = program
            .card()
            .abilities
            .iter()
            .find(|ability| matches!(ability.node.source.origin, AbilityOrigin::Printed { .. }))
            .unwrap()
            .node
            .id;
        let mut game = evolution::position(1, &program, &card(vec![]));
        resolved(
            game.activate_internal_card("s", definition, PlayerId { seat: 1 })
                .unwrap(),
        );
        while game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
            game.resume_internal_card().unwrap();
        }
        start(&mut game, Viewer::P1);
        form(&mut game, Viewer::P1);
        let payment = question(&game, Viewer::P1);
        let QuestionShape::Evolution(EvolutionQuestion::Payment(domain)) = payment.shape else {
            panic!("adjusted evolution payment");
        };
        assert_eq!(domain.total_pp, 0);
        assert!(!domain.ep_allowed);
        assert_eq!(
            game.submit_player(
                Viewer::P1,
                Command::Evolution {
                    token: payment.token,
                    answer: EvolutionAnswer::Payment {
                        pp: 0,
                        ep: false,
                        super_evolution: false
                    }
                }
            )
            .kind,
            SubmissionKind::Applied
        );
        assert_eq!(
            game.projection(View::Referee).unwrap()["P1"]["pp"]["current"],
            2
        );
    }
}

#[test]
fn player_evolution_opponent_private_cards_do_not_change_any_visible_stage() {
    let (base, evolved) = evolution::programs();
    let mut stages = Vec::new();
    for hidden in [
        json!([{"id":"private-a","card":"unit-spell"},{"id":"private-z","card":"unit-amulet"}]),
        json!([{"id":"hidden-z","card":"unit-amulet"},{"id":"hidden-a","card":"unit-spell"}]),
    ] {
        let zones =
            json!({"P2":{"hand":hidden,"deck":[{"id":"hidden-deck","card":hidden[0]["card"]}]}});
        let mut game = evolution::position_with_zones(1, base, evolved, false, &zones);
        game.advance_player_input();
        let main = question(&game, Viewer::P1);
        start(&mut game, Viewer::P1);
        let forms = question(&game, Viewer::P1);
        let before = exact_authority(&game);
        assert_eq!(question(&game, Viewer::P1), forms);
        assert_eq!(exact_authority(&game), before);
        form(&mut game, Viewer::P1);
        stages.push((
            main,
            forms,
            question(&game, Viewer::P1),
            game.input(Viewer::P2),
        ));
    }
    assert_eq!(stages[0], stages[1]);
}
