//! What the turn planner values and how widely it searches.

/// What the turn planner counts. The evaluation's terms are in hundredths of a point, a point being
/// about one life of a healthy leader; percentages and the search's widths say so themselves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Weights {
    /// Percent the life curve of the seat's own leader is scaled by.
    pub(super) own_life: i64,
    /// Percent the life curve of the opposing leader is scaled by.
    pub(super) their_life: i64,
    /// A follower on the field, before its numbers.
    pub(super) unit_base: i64,
    /// Each point of a follower's attack.
    pub(super) unit_attack: i64,
    /// Each point of a follower's remaining life.
    pub(super) unit_life: i64,
    /// A follower that guards its leader.
    pub(super) ward: i64,
    /// A follower that destroys whatever it fights.
    pub(super) bane: i64,
    /// Each point of attack of a follower that heals its leader.
    pub(super) drain: i64,
    /// A follower the other seat's effects cannot choose.
    pub(super) aura: i64,
    /// A follower that cannot be attacked.
    pub(super) intimidate: i64,
    /// A follower that may attack standing followers.
    pub(super) assail: i64,
    /// Percent of a profitable attack on an exposed follower that is counted as lost.
    pub(super) trade_fear: i64,
    /// Percent of an acted follower's worth counted as lost to attackers that are not on the
    /// field yet.
    pub(super) exposed: i64,
    /// Percent of the damage the other seat's field can deal that is counted as dealt.
    pub(super) incoming: i64,
    /// Percent of the damage the seat's own field can deal next turn that is counted as dealt.
    pub(super) outgoing: i64,
    /// The other seat's field can end the game on its next turn.
    pub(super) lethal_threat: i64,
    /// The seat's own field can end the game on its next turn.
    pub(super) lethal_setup: i64,
    /// A card in the seat's own hand, before its cost.
    pub(super) hand_card: i64,
    /// Each point of cost of a card in the seat's own hand, up to [`HAND_COST_CAP`].
    pub(super) hand_cost: i64,
    /// A card in the other seat's hand.
    pub(super) their_hand: i64,
    /// A card in an EX area.
    pub(super) ex_card: i64,
    /// A field card that is no follower.
    pub(super) amulet: i64,
    /// Each play point the seat leaves unspent.
    pub(super) pp_waste: i64,
    /// Each evolution point left.
    pub(super) ep: i64,
    /// A super evolution point left.
    pub(super) sep: i64,
    /// Each card a deck is short of [`DECK_MARGIN`].
    pub(super) deck_out: i64,
    /// Answers tried for each question a root action asks.
    pub(super) root_breadth: i64,
    /// Answers tried for each question a deeper action asks; only the best is followed.
    pub(super) deep_breadth: i64,
    /// What each further action of a line costs its node's place in the queue.
    pub(super) depth_cost: i64,
}

/// Costs above this add nothing to a hand card's value: the card is too far from being played.
pub(super) const HAND_COST_CAP: i64 = 7;
/// Cards in a deck below which running out is counted.
pub(super) const DECK_MARGIN: i64 = 4;

impl Weights {
    pub(super) const BALANCED: Self = Self {
        own_life: 100,
        their_life: 100,
        unit_base: 100,
        unit_attack: 100,
        unit_life: 80,
        ward: 60,
        bane: 120,
        drain: 30,
        aura: 60,
        intimidate: 80,
        assail: 60,
        trade_fear: 70,
        exposed: 30,
        incoming: 50,
        outgoing: 35,
        lethal_threat: 2_500,
        lethal_setup: 500,
        hand_card: 160,
        hand_cost: 20,
        their_hand: 220,
        ex_card: 150,
        amulet: 180,
        pp_waste: 30,
        ep: 120,
        sep: 200,
        deck_out: 500,
        root_breadth: 4,
        deep_breadth: 2,
        depth_cost: 20,
    };
}
