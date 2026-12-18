use super::*;

#[test]
fn static_grants_reject_keywords_without_a_runtime_consumer() {
    let input = &inputs().2;
    let source = input["authors"]
        .as_array()
        .unwrap()
        .iter()
        .find(|author| author["input"]["card_no"] == "BP16-073")
        .unwrap();
    let mut candidate = source["input"].clone();
    let card = &mut candidate["tree"]["cards"]["BP16-073"];
    let abilities = if card["abilities"].is_array() {
        &mut card["abilities"]
    } else {
        &mut card["faces"]
            .as_object_mut()
            .unwrap()
            .values_mut()
            .next()
            .unwrap()["abilities"]
    };
    abilities[1]["static"]["effects"][0]["grant"]["keywords"] = json!(["single_drive"]);
    match lowerer().lower_current(&candidate) {
        Err(error) => assert_eq!(error.code, "unsupported_construct"),
        Ok(_) => panic!("an unsupported static keyword was admitted"),
    }
}
