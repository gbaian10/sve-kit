use super::*;
use crate::rule_fixtures;
use std::sync::OnceLock;

fn header() -> Value {
    json!({"ub_activated":{"who":"self","holder":{"who":"self","zone":"field","kind":"follower","other":true}}})
}
fn tree(ub: bool, depart: bool, cost: u8) -> Value {
    let mut tree = fanfare::expanded::tree().clone();
    let mut entry = tree["cards"]["BP01-041"]["abilities"][0].clone();
    entry["line"] = json!(1_u8);
    entry["activate"] = json!({"cost":{"pp":cost},"do":if depart {
        json!([{"move":{"ref":{"who":"self","zone":"field","kind":"follower","other":true},"to":"cemetery"}}])
    } else { json!([]) }});
    if ub {
        entry["activate"]["ub"] = json!(true);
    }
    let mut observer = entry.clone();
    observer["line"] = json!(2_u8);
    observer.as_object_mut().unwrap().remove("activate");
    observer["auto"] = json!({"on":header(),"do":[{"life":{"who":"self","delta":1}}]});
    let meta = tree["cards"]["BP01-041"]["meta"].clone();
    let card = json!({"meta":meta,"abilities":[entry,observer]});
    tree["cards"] = json!({"unit-follower":card,"unit-amulet":card});
    tree
}
pub(super) fn title_catalog() -> Arc<Catalog> {
    static CATALOG: OnceLock<Arc<Catalog>> = OnceLock::new();
    Arc::clone(CATALOG.get_or_init(|| {
        let (snapshot, keywords, document) = catalog_documents(&json!("1"));
        let mut rows = snapshot
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .collect::<Vec<_>>();
        let mut follower = rows[1].clone();
        follower["number"] = json!("unit-other-follower");
        rows.push(follower);
        let mut equipment = rows[1].clone();
        equipment["number"] = json!("unit-equipment");
        equipment["faces"][0]["name"] = json!("unit-equipment");
        equipment["faces"][0]["card_type"] = json!("イクイップメント・トークン");
        equipment["faces"][0]["power"] = json!("-");
        equipment["faces"][0]["hp"] = json!("-");
        rows.push(equipment);
        let snapshot = rows
            .iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        let mut document: Value = serde_json::from_str(&document).unwrap();
        document["cards"]["unit-other-follower"] = document["cards"]["unit-follower"].clone();
        document["cards"]["unit-equipment"] = document["cards"]["unit-follower"].clone();
        let document = document.to_string();
        let snapshot = snapshot
            .lines()
            .map(|line| {
                let mut row: Value = serde_json::from_str(line).unwrap();
                row["faces"][0]["title"] = json!("UB test");
                row.to_string()
            })
            .collect::<Vec<_>>()
            .join("\n");
        let rules = rule_fixtures::rules(
            &snapshot,
            json!([rule_fixtures::title(
                "ub_test",
                "unit-follower",
                json!([{"kind":"ub_enabled"}])
            )]),
            json!([]),
        );
        Arc::new(
            rule_fixtures::catalog(
                &snapshot,
                &keywords,
                &[("unit.yaml".into(), document)],
                &rules.to_string(),
            )
            .unwrap(),
        )
    }))
}

pub(super) fn finish(game: &mut Game) {
    while game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
        game.resume_internal_card().unwrap();
    }
}

#[test]
fn an_explicit_ub_holder_alias_does_not_authorize_other_subject_events() {
    let mut input = tree(true, false, 0);
    for on in [
        json!({"enter_field":{"ref":"this"}}),
        json!({"phase":{"whose":"self","which":"end"}}),
    ] {
        input["cards"]["unit-follower"]["abilities"][1]["auto"] = json!({
            "on":on,"do":[{"buff":{"on":"this","power":1}}]
        });
        lowerer().lower(&input).unwrap();
        input["cards"]["unit-follower"]["abilities"][1]["auto"]["do"][0]["buff"]["on"] =
            json!({"event":"holder"});
        let error = lowerer().lower(&input).unwrap_err();
        assert_eq!(error.code, "unsupported_construct");
        assert!(
            error
                .path
                .starts_with("/cards/unit-follower/abilities/1/auto/do/0")
        );
    }
}
