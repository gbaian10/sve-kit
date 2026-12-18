use super::admission_fixture::finish;
use super::event_cemetery::finish_checks;
use super::*;
use sve_engine::game::player::observation::ProcessingStage;

const PLAYER: PlayerId = PlayerId { seat: 1 };

fn pending_play(game: &mut Game, card: &str, line: u64) -> CardPlay {
    finish_checks(game);
    let question = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &question.domain else {
        panic!("{card}: expected a pending ability");
    };
    let option = options
        .iter()
        .find(|option| option.card == card && option.line == line)
        .unwrap();
    game.answer_internal_card(
        question.actor,
        question.token,
        Answer::Pending(option.handle),
    )
    .unwrap()
}

fn field_entry(game: &mut Game) {
    let entered = game.play_internal_card("source", PLAYER).unwrap();
    finish(game, entered);
    finish_checks(game);
    let state = game.projection(View::Referee).unwrap();
    assert_eq!(
        state["P1"]["field"],
        json!(["source"]),
        "the card enters before its Fanfare is played"
    );
}

fn declares_target(game: &Game, play: &CardPlay, card: &str, target_count: usize) {
    let CardPlay::Awaiting(question) = play else {
        panic!("{card}: expected a formal target question");
    };
    let InputDomain::Targets(domain) = &question.domain else {
        panic!("{card}: expected targets");
    };
    assert_eq!(domain.cardinality.minimum, Nat(1), "{card}");
    assert_eq!(domain.members.len(), target_count, "{card}");
    let observation = game.observe(Viewer::P1).unwrap();
    assert_eq!(
        observation.processing.last().unwrap().stage,
        Some(ProcessingStage::Target),
        "{card}"
    );
}

#[test]
fn fanfares_still_declare_their_available_self_or_leader_target() {
    for (card, line) in [("BP01-094", 1), ("BP01-157", 2), ("BP15-115", 3)] {
        let mut initial = draw_position();
        initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":card}]);
        let mut game = game(&initial);
        field_entry(&mut game);
        let play = pending_play(&mut game, card, line);
        declares_target(&game, &play, card, 1);
    }
}

#[test]
fn bp05_059_declares_its_own_follower_before_resolving_damage() {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["field"] = json!([{"id":"source","card":"BP05-059"}]);
    let mut game = game(&initial);
    let definition = game.internal_activated_sources("source").unwrap()[0].definition;
    let play = game
        .activate_internal_card("source", definition, PLAYER)
        .unwrap();
    declares_target(&game, &play, "BP05-059", 1);
}

fn evolve(game: &mut Game, form: &str, pp: u8) {
    let mut decision =
        json!({"do":"evolve","source":"source","evolve_card":"form","pay":{"pp":pp}});
    if form == "BP19-083" {
        decision["definition"] = json!(ability("BP19-082", 0).0);
    }
    let result = game.internal_rule_action(&decision).unwrap();
    assert_eq!(result.outcome, "resolved", "{form}");
    assert_eq!(
        game.projection(View::Referee).unwrap()["objects"]["source"]["evolved_with"],
        "form",
        "{form} is attached before its evolution trigger is played"
    );
}

#[test]
fn bp15_116_declares_its_own_evolved_follower_as_a_target() {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["field"] = json!([{"id":"source","card":"BP15-115"}]);
    initial["players"]["P1"]["zones"]["evolve_deck"] = json!([{"id":"form","card":"BP15-116"}]);
    let mut game = game(&initial);
    evolve(&mut game, "BP15-116", 1);
    let play = pending_play(&mut game, "BP15-116", 2);
    declares_target(&game, &play, "BP15-116", 1);
}
