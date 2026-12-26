//! `Approver`: asks the person at this Mac whether an agent's call may go through.

use crate::domain::types::approval::Answer;

pub trait Approver {
    /// Show `question` as it is, and wait for the answer.
    fn ask(&self, question: &str) -> Answer;
}
