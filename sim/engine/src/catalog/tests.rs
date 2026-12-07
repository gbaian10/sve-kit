use super::Catalog;
use serde_json::json;

fn token(number: &str, name: &str) -> serde_json::Value {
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
    ]
    .map(|card| card.to_string())
    .join("\n");
    let registry = json!({"format":1_u8,"kind":"keyword_registry","rule_names":{}}).to_string();
    let document = json!({"format":1_u8,"kind":"fixture_cards","cards":{
        "alpha":{"status":"complete"},
        "beta":{"status":"complete","rules_name":"Beta"},
        "shared-1":{"status":"complete","rules_name":"Shared"},
        "shared-2":{"status":"complete","rules_name":"Shared","token_template":true},
        "draft":{"status":"partial"}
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
}
