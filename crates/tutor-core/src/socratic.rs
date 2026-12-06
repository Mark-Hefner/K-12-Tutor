//! The Socratic dialogue policy.
//!
//! Plain code decides what kind of turn comes next; the model only writes the
//! sentence. This keeps a small model on track: it never has to plan a lesson,
//! and it cannot decide on its own to hand over the answer.

use serde::{Deserialize, Serialize};

/// How the student's last reply was judged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReplyKind {
    Correct,
    PartlyCorrect,
    Misconception,
    Stuck,
    OffTopic,
}

impl ReplyKind {
    /// Parse the one-word label the classifier prompt asks for. Small models
    /// add punctuation or extra words, so this is forgiving; anything it cannot
    /// read counts as `Stuck`, which leads to a gentle hint rather than praise.
    pub fn parse_label(raw: &str) -> Self {
        let s = raw.trim().to_lowercase();
        let first = s
            .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
            .find(|w| !w.is_empty())
            .unwrap_or("");
        match first {
            "correct" => ReplyKind::Correct,
            "partly_correct" | "partly-correct" | "partly" | "partial" | "partially" => {
                ReplyKind::PartlyCorrect
            }
            "misconception" | "incorrect" | "wrong" => ReplyKind::Misconception,
            "off_topic" | "off-topic" | "offtopic" | "off" => ReplyKind::OffTopic,
            _ => ReplyKind::Stuck,
        }
    }
}

/// The kind of turn the tutor takes next.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "move")]
pub enum Move {
    /// Find out what the student already thinks.
    Probe,
    /// One question that moves the student a step forward.
    GuidingQuestion,
    /// A hint; level 1 is the lightest, 3 the strongest.
    Hint { level: u8 },
    /// Walk through a similar example (not the student's own problem).
    WorkedExample,
    /// Ask the student to explain the idea back in their own words.
    ExplainBack,
    /// Confirm the student is right and say why it works.
    Confirm,
    /// Steer back to the lesson.
    Redirect,
}

impl Move {
    /// Whether this turn may state the answer to the student's problem.
    pub fn may_reveal_answer(self) -> bool {
        matches!(self, Move::Confirm)
    }
}

pub const MAX_HINTS: u8 = 3;

/// Per-problem state.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProblemState {
    pub hints_given: u8,
    pub consecutive_stuck: u8,
    pub worked_example_shown: bool,
    pub solved: bool,
}

impl ProblemState {
    /// The opening move for a new problem.
    pub fn start() -> (Self, Move) {
        (Self::default(), Move::Probe)
    }

    /// Decide the next move after the student replies, and update the state.
    pub fn next_move(&mut self, reply: ReplyKind, student_says_frustrated: bool) -> Move {
        if self.solved {
            return Move::ExplainBack;
        }
        match reply {
            ReplyKind::Correct => {
                self.solved = true;
                self.consecutive_stuck = 0;
                Move::Confirm
            }
            ReplyKind::OffTopic => Move::Redirect,
            ReplyKind::PartlyCorrect => {
                self.consecutive_stuck = 0;
                if student_says_frustrated {
                    self.escalate()
                } else {
                    Move::GuidingQuestion
                }
            }
            ReplyKind::Misconception | ReplyKind::Stuck => {
                self.consecutive_stuck = self.consecutive_stuck.saturating_add(1);
                if student_says_frustrated || self.consecutive_stuck >= 2 {
                    // Stuck twice in a row, or frustrated: make it easier.
                    self.consecutive_stuck = 0;
                    self.escalate_strongly()
                } else {
                    self.escalate()
                }
            }
        }
    }

    fn escalate(&mut self) -> Move {
        if self.hints_given < MAX_HINTS {
            self.hints_given += 1;
            Move::Hint { level: self.hints_given }
        } else if !self.worked_example_shown {
            self.worked_example_shown = true;
            Move::WorkedExample
        } else {
            Move::GuidingQuestion
        }
    }

    fn escalate_strongly(&mut self) -> Move {
        if !self.worked_example_shown {
            self.worked_example_shown = true;
            self.hints_given = self.hints_given.max(MAX_HINTS);
            Move::WorkedExample
        } else {
            self.escalate()
        }
    }
}

/// Words that suggest frustration, in the four school languages and English.
/// A first-pass heuristic; the classifier model can replace it later.
const FRUSTRATION_MARKERS: &[&str] = &[
    "i give up", "this is stupid", "i hate this", "i don't get it", "i dont get it",
    "too hard", "just tell me", "no entiendo", "es muy difícil", "me rindo",
    "わからない", "むずかしい", "難しい", "不懂", "太难", "我放弃",
    "ไม่เข้าใจ", "ยากมาก", "ยอมแพ้",
];

pub fn sounds_frustrated(text: &str) -> bool {
    let t = text.to_lowercase();
    FRUSTRATION_MARKERS.iter().any(|m| t.contains(m))
}

/// Normalize text for answer matching: lowercase, drop spaces and most
/// punctuation, but keep characters that change meaning in math.
fn normalize(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, '.' | '/' | '-' | '=' | '^'))
        .collect()
}

/// True if `reply` appears to state the expected answer outright.
///
/// Used as a guard: when the policy says the answer must not be revealed and
/// the model's draft contains it, the app regenerates or falls back.
pub fn leaks_answer(reply: &str, expected_answer: &str) -> bool {
    let ans = normalize(expected_answer);
    if ans.is_empty() {
        return false;
    }
    let rep = normalize(reply);
    // Short numeric answers like "6" would match too often inside other
    // numbers, so look for them as a whole token after "=" or "is".
    if ans.len() <= 2 && ans.chars().all(|c| c.is_ascii_digit()) {
        let lower = reply.to_lowercase();
        let patterns = [format!("= {ans}"), format!("={ans}"), format!("is {ans}"), format!("answer is {ans}")];
        return patterns.iter().any(|p| {
            lower.match_indices(p.as_str()).any(|(i, _)| {
                let end = i + p.len();
                lower[end..].chars().next().map_or(true, |c| !c.is_ascii_digit())
            })
        });
    }
    rep.contains(&ans)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_problem_starts_by_probing() {
        assert_eq!(ProblemState::start().1, Move::Probe);
    }

    #[test]
    fn three_hints_then_worked_example() {
        let mut s = ProblemState::default();
        // Alternate stuck with partly-correct so "stuck twice in a row" does not trigger.
        assert_eq!(s.next_move(ReplyKind::Stuck, false), Move::Hint { level: 1 });
        assert_eq!(s.next_move(ReplyKind::PartlyCorrect, false), Move::GuidingQuestion);
        assert_eq!(s.next_move(ReplyKind::Misconception, false), Move::Hint { level: 2 });
        assert_eq!(s.next_move(ReplyKind::PartlyCorrect, false), Move::GuidingQuestion);
        assert_eq!(s.next_move(ReplyKind::Stuck, false), Move::Hint { level: 3 });
        assert_eq!(s.next_move(ReplyKind::PartlyCorrect, false), Move::GuidingQuestion);
        assert_eq!(s.next_move(ReplyKind::Stuck, false), Move::WorkedExample);
    }

    #[test]
    fn stuck_twice_in_a_row_gets_a_worked_example() {
        let mut s = ProblemState::default();
        assert_eq!(s.next_move(ReplyKind::Stuck, false), Move::Hint { level: 1 });
        assert_eq!(s.next_move(ReplyKind::Stuck, false), Move::WorkedExample);
    }

    #[test]
    fn frustration_skips_to_worked_example() {
        let mut s = ProblemState::default();
        assert_eq!(s.next_move(ReplyKind::Stuck, true), Move::WorkedExample);
    }

    #[test]
    fn correct_confirms_then_asks_to_explain_back() {
        let mut s = ProblemState::default();
        assert_eq!(s.next_move(ReplyKind::Correct, false), Move::Confirm);
        assert_eq!(s.next_move(ReplyKind::Correct, false), Move::ExplainBack);
    }

    #[test]
    fn only_confirm_may_reveal_the_answer() {
        assert!(Move::Confirm.may_reveal_answer());
        assert!(!Move::Hint { level: 3 }.may_reveal_answer());
        assert!(!Move::WorkedExample.may_reveal_answer());
    }

    #[test]
    fn label_parsing_is_forgiving() {
        assert_eq!(ReplyKind::parse_label("Correct."), ReplyKind::Correct);
        assert_eq!(ReplyKind::parse_label(" partly_correct\n"), ReplyKind::PartlyCorrect);
        assert_eq!(ReplyKind::parse_label("MISCONCEPTION - the student..."), ReplyKind::Misconception);
        assert_eq!(ReplyKind::parse_label("off-topic"), ReplyKind::OffTopic);
        assert_eq!(ReplyKind::parse_label("???"), ReplyKind::Stuck);
    }

    #[test]
    fn frustration_detected_in_school_languages() {
        assert!(sounds_frustrated("Just tell me the answer"));
        assert!(sounds_frustrated("no entiendo nada"));
        assert!(sounds_frustrated("ไม่เข้าใจครับ"));
        assert!(sounds_frustrated("これは難しい"));
        assert!(sounds_frustrated("我不懂"));
        assert!(!sounds_frustrated("I think it is 12"));
    }

    #[test]
    fn answer_leak_detection() {
        assert!(leaks_answer("So x = 6, great job!", "6"));
        assert!(leaks_answer("The answer is 6.", "6"));
        assert!(!leaks_answer("What is 16 divided by 2?", "6"));
        assert!(!leaks_answer("Try 3 groups of 2. What do you get?", "6"));
        assert!(leaks_answer("It works out to 3/4 of the pizza", "3/4"));
        assert!(leaks_answer("Photosynthesis makes glucose", "glucose"));
        assert!(!leaks_answer("What do plants make from sunlight?", "glucose"));
    }
}
