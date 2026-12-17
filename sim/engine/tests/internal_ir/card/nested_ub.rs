use super::*;
use sve_engine::EngineFailure;
use sve_engine::game::internal::{DecisionView, InputDomain};

#[derive(Clone, Copy)]
enum Case {
    Variable,
    HeaderPayment,
    Granted,
    Silenced,
    Limited,
}

fn life(n: u8) -> Value {
    json!({"life":{"who":"self","delta":n}})
}

fn tree(case: Case) -> Value {
    let mut tree = fanfare::expanded::tree().clone();
    let prototype = tree["cards"]["BP01-041"].clone();
    let mut parent = prototype["abilities"][0].clone();
    let mut child = parent.clone();
    let mut steps = vec![life(1)];
    steps.extend([json!({"play_ability":{"of":"friend","ability":{"ub":true,"n":1},"cost_policy":"waive_original"}}), life(10)]);
    parent["activate"] = json!({"cost":{"pp":1},"targets":[{"bind":"friend","from":{"who":"self","zone":"field","kind":"follower","other":true},"n":1}],"do":steps});
    child["line"] = json!(5);
    child["activate"] =
        json!({"ub":true,"cost":{"steps":[{"pp":9},{"act_self":true}]},"do":[life(2)]});
    match case {
        Case::Variable => {
            child["activate"] = json!({"ub":true,"x":{},"cost":{"steps":[{"pp":"x"},{"act_self":true}]},"do":[{"life":{"who":"self","delta":"x"}}]});
        }
        Case::HeaderPayment => {
            child.as_object_mut().unwrap().remove("activate");
            child["fanfare"] = json!({"ub":true,"optional_cost":{"act":{"sel":{"who":"self","zone":"field","kind":"follower","orig_cost_eq":99},"n":1},"result":"payment"},"do":[{"if":{"cond":{"paid":{"receipt":"payment"}},"then":[life(2)]}}]});
        }
        Case::Limited => {
            child["activate"]["per_turn"] = json!(1);
            child["activate"]["cost"] = json!({"steps":[{"pp":1},{"act_self":true}]});
        }
        Case::Granted | Case::Silenced => {}
    }
    let mut outer = prototype.clone();
    outer["abilities"] = json!([parent]);
    let mut inner = prototype;
    inner["abilities"] = json!([child]);
    tree["cards"] = json!({"unit-other-follower":outer,"unit-follower":inner});
    if matches!(case, Case::Granted | Case::Silenced) {
        let mut provider = tree["cards"]["unit-other-follower"].clone();
        let mut aura = provider["abilities"][0].clone();
        aura.as_object_mut().unwrap().remove("activate");
        aura["static"] = json!({"zone":"equipment","effects":[{"grant":{"on":"host","abilities":[{"activate":{"ub":true,"cost":{"steps":[{"pp":9},{"act_self":true}]},"do":[life(4)]}}]}}]});
        provider["abilities"] = json!([aura]);
        tree["cards"]["unit-equipment"] = provider;
    }

    tree
}

fn build(case: Case, title: bool) -> (Game, AbilityId, AbilityId) {
    let programs = lowerer().lower(&tree(case)).unwrap();
    let mut initial = setup(1, json!([]));
    initial["players"]["P1"]["pp"] = json!({"current":10,"max":10});
    initial["players"]["P1"]["zones"]["hand"] = json!([]);
    initial["players"]["P1"]["zones"]["field"] =
        json!([{"id":"parent","card":"unit-other-follower"},{"id":"child","card":"unit-follower"}]);
    initial["players"]["P2"]["zones"]["field"] = json!([]);
    if matches!(case, Case::Granted | Case::Silenced) {
        initial["players"]["P1"]["zones"]["equipment"] =
            json!([{"id":"equipment","card":"unit-equipment","state":{"equipped_to":"child"}}]);
    }
    if matches!(case, Case::Silenced) {
        initial["players"]["P1"]["zones"]["field"][1]["state"] = json!({"silenced":true});
    }
    if title {
        initial["players"]["P1"]["construction"] = json!("title");
        initial["players"]["P1"]["title_code"] = json!("ub_test");
    }
    let mut game = Game::new(
        event_ability::title_catalog(),
        &initial,
        &Value::Null,
        &Value::Null,
        "nested-ub",
    )
    .unwrap();
    for (number, program) in &programs {
        game.load_internal_card(number, program).unwrap();
    }
    let parent = programs["unit-other-follower"].card().abilities[0].node.id;
    let child = programs["unit-follower"].card().abilities[0].node.id;
    (game, parent, child)
}

fn awaiting(play: CardPlay) -> DecisionView {
    let CardPlay::Awaiting(question) = play else {
        panic!("expected a question");
    };
    question
}

fn target(game: &mut Game, parent: AbilityId) -> CardPlay {
    let question = awaiting(
        game.activate_internal_card("parent", parent, PlayerId { seat: 1 })
            .unwrap(),
    );
    let InputDomain::Targets(options) = &question.domain else {
        panic!("formal follower target");
    };
    assert_eq!(
        options.members.len(),
        1,
        "only the other own follower is a formal target"
    );
    game.answer_internal_card(question.actor, question.token, Answer::Targets(vec![0]))
        .unwrap()
}

fn select(game: &mut Game, parent: AbilityId, granted: bool) -> CardPlay {
    let question = awaiting(target(game, parent));
    let InputDomain::Abilities(options) = &question.domain else {
        panic!("effective UB abilities");
    };
    assert_eq!(
        options.len(),
        if granted { 2 } else { 1 },
        "effective choices include the printed UB and any installed UB"
    );
    let option = options
        .iter()
        .find(|option| (option.source_card == "unit-equipment") == granted)
        .unwrap();
    game.answer_internal_card(
        question.actor,
        question.token,
        Answer::Ability(option.handle),
    )
    .unwrap()
}

fn state(game: &Game, pp: u8, life: u8, ub: u8) {
    let state = game.projection(View::Referee).unwrap();
    assert_eq!(
        state["P1"]["pp"]["current"], pp,
        "only costs authorized by this play are paid"
    );
    assert_eq!(
        state["P1"]["leader"]["life"], life,
        "both nested and resumed bodies have their expected effects"
    );
    assert_eq!(
        state["semantic_state"]["counters_this_turn"]["P1"]["ub_activated"], ub,
        "only committed UB plays contribute to this turn's history"
    );
}

#[test]
fn original_head_materials_are_absent_but_its_paid_branch_is_authorized() {
    let (mut game, parent, _) = build(Case::HeaderPayment, true);
    resolved(select(&mut game, parent, false));
    state(&game, 9, 33, 1);
}

#[test]
fn waived_play_still_requires_title_validity_and_an_effective_ability() {
    let (mut disabled, parent, _) = build(Case::Granted, false);
    resolved(target(&mut disabled, parent));
    state(&disabled, 9, 31, 0);
    let (mut silenced, parent, _) = build(Case::Silenced, true);
    resolved(target(&mut silenced, parent));
    state(&silenced, 9, 31, 0);
}

#[test]
fn authorized_ub_remains_eligible_after_normal_quota_use_and_records_every_effect_play() {
    let (mut game, parent, child) = build(Case::Limited, true);
    resolved(
        game.activate_internal_card("child", child, PlayerId { seat: 1 })
            .unwrap(),
    );
    state(&game, 9, 22, 1);
    event_ability::finish(&mut game);
    resolved(select(&mut game, parent, false));
    state(&game, 8, 35, 2);
    event_ability::finish(&mut game);
    resolved(select(&mut game, parent, false));
    state(&game, 7, 48, 3);
}

#[test]
fn an_effect_play_counts_for_normal_quota_without_limiting_its_effect_authorization() {
    let (mut game, parent, child) = build(Case::Limited, true);
    resolved(select(&mut game, parent, false));
    state(&game, 9, 33, 1);
    event_ability::finish(&mut game);
    let before = game.projection(View::Referee).unwrap();
    assert_eq!(
        before["objects"]["child"]["acted"], false,
        "waived original Act has not been paid"
    );
    let error = game
        .activate_internal_card("child", child, PlayerId { seat: 1 })
        .unwrap_err();
    assert!(
        matches!(error, EngineFailure::IllegalPlay(message) if message == "activated ability quota exhausted"),
        "normal play must be refused by the per-ability usage limit"
    );
    assert_eq!(
        game.projection(View::Referee).unwrap(),
        before,
        "normal refusal cannot consume resources or mutate the field"
    );
    resolved(select(&mut game, parent, false));
    state(&game, 8, 46, 2);
}

#[test]
fn x_pp_waived_original_cost_seeds_zero_without_asking_or_spending_pp() {
    let (mut game, parent, _) = build(Case::Variable, true);
    resolved(select(&mut game, parent, false));
    state(&game, 9, 31, 1);
    assert_eq!(
        game.projection(View::Referee).unwrap()["objects"]["child"]["acted"],
        false,
        "waiving the original X cost also waives its source posture fee"
    );
}
