//! Disclosed occurrences are observations, never answerable authority identities.

use super::{BattleReferences, ProjectionError, objects::ObjectScope, sources};
use crate::catalog::Catalog;
use crate::game::player::{Viewer, observation as native};
use core::result;
use sve_battle_contract::{Nat, Seat, observation as wire};

type Result<T> = result::Result<T, ProjectionError>;

/// Project disclosed pending occurrences from one authority-produced observation.
///
/// Runner fixtures supply observations directly; hosts use `Game::battle_observation`
/// so all board components share one authority read and object scope.
///
/// # Errors
/// Refuses mismatched catalogs, unknown printing or face coordinates, foreign
/// current handles, cross-viewer admission budgets and inexact wire integers.
#[cfg(all(test, feature = "runner"))]
pub(super) fn project_pending(
    catalog: &Catalog,
    references: &BattleReferences,
    observation: &native::Observation,
) -> Result<Vec<wire::PendingTrigger>> {
    references.validate_catalog(catalog)?;
    let objects = ObjectScope::new(observation)?;
    scoped(catalog, references, observation, &objects)
}

pub(super) fn scoped(
    catalog: &Catalog,
    references: &BattleReferences,
    observation: &native::Observation,
    objects: &ObjectScope<'_>,
) -> Result<Vec<wire::PendingTrigger>> {
    observation
        .pending
        .iter()
        .map(|pending| {
            if pending.controller != observation.viewer && pending.admission_remaining.is_some() {
                return Err(ProjectionError::Unavailable);
            }
            Ok(wire::PendingTrigger {
                source: sources::source(catalog, references, objects, &pending.source)?,
                controller: match pending.controller {
                    Viewer::P1 => Seat::P1,
                    Viewer::P2 => Seat::P2,
                },
                timing: pending.timing,
                admission_remaining: pending
                    .admission_remaining
                    .map(Nat::try_from)
                    .transpose()
                    .map_err(ProjectionError::from)?,
            })
        })
        .collect()
}
