use super::event_cemetery::{finish_checks, prepared};
use super::event_combat_life::{attack, combat, grant, initial, life, resolve};
use super::*;

#[test]
fn evolved_ruby_and_needle_dragonewt_damage_the_leader_before_actual_combat() {
    for (cards, keywords, damage) in [(RUBY_EVOLVED, true, 1_u8), (NEEDLE, false, 2_u8)] {
        for card in cards {
            let action = if keywords {
                grant(&[KeywordId::Storm, KeywordId::Ward])
            } else {
                life(PlayerRef::Controller {}, 0)
            };
            let mut game = prepared(&initial(card, "combat-high", "P1", "P1"), action);
            activate(&mut game, "P1");
            finish_checks(&mut game);
            attack(&mut game, "material", "P2.leader");
            resolve(&mut game, card, 1, true);
            assert_eq!(
                game.projection(View::Referee).unwrap()["P2"]["leader"]["life"],
                20_u8.checked_sub(damage).unwrap(),
                "the printed automatic damage precedes the battle"
            );
            combat(&mut game);
            assert_eq!(
                game.projection(View::Referee).unwrap()["P2"]["leader"]["life"],
                16_u8.checked_sub(damage).unwrap(),
                "the declared attack then deals its own four damage"
            );
        }
    }
}

fn resolve_attack_token(game: &mut Game, card: &str) {
    finish_checks(game);
    let question = game.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(options) = &question.domain else {
        panic!("printed token occurrence");
    };
    assert_eq!(
        options.len(),
        1_usize,
        "one attack creates one printed occurrence"
    );
    assert_eq!(
        options[0].card, card,
        "the attack retains its printed token provider"
    );
    let mut progress = game
        .answer_internal_card(
            question.actor,
            question.token,
            Answer::Pending(options[0].handle),
        )
        .unwrap();
    while let CardPlay::Awaiting(declaration) = progress {
        let InputDomain::TokenCapacity { choices } = &declaration.domain else {
            panic!("the single EX token has only a capacity question");
        };
        assert_eq!(
            choices.len(),
            1_usize,
            "the available EX space admits the complete single token"
        );
        progress = game
            .answer_internal_card(
                declaration.actor,
                declaration.token,
                Answer::TokenCapacity(0),
            )
            .unwrap();
    }
    assert!(
        matches!(progress, CardPlay::Resolved(_)),
        "the real token occurrence completes"
    );
    finish_checks(game);
}

#[test]
fn dark_elf_keeps_both_its_attack_token_and_repeated_combat_stand() {
    for card in DARKELF {
        let mut value = initial(card, "combat-low", "P1", "P2");
        value["players"]["P2"]["zones"]["field"][1]["state"] =
            json!({"entered_this_turn":false,"acted":true,"power":1_u8});
        let mut game = prepared(&value, life(PlayerRef::Controller {}, 0));
        let before = game.projection(View::Referee).unwrap()["P1"]["ex"]
            .as_array()
            .unwrap()
            .len();
        for n in 1_usize..=2 {
            attack(&mut game, "source", "material");
            resolve_attack_token(&mut game, card);
            assert_eq!(
                game.projection(View::Referee).unwrap()["P1"]["ex"]
                    .as_array()
                    .unwrap()
                    .len(),
                before.checked_add(n).unwrap(),
                "each actual attack creates one real Fairy Wisp in EX"
            );
            combat(&mut game);
            resolve(&mut game, card, 1, true);
            assert_eq!(
                game.projection(View::Referee).unwrap()["objects"]["source"]["acted"],
                false,
                "each real combat damage stands the surviving Dark Elf"
            );
        }
    }
}

#[test]
fn cheetah_heals_into_real_storm_and_can_then_attack_on_its_entry_turn() {
    for card in CHEETAH {
        let mut value = initial(card, "combat-high", "P1", "P1");
        value["players"]["P1"]["zones"]["field"][0]["state"]["entered_this_turn"] = json!(true);
        let mut game = prepared(&value, life(PlayerRef::Controller {}, 1));
        assert_eq!(
            game.internal_rule_action(
                &json!({"do":"attack","attacker":"source","target":"P2.leader"})
            )
            .unwrap()
            .outcome,
            "cannot-attack",
            "the newly entered source cannot attack before its printed grant"
        );
        activate(&mut game, "P1");
        finish_checks(&mut game);
        resolve(&mut game, card, 1, true);
        assert_eq!(
            game.projection(View::Referee).unwrap()["P1"]["leader"]["life"],
            11_u8,
            "the grant follows an actual one-point heal"
        );
        attack(&mut game, "source", "P2.leader");
        combat(&mut game);
        assert!(
            game.projection(View::Referee).unwrap()["P2"]["leader"]["life"]
                .as_u64()
                .unwrap()
                < 20,
            "Storm allows the actual attack to complete on the entry turn"
        );
    }
}

const RUBY_EVOLVED: &[&str] = &["BP03-099", "BP03-P28"];

const NEEDLE: &[&str] = &["BP07-063"];

const DARKELF: &[&str] = &["BP08-014"];

const CHEETAH: &[&str] = &["BP21-107"];
