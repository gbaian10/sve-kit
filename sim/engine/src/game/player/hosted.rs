use super::{
    Command, DecisionShape, Input, MainIntent, MainKind, Question, QuestionPurpose, QuestionShape,
    QuestionToken, Submission, SubmissionKind, Viewer, Waiting,
};
use crate::battle::{BattleReferences, EventFeed, FeedUpdate, ProjectionError};
#[cfg(feature = "bench-probes")]
use crate::bench_probes::{copied_game, live_table};
use crate::game::Game;
use alloc::borrow::Cow;
use alloc::sync::Arc;
#[cfg(feature = "bench-probes")]
use core::ptr::from_ref;
use std::sync::OnceLock;
use sve_battle_contract::presentation::Notice;

#[derive(Default)]
pub(in crate::game) struct InputCache(Option<OnceLock<Arc<[Input; 2]>>>);

impl Clone for InputCache {
    fn clone(&self) -> Self {
        #[cfg(feature = "bench-probes")]
        copied_game();
        // Rule probes and rollback targets are free to mutate independently.
        Self::default()
    }
}

/// The input of the stop a main action was submitted at, kept only while that submission runs
/// so the origin of a declaration made there can share it. Copies never carry it.
#[derive(Default)]
pub(in crate::game) struct StopInputs(Option<Arc<[Input; 2]>>);

impl Clone for StopInputs {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl InputCache {
    /// What this stop has already worked out, for the declarations made at it.
    pub(super) fn stop(&self) -> StopInputs {
        StopInputs(self.0.as_ref().and_then(OnceLock::get).cloned())
    }

    /// A frozen origin's input: the one its stop worked out, otherwise worked out on first read.
    pub(in crate::game) fn origin(stop: StopInputs) -> Self {
        Self(Some(stop.0.map_or_else(OnceLock::new, OnceLock::from)))
    }

    pub(super) const fn enabled(&self) -> bool {
        self.0.is_some()
    }

    pub(in crate::game) const fn lazy() -> Self {
        Self(Some(OnceLock::new()))
    }

    pub(super) fn prepared(question: Question) -> Self {
        let input = Self::split(Box::new(question));
        Self(Some(OnceLock::from(Arc::new(input))))
    }

    pub(super) fn read(&self, game: &Game, viewer: Viewer) -> Input {
        self.inspect(game, viewer).into_owned()
    }

    pub(super) fn inspect(&self, game: &Game, viewer: Viewer) -> Cow<'_, Input> {
        self.cached(game, viewer).map_or_else(
            || Cow::Owned(game.compute_player_input(Some(viewer))),
            Cow::Borrowed,
        )
    }

    fn cached(&self, game: &Game, viewer: Viewer) -> Option<&Input> {
        let stop = self.0.as_ref()?;
        let [first, second] = stop
            .get_or_init(|| Arc::new(Self::read_stop(game)))
            .as_ref();
        Some(match viewer {
            Viewer::P1 => first,
            Viewer::P2 => second,
        })
    }

    fn read_stop(game: &Game) -> [Input; 2] {
        match game.compute_player_input(None) {
            Input::Question(question) => Self::split(question),
            Input::Finished { winner } => [Input::Finished { winner }, Input::Finished { winner }],
            // A private question can fail while its public waiting summary is still readable.
            Input::EngineFault | Input::Waiting(_) => {
                [Viewer::P1, Viewer::P2].map(|viewer| game.compute_player_input(Some(viewer)))
            }
        }
    }

    fn split(question: Box<Question>) -> [Input; 2] {
        // Match the public waiting summary in compute_player_input.
        let dice = match question.shape {
            QuestionShape::Decision(DecisionShape::DiceReroll { value, remaining }) => {
                Some((value, remaining))
            }
            QuestionShape::ActionWindow(_)
            | QuestionShape::Closing(_)
            | QuestionShape::Decision(_)
            | QuestionShape::Evolution(_)
            | QuestionShape::Opening(_) => None,
        };
        let actor = question.actor;
        let waiting = Input::Waiting(Waiting { actor, dice });
        let input = Input::Question(question);
        match actor {
            Viewer::P1 => [input, waiting],
            Viewer::P2 => [waiting, input],
        }
    }

    pub(super) fn after_submission(mut self, kind: SubmissionKind) -> Self {
        if kind != SubmissionKind::Rejected
            && let Some(stop) = &mut self.0
        {
            *stop = OnceLock::new();
        }
        self
    }
}

/// A player-controlled authority with inputs shared between submissions and projections.
#[derive(Debug)]
pub struct HostedGame(Game);

impl HostedGame {
    /// Take ownership after authority setup. The host can advance rules only by submitting commands.
    #[must_use]
    pub fn new(mut game: Game) -> Self {
        game.player_inputs = InputCache::lazy();
        // Hosts consume the player journal. Only the authority-facing APIs need Step JSON.
        game.skip_step_events = true;
        game.emitted.clear();
        Self(game)
    }

    /// Read the current authority without changing its rules state.
    #[must_use]
    pub const fn game(&self) -> &Game {
        &self.0
    }

    pub(crate) fn input(&self, viewer: Viewer) -> &Input {
        self.0
            .player_inputs
            .cached(&self.0, viewer)
            .unwrap_or(&Input::EngineFault)
    }

    pub(crate) fn deferred_question(&self) -> Option<(Viewer, QuestionToken, QuestionPurpose)> {
        // Once a reader has built this stop, answers go through that question.
        if self.0.player_inputs.0.as_ref()?.get().is_some() {
            return None;
        }
        self.0.deferred_question()
    }

    pub(crate) fn first_main_intent(
        &self,
        actor: Viewer,
        kinds: impl Iterator<Item = MainKind>,
    ) -> crate::Result<Option<MainIntent>> {
        let Some((asked, token, QuestionPurpose::MainAction)) = self.deferred_question() else {
            return Ok(None);
        };
        if asked != actor {
            return Ok(None);
        }
        let mut intents = Vec::new();
        for kind in kinds {
            self.0
                .append_main_intents(actor, token, kind, true, &mut intents)?;
            if let Some(intent) = intents.pop() {
                return Ok(Some(intent));
            }
        }
        Ok(None)
    }

    /// A separate game at the same stop. It keeps the input already prepared for this stop,
    /// which a plain copy of the game would have to work out again.
    pub(crate) fn fork(&self) -> Self {
        let mut game = self.0.clone();
        game.player_inputs = InputCache(Some(
            self.0
                .player_inputs
                .0
                .as_ref()
                .and_then(OnceLock::get)
                .cloned()
                .map_or_else(OnceLock::new, OnceLock::from),
        ));
        Self(game)
    }

    /// Submit an authenticated command and prepare the next input.
    #[must_use]
    pub fn submit(&mut self, viewer: Viewer, command: Command) -> Submission {
        let (kind, input) = self.apply(viewer, command);
        Submission {
            kind,
            input: input.clone(),
        }
    }

    pub(crate) fn apply(&mut self, viewer: Viewer, command: Command) -> (SubmissionKind, &Input) {
        let kind = self.apply_command(viewer, command, None);
        (kind, self.input(viewer))
    }

    pub(crate) fn apply_command(
        &mut self,
        viewer: Viewer,
        command: Command,
        selected_main: Option<&MainIntent>,
    ) -> SubmissionKind {
        #[cfg(feature = "bench-probes")]
        let _live = live_table(from_ref(&self.0.state.objects).addr());
        self.0.apply_player_command(viewer, command, selected_main)
    }

    /// Transfer short-lived disclosures to this seat's channel.
    /// # Errors
    /// Refuses unavailable references or disclosures.
    pub fn take_battle_notices(
        &mut self,
        viewer: Viewer,
        references: &BattleReferences,
    ) -> Result<Vec<Notice>, ProjectionError> {
        self.0.take_battle_notices(viewer, references)
    }

    /// Record the delivered state and collect the events for this update.
    pub fn deliver_events(
        &mut self,
        feed: &mut EventFeed,
        references: &BattleReferences,
        baseline: bool,
    ) -> FeedUpdate {
        if baseline {
            feed.baseline(&mut self.0)
        } else {
            feed.deliver(&mut self.0, references)
        }
    }
}

#[cfg(test)]
mod tests;
