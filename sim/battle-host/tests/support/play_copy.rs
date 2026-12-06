use sve_battle_contract::{Command, QuestionId};
use sve_engine::game::player::{MainIntentKind, QuestionShape, SubmissionKind, Viewer};
use sve_engine::policy::{BasicPolicy, Choice, PolicyFailure, Stop, Strategy};

/// `BasicPolicy` in the one-printing fixture, playing the requested copy at its first play.
pub(crate) struct PlayCopy {
    inner: BasicPolicy,
    copy: usize,
    pub(crate) play_question: Option<QuestionId>,
    pending: Option<Choice>,
}

impl PlayCopy {
    pub(crate) const fn new(viewer: Viewer, copy: usize) -> Self {
        Self {
            inner: BasicPolicy::new(viewer),
            copy,
            play_question: None,
            pending: None,
        }
    }
}

impl Strategy for PlayCopy {
    fn viewer(&self) -> Viewer {
        self.inner.viewer()
    }

    fn answer(&mut self, stop: &Stop<'_>) -> Result<Command, PolicyFailure> {
        let mut choice = self.inner.choose(stop.observation(), stop.question())?;
        if self.play_question.is_none()
            && let Choice::MainAction { intent, .. } = &mut choice
            && matches!(intent.kind, MainIntentKind::Play { .. })
            && let QuestionShape::ActionWindow(actions) = stop.question()
        {
            let alternative = actions
                .intents
                .iter()
                .filter(|action| matches!(action.kind, MainIntentKind::Play { .. }))
                .nth(self.copy)
                .ok_or(PolicyFailure::InvalidQuestion)?;
            *intent = alternative.clone();
            self.play_question = Some(stop.wire().id.clone());
        }
        let command = stop
            .command(&choice)
            .map_err(|_error| PolicyFailure::InvalidQuestion)?;
        self.pending = Some(choice);
        Ok(command)
    }

    fn submitted(&mut self, _command: &Command, result: SubmissionKind) {
        if let Some(choice) = self.pending.take() {
            self.inner.record_submission(&choice, result);
        }
    }
}
