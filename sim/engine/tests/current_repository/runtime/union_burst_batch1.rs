use super::*;
use std::{fs::read_to_string, path::PathBuf};
use sve_engine::game::internal::DecisionView;

struct Fixture {
    selection: SelectedEffects,
    programs: Vec<(String, WellFormedCardProgram)>,
}

fn fixture() -> &'static Fixture {
    static FIXTURE: OnceLock<Fixture> = OnceLock::new();
    FIXTURE.get_or_init(|| {
        let (mut snapshot, keywords, mut input) = inputs().clone();
        let rows: Vec<Value> = snapshot.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        let template = expanded::tree()["cards"]["synthetic-evolution"].clone();
        let mut tree = expanded::tree().clone();
        let mut loaded = Vec::new();
        for number in [
            "CP04-006",
            "CP04-010",
            "CP04-014",
            "CP04-020",
            "CP04-028",
            "CP04-050",
            "CP04-068",
            "CP04-082",
            "CP04-110",
            "CP04-117",
            "PCS01-005",
        ] {
            let form = rows.iter().find(|row| row["number"] == number).unwrap();
            let name = format!("ub-base-{number}");
            let face = json!({"name":form["faces"][0]["name"],"card_type":"フォロワー","card_class":"ニュートラル","cost":"1","power":"1","hp":"1","traits":[],"text":null,"sections":[]});
            add_card(&mut snapshot, &mut input, &name, &face);
            tree["cards"] = json!({name.clone():template.clone()});
            loaded.push((name.clone(), lowerer().lower(&tree).unwrap().remove(&name).unwrap()));
        }
        for (name, kind, power, hp) in [("ub-enemy", "フォロワー", "10", "20"), ("ub-amulet", "アミュレット", "-", "-")] {
            add_card(&mut snapshot, &mut input, name, &json!({"name":name,"card_type":kind,"card_class":"ニュートラル","cost":"1","power":power,"hp":hp,"traits":[],"text":null,"sections":[]}));
            loaded.push((name.into(), WellFormedCardProgram::check(CardProgram {abilities:vec![],card_play_costs:vec![]}).unwrap()));
        }
        let mut rules: Value = serde_saphyr::from_str(&read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../authored/rules/engine/index.yaml")).unwrap()).unwrap();
        rules["input"]["snapshot_sha256"] = json!(rule_fixtures::hash(snapshot.as_bytes()));
        let selected = repository::select_with_rules(&snapshot, &keywords, &input, &rules.to_string(),).unwrap();
        Fixture {selection: selected, programs: loaded}
    })
}
fn add_card(snapshot: &mut String, input: &mut Value, name: &str, face: &Value) {
    snapshot.push_str(&json!({"number":name,"faces":[face]}).to_string());
    snapshot.push('\n');
    input["documents"].as_array_mut().unwrap().push(json!([format!("{name}.yaml"),json!({"format":1_u8,"kind":"fixture_cards","cards":{name:{"status":"complete"}}}).to_string()]));
}
pub(super) fn position(card: &str, zone: &str) -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["construction"] = json!("title");
    initial["players"]["P1"]["title_code"] = json!("princess_connect_re_dive");
    initial["players"]["P1"]["leader"]["life"] = json!(10_u8);
    initial["players"]["P1"]["zones"][zone] = json!([{"id":"source","card":card}]);
    initial["players"]["P1"]["zones"]["deck"] = json!([{"id":"draw1","card":"BP01-037"},{"id":"draw2","card":"BP01-037"},{"id":"draw3","card":"BP01-037"}]);
    initial["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"ub-enemy"}]);
    initial
}
pub(super) fn build(initial: &Value) -> Game {
    let prepared = fixture();
    let mut game = Game::from_selected_effects(
        prepared.selection.clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "ub-batch",
    )
    .unwrap();
    for (card, program) in &prepared.programs {
        game.load_internal_card(card, program).unwrap();
    }
    game
}
pub(super) fn question(play: CardPlay) -> DecisionView {
    let CardPlay::Awaiting(question) = play else {
        panic!("expected question")
    };
    question
}
pub(super) fn finish(game: &mut Game, mut play: CardPlay) -> CardPlay {
    while let CardPlay::Awaiting(question) = play {
        let answer = match &question.domain {
            InputDomain::DiceReroll { .. } => panic!("unexpected fixture dice reroll"),
            InputDomain::WardEntry { .. } => Answer::WardEntry(false),
            InputDomain::OptionalCost => Answer::OptionalCost(true),
            InputDomain::Targets(domain) | InputDomain::CostMaterials(domain) => {
                let count = domain
                    .cardinality
                    .maximum
                    .unwrap_or(domain.cardinality.minimum)
                    .0
                    .min(u64::try_from(domain.members.len()).unwrap());
                let handles = domain
                    .members
                    .iter()
                    .take(usize::try_from(count).unwrap())
                    .map(|member| member.handle)
                    .collect();
                if matches!(question.domain, InputDomain::Targets(_)) {
                    Answer::Targets(handles)
                } else {
                    Answer::CostMaterials(handles)
                }
            }
            InputDomain::TokenCapacity { .. }
            | InputDomain::ResourceEntryPayment { .. }
            | InputDomain::DriveTrigger { .. }
            | InputDomain::Quick { .. }
            | InputDomain::BeforeDraw
            | InputDomain::Pending(_)
            | InputDomain::TriggerQuota(_)
            | InputDomain::Integer(_)
            | InputDomain::DeclareName(_)
            | InputDomain::Order(_)
            | InputDomain::DamageReplacements(_)
            | InputDomain::Search(_)
            | InputDomain::SearchPartition(_)
            | InputDomain::Distribution(_)
            | InputDomain::SearchReplacement
            | InputDomain::Abilities(_)
            | InputDomain::Modes { .. } => panic!("unexpected printed question"),
        };
        play = game
            .answer_internal_card(question.actor, question.token, answer)
            .unwrap();
    }
    play
}
pub(super) fn pending(game: &mut Game, card: &str) -> CardPlay {
    if game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
        game.resume_internal_card().unwrap();
    }
    let question = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &question.domain else {
        panic!("pending")
    };
    let option = options.iter().find(|option| option.card == card).unwrap();
    game.answer_internal_card(
        question.actor,
        question.token,
        Answer::Pending(option.handle),
    )
    .unwrap()
}
pub(super) fn enter(game: &mut Game) {
    let play = game
        .play_internal_card("source", PlayerId { seat: 1 })
        .unwrap();
    assert!(
        matches!(finish(game, play), CardPlay::Entered(_)),
        "the real follower enters before its pending fanfare"
    );
}
pub(super) fn activate(game: &mut Game, card: &str) -> CardPlay {
    let definition = fixture().selection.current[card]
        .program
        .card()
        .abilities
        .iter()
        .find(|a| a.node.kind == AbilityKind::Activated)
        .unwrap()
        .node
        .id;
    game.activate_internal_card("source", definition, PlayerId { seat: 1 })
        .unwrap()
}
pub(super) fn ub(result: &Activation) {
    assert_eq!(
        result
            .progress
            .facts
            .iter()
            .filter(|fact| matches!(
                fact,
                Fact::AbilityPlayed {
                    qualification: AbilityQualification::UnionBurst,
                    ..
                }
            ))
            .count(),
        1,
        "one proper ability play records exactly one UB qualification"
    );
}

fn keyword(game: &Game, expected: &str) {
    assert!(
        game.projection(View::Referee).unwrap()["objects"]["source"]["keywords"]
            .as_array()
            .unwrap()
            .contains(&json!(expected)),
        "the source retains its printed keyword"
    );
}

#[test]
fn akino_heals_and_draws_then_uses_hand_size_for_two_targets() {
    for card in ["CP04-094", "CP04-SL24"] {
        let mut initial = position(card, "hand");
        initial["players"]["P2"]["zones"]["field"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"enemy2","card":"ub-enemy"}));
        let mut game = build(&initial);
        enter(&mut game);
        let play = pending(&mut game, card);
        resolved(finish(&mut game, play));
        game.resume_internal_card().unwrap();
        let activation = activate(&mut game, card);
        ub(&resolved(finish(&mut game, activation)));
        keyword(&game, "守護");
        let state = game.projection(View::Referee).unwrap();
        assert_eq!(state["P1"]["leader"]["life"], 13_u8);
        assert_eq!(state["P1"]["hand"].as_array().unwrap().len(), 3);
        for enemy in ["enemy", "enemy2"] {
            assert_eq!(state["objects"][enemy]["damage"], 3_u8);
        }
    }
}
