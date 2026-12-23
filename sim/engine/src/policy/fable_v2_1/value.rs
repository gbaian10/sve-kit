//! The value of a board on which the seat ends its turn.
//!
//! Everything is read as if the seat passed at once: followers it leaves acted can be
//! attacked, the other seat's whole field attacks next, and play points left are lost.

use super::board::{Board, Keyword, Side, Unit};
use super::profile::{DECK_MARGIN, HAND_COST_CAP, Weights};

/// Cards a hand keeps at the end of a turn.
const HAND_LIMIT: i64 = 7;
/// The cost assumed of a card the seat is quoted none for.
pub(super) const UNQUOTED_COST: i64 = 3;

/// The value of a leader's life: each point is worth more the fewer are left.
fn life_curve(life: i64) -> i64 {
    const BANDS: [(i64, i64, i64); 4] = [(0, 5, 220), (5, 10, 150), (10, 15, 110), (15, 20, 80)];
    let mut value = life.saturating_sub(20).max(0).saturating_mul(40);
    for (low, high, weight) in BANDS {
        let points = life.min(high).saturating_sub(low).max(0);
        value = value.saturating_add(points.saturating_mul(weight));
    }
    value
}

fn percent(value: i64, share: i64) -> i64 {
    value.saturating_mul(share).checked_div(100).unwrap_or(0)
}

/// `certain` and `feared` mixed by the percent `share` of the feared one.
fn blend(certain: i64, feared: i64, share: i64) -> i64 {
    percent(certain, 100_i64.saturating_sub(share)).saturating_add(percent(feared, share))
}

/// What a follower on the field is worth to its controller.
pub(super) fn worth(unit: &Unit<'_>, weights: &Weights) -> i64 {
    let mut value = weights
        .unit_base
        .saturating_add(unit.attack.saturating_mul(weights.unit_attack))
        .saturating_add(unit.life.saturating_mul(weights.unit_life));
    for (keyword, bonus) in [
        (Keyword::Ward, weights.ward),
        (Keyword::Bane, weights.bane),
        (Keyword::Aura, weights.aura),
        (Keyword::Intimidate, weights.intimidate),
        (Keyword::Assail, weights.assail),
        (Keyword::Drain, unit.attack.saturating_mul(weights.drain)),
    ] {
        if unit.has(keyword) {
            value = value.saturating_add(bonus);
        }
    }
    value
}

fn total(units: &[Unit<'_>], weights: &Weights) -> i64 {
    units
        .iter()
        .fold(0_i64, |sum, unit| sum.saturating_add(worth(unit, weights)))
}

/// What the other seat's field is expected to do on its turn.
struct Reply {
    /// Value the seat loses to attacks that pay for the attacker.
    loss: i64,
    /// Damage the attackers left over deal to the leader.
    incoming: i64,
    /// Damage to the leader if every attacker went for it through the guards.
    worst: i64,
    /// Attack of the seat's followers that are still there afterwards.
    surviving: i64,
    /// Worth of the followers left within reach of attackers the other seat has yet to bring.
    risk: i64,
}

/// Percent of the attackers a seat brings from its hand that destroy a follower of this life.
const fn frail(life: i64) -> i64 {
    match life {
        ..=2 => 100,
        3 => 85,
        4 => 70,
        5 => 55,
        _ => 40,
    }
}

/// The other seat's best attacks, greedily: its followers stand again on its turn, and each
/// may attack one acted follower or the leader. A guard that survives keeps the rest safe.
fn reply(mine: &[Unit<'_>], theirs: &[Unit<'_>], guarding: bool, weights: &Weights) -> Reply {
    let reached = |unit: &Unit<'_>| !unit.has(Keyword::Intimidate);
    let blocks =
        |unit: &Unit<'_>| unit.has(Keyword::Ward) && (unit.acted || guarding) && reached(unit);
    let exposed =
        |unit: &Unit<'_>| (unit.acted || (guarding && unit.has(Keyword::Ward))) && reached(unit);
    let mut order: Vec<&Unit<'_>> = mine.iter().filter(|unit| exposed(unit)).collect();
    // Guards are attacked first; among equals the most valuable follower is.
    order.sort_by_key(|unit| (!blocks(unit), worth(unit, weights).saturating_neg()));
    let mut spent = vec![false; theirs.len()];
    let mut reply = Reply {
        loss: 0,
        incoming: 0,
        worst: 0,
        surviving: mine
            .iter()
            .fold(0_i64, |sum, unit| sum.saturating_add(unit.attack)),
        risk: 0,
    };
    let mut walled = false;
    for unit in order {
        if walled && !blocks(unit) {
            continue;
        }
        let mut best: Option<(usize, i64)> = None;
        for (index, attacker) in theirs.iter().enumerate() {
            if spent.get(index).copied().unwrap_or(true) || !attacker.fells(unit) {
                continue;
            }
            let paid = if unit.fells(attacker) {
                worth(attacker, weights)
            } else {
                0
            };
            let gain = worth(unit, weights).saturating_sub(paid);
            if best.is_none_or(|(_, kept)| gain > kept) {
                best = Some((index, gain));
            }
        }
        match best {
            Some((index, gain)) if gain > 0 => {
                if let Some(used) = spent.get_mut(index) {
                    *used = true;
                }
                reply.loss = reply.loss.saturating_add(gain);
                reply.surviving = reply.surviving.saturating_sub(unit.attack);
            }
            Some(_) | None => {
                walled |= blocks(unit);
                let stake = percent(worth(unit, weights), frail(unit.life));
                reply.risk = reply.risk.saturating_add(stake);
            }
        }
    }
    let mut power = 0_i64;
    for (attacker, used) in theirs.iter().zip(&spent) {
        power = power.saturating_add(attacker.attack);
        if !used && !walled {
            reply.incoming = reply.incoming.saturating_add(attacker.attack);
        }
    }
    let wall = mine
        .iter()
        .filter(|unit| blocks(unit))
        .fold(0_i64, |sum, unit| sum.saturating_add(unit.life));
    reply.worst = power.saturating_sub(wall).max(0);
    reply
}

/// What a card in the seat's own hand is worth at the cost it is quoted.
pub(super) fn held(cost: Option<i64>, weights: &Weights) -> i64 {
    let cost = cost.unwrap_or(UNQUOTED_COST).clamp(0, HAND_COST_CAP);
    weights
        .hand_card
        .saturating_add(cost.saturating_mul(weights.hand_cost))
}

fn hand(board: &Board<'_>, weights: &Weights) -> i64 {
    let mut values: Vec<i64> = board
        .hand_costs
        .iter()
        .map(|cost| held(*cost, weights))
        .collect();
    // The cheapest cards are the ones discarded over the hand limit.
    values.sort_unstable_by_key(|value| value.saturating_neg());
    let kept = usize::try_from(HAND_LIMIT).unwrap_or(usize::MAX);
    values
        .iter()
        .take(kept)
        .fold(0_i64, |sum, value| sum.saturating_add(*value))
}

fn short(side: &Side<'_>) -> i64 {
    DECK_MARGIN.saturating_sub(side.deck).max(0)
}

fn valued(board: &Board<'_>, weights: &Weights, guarding: bool) -> i64 {
    let (mine, theirs) = (&board.mine, &board.theirs);
    let reply = reply(&mine.units, &theirs.units, guarding, weights);

    let mut own = blend(
        life_curve(mine.life),
        life_curve(mine.life.saturating_sub(reply.incoming).max(0)),
        weights.incoming,
    );
    if reply.worst >= mine.life {
        own = own.saturating_sub(weights.lethal_threat);
    }
    // Their guards are taken to be acted when the turn comes back.
    let wall = theirs
        .units
        .iter()
        .filter(|unit| unit.has(Keyword::Ward) && !unit.has(Keyword::Intimidate))
        .fold(0_i64, |sum, unit| sum.saturating_add(unit.life));
    let outgoing = reply.surviving.saturating_sub(wall).max(0);
    let mut other = blend(
        life_curve(theirs.life),
        life_curve(theirs.life.saturating_sub(outgoing).max(0)),
        weights.outgoing,
    );
    if outgoing >= theirs.life {
        other = other.saturating_sub(weights.lethal_setup);
    }

    // A seat with few cards brings fewer attackers from its hand.
    let threat = theirs.hand.saturating_add(1).clamp(1, 3);
    let risk = percent(reply.risk, weights.exposed)
        .saturating_mul(threat)
        .checked_div(3)
        .unwrap_or(0);
    let field = total(&mine.units, weights)
        .saturating_sub(percent(reply.loss, weights.trade_fear))
        .saturating_sub(risk)
        .saturating_sub(total(&theirs.units, weights));
    let cards = hand(board, weights)
        .saturating_sub(
            theirs
                .hand
                .min(HAND_LIMIT)
                .saturating_mul(weights.their_hand),
        )
        .saturating_add(
            mine.ex
                .saturating_sub(theirs.ex)
                .saturating_mul(weights.ex_card),
        )
        .saturating_add(
            mine.amulets
                .saturating_sub(theirs.amulets)
                .saturating_mul(weights.amulet),
        );
    let points = mine
        .ep
        .saturating_sub(theirs.ep)
        .saturating_mul(weights.ep)
        .saturating_add(
            mine.sep
                .saturating_sub(theirs.sep)
                .saturating_mul(weights.sep),
        )
        .saturating_sub(mine.pp.saturating_mul(weights.pp_waste));
    let decks = short(theirs)
        .saturating_sub(short(mine))
        .saturating_mul(weights.deck_out);

    percent(own, weights.own_life)
        .saturating_sub(percent(other, weights.their_life))
        .saturating_add(field)
        .saturating_add(cards)
        .saturating_add(points)
        .saturating_add(decks)
}

fn guards_stand(board: &Board<'_>) -> bool {
    board
        .mine
        .units
        .iter()
        .any(|unit| unit.has(Keyword::Ward) && !unit.acted)
}

/// Whether acting the seat's standing guards at the end of this turn is worth more than
/// keeping them out of reach.
pub(super) fn guarding(board: &Board<'_>, weights: &Weights) -> bool {
    guards_stand(board) && valued(board, weights, true) >= valued(board, weights, false)
}

/// The value of ending the turn on `board`, with the standing guards acted or not, whichever
/// is worth more.
pub(super) fn settled(board: &Board<'_>, weights: &Weights) -> i64 {
    let kept = valued(board, weights, false);
    if guards_stand(board) {
        kept.max(valued(board, weights, true))
    } else {
        kept
    }
}
