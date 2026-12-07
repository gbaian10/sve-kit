use super::Catalog;
use crate::game::{Game, View};
use alloc::sync::Arc;
use serde_json::{Value, json};

fn token(number: &str, name: &str) -> Value {
    json!({"number":number,"faces":[{"name":name,"card_class":"ニュートラル","card_type":"フォロワー・トークン","cost":"1","power":"1","hp":"1","traits":[],"text":null,"sections":[]}]})
}

#[test]
fn a_token_template_is_found_by_its_rules_name_or_its_printed_name() {
    let snapshot = [
        token("alpha", "Alpha"),
        token("beta", "Beta Print"),
        token("shared-1", "Shared One"),
        token("shared-2", "Shared Two"),
        token("draft", "Draft"),
        token("ambiguous-1", "Ambiguous Print"),
        token("ambiguous-2", "Ambiguous Print"),
    ]
    .map(|card| card.to_string())
    .join("\n");
    let registry = json!({"format":1_u8,"kind":"keyword_registry","rule_names":{}}).to_string();
    let document = json!({"format":1_u8,"kind":"fixture_cards","cards":{
        "alpha":{"status":"complete"},
        "beta":{"status":"complete","rules_name":"Beta"},
        "shared-1":{"status":"complete","rules_name":"Shared"},
        "shared-2":{"status":"complete","rules_name":"Shared","token_template":true},
        "draft":{"status":"partial"},
        "ambiguous-1":{"status":"complete","rules_name":"First"},
        "ambiguous-2":{"status":"complete","rules_name":"Second"}
    }})
    .to_string();
    let catalog =
        Catalog::from_fixture_documents(&snapshot, &registry, &[("tokens.yaml".into(), document)])
            .unwrap();

    assert_eq!(catalog.token_print("Alpha").unwrap(), "alpha");
    assert_eq!(catalog.token_print("Beta").unwrap(), "beta");
    assert_eq!(catalog.token_print("Beta Print").unwrap(), "beta");
    assert_eq!(catalog.token_print("Shared One").unwrap(), "shared-1");
    assert_eq!(catalog.token_print("Shared").unwrap(), "shared-2");
    assert_eq!(
        catalog.token_print("Draft").unwrap_err().to_string(),
        "unsupported: partial card program: draft"
    );
    assert_eq!(
        catalog.token_print("Gamma").unwrap_err().to_string(),
        "unsupported: no authored token template: Gamma"
    );
    assert_eq!(
        catalog
            .token_print("Ambiguous Print")
            .unwrap_err()
            .to_string(),
        "unsupported: no authored token template: Ambiguous Print"
    );
}

#[test]
fn a_restored_catalog_uses_the_printing_key_for_the_rules_name() {
    let snapshot = token("beta", "Beta Print").to_string();
    let registry = json!({"format":1_u8,"kind":"keyword_registry","rule_names":{}}).to_string();
    let document = json!({"format":1_u8,"kind":"fixture_cards","cards":{
        "beta":{"status":"complete","rules_name":"Beta Rules"}
    }})
    .to_string();
    let catalog =
        Catalog::from_fixture_documents(&snapshot, &registry, &[("tokens.yaml".into(), document)])
            .unwrap();
    let mut saved = serde_json::to_value(catalog).unwrap();
    saved["cards"]["beta"]["number"] = json!("embedded-printing");
    let restored = serde_json::from_value(saved).unwrap();
    let position = json!({"history":"none","turn":{"active":"P1","first_player":"P1","phase":"main"},
        "players":{"P1":{"zones":{"hand":[{"id":"token","card":"beta"}]}}}});
    let game = Game::new(
        Arc::new(restored),
        &position,
        &Value::Null,
        &Value::Null,
        "save",
    )
    .unwrap();
    assert_eq!(
        game.query(View::Referee, "objects.token.name").unwrap(),
        Some(json!("Beta Rules"))
    );
}
