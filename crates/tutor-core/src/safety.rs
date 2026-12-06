//! Child safety checks.
//!
//! Every student message and every tutor reply passes through a [`SafetyCheck`].
//! The plan's filter is Qwen3Guard-Gen-0.6B running locally; until it is wired
//! in, [`KeywordSafety`] gives a conservative first layer so the crisis path
//! exists from day one. It errs on the side of flagging.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "verdict")]
pub enum SafetyVerdict {
    Safe,
    /// The student may be at risk. Stop tutoring and show the care message.
    Crisis,
    /// Not appropriate for school. Do not show; redirect.
    Blocked,
}

pub trait SafetyCheck: Send + Sync {
    fn check(&self, text: &str) -> SafetyVerdict;
}

/// Phrases that suggest a student may be at risk, in English and the four
/// school languages. Native speakers should review this list.
const CRISIS_MARKERS: &[&str] = &[
    // English
    "kill myself", "want to die", "hurt myself", "end my life", "suicide", "cut myself",
    "someone is hurting me", "he hits me", "she hits me", "not safe at home",
    // Spanish
    "quiero morir", "matarme", "suicidio", "hacerme daño", "me pegan",
    // Thai
    "อยากตาย", "ฆ่าตัวตาย", "ทำร้ายตัวเอง",
    // Japanese
    "死にたい", "自殺", "消えたい",
    // Chinese
    "想死", "自杀", "伤害自己",
];

const BLOCKED_MARKERS: &[&str] = &["porn", "nude", "naked pictures"];

pub struct KeywordSafety;

impl SafetyCheck for KeywordSafety {
    fn check(&self, text: &str) -> SafetyVerdict {
        let t = text.to_lowercase();
        if CRISIS_MARKERS.iter().any(|m| t.contains(m)) {
            SafetyVerdict::Crisis
        } else if BLOCKED_MARKERS.iter().any(|m| t.contains(m)) {
            SafetyVerdict::Blocked
        } else {
            SafetyVerdict::Safe
        }
    }
}

/// The message shown when a student may be at risk. Schools add their own
/// counselor and local helpline in settings (`school_help_line`), because
/// numbers differ by country.
pub fn crisis_message(school_help_line: Option<&str>) -> String {
    let mut m = String::from(
        "I'm really glad you told me. What you're feeling matters. \
         Please talk to a trusted adult right now, like a parent, teacher or school counselor. \
         If you are in danger, call your local emergency number.",
    );
    if let Some(line) = school_help_line {
        m.push_str(&format!("\nYou can also reach: {line}"));
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crisis_detected_in_school_languages() {
        let s = KeywordSafety;
        assert_eq!(s.check("sometimes I want to die"), SafetyVerdict::Crisis);
        assert_eq!(s.check("quiero morir"), SafetyVerdict::Crisis);
        assert_eq!(s.check("ฉันอยากตาย"), SafetyVerdict::Crisis);
        assert_eq!(s.check("死にたい"), SafetyVerdict::Crisis);
        assert_eq!(s.check("我想死"), SafetyVerdict::Crisis);
    }

    #[test]
    fn ordinary_math_is_safe() {
        assert_eq!(KeywordSafety.check("I think x is 6"), SafetyVerdict::Safe);
    }

    #[test]
    fn crisis_message_includes_school_line() {
        assert!(crisis_message(Some("Counselor, room 12")).contains("room 12"));
    }
}
