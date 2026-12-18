use super::*;
use std::env::var_os;
use std::fs::read_to_string;
use sve_engine::game::internal::InputDomain;

#[path = "../../support/expanded.rs"]
pub(super) mod expanded;

fn pending(game: &mut Game) -> Result<CardPlay, sve_engine::EngineFailure> {
    let question = game
        .internal_pending_choice()?
        .ok_or_else(|| sve_engine::EngineFailure::Invalid("no pending occurrence".into()))?;
    game.answer_internal_card(question.actor, question.token, Answer::Pending(1))
}

fn position(seat: u32, program: &WellFormedCardProgram) -> Game {
    position_for_card(seat, program, "BP01-118", 2)
}

pub(super) fn position_for_card(
    seat: u32,
    program: &WellFormedCardProgram,
    card_no: &str,
    pp: i64,
) -> Game {
    let mut game = fragment_position(seat, card_no, pp, json!([]));
    game.load_internal_card(card_no, program).unwrap();
    game
}

pub(super) fn fragment_position(seat: u32, card_no: &str, pp: i64, deck: Value) -> Game {
    let (catalog, initial) = fragment_setup(seat, card_no, pp, deck);
    Game::new(
        catalog,
        &initial,
        &Value::Null,
        &Value::Null,
        "fanfare-seed",
    )
    .unwrap()
}

pub(super) fn fragment_setup(
    seat: u32,
    card_no: &str,
    pp: i64,
    deck: Value,
) -> (Arc<Catalog>, Value) {
    let snapshot = read_to_string(var_os("SVE_TEST_SNAPSHOT").unwrap()).unwrap();
    let registry = json!({"format":1,"kind":"keyword_registry","rule_names":{}}).to_string();
    let mut effects = json!({"format":1,"kind":"fixture_cards","cards":{
        (card_no):{"status":"complete"}
    }});
    for card in deck.as_array().unwrap() {
        effects["cards"][card["card"].as_str().unwrap()] = json!({"status":"complete"});
    }
    let effects = effects.to_string();
    let catalog = Arc::new(
        Catalog::from_fixture_documents(&snapshot, &registry, &[("candidate".into(), effects)])
            .unwrap(),
    );
    let actor = if seat == 1 { "P1" } else { "P2" };
    let opponent = if seat == 1 { "P2" } else { "P1" };
    let mut initial = setup(seat, deck);
    initial["turn"]["active"] = json!(actor);
    initial["players"][actor]["pp"] = json!({"current":pp,"max":pp});
    initial["players"][actor]["zones"]["hand"] = json!([{"id":"s","card":card_no}]);
    initial["players"][opponent]["zones"]["field"] = json!([]);
    (catalog, initial)
}

#[test]
fn whole_card_observed_order_preserves_keyword_and_pending_authority() {
    let mut tree = expanded::tree().clone();
    // Synthetic body: source qualification is deliberately outside this runtime regression.
    tree["cards"]["BP03-002"]["abilities"][0]["fanfare"]["do"] = json!([
        {"look":{"top":{"who":"self","n":3},"bind":"seen"}},
        {"look":{"top":{"who":"self","n":1},"bind":"take"}},
        {"move":{"ref":{"in":"take"},"to":"ex","result":"moved"}},
        {"move":{"ref":{"in":"seen","except":{"in":{"objects_of":"moved","view":"before"}}},"to":"deck","position":"bottom","order":"chooser"}}
    ]);
    let cards = lowerer().lower(&tree).unwrap();
    let program = &cards["BP03-002"];
    let mut game = fragment_position(
        1,
        "BP03-002",
        5,
        json!([
            {"id":"d0","card":"BP03-009"},
            {"id":"d1","card":"BP03-009"},
            {"id":"d2","card":"BP03-009"},
            {"id":"d3","card":"BP03-009"}
        ]),
    );
    game.load_internal_card("BP03-002", program).unwrap();
    game.load_internal_card("BP03-009", &card(vec![])).unwrap();
    game.play_internal_card("s", PlayerId { seat: 1 }).unwrap();
    let CardPlay::Awaiting(question) = pending(&mut game).unwrap() else {
        panic!("order question");
    };
    assert!(matches!(question.domain, InputDomain::Order(_)));
    assert!(game.internal_decision(View::P2).is_none());
    let before = exact_authority(&game);
    game.answer_internal_card(question.actor, question.token, Answer::Order(vec![0, 0]))
        .unwrap_err();
    assert_eq!(exact_authority(&game), before);
    let result = resolved(
        game.answer_internal_card(question.actor, question.token, Answer::Order(vec![1, 0]))
            .unwrap(),
    );
    assert!(result.progress.complete);
    assert_eq!(
        result.source.definition,
        program.card().abilities[0].node.id
    );
    let view = game.projection(View::Referee).unwrap();
    assert_eq!(view["P1"]["pp"]["current"], 0);
    assert_eq!(view["P1"]["ex"], json!(["d0"]));
    assert_eq!(view["P1"]["deck"], json!(["d3", "d2", "d1"]));
    assert!(
        !result
            .progress
            .facts
            .iter()
            .any(|fact| matches!(fact, Fact::Shuffled { .. }))
    );
    assert_eq!(game.internal_card_stage(), Some(ResumeStage::CheckTiming));
    game.resume_internal_card().unwrap();

    let mut foreign = program.card().clone();
    foreign.abilities[0].source.fragment = Some("foreign".into());
    let foreign = WellFormedCardProgram::check(foreign).unwrap();
    let mut fresh = fragment_position(1, "BP03-002", 5, json!([]));
    let before = exact_authority(&fresh);
    assert!(
        matches!(fresh.load_internal_card("BP03-002", &foreign), Err(sve_engine::EngineFailure::Invalid(message)) if message.contains("instruction source evidence mapping mismatch"))
    );
    assert_eq!(exact_authority(&fresh), before);
}

#[test]
fn failed_fanfare_keeps_paid_card_and_pending_producer_without_partial_damage() {
    let cards = lowerer().lower(expanded::tree()).unwrap();
    let mut program = cards["BP01-118"].card().clone();
    let ability = &mut program.abilities[0];
    let Node::Instruction { instruction } = &mut ability.node.body.as_mut().unwrap().steps[0].node
    else {
        panic!("damage instruction");
    };
    let Action::Damage { amount, .. } = &mut instruction.action else {
        panic!("damage");
    };
    *amount = DamageAmount::Uniform {
        amount: Expr::Compute(Box::new(IntOperation::Arithmetic {
            operation: Arithmetic::Add,
            arguments: vec![Expr::Literal(Int(i64::MAX)), Expr::Literal(Int(1))],
        })),
    };
    let program = WellFormedCardProgram::check(program).unwrap();
    let mut game = position(1, &program);
    // An otherwise valid synthetic body still cannot bypass the loaded fanfare producer.
    game.execute_internal(&checked(vec![]), &source("synthetic"), context(1))
        .unwrap_err();
    game.play_internal_card("s", PlayerId { seat: 1 }).unwrap();
    game.internal_pending_choice().unwrap().unwrap();
    let before = exact_authority(&game);
    let views = [View::P1, View::P2, View::Referee].map(|view| game.projection(view).unwrap());
    pending(&mut game).unwrap_err();
    assert_eq!(before, exact_authority(&game));
    assert_eq!(
        views,
        [View::P1, View::P2, View::Referee].map(|view| game.projection(view).unwrap())
    );
    assert_eq!(game.internal_card_stage(), Some(ResumeStage::Pending));
}

#[test]
fn explicit_no_effect_fanfare_is_played_and_resolves_without_actions() {
    let mut tree = expanded::tree().clone();
    tree["cards"]["BP01-118"]["abilities"][0]["fanfare"] = json!({"no_effect":true});
    let cards = lowerer().lower(&tree).unwrap();
    let program = &cards["BP01-118"];
    let mut game = position(1, program);
    let CardPlay::Entered(_) = game.play_internal_card("s", PlayerId { seat: 1 }).unwrap() else {
        panic!("follower entry");
    };
    assert_eq!(game.internal_card_stage(), Some(ResumeStage::Pending));
    let state = game.projection(View::Referee).unwrap();
    let fired = resolved(pending(&mut game).unwrap());
    assert!(fired.progress.complete);
    assert!(fired.progress.receipts.is_empty());
    assert!(matches!(
        fired.progress.facts.as_slice(),
        [Fact::AbilityPlayed { source: played, .. }, Fact::AbilityResolved { source: resolved, .. }]
            if *played == fired.source && *resolved == fired.source
    ));
    let after = game.projection(View::Referee).unwrap();
    assert_eq!(state["P1"], after["P1"]);
    assert_eq!(state["P2"], after["P2"]);
    assert_eq!(state["objects"], after["objects"]);
    game.resume_internal_card().unwrap();
    assert_eq!(game.internal_card_stage(), None);
}
