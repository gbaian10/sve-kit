use super::union_burst_batch1::{pending, ub};
use super::*;

pub(super) fn aliases(representative: &str) -> Vec<String> {
    let selected = selection();
    let identity = &selected.current[representative].card_id;
    selected
        .current
        .iter()
        .filter(|(_, card)| &card.card_id == identity)
        .map(|(printing, _)| printing.clone())
        .collect()
}
fn position(card: &str) -> Value {
    let mut initial = draw_position();
    initial["players"]["P1"]["zones"]["hand"] = json!([]);
    initial["players"]["P1"]["zones"]["field"] = json!([{"id":"source","card":card}]);
    initial["players"]["P2"]["zones"]["field"] =
        json!([{"id":"enemy","card":"BP01-040","state":{"hp":50_u8,"max_hp":50_u8}}]);
    for seat in ["P1", "P2"] {
        initial["players"][seat]["zones"]["deck"] = json!(
            (0_u8..8)
                .map(|n| json!({"id":format!("{seat}-draw{n}"),"card":"CP04-071"}))
                .collect::<Vec<_>>()
        );
    }
    initial
}
pub(super) fn princess(initial: &mut Value) {
    initial["players"]["P1"]["construction"] = json!("title");
    initial["players"]["P1"]["title_code"] = json!("princess_connect_re_dive");
    initial["players"]["P1"]["leader"]["life"] = json!(6_u8);
}
pub(super) fn game(initial: &Value) -> Game {
    Game::from_selected_effects(
        selection().clone(),
        initial,
        &Value::Null,
        &Value::Null,
        "final-light",
    )
    .unwrap()
}
pub(super) fn checks(game: &mut Game) {
    while game.internal_card_stage() == Some(ResumeStage::CheckTiming) {
        game.resume_internal_card().unwrap();
    }
}
fn finish(game: &mut Game, mut play: CardPlay, mode: u64) -> CardPlay {
    while let CardPlay::Awaiting(question) = play {
        let answer = match &question.domain {
            InputDomain::OptionalCost => Answer::OptionalCost(false),
            InputDomain::WardEntry { .. } => Answer::WardEntry(false),
            InputDomain::Quick { .. } => Answer::Quick(None),
            InputDomain::Modes { modes, .. } => {
                let chosen = if mode == 0 {
                    *modes.first().unwrap()
                } else {
                    ModeId(mode)
                };
                assert!(
                    modes.contains(&chosen),
                    "the printed mode must remain available to this instance"
                );
                Answer::Modes(vec![chosen])
            }
            InputDomain::Targets(domain) | InputDomain::CostMaterials(domain) => {
                let count = usize::try_from(
                    domain
                        .cardinality
                        .maximum
                        .unwrap_or(domain.cardinality.minimum)
                        .0,
                )
                .unwrap()
                .min(domain.members.len());
                let handles = domain
                    .members
                    .iter()
                    .take(count)
                    .map(|member| member.handle)
                    .collect();
                if matches!(&question.domain, InputDomain::Targets(_)) {
                    Answer::Targets(handles)
                } else {
                    Answer::CostMaterials(handles)
                }
            }
            _ => panic!("unexpected final-light input"),
        };
        play = game
            .answer_internal_card(question.actor, question.token, answer)
            .unwrap();
    }
    play
}
fn terminal(play: &CardPlay) {
    assert!(
        matches!(
            play,
            CardPlay::Resolved(_)
                | CardPlay::Entered(_)
                | CardPlay::Cancelled
                | CardPlay::Continued(_)
        ),
        "every phase or optional occurrence must finish"
    );
}
fn settle(game: &mut Game, mode: u64) {
    loop {
        checks(game);
        let Some(question) = game.internal_pending_choice().unwrap() else {
            break;
        };
        let InputDomain::Pending(options) = &question.domain else {
            panic!("pending");
        };
        let play = game
            .answer_internal_card(
                question.actor,
                question.token,
                Answer::Pending(options[0].handle),
            )
            .unwrap();
        terminal(&finish(game, play, mode));
    }
}
fn activated(game: &mut Game, source: &str, card: &str) -> CardPlay {
    let id = selection().current[card]
        .program
        .card()
        .abilities
        .iter()
        .find(|entry| entry.node.kind == AbilityKind::Activated)
        .unwrap()
        .node
        .id;
    game.activate_internal_card(source, id, PlayerId { seat: 1 })
        .unwrap()
}

pub(super) fn ranpha_entry(card: &str, zone: &str) {
    let mut initial = position(card);
    princess(&mut initial);
    initial["players"]["P1"]["zones"]["field"] = json!([]);
    initial["players"]["P1"]["zones"][zone] = json!([{"id":"source","card":card}]);
    let mut board = game(&initial);
    assert!(
        matches!(
            board
                .play_internal_card("source", PlayerId { seat: 1 })
                .unwrap(),
            CardPlay::Entered(_)
        ),
        "the real four-cost follower enters from the selected public play origin"
    );
    let play = pending(&mut board, card);
    let outcome = resolved(finish(&mut board, play, 0));
    ub(&outcome);
    settle(&mut board, 0);
    let after = board.projection(View::Referee).unwrap();
    assert_eq!(
        after["objects"]["enemy"]["hp"], 45_u8,
        "the UB fanfare deals its printed five damage"
    );
    assert_eq!(
        after["P1"]["pp"]["current"],
        if zone == "hand" { 6_u8 } else { 8_u8 },
        "only a non-Hand entry recovers two PP"
    );
    assert_eq!(
        after["P2"]["leader"]["life"], 20_u8,
        "the follower does not observe its own UB"
    );
}
pub(super) fn ranpha_modes(card: &str) {
    let mut initial = position(card);
    princess(&mut initial);
    initial["players"]["P1"]["zones"]["field"]
        .as_array_mut()
        .unwrap()
        .extend([
            json!({"id":"other","card":card}),
            json!({"id":"ninon1","card":"CP04-035"}),
            json!({"id":"ninon2","card":"CP04-035"}),
        ]);
    initial["players"]["P1"]["zones"]["hand"] = json!([{"id":"healer","card":"CP04-001"}]);
    let mut board = game(&initial);
    let first = activated(&mut board, "ninon1", "CP04-035");
    ub(&resolved(finish(&mut board, first, 0)));
    settle(&mut board, 1);
    assert_eq!(
        board.projection(View::Referee).unwrap()["P2"]["leader"]["life"],
        16_u8,
        "each different observer instance may use its own first mode"
    );
    let second = activated(&mut board, "ninon2", "CP04-035");
    ub(&resolved(finish(&mut board, second, 0)));
    settle(&mut board, 2);
    let twice = board.projection(View::Referee).unwrap();
    assert_eq!(
        twice["P1"]["leader"]["life"], 10_u8,
        "both observers choose their unused healing mode"
    );
    assert_eq!(
        twice["P1"]["pp"]["current"], 2_u8,
        "two Ninon abilities paid four PP each"
    );
    assert!(
        matches!(
            board
                .play_internal_card("healer", PlayerId { seat: 1 })
                .unwrap(),
            CardPlay::Entered(_)
        ),
        "Kokkoro enters while her UB is effective at ten life"
    );
    let third = pending(&mut board, "CP04-001");
    ub(&resolved(finish(&mut board, third, 0)));
    settle(&mut board, 0);
    let exhausted = board.projection(View::Referee).unwrap();
    assert_eq!(
        exhausted["P1"]["leader"]["life"], 11_u8,
        "only Kokkoro heals after both observer modes were used"
    );
    assert_eq!(
        exhausted["P2"]["leader"]["life"], 16_u8,
        "exhausted observers cannot repeat damage mode"
    );
    assert!(
        board.internal_pending_choice().unwrap().is_none(),
        "no unplayable mode occurrence remains waiting"
    );
}
