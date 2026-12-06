use super::event_cemetery::finish_checks;
use super::union_burst_batch1::{finish, pending, question};
use super::*;

fn genesis_start(kind: &str, full: bool) -> (Game, DecisionView) {
    let mut setup = draw_position();
    setup["players"]["P1"]["zones"]["hand"] = json!([
        {"id":"genesis","card":"GFB01a-023EN"},
        {"id":"first-pick","card":"BP01-037"},
        {"id":"spell","card":"BP01-007"}
    ]);
    setup["players"]["P2"]["zones"]["hand"] = json!([{"id":"second-pick","card":kind}]);
    if full {
        setup["players"]["P2"]["zones"]["field"] = json!(
            (0_u8..5)
                .map(|index| json!({"id":format!("filler-{index}"),"card":"BP01-037"}))
                .collect::<Vec<_>>()
        );
    }
    let mut board = game(&setup);
    let play = board
        .play_internal_card("genesis", PlayerId { seat: 1 })
        .unwrap();
    assert!(
        matches!(finish(&mut board, play), CardPlay::Entered(_)),
        "the amulet enters before the fanfare"
    );
    let fanfare = pending(&mut board, "GFB01a-023EN");
    (board, question(fanfare))
}

fn hand_pick(board: &mut Game, question: &DecisionView, choose: bool) -> CardPlay {
    let InputDomain::Targets(domain) = &question.domain else {
        panic!("expected private hand choices");
    };
    assert_eq!(
        domain.cardinality.minimum,
        Nat(0),
        "each player can decline"
    );
    assert_eq!(
        domain.cardinality.maximum,
        Some(Nat(1)),
        "each hand contributes at most one card"
    );
    let answers = if choose {
        vec![domain.members[0].handle]
    } else {
        vec![]
    };
    board
        .answer_internal_card(question.actor, question.token, Answer::Targets(answers))
        .unwrap()
}

/// The first seat's secret pick is locked while the second seat chooses. No seat speculates
/// part-way through a resolution, so the pick cannot reach a supposed game.
#[test]
fn speculation_of_a_secret_joint_choice_depends_only_on_the_answering_seats_information() {
    use sve_engine::game::player::{DeckConstruction, Hypothesis, Input, PlayerDeck};
    use sve_engine::game::player::SpeculationError;
    use sve_engine::policy::{Meter, Stop};

    let (mut chose, first) = genesis_start("BP01-006", false);
    let mut declined = chose.clone();
    hand_pick(&mut declined, &first, false);
    hand_pick(&mut chose, &first, true);
    let viewer = Viewer::P2;
    // Compared without printing either board: a board's text holds card names.
    let same_board = declined.observe(viewer).unwrap() == chose.observe(viewer).unwrap();
    let same_question = declined.input(viewer) == chose.input(viewer);
    assert!(same_board && same_question, "the second seat must see the same stop");
    let decks = [
        vec!["GFB01a-023EN".into(), "BP01-037".into(), "BP01-037".into()],
        vec!["BP01-006".into()],
    ]
    .map(|main| PlayerDeck {
        construction: DeckConstruction::Class("ニュートラル".into()),
        main,
        evolve: Vec::new(),
    });
    let hypothesis = Hypothesis::new(selection(), &decks).unwrap();
    let outcome = |game: &Game| {
        let Input::Question(question) = game.input(viewer) else {
            panic!("expected the second private choice");
        };
        let observation = game.observe(viewer).unwrap();
        let wire = game
            .battle_input(
                viewer,
                &sve_battle_contract::QuestionId::new("second".into()),
                repository::battle_references(),
            )
            .unwrap();
        let stop = Stop::new(&observation, &question.shape, &wire)
            .unwrap()
            .over(game);
        let mut meter = Meter::new(1);
        (stop.speculate(&hypothesis, 11, &mut meter).err(), meter)
    };
    let refused = outcome(&declined);
    assert_eq!(refused, (Some(SpeculationError::Unsettled), Meter::new(1)));
    assert!(
        refused == outcome(&chose),
        "identical visible inputs were refused differently"
    );
}

#[test]
fn genesis_choices_stay_private_until_both_players_answer_and_ties_enter_together() {
    let (mut board, first) = genesis_start("BP01-006", false);
    assert_eq!(first.actor.seat, 1, "the active player chooses first");
    let InputDomain::Targets(domain) = &first.domain else {
        panic!("private choice");
    };
    assert_eq!(domain.members.len(), 1, "the spell is excluded");
    assert!(
        board.internal_decision(View::P2).is_none(),
        "the other player cannot see the private question"
    );
    let mut without_pick = board.clone();
    let second_without_pick = question(hand_pick(&mut without_pick, &first, false));
    let second = question(hand_pick(&mut board, &first, true));
    assert_eq!(second.actor.seat, 2, "the non-active player chooses second");
    assert!(
        board.internal_decision(View::P1).is_none(),
        "the active player cannot see the opposing question"
    );
    let opponent = board.projection(View::P2).unwrap();
    assert_eq!(
        opponent,
        without_pick.projection(View::P2).unwrap(),
        "the first answer does not affect the other player's view"
    );
    assert_eq!(
        second, second_without_pick,
        "the first answer does not affect the second question"
    );
    assert!(
        board
            .events(Viewer::P2, None)
            .unwrap()
            .eq(without_pick.events(Viewer::P2, None).unwrap()),
        "the first answer produces no observable events"
    );
    let opponent = opponent.to_string();
    assert!(
        !opponent.contains("first-pick") && !opponent.contains("BP01-037"),
        "the first selected object and its printing stay private"
    );
    let play = hand_pick(&mut board, &second, true);
    finish(&mut board, play);
    finish_checks(&mut board);
    let state = board.projection(View::Referee).unwrap();
    assert_eq!(
        state["P1"]["field"],
        json!(["genesis", "first-pick"]),
        "the matching cost enters its owner's field"
    );
    assert_eq!(
        state["P2"]["field"],
        json!(["second-pick"]),
        "the equal cost enters the other field"
    );
    let entered = board.internal_pending_choice().unwrap().unwrap();
    let InputDomain::Pending(abilities) = entered.domain else {
        panic!("summoned fanfare");
    };
    assert!(
        abilities.iter().any(|ability| ability.card == "BP01-037"),
        "summoning a follower still triggers its fanfare"
    );
}

#[test]
fn genesis_ranks_the_revealed_costs_and_respects_a_full_field() {
    for (opposing_card, full) in [("BP04-117", false), ("BP01-006", true)] {
        let (mut board, first) = genesis_start(opposing_card, full);
        let second = question(hand_pick(&mut board, &first, true));
        let play = hand_pick(&mut board, &second, true);
        finish(&mut board, play);
        let state = board.projection(View::Referee).unwrap();
        assert_eq!(
            state["P1"]["field"],
            json!(["genesis", "first-pick"]),
            "the matching cost enters its owner's field"
        );
        assert_eq!(
            state["P2"]["hand"],
            json!(["second-pick"]),
            "a higher cost or full field leaves the other card in hand"
        );
    }
}

#[test]
fn genesis_has_no_second_cost_when_both_or_one_player_declines() {
    for own in [false, true] {
        let (mut board, first) = genesis_start("BP01-006", false);
        let second = question(hand_pick(&mut board, &first, own));
        let play = hand_pick(&mut board, &second, false);
        finish(&mut board, play);
        let state = board.projection(View::Referee).unwrap();
        assert_eq!(
            state["P1"]["field"],
            json!(["genesis"]),
            "there is no second cost to summon"
        );
        assert_eq!(
            state["P2"]["field"],
            json!([]),
            "the other player revealed no card"
        );
    }
}

fn finish_search(board: &mut Game, question: DecisionView, choose: bool) -> Activation {
    let InputDomain::Search(domain) = question.domain else {
        panic!("expected a private search");
    };
    let handles = if choose {
        vec![domain.cards[0].handle]
    } else {
        vec![]
    };
    resolved(
        board
            .answer_internal_card(
                question.actor,
                question.token,
                Answer::Search(SearchAnswer::Ungrouped(handles)),
            )
            .unwrap(),
    )
}

fn assert_searched(board: &mut Game, activation: &Activation, seat: u32, elf: &str) {
    let facts = &activation.progress.facts;
    assert_eq!(
        facts
            .iter()
            .filter(|fact| matches!(fact,
                Fact::DeckSearched { player } if player.seat == seat
            ))
            .count(),
        1,
        "one search publishes one fact for its actor"
    );
    assert!(
        facts.iter().any(|fact| matches!(fact,
            Fact::Shuffled { player } if player.seat == seat
        )),
        "a completed search shuffles that actor's deck"
    );
    let play = pending(board, elf);
    resolved(play);
    finish_checks(board);
    assert_eq!(
        board.projection(View::Referee).unwrap()["objects"]["elf"]["counters"]["dream counter"],
        1_u8,
        "the observer's ability adds one counter"
    );
    assert!(
        board.internal_pending_choice().unwrap().is_none(),
        "there is no second search trigger"
    );
}

#[test]
fn evolved_elf_observes_a_search_with_no_matching_card_or_no_ex_capacity() {
    for found in [false, true] {
        let mut setup = draw_position();
        setup["players"]["P1"]["leader"]["class"] = json!("エルフ");
        setup["players"]["P1"]["zones"]["field"] = json!([{"id":"elf","card":"GFE01-001EN"}]);
        setup["players"]["P1"]["zones"]["evolve_deck"] =
            json!([{"id":"form","card":"GFE01-002EN"}]);
        setup["players"]["P1"]["zones"]["deck"] = json!([
            {"id":"deck-card","card":if found { "BP08-113" } else { "BP01-037" } }
        ]);
        setup["players"]["P1"]["zones"]["ex"] = json!(
            (0_u8..5)
                .map(|index| json!({"id":format!("ex-{index}"),"card":"BP01-037"}))
                .collect::<Vec<_>>()
        );
        let mut board = game(&setup);
        board
            .internal_rule_action(
                &json!({"do":"evolve","source":"elf","evolve_card":"form","pay":{"pp":1_u8}}),
            )
            .unwrap();
        let evolve = pending(&mut board, "GFE01-002EN");
        let question = question(evolve);
        assert!(
            board.internal_decision(View::P2).is_none(),
            "the other player cannot see the private question"
        );
        let InputDomain::Search(domain) = &question.domain else {
            panic!("Treasure Map search");
        };
        assert_eq!(
            domain.cards.len(),
            usize::from(found),
            "the evolve ability only finds Treasure Map"
        );
        let activation = finish_search(&mut board, question, found);
        assert_searched(&mut board, &activation, 1, "GFE01-002EN");
        let state = board.projection(View::Referee).unwrap();
        assert_eq!(
            state["P1"]["deck"],
            json!(["deck-card"]),
            "no card moved from the deck"
        );
        assert_eq!(
            state["P1"]["ex"].as_array().unwrap().len(),
            5,
            "the full EX remains unchanged"
        );
    }
}

#[test]
fn base_elf_observes_either_players_search_without_revealing_its_result() {
    for (seat, active, observer) in [(1, "P1", View::P2), (2, "P2", View::P1)] {
        let mut setup = draw_position();
        setup["turn"]["active"] = json!(active);
        setup["players"]["P1"]["zones"]["field"] = json!([{"id":"elf","card":"GFE01-001EN"}]);
        setup["players"]["P2"]["zones"]["field"] = json!([]);
        setup["players"][active]["zones"]["deck"] =
            json!([{"id":"secret-deck-card","card":"BP01-037"}]);
        let action = search_to_hand(None);
        let mut board = with_producer(&setup, action);
        let play = board
            .activate_internal_card("producer", AbilityId(1), PlayerId { seat })
            .unwrap();
        assert!(
            board.internal_decision(observer).is_none(),
            "the opponent receives no search domain"
        );
        let activation = finish_search(&mut board, question(play), true);
        assert_searched(&mut board, &activation, seat, "GFE01-001EN");
        let private = board.projection(View::Referee).unwrap();
        assert_eq!(
            private[active]["hand"],
            json!(["secret-deck-card"]),
            "the found card entered the searcher's hand"
        );
        let public = board.projection(observer).unwrap().to_string();
        assert!(
            !public.contains("secret-deck-card"),
            "the opponent cannot track the moved object"
        );
        assert!(
            !public.contains("BP01-037"),
            "the opponent cannot identify an unfiltered result"
        );
    }
}

fn search_to_hand(limit: Option<i64>) -> Action {
    let candidate = Binding::new(1, ScopeId(2));
    let filter = if limit.is_some() {
        Expr::Compute(Box::new(Predicate::KindEquals {
            left: Expr::Live(Box::new(KindRead::Kind {
                object: ObjectView::Current {
                    object: Box::new(ObjectOperand::Bound { binding: candidate }),
                },
                view: CharacteristicView::Effective,
            })),
            right: Expr::Literal(CardKind::Follower),
        }))
    } else {
        Expr::Literal(Bool(true))
    };
    Action::Search {
        decision: DecisionId(2),
        player: PlayerRef::Controller {},
        deck: PlayerRef::Controller {},
        candidate,
        filter,
        cardinality: Cardinality {
            minimum: Nat(u64::from(limit.is_none())),
            maximum: Some(Nat(1)),
        },
        groups: limit.map(|limit| SelectionConstraint {
            groups: vec![SelectionGroup {
                selector: Selector::Zone {
                    players: PlayerSet {
                        relation: PlayerRelation::SelfPlayer,
                        relative_to: PlayerRef::Controller {},
                        cardinality: Cardinality {
                            minimum: Nat(1),
                            maximum: Some(Nat(1)),
                        },
                        text_quantifier: TextQuantifier::One,
                    },
                    zone: ZoneKind::Deck,
                    view: SelectionView::Current {},
                    binding: Binding::new(4, ScopeId(4)),
                    predicate: Box::new(Expr::Literal(Bool(true))),
                },
                cardinality: Cardinality {
                    minimum: Nat(0),
                    maximum: Some(Nat(1)),
                },
            }],
            cardinality: Cardinality {
                minimum: Nat(0),
                maximum: Some(Nat(1)),
            },
            distinct_by: None,
            disjoint: Disjointness::Disjoint,
            aggregate_bounds: vec![AggregateBound {
                property: NumericProperty::Count,
                comparison: Comparison::LessEqual,
                value: Expr::Literal(Int(limit)),
            }],
        }),
        destination: Some(SearchDestination::Single {
            movement: MoveSpec {
                to: MoveDestination::Owners {
                    zone: OwnerZone::Hand,
                },
                initial_posture: None,
                entry_effects: vec![],
                position: None,
                order: None,
            },
        }),
        continuation: SearchContinuation {
            found: Binding::new(2, ScopeId(3)),
            revealed: Binding::new(3, ScopeId(3)),
        },
    }
}

#[test]
fn a_search_capped_at_zero_skips_both_event_and_shuffle() {
    let mut setup = draw_position();
    setup["players"]["P1"]["zones"]["field"] = json!([{"id":"elf","card":"GFE01-001EN"}]);
    setup["players"]["P1"]["zones"]["deck"] = json!([{"id":"deck-card","card":"BP01-037"}]);
    let mut board = with_producer(&setup, search_to_hand(Some(0)));
    let activation = activate(&mut board, "P1");
    assert!(
        !activation
            .progress
            .facts
            .iter()
            .any(|fact| matches!(fact, Fact::DeckSearched { .. } | Fact::Shuffled { .. })),
        "the zero cap skips the whole procedure"
    );
    finish_checks(&mut board);
    assert!(
        board.internal_pending_choice().unwrap().is_none(),
        "there is no second search trigger"
    );
}

#[test]
fn genesis_allows_an_empty_choice_when_a_hand_contains_only_spells() {
    let (mut board, first) = genesis_start("BP01-007", false);
    let second = question(hand_pick(&mut board, &first, true));
    let InputDomain::Targets(domain) = &second.domain else {
        panic!("private hand choice");
    };
    assert_eq!(domain.members.len(), 0, "the only spell is excluded");
    let play = hand_pick(&mut board, &second, false);
    finish(&mut board, play);
    let state = board.projection(View::Referee).unwrap();
    assert_eq!(
        state["P1"]["hand"],
        json!(["first-pick", "spell"]),
        "one reveal does not reach rank two"
    );
    assert_eq!(
        state["P2"]["hand"],
        json!(["second-pick"]),
        "the opposing spell stays in hand"
    );
}

#[test]
fn genesis_quick_ability_pays_pp_and_buries_its_source_before_destroying() {
    let mut setup = draw_position();
    setup["turn"]["active"] = json!("P2");
    setup["players"]["P1"]["zones"]["field"] = json!([{"id":"genesis","card":"GFB01a-023EN"}]);
    setup["players"]["P2"]["zones"]["field"] = json!([{"id":"enemy","card":"BP01-037"}]);
    let mut board = game(&setup);
    board
        .internal_rule_action(&json!({"do":"end-phase"}))
        .unwrap();
    finish_checks(&mut board);
    let window = board.internal_quick_choice().unwrap().unwrap();
    let InputDomain::Quick { options, .. } = &window.domain else {
        panic!("Quick options");
    };
    let genesis = options
        .iter()
        .find(|option| option.card == "GFB01a-023EN")
        .unwrap();
    let play = board
        .answer_internal_card(
            window.actor,
            window.token,
            Answer::Quick(Some(genesis.handle)),
        )
        .unwrap();
    resolved(finish(&mut board, play));
    finish_checks(&mut board);
    let state = board.projection(View::Referee).unwrap();
    assert_eq!(state["P1"]["pp"]["current"], 8_u8, "the Quick costs two PP");
    assert_eq!(
        state["P1"]["cemetery"],
        json!(["genesis"]),
        "the source is buried as payment"
    );
    assert_eq!(
        state["P2"]["cemetery"],
        json!(["enemy"]),
        "the chosen enemy is destroyed"
    );
}

#[test]
fn evolved_elf_discounts_actual_search_results_by_branch_and_leader_class() {
    for (leader_class, after_israfil) in [("エルフ", 8_u8), ("ニュートラル", 1_u8)] {
        let mut setup = draw_position();
        setup["players"]["P1"]["leader"]["class"] = json!(leader_class);
        setup["players"]["P1"]["zones"]["field"] =
            json!([{"id":"elf","card":"GFE01-001EN","state":{"counters":{"dream_counter":2_u8}}}]);
        setup["players"]["P1"]["zones"]["evolve_deck"] =
            json!([{"id":"form","card":"GFE01-002EN"}]);
        setup["players"]["P1"]["zones"]["deck"] =
            json!([{"id":"map","card":"BP08-113"}, {"id":"israfil","card":"BP04-117"}]);
        let mut board = game(&setup);
        board
            .internal_rule_action(
                &json!({"do":"evolve","source":"elf","evolve_card":"form","pay":{"pp":1_u8}}),
            )
            .unwrap();
        let evolve = pending(&mut board, "GFE01-002EN");
        finish_search(&mut board, question(evolve), true);
        resolved(pending(&mut board, "GFE01-002EN"));
        finish_checks(&mut board);
        let activated = selection().current["GFE01-002EN"]
            .program
            .card()
            .abilities
            .iter()
            .find(|located| located.source.line == 3 && located.node.kind == AbilityKind::Activated)
            .unwrap()
            .node
            .id;
        let search = board
            .activate_internal_card("elf", activated, actor())
            .unwrap();
        finish_search(&mut board, question(search), true);
        resolved(pending(&mut board, "GFE01-002EN"));
        finish_checks(&mut board);
        let map_play = board.play_internal_card("map", actor()).unwrap();
        finish(&mut board, map_play);
        finish_checks(&mut board);
        assert_eq!(
            board.projection(View::Referee).unwrap()["P1"]["pp"]["current"],
            9_u8
        );
        let follower_play = board.play_internal_card("israfil", actor()).unwrap();
        finish(&mut board, follower_play);
        assert_eq!(
            board.projection(View::Referee).unwrap()["P1"]["pp"]["current"],
            after_israfil
        );
    }
}
