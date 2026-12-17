use super::*;
use core::slice;
use std::sync::OnceLock;
use sve_engine::game::internal::InputDomain;
use sve_engine::game::player::Viewer;
use sve_engine::game::player::observation::Observation;
use sve_engine::game::player::observation::ObservedZone;

#[expect(
    clippy::panic,
    reason = "Unexpected intrinsic fixture shapes must fail the test."
)]
fn map_steps(nodes: &mut [Located<Node>], span: &SourceSpan, origin: &AbilitySource) {
    for step in nodes {
        step.source = span.clone();
        match &mut step.node {
            Node::Instruction { instruction } => instruction.source = origin.clone(),
            Node::Control {
                control: Control::EachObject { body, .. },
            } => map_steps(&mut body.steps, span, origin),
            Node::Control { .. } | Node::Capture { .. } | Node::Decision { .. } => {
                panic!("unexpected intrinsic projection")
            }
        }
    }
}

#[expect(
    clippy::panic,
    reason = "Unexpected intrinsic costs must fail the test."
)]
fn relabel(mut ability: Located<Ability>, card: &str, line: u64) -> Located<Ability> {
    let mut span = source(card);
    span.fragment = None;
    span.line = u32::try_from(line).unwrap();
    let printed = AbilityOrigin::Printed {
        face: FaceId("0".into()),
        line: Nat(line),
    };
    match &mut ability.node.source.origin {
        AbilityOrigin::Keyword { origin, .. } => **origin = printed,
        origin @ (AbilityOrigin::Printed { .. } | AbilityOrigin::Granted { .. }) => {
            *origin = printed;
        }
    }
    ability.source = span.clone();
    let origin = ability.node.source.clone();
    if let Some(play) = &mut ability.node.play {
        let CostSpec::Ordered { steps } = &mut play.costs else {
            panic!("intrinsic costs")
        };
        for step in steps {
            step.instruction.source = origin.clone();
        }
    }
    map_steps(
        &mut ability.node.body.as_mut().unwrap().steps,
        &span,
        &origin,
    );
    ability
}

pub(super) fn position(
    seat: u32,
    base: &WellFormedCardProgram,
    form: &WellFormedCardProgram,
) -> Game {
    position_with_decks(seat, base, form, false)
}

pub(super) fn position_with_decks(
    seat: u32,
    base: &WellFormedCardProgram,
    form: &WellFormedCardProgram,
    turn_decks: bool,
) -> Game {
    position_with_zones(seat, base, form, turn_decks, &Value::Null)
}

pub(super) fn position_with_zones(
    seat: u32,
    base: &WellFormedCardProgram,
    form: &WellFormedCardProgram,
    turn_decks: bool,
    zones: &Value,
) -> Game {
    named_position(seat, base, form, turn_decks, zones, &["unit-follower"])
}

pub(super) fn position_with_form_name(
    seat: u32,
    base: &WellFormedCardProgram,
    form: &WellFormedCardProgram,
    name: &str,
) -> Game {
    named_position(seat, base, form, false, &Value::Null, &[name])
}

pub(super) fn position_with_form_faces(
    seat: u32,
    base: &WellFormedCardProgram,
    form: &WellFormedCardProgram,
    names: &[&str],
) -> Game {
    named_position(seat, base, form, false, &Value::Null, names)
}

pub(super) fn documents_for_forms(form_names: &[&str]) -> (String, String, String) {
    let snapshot = [("unit-follower","フォロワー","1","2","3"),("unit-form","フォロワー・エボルヴ","-","4","5"),("unit-spell","スペル","1","-","-"),("unit-amulet","アミュレット","1","-","-"),("unit-other","スペル","2","-","-")]
        .iter().map(|(number,kind,cost,power,hp)| {
            let names = if *number == "unit-form" { form_names } else { slice::from_ref(number) };
            let faces = names.iter().map(|name| json!({"name":name,"card_class":"ニュートラル","card_type":kind,"cost":cost,"power":power,"hp":hp,"traits":[],"text":null,"sections":[]})).collect::<Vec<_>>();
            json!({"number":number,"faces":faces}).to_string()
        }).collect::<Vec<_>>().join("\n");
    let registry = json!({"format":1,"kind":"keyword_registry","rule_names":{}}).to_string();
    let document=json!({"format":1,"kind":"fixture_cards","cards":{
        "unit-follower":{"status":"complete"},"unit-form":{"status":"complete"},"unit-spell":{"status":"complete"},"unit-amulet":{"status":"complete"},"unit-other":{"status":"complete"}
    }}).to_string();
    (snapshot, registry, document)
}

fn named_position(
    seat: u32,
    base: &WellFormedCardProgram,
    form: &WellFormedCardProgram,
    turn_decks: bool,
    zones: &Value,
    form_names: &[&str],
) -> Game {
    let (snapshot, registry, document) = documents_for_forms(form_names);
    let catalog = Arc::new(
        Catalog::from_fixture_documents(
            &snapshot,
            &registry,
            &[("evolution.yaml".into(), document)],
        )
        .unwrap(),
    );
    position_with_catalog(catalog, seat, base, form, turn_decks, zones)
}

pub(super) fn position_with_catalog(
    catalog: Arc<Catalog>,
    seat: u32,
    base: &WellFormedCardProgram,
    form: &WellFormedCardProgram,
    turn_decks: bool,
    zones: &Value,
) -> Game {
    let actor = if seat == 1 { "P1" } else { "P2" };
    let mut initial = setup(
        seat,
        json!([{"id":"d","card":"unit-spell"},{"id":"d2","card":"unit-spell"},{"id":"d3","card":"unit-spell"}]),
    );
    initial["turn"]["active"] = json!(actor);
    initial["turn"]["elapsed_turns"][actor] = json!(7);
    initial["players"][actor]["sep"] = json!(1);
    initial["players"][actor]["zones"]["hand"] = json!([]);
    initial["players"][actor]["zones"]["field"] =
        json!([{"id":"s","card":"unit-follower"},{"id":"u","card":"unit-follower"}]);
    initial["players"][actor]["zones"]["evolve_deck"] = json!([{"id":"e","card":"unit-form"}]);
    if turn_decks {
        for player in ["P1", "P2"] {
            initial["players"][player]["zones"]["deck"] = json!(
                (0..3)
                    .map(|i| json!({"id":format!("{player}-d{i}"),"card":"unit-spell"}))
                    .collect::<Vec<_>>()
            );
        }
    }
    for player in ["P1", "P2"] {
        if let Some(zones) = zones[player].as_object() {
            initial["players"][player]["zones"]
                .as_object_mut()
                .unwrap()
                .extend(zones.clone());
        }
    }
    let mut game = Game::new(
        catalog,
        &initial,
        &Value::Null,
        &Value::Null,
        "evolution-seed",
    )
    .unwrap();
    game.load_internal_card("unit-follower", base).unwrap();
    game.load_internal_card("unit-form", form).unwrap();
    game.load_internal_card("unit-spell", &card(vec![]))
        .unwrap();
    game.load_internal_card("unit-amulet", &card(vec![]))
        .unwrap();
    game.load_internal_card("unit-other", &card(vec![]))
        .unwrap();
    game
}

// Schema compilation dominates these tests, so they share one immutable lowered fixture.
pub(super) fn programs() -> &'static (WellFormedCardProgram, WellFormedCardProgram) {
    static PROGRAMS: OnceLock<(WellFormedCardProgram, WellFormedCardProgram)> = OnceLock::new();
    PROGRAMS.get_or_init(lowered_programs)
}

fn lowered_programs() -> (WellFormedCardProgram, WellFormedCardProgram) {
    let lowered = lowerer().lower(fanfare::expanded::tree()).unwrap();
    let intrinsic = relabel(
        lowered["synthetic-evolution"].card().abilities[0].clone(),
        "unit-follower",
        1,
    );
    let sink = damage(
        8,
        RecipientSet::Objects {
            objects: zone(ZoneKind::Field, 80),
        },
        99,
    );
    let base = card(vec![
        intrinsic,
        ability(7, vec![draw(7, 0)]),
        ability(8, vec![sink]),
    ]);
    let mut evolved = relabel(
        lowered["BP20-R14"].card().abilities[0].clone(),
        "unit-form",
        1,
    );
    evolved.node.id = AbilityId(7);
    evolved.node.body.as_mut().unwrap().steps.extend([
        source_information::source_hit(
            10,
            source_information::source_read(
                &ObjectView::SourceInformation {},
                CharacteristicView::Original,
                None,
            ),
        ),
        source_information::source_hit(
            11,
            source_information::source_read(
                &ObjectView::SourceInformation {},
                CharacteristicView::Effective,
                Some(Stat::Attack),
            ),
        ),
    ]);
    map_steps(
        &mut evolved.node.body.as_mut().unwrap().steps,
        &evolved.source,
        &evolved.node.source,
    );
    let lastword = relabel(
        triggers::lastword(ability(
            8,
            vec![source_information::source_hit(12, Expr::Literal(Int(2)))],
        )),
        "unit-form",
        8,
    );
    (base, card(vec![evolved, lastword]))
}

fn assert_evolved_observation(
    before: &Observation,
    after: &Observation,
    actor: usize,
    state: EvolutionState,
) {
    let field_card = |observation: &Observation| {
        observation.players[actor]
            .zones
            .iter()
            .find(|zone| zone.kind == ObservedZone::Field)
            .unwrap()
            .cards[0]
            .card
            .clone()
    };
    let evolved = field_card(after);
    assert_eq!(
        evolved.handle,
        field_card(before).handle,
        "evolution must retain continuous identification"
    );
    assert_eq!(
        evolved.properties.card, "unit-form",
        "visible catalog identity must follow the evolution card"
    );
    assert_eq!(
        evolved.properties.state.unwrap().evolution,
        state,
        "observation must follow the authority evolution facet"
    );
}

#[test]
fn bp20_r14_evolve_draw_fragment_uses_new_print_instance_and_real_super_facet() {
    let (base, form) = programs();
    for seat in [1, 2] {
        let mut game = position(seat, base, form);
        let observations = [Viewer::P1, Viewer::P2].map(|viewer| game.observe(viewer).unwrap());
        let prior = resolved(
            game.activate_internal_card("s", AbilityId(7), PlayerId { seat })
                .unwrap(),
        );
        game.resume_internal_card().unwrap();
        let super_evolution = u64::from(seat == 2);
        let step=game.internal_rule_action(&json!({"do":"evolve","source":"s","evolve_card":"e","pay":{"pp":1,"ep":0,"sep":super_evolution},"kind":"forged-unused"})).unwrap();
        assert_eq!(step.outcome, "resolved");
        for before in &observations {
            let after = game.observe(before.viewer).unwrap();
            assert_evolved_observation(
                before,
                &after,
                usize::from(seat != 1),
                if seat == 1 {
                    EvolutionState::Evolved
                } else {
                    EvolutionState::SuperEvolved
                },
            );
        }
        assert!(
            step.events
                .iter()
                .any(|event| event["kind"] == "公開" && event["object"] == "e")
        );
        let question = game.internal_pending_choice().unwrap().unwrap();
        assert!(
            matches!(&question.domain,InputDomain::Pending(options) if options.len()==1 && options[0].card=="unit-form" && options[0].event.contains(if seat==1 {"Evolved"} else {"SuperEvolved"}))
        );
        let evolved = resolved(
            game.answer_internal_card(question.actor, question.token, Answer::Pending(1))
                .unwrap(),
        );
        assert_eq!(evolved.source.holder, prior.source.holder);
        assert_eq!(evolved.source.definition, prior.source.definition);
        assert_ne!(evolved.source.instance, prior.source.instance);
        assert_eq!(evolved.source.holder.generation, Generation(0));
        let opponent = if seat == 1 { "P2" } else { "P1" };
        let view = game.projection(View::Referee).unwrap();
        assert_eq!(view[opponent]["leader"]["life"], 15 - super_evolution);
        assert_eq!(
            view[if seat == 1 { "P1" } else { "P2" }]["pp"]["current"],
            1
        );
        assert!(
            evolved
                .progress
                .facts
                .iter()
                .any(|fact| matches!(fact, Fact::Draw(_)))
        );
        game.resume_internal_card().unwrap();
        resolved(
            game.activate_internal_card("u", AbilityId(8), PlayerId { seat })
                .unwrap(),
        );
        game.resume_internal_card().unwrap();
        let lastword = game.internal_pending_choice().unwrap().unwrap();
        let lastword = resolved(
            game.answer_internal_card(lastword.actor, lastword.token, Answer::Pending(1))
                .unwrap(),
        );
        assert_eq!(lastword.source.holder, evolved.source.holder);
        assert_eq!(lastword.source.definition, AbilityId(8));
        assert_eq!(
            game.projection(View::Referee).unwrap()[opponent]["leader"]["life"],
            13 - super_evolution
        );
        game.resume_internal_card().unwrap();
        assert!(game.internal_pending_choice().unwrap().is_none());
    }
}

#[test]
fn super_evolve_pending_is_kind_checked_and_controller_orders_both_facets() {
    let (base, _) = programs();
    let mut triggers = second::evolve_triggers().into_iter();
    let mut evolve = relabel(triggers.next().unwrap(), "unit-form", 1);
    evolve.node.id = AbilityId(1);
    let mut super_evolve = relabel(triggers.next().unwrap(), "unit-form", 2);
    super_evolve.node.id = AbilityId(2);
    let mut invalid = super_evolve.clone();
    let TriggerCondition::Event {
        pattern: EventPattern::Evolve { predicate, .. },
    } = &mut invalid.node.trigger.as_mut().unwrap().on
    else {
        panic!("evolve");
    };
    let Expr::Compute(and) = predicate else {
        panic!("and");
    };
    let Predicate::And { predicates } = and.as_mut() else {
        panic!("and");
    };
    *predicate = predicates[0].clone();
    WellFormedCardProgram::check(CardProgram {
        abilities: vec![invalid],
        card_play_costs: vec![],
    })
    .unwrap_err();
    let form = card(vec![evolve, super_evolve]);
    for super_payment in [0, 1] {
        let mut game = position(1, base, &form);
        game.internal_rule_action(&json!({"do":"evolve","source":"s","evolve_card":"e","pay":{"pp":1,"ep":0,"sep":super_payment}})).unwrap();
        let q = game.internal_pending_choice().unwrap().unwrap();
        assert!(
            matches!(&q.domain, InputDomain::Pending(options) if options.len() == if super_payment==1 {2} else {1})
        );
        let handle = if super_payment == 1 { 2 } else { 1 };
        let first = resolved(
            game.answer_internal_card(q.actor, q.token, Answer::Pending(handle))
                .unwrap(),
        );
        assert_eq!(first.source.definition, AbilityId(handle));
        assert_eq!(
            game.projection(View::Referee).unwrap()["P1"]["sep"],
            1 - super_payment
        );
        game.resume_internal_card().unwrap();
        if super_payment == 1 {
            let q = game.internal_pending_choice().unwrap().unwrap();
            assert!(matches!(&q.domain, InputDomain::Pending(options) if options.len()==1));
            game.answer_internal_card(q.actor, q.token, Answer::Pending(1))
                .unwrap();
            game.resume_internal_card().unwrap();
        }
        assert!(game.internal_pending_choice().unwrap().is_none());
    }
}

fn cemetery_condition() -> Value {
    json!({"cmp":{"left":{"count":{"who":"self","zone":"cemetery","orig_cost_eq":1}},"op":"ge","right":10}})
}

fn cemetery_program(condition: &Value) -> WellFormedCardProgram {
    let mut tree = fanfare::expanded::tree().clone();
    let abilities = &mut tree["cards"]["synthetic-evolution"]["abilities"];
    abilities[0]["evolve"] = json!({"cost":{"pp":1},"usable_if":condition});
    let mut ordinary = abilities[0].clone();
    ordinary["line"] = json!(2);
    ordinary["evolve"] = json!({"cost":{"pp":1}});
    abilities.as_array_mut().unwrap().push(ordinary);
    let lowered = lowerer().lower(&tree).unwrap();
    card(
        lowered["synthetic-evolution"]
            .card()
            .abilities
            .iter()
            .zip(1_u64..)
            .map(|(ability, line)| relabel(ability.clone(), "unit-follower", line))
            .collect(),
    )
}

#[test]
fn cemetery_evolution_lowering_rejects_hidden_filters_and_invalid_cost_syntax() {
    let mut cases = vec![];
    for (key, value) in [
        ("zone", json!("hand")),
        ("zone", json!("deck")),
        (
            "orig_cost_eq",
            json!({"resource":{"who":"self","kind":"pp"}}),
        ),
        ("cost_eq", json!(1)),
    ] {
        let mut condition = cemetery_condition();
        if key == "cost_eq" {
            condition["cmp"]["left"]["count"]
                .as_object_mut()
                .unwrap()
                .remove("orig_cost_eq");
        }
        condition["cmp"]["left"]["count"][key] = value;
        cases.push(condition);
    }
    for condition in cases {
        let mut tree = fanfare::expanded::tree().clone();
        tree["cards"]["synthetic-evolution"]["abilities"][0]["evolve"]["usable_if"] = condition;
        assert!(
            lowerer().lower(&tree).is_err(),
            "unimplemented queries must fail closed"
        );
    }
}

fn qualification_game() -> Game {
    Game::new(
        catalog(),
        &setup(1, json!([])),
        &Value::Null,
        &Value::Null,
        "qualification-admission",
    )
    .unwrap()
}

#[test]
fn cemetery_evolution_admission_rejects_filtered_private_zone_reads() {
    let base = cemetery_program(&cemetery_condition());
    qualification_game()
        .load_internal_card("unit-follower", &base)
        .unwrap();
    for hidden in [ZoneKind::Hand, ZoneKind::Deck] {
        let mut candidate = base.card().clone();
        let CostSpec::Ordered { steps } =
            &mut candidate.abilities[0].node.play.as_mut().unwrap().costs
        else {
            panic!("fixed costs")
        };
        let Expr::Compute(operation) = &mut steps[0]
            .instruction
            .precondition
            .as_mut()
            .unwrap()
            .predicate
        else {
            panic!("comparison")
        };
        let Predicate::CompareInt {
            left: Expr::Compute(count),
            ..
        } = operation.as_mut()
        else {
            panic!("count comparison")
        };
        let IntOperation::FromNat {
            value: Expr::Live(read),
        } = count.as_mut()
        else {
            panic!("count conversion")
        };
        let NatRead::ZoneCount {
            selector: Selector::Zone { zone, .. },
        } = read.as_mut()
        else {
            panic!("public selector")
        };
        *zone = hidden;
        assert_cemetery_qualification_rejected(candidate);
    }
}

fn assert_cemetery_qualification_rejected(candidate: CardProgram) {
    let checked = WellFormedCardProgram::check(candidate).unwrap();
    let mut game = qualification_game();
    let before = game.projection(View::Referee).unwrap();
    assert!(
        game.load_internal_card("unit-follower", &checked).is_err(),
        "only the exact public original-cost prerequisite is admitted"
    );
    assert_eq!(
        game.projection(View::Referee).unwrap(),
        before,
        "rejected admission does not alter the game"
    );
}

fn conditional_evolution(query: &Value) -> WellFormedCardProgram {
    let mut tree = fanfare::expanded::tree().clone();
    tree["cards"]["synthetic-evolution"]["abilities"][0]["evolve"] =
        json!({"cost":{"pp":0},"usable_if":{"exists":query}});
    let lowered = lowerer().lower(&tree).unwrap();
    card(vec![relabel(
        lowered["synthetic-evolution"].card().abilities[0].clone(),
        "unit-follower",
        1,
    )])
}

#[test]
fn commander_evolution_qualification_rejects_hidden_zones() {
    for zone in ["hand", "deck"] {
        let query = json!({"who":"self","zone":zone,"trait":"指揮官"});
        let mut tree = fanfare::expanded::tree().clone();
        tree["cards"]["synthetic-evolution"]["abilities"][0]["evolve"]["usable_if"] =
            json!({"exists":query});
        assert!(
            lowerer().lower(&tree).is_err(),
            "an intrinsic qualification cannot inspect private filtered cards"
        );
    }
}

#[test]
fn commander_evolution_admission_rejects_a_guard_on_the_payment_instruction() {
    let mut candidate =
        conditional_evolution(&json!({"who":"self","zone":"field","kind":"follower"}))
            .card()
            .clone();
    let CostSpec::Ordered { steps } = &mut candidate.abilities[0].node.play.as_mut().unwrap().costs
    else {
        panic!("fixed ordered costs");
    };
    let mut guard = steps[0].instruction.precondition.take().unwrap();
    guard.protects = steps[1].instruction.id;
    steps[1].instruction.precondition = Some(guard);
    assert!(
        WellFormedCardProgram::check(candidate).is_err(),
        "a guard on payment cannot be silently ignored or turn a required cost into an optional one"
    );
}

#[test]
fn entry_origin_evolution_rejects_unknown_zones_and_event_subjects_without_an_event() {
    for condition in [
        json!({"entered_from":{"ref":"this","from":"banish"}}),
        json!({"entered_from":{"ref":"this","from":"hand"}}),
        json!({"entered_from":{"ref":"this","from":"deck"}}),
        json!({"entered_from":{"ref":"it","from":"cemetery"}}),
    ] {
        let mut tree = fanfare::expanded::tree().clone();
        tree["cards"]["synthetic-evolution"]["abilities"][0]["evolve"]["usable_if"] = condition;
        lowerer().lower(&tree).unwrap_err();
    }
    for zone in [
        ZoneKind::Hand,
        ZoneKind::Deck,
        ZoneKind::Ex,
        ZoneKind::Evolve,
    ] {
        let mut candidate =
            cemetery_program(&json!({"entered_from":{"ref":"this","from":"cemetery"}}))
                .card()
                .clone();
        let CostSpec::Ordered { steps } =
            &mut candidate.abilities[0].node.play.as_mut().unwrap().costs
        else {
            panic!("ordered evolution cost")
        };
        let predicate = &mut steps[0]
            .instruction
            .precondition
            .as_mut()
            .unwrap()
            .predicate;
        *predicate = Expr::Live(Box::new(BoolRead::FieldEntryOrigin {
            object: ObjectOperand::SourceHolder {},
            zone,
        }));
        assert_cemetery_qualification_rejected(candidate);
    }
}
