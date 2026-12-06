//! Grade bands change how the tutor speaks, not what it does.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GradeBand {
    /// Kindergarten to grade 2.
    K2,
    /// Grades 3 to 5.
    G3to5,
    /// Grades 6 to 8.
    G6to8,
    /// Grades 9 to 12.
    G9to12,
}

impl GradeBand {
    /// Grade 0 is kindergarten. Grades above 12 are treated as 12.
    pub fn from_grade(grade: u8) -> Self {
        match grade {
            0..=2 => GradeBand::K2,
            3..=5 => GradeBand::G3to5,
            6..=8 => GradeBand::G6to8,
            _ => GradeBand::G9to12,
        }
    }

    /// Longest reply, in sentences.
    pub fn max_sentences(self) -> u8 {
        match self {
            GradeBand::K2 => 2,
            GradeBand::G3to5 => 3,
            GradeBand::G6to8 => 4,
            GradeBand::G9to12 => 6,
        }
    }

    /// Style guidance placed in the system prompt.
    pub fn style(self) -> &'static str {
        match self {
            GradeBand::K2 => "The student is 5 to 8 years old. Use very short, simple words. Offer choices (\"Is it more or less?\"). Use counting and pictures in words. Be warm and playful.",
            GradeBand::G3to5 => "The student is 8 to 11 years old. Use plain words. Ask \"What do you notice?\" and \"How could you check?\". Refer to number lines, bar models or drawings.",
            GradeBand::G6to8 => "The student is 11 to 14 years old. Ask for reasoning: \"Why does that work?\". When hinting, name the strategy, not the step.",
            GradeBand::G9to12 => "The student is 14 to 18 years old. Use full notation. Ask for justification, offer counterexamples, and ask \"What would change if...?\".",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bands_cover_k_to_12() {
        assert_eq!(GradeBand::from_grade(0), GradeBand::K2);
        assert_eq!(GradeBand::from_grade(3), GradeBand::G3to5);
        assert_eq!(GradeBand::from_grade(8), GradeBand::G6to8);
        assert_eq!(GradeBand::from_grade(12), GradeBand::G9to12);
        assert_eq!(GradeBand::from_grade(20), GradeBand::G9to12);
    }

    #[test]
    fn younger_students_get_shorter_replies() {
        assert!(GradeBand::K2.max_sentences() < GradeBand::G9to12.max_sentences());
    }
}
