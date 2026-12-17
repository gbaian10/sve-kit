//! Search and Look reduction fragments; targets and full printed abilities remain unadmitted.

use super::*;

pub(super) fn reduce(id: u64, moved: MovementReceipt) -> Located<Node> {
    let affected = Binding::new(90, ScopeId(90));
    let duration = Duration {
        end: DurationEnd::CurrentTurnEnd {},
        anchor: TimeAnchor::Installation {},
        usage: None,
        intervals: vec![],
    };
    instruction(
        id,
        Action::InstallEffect {
            subjects: InstallationSubjects::Objects {
                objects: Selector::MoveAfter {
                    receipt: moved,
                    permission: FollowPermission::SameEffectExplicitReference {},
                },
                affected,
            },
            capture: InstallationTime::InstructionStart,
            effect: Box::new(Effect::CostModifier {
                kind: CostKind::Play,
                subjects: Selector::Bound {
                    reference: affected,
                },
                change: CostChange::Delta {
                    amount: Expr::Literal(Int(-2)),
                },
                duration: duration.clone(),
                usage: None,
            }),
            duration,
        },
    )
}
