use super::{Action, Binding, BodyContext, Expr, Int, LoweringError, Nat, ast, unsupported};
use crate::ir::{
    Comparison, ObjectReceipt, ReceiptId, ReceiptReference, RevealUntilMembers, reveal_until,
};
use alloc::collections::BTreeSet;

pub(super) fn lower(
    context: &mut BodyContext<'_>,
    value: &ast::RevealUntil,
    path: &str,
) -> Result<Action, LoweringError> {
    let ast::SelfPlayer::Controller = value.sel.who;
    let ast::DeckZone::Deck = value.sel.zone;
    let ast::RevealFollower::Follower = value.sel.kind;
    if value.n == 0 {
        return Err(unsupported(path));
    }
    let (comparison, threshold) = match (&value.sel.orig_cost_le, &value.sel.orig_cost_gt) {
        (Some(maximum), None) => (
            Comparison::LessEqual,
            Expr::Literal(Int(
                i64::try_from(*maximum).map_err(|_overflow| unsupported(path))?
            )),
        ),
        (None, Some(minimum)) => (
            Comparison::Greater,
            context.number(minimum, path, &mut BTreeSet::new())?,
        ),
        // Without a cost bound every follower matches; every original cost is at least zero.
        (None, None) => (Comparison::GreaterEqual, Expr::Literal(Int(0))),
        (Some(_), Some(_)) => return Err(unsupported(path)),
    };
    let candidate = Binding::new(context.allocator.id(path)?, context.scope);
    Ok(Action::RevealUntil {
        deck: super::PlayerRef::Controller {},
        candidate,
        predicate: reveal_until::filter(candidate, comparison, threshold),
        required: Expr::Literal(Nat(value.n)),
    })
}

pub(super) fn remember(
    context: &mut BodyContext<'_>,
    value: &ast::RevealUntil,
    receipt: ReceiptId,
    path: &str,
) -> Result<(), LoweringError> {
    for (name, members) in [
        (&value.bind, RevealUntilMembers::Revealed),
        (&value.matched, RevealUntilMembers::Matched),
    ] {
        if name.is_empty()
            || context.local.targets.contains_key(name)
            || context.local.observations.contains_key(name)
            || context.local.searches.contains(name)
            || context.receipt_reads.evolutions.contains_key(name)
        {
            return Err(unsupported(path));
        }
        context.local.observations.insert(
            name.clone(),
            ObjectReceipt::RevealUntil {
                receipt: ReceiptReference::new(receipt),
                members,
            },
        );
    }
    Ok(())
}
