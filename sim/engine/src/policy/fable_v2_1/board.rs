//! What the evaluation reads of one observation: both seats' leaders, followers and counts.

use crate::game::player::observation::{
    CardObservation, Observation, ObservedZone, PlayerObservation,
};
use crate::game::player::{ObjectHandle, Viewer};
use crate::ir::{EvolutionState, Posture};

/// A keyword the evaluation reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Keyword {
    Ward,
    Bane,
    Drain,
    Aura,
    Intimidate,
    Assail,
}

impl Keyword {
    const ALL: [Self; 6] = [
        Self::Ward,
        Self::Bane,
        Self::Drain,
        Self::Aura,
        Self::Intimidate,
        Self::Assail,
    ];

    /// The keyword as an observation may state it: the registered rules name, or the
    /// engine's own key where the registry names none.
    const fn names(self) -> [&'static str; 2] {
        match self {
            Self::Ward => ["守護", "guard"],
            Self::Bane => ["必殺", "bane"],
            Self::Drain => ["ドレイン", "drain"],
            Self::Aura => ["オーラ", "aura"],
            Self::Intimidate => ["威圧", "intimidate"],
            Self::Assail => ["指定攻撃", "assail"],
        }
    }

    const fn bit(self) -> u8 {
        match self {
            Self::Ward => 1,
            Self::Bane => 2,
            Self::Drain => 4,
            Self::Aura => 8,
            Self::Intimidate => 16,
            Self::Assail => 32,
        }
    }
}

/// One follower on a field.
#[derive(Clone, Copy, Debug)]
pub(super) struct Unit<'seen> {
    pub(super) handle: &'seen ObjectHandle,
    pub(super) attack: i64,
    pub(super) life: i64,
    pub(super) acted: bool,
    /// The bits of the keywords it has.
    keywords: u8,
}

impl<'seen> Unit<'seen> {
    pub(super) fn read(card: &'seen CardObservation) -> Option<Self> {
        let state = card.properties.state.as_ref()?;
        let numbers = state.stats?;
        let keywords = Keyword::ALL
            .into_iter()
            .filter(|keyword| {
                let names = keyword.names();
                state
                    .keywords
                    .iter()
                    .any(|stated| names.contains(&stated.as_str()))
            })
            .fold(0, |bits, keyword| bits | keyword.bit());
        Some(Self {
            handle: &card.handle,
            attack: numbers.attack.max(0),
            life: numbers.life.max(0),
            acted: state.posture == Posture::Acted,
            keywords,
        })
    }

    pub(super) const fn has(&self, keyword: Keyword) -> bool {
        self.keywords & keyword.bit() != 0
    }

    /// Whether this follower destroys `other` when the two fight.
    pub(super) const fn fells(&self, other: &Unit<'_>) -> bool {
        self.attack > 0 && (self.attack >= other.life || self.has(Keyword::Bane))
    }
}

/// One seat's public resources and what it has in each zone.
#[derive(Clone, Debug)]
pub(super) struct Side<'seen> {
    pub(super) life: i64,
    pub(super) pp: i64,
    pub(super) ep: i64,
    pub(super) sep: i64,
    pub(super) hand: i64,
    pub(super) deck: i64,
    pub(super) ex: i64,
    pub(super) units: Vec<Unit<'seen>>,
    /// Field cards that are no followers.
    pub(super) amulets: i64,
}

fn count(cards: u64) -> i64 {
    i64::try_from(cards).unwrap_or(i64::MAX)
}

impl<'seen> Side<'seen> {
    fn read(player: &'seen PlayerObservation) -> Self {
        let resources = player.resources;
        let mut side = Self {
            life: resources.life,
            pp: resources.pp.max(0),
            ep: resources.ep.max(0),
            sep: resources.sep.max(0),
            hand: 0,
            deck: 0,
            ex: 0,
            units: Vec::new(),
            amulets: 0,
        };
        for zone in &player.zones {
            match zone.kind {
                ObservedZone::Hand => side.hand = count(zone.count),
                ObservedZone::Deck => side.deck = count(zone.count),
                ObservedZone::Ex => side.ex = count(zone.count),
                ObservedZone::Field => {
                    side.units = zone
                        .cards
                        .iter()
                        .filter_map(|member| Unit::read(&member.card))
                        .collect();
                    let units = i64::try_from(side.units.len()).unwrap_or(i64::MAX);
                    side.amulets = count(zone.count).saturating_sub(units).max(0);
                }
                ObservedZone::EvolveDeck
                | ObservedZone::Cemetery
                | ObservedZone::Banish
                | ObservedZone::Resolution
                | ObservedZone::Evolution
                | ObservedZone::Race
                | ObservedZone::Drive
                | ObservedZone::Trigger
                | ObservedZone::Equipment
                | ObservedZone::LimitBreak => {}
            }
        }
        side
    }

    /// The follower `handle` names, when it is on this seat's field.
    pub(super) fn unit(&self, handle: &ObjectHandle) -> Option<&Unit<'seen>> {
        self.units.iter().find(|unit| unit.handle == handle)
    }
}

/// Both seats as the observing seat sees them.
#[derive(Clone, Debug)]
pub(super) struct Board<'seen> {
    pub(super) mine: Side<'seen>,
    pub(super) theirs: Side<'seen>,
    /// The cost quoted for each card in the seat's own hand; a card without a quote has none.
    pub(super) hand_costs: Vec<Option<i64>>,
}

impl<'seen> Board<'seen> {
    pub(super) fn read(observation: &'seen Observation) -> Self {
        let [first, second] = &observation.players;
        let (own, other) = match observation.viewer {
            Viewer::P1 => (first, second),
            Viewer::P2 => (second, first),
        };
        let hand = own
            .zones
            .iter()
            .find(|zone| zone.kind == ObservedZone::Hand);
        let hand_costs = hand.map_or_else(Vec::new, |zone| {
            zone.cards
                .iter()
                .map(|member| cost_of(observation, &member.card.handle))
                .collect()
        });
        Self {
            mine: Side::read(own),
            theirs: Side::read(other),
            hand_costs,
        }
    }
}

/// The play points the seat is quoted for its own card `handle`, when the whole cost is known.
pub(super) fn cost_of(observation: &Observation, handle: &ObjectHandle) -> Option<i64> {
    observation
        .costs
        .cards
        .iter()
        .find(|quote| &quote.card == handle)
        .and_then(|quote| quote.cost.total_pp)
}

const fn mix(digest: u64, value: u64) -> u64 {
    // FNV-1a over whole words: equal boards give equal digests on every platform.
    (digest ^ value).wrapping_mul(0x0000_0100_0000_01B3)
}

fn mix_text(digest: u64, text: &str) -> u64 {
    text.bytes().fold(mix(digest, 0xFF), |digest, byte| {
        mix(digest, u64::from(byte))
    })
}

const fn mix_number(digest: u64, value: i64) -> u64 {
    mix(digest, u64::from_le_bytes(value.to_le_bytes()))
}

/// Use a compact board summary to spend fewer edges on different orders of similar actions.
pub(super) fn signature(observation: &Observation) -> u64 {
    let mut digest = 0xCBF2_9CE4_8422_2325_u64;
    for player in &observation.players {
        let resources = player.resources;
        for value in [
            resources.life,
            resources.pp,
            resources.maximum_pp,
            resources.ep,
            resources.sep,
        ] {
            digest = mix_number(digest, value);
        }
        digest = mix(
            digest,
            u64::try_from(player.effects.len()).unwrap_or(u64::MAX),
        );
        for zone in &player.zones {
            digest = mix(digest, zone.count);
            let listed = matches!(
                zone.kind,
                ObservedZone::Field | ObservedZone::Hand | ObservedZone::Ex
            );
            if !listed {
                continue;
            }
            for member in &zone.cards {
                let properties = &member.card.properties;
                digest = mix_text(digest, &properties.card);
                digest = mix(digest, properties.face);
                let Some(state) = &properties.state else {
                    continue;
                };
                let (attack, life) = state
                    .stats
                    .map_or((0, 0), |numbers| (numbers.attack, numbers.life));
                digest = mix_number(digest, attack);
                digest = mix_number(digest, life);
                digest = mix(digest, u64::from(state.posture == Posture::Acted));
                digest = mix(
                    digest,
                    match state.evolution {
                        EvolutionState::Base => 0,
                        EvolutionState::Evolved => 1,
                        EvolutionState::SuperEvolved => 2,
                    },
                );
                for keyword in &state.keywords {
                    digest = mix_text(digest, keyword);
                }
                for counter in &state.counters {
                    digest = mix(mix_text(digest, &counter.name), counter.amount);
                }
                let effects = u64::try_from(state.effects.len()).unwrap_or(u64::MAX);
                digest = mix(digest, effects);
            }
        }
    }
    digest
}
