use super::AnswerError;
use crate::game::player;
use crate::ir::Nat;
use sve_battle_contract::{Answer, question as wire};

#[derive(Clone, Copy)]
pub(in crate::battle::question) enum Binding {
    OptionalCost,
    ResolutionPayment,
    May,
}

pub(super) fn project(
    binding: Binding,
) -> (wire::QuestionUse, wire::QuestionShape, super::Binding) {
    let usage = match binding {
        Binding::OptionalCost => wire::QuestionUse::OptionalCost,
        Binding::ResolutionPayment => wire::QuestionUse::ResolutionPayment,
        Binding::May => wire::QuestionUse::MayEffect,
    };
    (
        usage,
        wire::QuestionShape::Confirm {
            // Both booleans mirror the native input domain; submission checks affordability.
            allowed: vec![false, true],
            subject: None,
            origin: None,
        },
        super::Binding::Confirm(binding),
    )
}

impl Binding {
    pub(super) fn answer(self, answer: &Answer) -> Result<player::Answer, AnswerError> {
        let Answer::Confirm { accept } = answer else {
            return Err(AnswerError);
        };
        Ok(match self {
            Self::OptionalCost | Self::ResolutionPayment => player::Answer::OptionalCost(*accept),
            Self::May => player::Answer::Integer(Nat(u64::from(*accept))),
        })
    }

    pub(super) const fn stated(self, answer: &player::Answer) -> Result<Answer, AnswerError> {
        let accept = match (self, answer) {
            (
                Self::OptionalCost | Self::ResolutionPayment,
                player::Answer::OptionalCost(accept),
            ) => *accept,
            (Self::May, player::Answer::Integer(Nat(value))) if *value <= 1 => *value == 1,
            _ => return Err(AnswerError),
        };
        Ok(Answer::Confirm { accept })
    }
}
