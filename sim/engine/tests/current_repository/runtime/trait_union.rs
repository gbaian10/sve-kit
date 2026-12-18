use super::*;
use sve_engine::game::internal::DecisionView;

const PLAYER: PlayerId = PlayerId { seat: 1 };

fn rules_game(initial: &Value) -> Game {
    Game::from_selected_effects(
        selection().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "trait-union",
    )
    .unwrap()
}

fn position(card: &str) -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["field"] = json!([]);
    initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"source","card":card}]);
    initial["players"]["P1"]["zones"]["deck"] = json!([
        {"id":"draw","card":"BP01-037"},
        {"id":"draw_b","card":"BP01-037"}
    ]);
    initial
}

/// Card numbers offered by a target or material question, sorted.
fn offered(question: &DecisionView) -> Vec<String> {
    let members = match &question.domain {
        InputDomain::Targets(domain) | InputDomain::CostMaterials(domain) => &domain.members,
        other => panic!("expected a card choice, got {other:?}"),
    };
    let mut cards = members
        .iter()
        .map(|member| member.card.clone().unwrap())
        .collect::<Vec<_>>();
    cards.sort_unstable();
    cards
}

fn pick(game: &mut Game, question: &DecisionView, card: &str) -> CardPlay {
    let (members, cost) = match &question.domain {
        InputDomain::Targets(domain) => (&domain.members, false),
        InputDomain::CostMaterials(domain) => (&domain.members, true),
        other => panic!("expected a card choice, got {other:?}"),
    };
    let handle = members
        .iter()
        .find(|member| member.card.as_deref() == Some(card))
        .unwrap_or_else(|| panic!("{card} must be offered"))
        .handle;
    let answer = if cost {
        Answer::CostMaterials(vec![handle])
    } else {
        Answer::Targets(vec![handle])
    };
    game.answer_internal_card(question.actor, question.token, answer)
        .unwrap()
}

/// Plays the source and takes its fanfare; Ward entry and optional payment prompts are accepted.
fn fanfare(game: &mut Game, card: &str) -> CardPlay {
    let mut entry = game.play_internal_card("source", PLAYER).unwrap();
    while let CardPlay::Awaiting(question) = &entry
        && matches!(question.domain, InputDomain::WardEntry { .. })
    {
        entry = game
            .answer_internal_card(question.actor, question.token, Answer::WardEntry(false))
            .unwrap();
    }
    assert!(
        matches!(entry, CardPlay::Entered(_)),
        "{card} enters before its fanfare"
    );
    let pending = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &pending.domain else {
        panic!("expected the fanfare of {card}");
    };
    let mut step = game
        .answer_internal_card(
            pending.actor,
            pending.token,
            Answer::Pending(options[0].handle),
        )
        .unwrap();
    while let CardPlay::Awaiting(question) = &step
        && matches!(question.domain, InputDomain::OptionalCost)
    {
        step = game
            .answer_internal_card(question.actor, question.token, Answer::OptionalCost(true))
            .unwrap();
    }
    step
}

fn awaiting(step: CardPlay, why: &str) -> DecisionView {
    let CardPlay::Awaiting(question) = step else {
        panic!("{why}");
    };
    question
}

#[test]
fn bp13_051_returns_a_cheap_beast_or_magic_creature_from_the_cemetery() {
    let mut initial = position("BP13-051");
    initial["players"]["P1"]["zones"]["cemetery"] = json!([
        {"id":"beast","card":"BP12-076"},
        {"id":"creature","card":"BP19-050"},
        {"id":"both","card":"BP16-050"},
        {"id":"expensive","card":"DSD01a-010"},
        {"id":"other","card":"BP01-037"}
    ]);
    let mut game = rules_game(&initial);
    let question = awaiting(fanfare(&mut game, "BP13-051"), "the cemetery target");
    assert_eq!(
        offered(&question),
        ["BP12-076", "BP16-050", "BP19-050"],
        "a card with both traits is one candidate; cost 4 and other traits are excluded"
    );
    resolved(pick(&mut game, &question, "BP19-050"));
    let state = game.projection(View::Referee).unwrap();
    assert_eq!(state["P1"]["field"], json!(["source", "creature"]));
}
