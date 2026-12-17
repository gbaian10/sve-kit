use super::*;

pub(super) const fn insertion() -> Action {
    Action::ScheduleTurn {
        player: PlayerRef::Controller {},
        operation: TurnOperation::InsertBefore {
            anchor: ScheduleAnchor::NextTurn {},
        },
        occurrence: Binding::new(99, ScopeId(1)),
    }
}
