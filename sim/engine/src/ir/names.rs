//! Closed self-name declarations shared by lowering and runtime admission.
use super::{
    Ability, CardName, CharacteristicPatch, ContinuousLayer, Duration, Effect, EffectTarget,
    ObjectOperand, Selector, TimestampBasis, ZoneKind,
};

pub(crate) const ALL_ZONES: [ZoneKind; 13] = [
    ZoneKind::Deck,
    ZoneKind::Hand,
    ZoneKind::Field,
    ZoneKind::Ex,
    ZoneKind::Cemetery,
    ZoneKind::Banish,
    ZoneKind::Evolve,
    ZoneKind::Resolution,
    ZoneKind::Race,
    ZoneKind::Drive,
    ZoneKind::Trigger,
    ZoneKind::Equipment,
    ZoneKind::LimitBreak,
];

pub(crate) fn name(ability: &Ability) -> Option<&CardName> {
    if !ability.is_printed_static()
        || !(ability.active_zones == [ZoneKind::Field] || ability.active_zones == ALL_ZONES)
    {
        return None;
    }
    let [
        Effect::Continuous {
            source,
            target: EffectTarget::Dynamic { selector },
            condition: None,
            patch: CharacteristicPatch::AddName { name },
            layer: ContinuousLayer::NonNumeric,
            timestamp,
            active_zones,
            duration,
            ..
        },
    ] = ability.declarations.as_slice()
    else {
        return None;
    };
    (source == &ability.source
        && active_zones == &ability.active_zones
        && !name.0.is_empty()
        && *selector
            == (Selector::Objects {
                objects: vec![ObjectOperand::SourceHolder {}],
            })
        && *timestamp
            == (TimestampBasis::ZoneEntry {
                object: ObjectOperand::SourceHolder {},
            })
        && *duration == Duration::permanent())
    .then_some(name)
}
