//! Pure policy tests import public player data, never Game or internal authority.

#![allow(
    clippy::panic,
    clippy::wildcard_enum_match_arm,
    reason = "Fixture assertions can panic and pattern checks only handle the expected variants."
)]

use sve_engine::game::player::observation::ObservedZone;
use sve_engine::game::player::{
    AbilityChoice, Answer, CardOption, DamageShare, DecisionShape, DiscardKind,
    DistributionQuestion, EvolutionAnswer, EvolutionQuestion, IntegerSource, PartitionQuestion,
    PendingChoice, QuestionShape, QuotaQuestion, ReplacementChoice, SearchAnswer,
    SearchPartitionQuestion, SearchQuestion, SearchReplacementQuestion, SelectionGroup,
    SelectionMember, SelectionQuestion, SelectionRole, TargetRoleAssignment, TokenCapacityQuestion,
    Viewer,
};
use sve_engine::ir::{
    Cardinality, ModeId, Nat, RoleCardinality, SearchReplacementAnswer, StepwiseAnswer, TriggerIcon,
};
use sve_engine::policy::{self, Choice, PolicyFailure};

const fn bounds(minimum: u64, maximum: u64) -> Cardinality {
    Cardinality {
        minimum: Nat(minimum),
        maximum: Some(Nat(maximum)),
    }
}

fn member(handle: u64, names: &[&str], cost: i64) -> SelectionMember {
    SelectionMember {
        handle,
        player: Viewer::P1,
        card: None,
        name: None,
        object: None,
        rules_names: Some(names.iter().map(|name| (*name).into()).collect()),
        original_cost: Some(cost),
    }
}

fn question(members: Vec<SelectionMember>, cardinality: Cardinality) -> SelectionQuestion {
    SelectionQuestion {
        original_costs: Some(
            members
                .iter()
                .map(|member| (member.handle, member.original_cost.unwrap_or_default()))
                .collect(),
        ),
        groups: vec![SelectionGroup {
            handles: members.iter().map(|member| member.handle).collect(),
            cardinality,
        }],
        members,
        cardinality,
        distinct_names: false,
        distinct_original_costs: false,
        roles: Vec::new(),
        minimum_original_cost: None,
        maximum_original_cost: None,
    }
}

fn searching(selection: &SelectionQuestion, grouped: bool) -> SearchQuestion {
    SearchQuestion {
        facts: None,
        cards: selection
            .members
            .iter()
            .map(|member| CardOption {
                handle: member.handle,
                card: String::new(),
                name: String::new(),
                object: None,
                rules_names: member.rules_names.clone(),
                original_cost: member.original_cost,
            })
            .collect(),
        cardinality: selection.cardinality,
        groups: grouped.then(|| selection.groups.clone()),
        distinct_names: selection.distinct_names,
        maximum_original_cost: selection.maximum_original_cost,
    }
}

#[test]
fn sparse_coordinates_preserve_candidate_order_and_question() {
    let question = question(
        vec![member(99, &["a"], 1), member(4, &["b"], 2)],
        bounds(0, 2),
    );
    let before = question.clone();
    let answer = policy::select(&question).unwrap();
    assert_eq!(answer.targets, vec![99]);
    assert_eq!(answer.roles, Vec::<TargetRoleAssignment>::new());
    assert_eq!(policy::select(&question).unwrap(), answer);
    assert_eq!(question, before);
}

#[test]
fn full_rules_names_reject_alias_overlap_without_display_name_fallback() {
    let mut question = question(
        vec![
            member(1, &["a", "alias"], 1),
            member(2, &["b", "alias"], 2),
            member(3, &["c"], 3),
        ],
        bounds(2, 2),
    );
    question.distinct_names = true;
    assert_eq!(policy::select(&question).unwrap().targets, vec![1, 3]);
    question.members.truncate(2);
    question.groups[0].handles = vec![1, 2];
    assert_eq!(policy::select(&question), Err(PolicyFailure::NoSolution));
    question.members[0].rules_names = None;
    question.members[0].name = Some("display".into());
    assert_eq!(
        policy::select(&question),
        Err(PolicyFailure::InvalidQuestion)
    );
}

#[test]
fn cost_map_and_aggregate_bounds_do_not_imply_distinct_costs() {
    let mut question = question(
        vec![member(8, &["a"], 2), member(9, &["b"], 2)],
        bounds(2, 2),
    );
    question.minimum_original_cost = Some(4);
    question.maximum_original_cost = Some(4);
    assert_eq!(policy::select(&question).unwrap().targets, vec![8, 9]);
    question.distinct_original_costs = true;
    assert_eq!(policy::select(&question), Err(PolicyFailure::NoSolution));
}

#[test]
fn cost_floor_requires_larger_selection_and_cost_cap_changes_the_first_answer() {
    let mut question = question(
        vec![
            member(7, &["a"], 1),
            member(8, &["b"], 2),
            member(9, &["c"], 3),
        ],
        bounds(1, 3),
    );
    question.minimum_original_cost = Some(5);
    assert_eq!(policy::select(&question).unwrap().targets, vec![8, 9]);
    question.minimum_original_cost = None;
    question.cardinality = bounds(2, 3);
    question.maximum_original_cost = Some(3);
    assert_eq!(policy::select(&question).unwrap().targets, vec![7, 8]);
}

#[test]
fn negative_costs_do_not_make_aggregate_pruning_unsound() {
    let mut question = question(
        vec![member(1, &["a"], 9), member(2, &["b"], -8)],
        bounds(2, 2),
    );
    question.maximum_original_cost = Some(1);
    assert_eq!(policy::select(&question).unwrap().targets, vec![1, 2]);
}

#[test]
fn overflowing_branch_does_not_hide_a_later_valid_answer() {
    let mut question = question(
        vec![
            member(1, &["a"], i64::MAX),
            member(2, &["b"], 1),
            member(3, &["c"], -1),
        ],
        bounds(2, 2),
    );
    question.maximum_original_cost = Some(i64::MAX);
    assert_eq!(policy::select(&question).unwrap().targets, vec![1, 3]);
    question.members.truncate(2);
    question.groups[0].handles = vec![1, 2];
    assert_eq!(policy::select(&question), Err(PolicyFailure::NoSolution));
}

#[test]
fn overlapping_group_eligibility_requires_backtracking_and_all_rows() {
    let mut selection = question(
        vec![member(70, &["a"], 1), member(80, &["b"], 2)],
        bounds(2, 2),
    );
    selection.groups = vec![
        SelectionGroup {
            handles: vec![70, 80],
            cardinality: bounds(1, 1),
        },
        SelectionGroup {
            handles: vec![70],
            cardinality: bounds(1, 1),
        },
        SelectionGroup {
            handles: Vec::new(),
            cardinality: bounds(0, 0),
        },
    ];
    assert_eq!(policy::select(&selection).unwrap().targets, vec![70, 80]);
    assert_eq!(
        policy::search(&searching(&selection, true)).unwrap(),
        SearchAnswer::Grouped(vec![vec![80], vec![70], vec![]])
    );
    assert_eq!(
        policy::search(&searching(&selection, false)).unwrap(),
        SearchAnswer::Ungrouped(vec![70, 80])
    );
}

#[test]
fn empty_search_keeps_group_shape() {
    let selection = question(Vec::new(), bounds(0, 0));
    assert_eq!(
        policy::search(&searching(&selection, true)).unwrap(),
        SearchAnswer::Grouped(vec![vec![]])
    );
    assert_eq!(
        policy::search(&searching(&selection, false)).unwrap(),
        SearchAnswer::Ungrouped(vec![])
    );
    let mut invalid = searching(&selection, true);
    invalid.groups = Some(Vec::new());
    assert_eq!(
        policy::search(&invalid),
        Err(PolicyFailure::InvalidQuestion)
    );
}

const fn role(role: u64, cardinality: RoleCardinality) -> SelectionRole {
    SelectionRole {
        destination: None,
        role: Nat(role),
        position: None,
        cardinality,
    }
}

#[test]
fn roles_partition_every_target_independently_of_groups() {
    let mut question = question(
        vec![
            member(1, &["a"], 1),
            member(2, &["b"], 2),
            member(3, &["c"], 3),
        ],
        bounds(3, 3),
    );
    question.roles = vec![
        role(
            8,
            RoleCardinality::Fixed {
                cardinality: bounds(1, 1),
            },
        ),
        role(2, RoleCardinality::IfNonempty { count: Nat(1) }),
        role(9, RoleCardinality::Remainder {}),
    ];
    let answer = policy::select(&question).unwrap();
    assert_eq!(answer.targets, vec![1, 2, 3]);
    assert_eq!(
        answer
            .roles
            .iter()
            .map(|role| (role.role.0, role.targets.clone()))
            .collect::<Vec<_>>(),
        vec![(8, vec![1]), (2, vec![2]), (9, vec![3])]
    );
}

#[test]
fn fixed_roles_absorb_flexible_counts_and_preserve_empty_roles() {
    let mut question = question(
        vec![member(1, &["a"], 1), member(2, &["b"], 2)],
        bounds(2, 2),
    );
    question.roles = vec![
        role(
            7,
            RoleCardinality::Fixed {
                cardinality: bounds(0, 2),
            },
        ),
        role(
            6,
            RoleCardinality::Fixed {
                cardinality: bounds(0, 0),
            },
        ),
    ];
    let answer = policy::select(&question).unwrap();
    assert_eq!(answer.roles[0].targets, vec![1, 2]);
    assert_eq!(answer.roles[1].targets, Vec::<u64>::new());
    question.roles[0].cardinality = RoleCardinality::Fixed {
        cardinality: bounds(0, 1),
    };
    assert_eq!(policy::select(&question), Err(PolicyFailure::NoSolution));
}

#[test]
fn empty_if_nonempty_role_has_an_explicit_empty_assignment() {
    let mut question = question(Vec::new(), bounds(0, 0));
    question.roles = vec![role(42, RoleCardinality::IfNonempty { count: Nat(1) })];
    let answer = policy::select(&question).unwrap();
    assert_eq!(answer.targets, Vec::<u64>::new());
    assert_eq!(answer.roles.len(), 1);
    assert_eq!(answer.roles[0].role, Nat(42));
    assert_eq!(answer.roles[0].targets, Vec::<u64>::new());
}

#[test]
fn malformed_roles_and_metadata_are_not_reported_as_infeasible() {
    let mut question = question(vec![member(1, &["a"], 1)], bounds(1, 1));
    question.roles = vec![role(1, RoleCardinality::IfNonempty { count: Nat(2) })];
    assert_eq!(
        policy::select(&question),
        Err(PolicyFailure::InvalidQuestion)
    );
    question.roles = vec![
        role(1, RoleCardinality::Remainder {}),
        role(2, RoleCardinality::Remainder {}),
    ];
    assert_eq!(
        policy::select(&question),
        Err(PolicyFailure::InvalidQuestion)
    );
    question.roles[1] = role(
        1,
        RoleCardinality::Fixed {
            cardinality: bounds(0, 1),
        },
    );
    assert_eq!(
        policy::select(&question),
        Err(PolicyFailure::InvalidQuestion)
    );
    question.roles.clear();
    question.minimum_original_cost = Some(1);
    question.original_costs = None;
    assert_eq!(
        policy::select(&question),
        Err(PolicyFailure::InvalidQuestion)
    );
    question.minimum_original_cost = None;
    question.cardinality = bounds(2, 1);
    assert_eq!(
        policy::select(&question),
        Err(PolicyFailure::InvalidQuestion)
    );
}

#[test]
fn malformed_domains_and_missing_search_costs_are_rejected() {
    let mut selection = question(
        vec![member(1, &["a"], 1), member(1, &["b"], 2)],
        bounds(1, 2),
    );
    assert_eq!(
        policy::select(&selection),
        Err(PolicyFailure::InvalidQuestion)
    );
    selection.members.pop();
    selection.groups[0].handles = vec![99];
    assert_eq!(
        policy::select(&selection),
        Err(PolicyFailure::InvalidQuestion)
    );
    selection.groups[0].handles = vec![1];
    let mut search = searching(&selection, false);
    search.maximum_original_cost = Some(2);
    search.cards[0].original_cost = None;
    assert_eq!(policy::search(&search), Err(PolicyFailure::InvalidQuestion));
}

#[test]
fn large_domains_are_not_truncated_to_sixteen_or_the_first_ten() {
    let members = (0..40)
        .map(|index| member(index, &["same"], i64::try_from(index).unwrap()))
        .collect();
    let mut question = question(members, bounds(1, 1));
    question.minimum_original_cost = Some(39);
    assert_eq!(policy::select(&question).unwrap().targets, vec![39]);
    question.distinct_names = true;
    question.minimum_original_cost = None;
    question.cardinality = bounds(20, 40);
    assert_eq!(policy::select(&question), Err(PolicyFailure::NoSolution));
}

#[test]
fn hard_group_search_reports_budget_exhaustion_without_claiming_no_solution() {
    let members = (0..40).map(|index| member(index, &["a"], 0)).collect();
    let mut question = question(members, bounds(40, 40));
    question.groups = vec![
        SelectionGroup {
            handles: (0..20).collect(),
            cardinality: bounds(15, 15),
        },
        SelectionGroup {
            handles: (0..20).collect(),
            cardinality: bounds(15, 15),
        },
        SelectionGroup {
            handles: (20..40).collect(),
            cardinality: bounds(10, 10),
        },
    ];
    assert_eq!(
        policy::select(&question),
        Err(PolicyFailure::SearchExhausted)
    );
}

#[test]
fn group_search_skips_candidates_without_any_group_eligibility() {
    let members = (0..40).map(|index| member(index, &["a"], 0)).collect();
    let mut question = question(members, bounds(1, 40));
    question.groups = vec![SelectionGroup {
        handles: vec![39],
        cardinality: bounds(1, 1),
    }];
    assert_eq!(policy::select(&question).unwrap().targets, vec![39]);
    question.cardinality = bounds(40, 40);
    question.groups[0].cardinality = bounds(0, 40);
    assert_eq!(policy::select(&question), Err(PolicyFailure::NoSolution));
}

#[test]
fn distribution_is_complete_and_obeys_empty_membership_exception() {
    let mut question = DistributionQuestion {
        members: vec![member(9, &[], 0), member(2, &[], 0)],
        total: Nat(7),
        minimum: Nat(2),
    };
    let answer = policy::distribute(&question).unwrap();
    assert_eq!(
        answer
            .iter()
            .map(|share| (share.handle, share.amount.0))
            .collect::<Vec<_>>(),
        vec![(9, 5), (2, 2)]
    );
    question.total = Nat(3);
    assert_eq!(
        policy::distribute(&question),
        Err(PolicyFailure::NoSolution)
    );
    question.total = Nat(u64::MAX);
    question.minimum = Nat(u64::MAX);
    assert_eq!(
        policy::distribute(&question),
        Err(PolicyFailure::NoSolution)
    );
    question.members.clear();
    assert_eq!(
        policy::distribute(&question).unwrap(),
        Vec::<DamageShare>::new()
    );
    question.members = vec![member(1, &[], 0), member(1, &[], 0)];
    assert_eq!(
        policy::distribute(&question),
        Err(PolicyFailure::InvalidQuestion)
    );
}

/// The answers listed for one decision, and whether the question admits others.
fn listed(shape: DecisionShape, limit: usize) -> Result<(Vec<Answer>, bool), PolicyFailure> {
    let found = policy::candidates(&QuestionShape::Decision(shape), limit)?;
    let answers = found.choices.into_iter().filter_map(|choice| match choice {
        Choice::Decision(answer) => Some(answer),
        _ => None,
    });
    Ok((answers.collect(), found.partial))
}

const fn option(handle: u64) -> CardOption {
    CardOption {
        handle,
        card: String::new(),
        name: String::new(),
        object: None,
        rules_names: None,
        original_cost: None,
    }
}

#[test]
fn candidates_keep_the_order_their_question_states() {
    let integer = |value| Answer::Integer(Nat(value));
    let ability = |handle| AbilityChoice {
        handle,
        source_card: String::new(),
        source_line: 1,
        source_section: None,
        holder: None,
        source: None,
    };
    let pending = |handle| PendingChoice {
        handle,
        card: String::new(),
        line: 1,
        event: String::new(),
        occurrence: None,
        source: None,
    };
    let quota = QuotaQuestion {
        candidates: vec![pending(6), pending(1)],
        earlier: Vec::new(),
    };
    let tokens = TokenCapacityQuestion {
        destination: Viewer::P1,
        zone: ObservedZone::Field,
        available: Nat(1),
        choices: vec![vec!["a".into()], vec!["b".into()]],
        faces: None,
        placements: None,
    };
    let replacement = SearchReplacementQuestion {
        original: None,
        replacement: None,
    };
    let reroll = |remaining| DecisionShape::DiceReroll {
        value: Nat(3),
        remaining: Nat(remaining),
    };
    let cases = [
        (reroll(1), vec![integer(0), integer(1)]),
        (reroll(0), vec![integer(0)]),
        (
            DecisionShape::ResolutionPayment,
            vec![Answer::OptionalCost(true), Answer::OptionalCost(false)],
        ),
        (
            DecisionShape::BeforeDraw,
            [StepwiseAnswer::Stop, StepwiseAnswer::Continue]
                .map(Answer::Stepwise)
                .to_vec(),
        ),
        (
            DecisionShape::SearchReplacement(replacement),
            [
                SearchReplacementAnswer::Original,
                SearchReplacementAnswer::Replacement,
            ]
            .map(Answer::SearchReplacement)
            .to_vec(),
        ),
        (
            DecisionShape::DeclareName(vec!["b".into(), "a".into()]),
            vec![
                Answer::DeclareName("b".into()),
                Answer::DeclareName("a".into()),
            ],
        ),
        (
            DecisionShape::Integer {
                bounds: bounds(2, 4),
                source: IntegerSource::Other,
            },
            vec![integer(2), integer(3), integer(4)],
        ),
        (
            DecisionShape::Abilities(vec![ability(4), ability(2)]),
            vec![Answer::Ability(4), Answer::Ability(2)],
        ),
        (
            DecisionShape::TriggerQuota(quota),
            vec![Answer::TriggerQuota(6), Answer::TriggerQuota(1)],
        ),
        (
            DecisionShape::TokenCapacity(tokens),
            vec![Answer::TokenCapacity(0), Answer::TokenCapacity(1)],
        ),
    ];
    for (shape, expected) in cases {
        assert_eq!(listed(shape, 64), Ok((expected, false)));
    }
}

#[test]
fn candidate_sets_come_smallest_first_and_a_cut_list_says_so() {
    let partition = |cardinality| {
        DecisionShape::SearchPartition(SearchPartitionQuestion {
            selection: PartitionQuestion {
                cards: [7, 3, 5].map(option).to_vec(),
                cardinality,
            },
            facts: None,
        })
    };
    let sets = |sets: &[&[u64]]| -> Vec<Answer> {
        let answers = sets.iter().map(|set| Answer::SearchPartition(set.to_vec()));
        answers.collect()
    };
    let all = sets(&[&[7], &[3], &[5], &[7, 3], &[7, 5], &[3, 5]]);
    assert_eq!(
        listed(partition(bounds(1, 2)), 64),
        Ok((all.clone(), false))
    );
    // As many as fit is the whole list; one fewer is a cut one.
    assert_eq!(listed(partition(bounds(1, 2)), 6), Ok((all.clone(), false)));
    assert_eq!(
        listed(partition(bounds(1, 2)), 5),
        Ok((all[..5].to_vec(), true))
    );
    // Choosing no card is listed where the question allows it, after every set that holds one.
    let or_none = [all, sets(&[&[]])].concat();
    assert_eq!(listed(partition(bounds(0, 2)), 64), Ok((or_none, false)));
    assert_eq!(
        listed(partition(bounds(0, 0)), 64),
        Ok((sets(&[&[]]), false))
    );
}

#[test]
fn candidate_orders_start_from_the_order_given() {
    let replacement = |handle| ReplacementChoice {
        handle,
        card: String::new(),
        name: String::new(),
        line: None,
        object: None,
        source: None,
    };
    let shape = || DecisionShape::DamageReplacements([7, 3, 5].map(replacement).to_vec());
    let orders = [
        [7, 3, 5],
        [7, 5, 3],
        [3, 7, 5],
        [3, 5, 7],
        [5, 7, 3],
        [5, 3, 7],
    ];
    let all: Vec<Answer> = orders.map(|order| Answer::Order(order.to_vec())).to_vec();
    assert_eq!(listed(shape(), 64), Ok((all.clone(), false)));
    assert_eq!(listed(shape(), 2), Ok((all[..2].to_vec(), true)));
}

#[test]
fn candidates_say_when_a_question_has_answers_they_do_not_list() {
    let integer = |maximum| DecisionShape::Integer {
        bounds: Cardinality {
            minimum: Nat(2),
            maximum,
        },
        source: IntegerSource::XCost,
    };
    let unbounded = (vec![Answer::Integer(Nat(2))], true);
    assert_eq!(listed(integer(None), 64), Ok(unbounded));
    let inverted = listed(integer(Some(Nat(1))), 64);
    assert_eq!(inverted, Err(PolicyFailure::InvalidQuestion));

    let modes = |cardinality, count| DecisionShape::Modes {
        modes: vec![ModeId(4), ModeId(9)],
        cardinality,
        count: Nat(count),
    };
    let either = vec![
        Answer::Modes(vec![ModeId(4)]),
        Answer::Modes(vec![ModeId(9)]),
    ];
    assert_eq!(
        listed(modes(bounds(1, 1), 2), 64),
        Ok((either.clone(), false))
    );
    // Only the smallest size that holds a mode is listed: both modes, or none, are left out.
    assert_eq!(
        listed(modes(bounds(1, 2), 2), 64),
        Ok((either.clone(), true))
    );
    assert_eq!(listed(modes(bounds(0, 1), 2), 64), Ok((either, true)));
    let unavailable = (vec![Answer::Modes(Vec::new())], false);
    assert_eq!(listed(modes(bounds(1, 1), 0), 64), Ok(unavailable));

    // Declining a Drive trigger never designates a target.
    let drive = |icon, targets: &[u64]| DecisionShape::DriveTrigger {
        icon,
        targets: targets.iter().copied().map(option).collect(),
    };
    let taken = |accept, target| Answer::DriveTrigger { accept, target };
    let stood = vec![
        taken(true, Some(8)),
        taken(true, Some(2)),
        taken(false, None),
    ];
    assert_eq!(
        listed(drive(TriggerIcon::Stand, &[8, 2]), 64),
        Ok((stood, false))
    );
    let drawn = (vec![taken(true, None), taken(false, None)], false);
    assert_eq!(listed(drive(TriggerIcon::Draw, &[]), 64), Ok(drawn));
    let front = (vec![taken(false, None)], false);
    assert_eq!(listed(drive(TriggerIcon::Front, &[]), 64), Ok(front));

    // One way to share an amount stands for all of them.
    let shares = DistributionQuestion {
        members: vec![member(9, &[], 0), member(2, &[], 0)],
        total: Nat(7),
        minimum: Nat(2),
    };
    let split = Answer::Distribution(policy::distribute(&shares).unwrap());
    let distribution = listed(DecisionShape::Distribution(shares.clone()), 64);
    assert_eq!(distribution, Ok((vec![split], true)));
    let exact = DistributionQuestion {
        total: Nat(4),
        ..shares
    };
    assert!(!listed(DecisionShape::Distribution(exact), 64).unwrap().1);

    // A selection too large to search through is listed as far as the search went.
    let many = (0..20).map(|handle| member(handle, &[], 0)).collect();
    let (found, partial) = listed(
        DecisionShape::Targets(question(many, bounds(1, 20))),
        usize::MAX,
    )
    .unwrap();
    assert!(partial && found.len() > 20, "{}", found.len());
}

#[test]
fn candidate_selections_answer_through_the_channel_of_their_question() {
    let cards = || {
        question(
            vec![member(5, &["a"], 1), member(8, &["b"], 2)],
            bounds(1, 1),
        )
    };
    let discard = |kind| DecisionShape::Discard {
        kind,
        cards: cards(),
    };
    let paid = [5, 8].map(|handle| Answer::CostMaterials(vec![handle]));
    assert_eq!(
        listed(discard(DiscardKind::Cost), 64),
        Ok((paid.to_vec(), false))
    );
    let discarded = [5, 8].map(|handle| Answer::Targets(vec![handle]));
    assert_eq!(
        listed(discard(DiscardKind::Effect), 64),
        Ok((discarded.to_vec(), false))
    );

    // With the EP first, as the default answer pays.
    let payment = |ep_allowed| DecisionShape::ResourceEntryPayment {
        materials: cards(),
        ep_allowed,
    };
    let entered = |handle, use_ep| Answer::ResourceEntryPayment {
        materials: vec![handle],
        use_ep,
    };
    let with_ep = vec![
        entered(5, true),
        entered(8, true),
        entered(5, false),
        entered(8, false),
    ];
    assert_eq!(listed(payment(true), 64), Ok((with_ep.clone(), false)));
    assert_eq!(listed(payment(true), 3), Ok((with_ep[..3].to_vec(), true)));
    assert_eq!(
        listed(payment(false), 64),
        Ok((with_ep[2..].to_vec(), false))
    );

    let evolving = |question| {
        let found = policy::candidates(&QuestionShape::Evolution(question), 64);
        found.map(|found| found.choices)
    };
    let materials =
        [5, 8].map(|handle| Choice::Evolution(EvolutionAnswer::Materials(vec![handle])));
    assert_eq!(
        evolving(EvolutionQuestion::Materials(cards())),
        Ok(materials.to_vec())
    );
    let hand = [5, 8].map(|handle| Choice::Evolution(EvolutionAnswer::Discard(vec![handle])));
    assert_eq!(
        evolving(EvolutionQuestion::Discard(cards())),
        Ok(hand.to_vec())
    );

    // Only targets carry roles, and their answer assigns every one.
    let mut roled = cards();
    roled.roles = vec![role(8, RoleCardinality::Remainder {})];
    let unroled = listed(DecisionShape::CostMaterials(roled.clone()), 64);
    assert_eq!(unroled, Err(PolicyFailure::InvalidQuestion));
    let (targets, partial) = listed(DecisionShape::Targets(roled), 64).unwrap();
    let assigned = |answer: &Answer| matches!(answer, Answer::TargetsWithRoles { roles, .. } if roles.len() == 1);
    assert!(
        targets.len() == 2 && targets.iter().all(assigned) && !partial,
        "{targets:?}"
    );
}

#[test]
fn searches_are_listed_in_the_order_the_default_answer_prefers() {
    let selection = question(
        vec![member(9, &["a"], 1), member(4, &["b"], 2)],
        bounds(0, 2),
    );
    let search = || DecisionShape::Search(searching(&selection, false));
    let found = |sets: &[&[u64]]| -> Vec<Answer> {
        let answers = sets
            .iter()
            .map(|set| Answer::Search(SearchAnswer::Ungrouped(set.to_vec())));
        answers.collect()
    };
    // Finding nothing is allowed, and comes last.
    let all = found(&[&[9], &[4], &[9, 4], &[]]);
    assert_eq!(listed(search(), 64), Ok((all.clone(), false)));
    assert_eq!(listed(search(), 1), Ok((all[..1].to_vec(), true)));
    let preferred = policy::search(&searching(&selection, false)).unwrap();
    assert_eq!(all[0], Answer::Search(preferred));
}

#[test]
fn assignments_of_the_same_cards_can_be_different_answers() {
    let mut selection = question(vec![member(9, &[], 0), member(4, &[], 0)], bounds(2, 2));
    let exactly_one = RoleCardinality::Fixed {
        cardinality: bounds(1, 1),
    };
    selection.roles = vec![role(1, exactly_one), role(2, exactly_one)];
    let (answers, partial) = listed(DecisionShape::Targets(selection.clone()), 64).unwrap();
    assert!(
        partial || answers.len() == 2,
        "either target can take the first role"
    );

    selection.groups = vec![
        SelectionGroup {
            handles: vec![9, 4],
            cardinality: bounds(1, 1)
        };
        2
    ];
    let shape = DecisionShape::Search(searching(&selection, true));
    let exchanged = |a, b| Answer::Search(SearchAnswer::Grouped(vec![vec![a], vec![b]]));
    assert_eq!(
        listed(shape.clone(), 64),
        Ok((vec![exchanged(9, 4), exchanged(4, 9)], false))
    );
    assert_eq!(listed(shape, 1), Ok((vec![exchanged(9, 4)], true)));
}
