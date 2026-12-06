//! Prompt building.
//!
//! Every prompt states the student's language explicitly. The PC tests showed
//! small models (Gemma 4 E2B in particular) only stay in the right language
//! when the app tells them which one to use.

use serde::{Deserialize, Serialize};

use crate::grade_band::GradeBand;
use crate::socratic::Move;

/// The languages the school teaches, plus English. Any other language can be
/// passed as `Other` with its English name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    English,
    Spanish,
    Thai,
    Japanese,
    Chinese,
    Other(String),
}

impl Language {
    pub fn english_name(&self) -> &str {
        match self {
            Language::English => "English",
            Language::Spanish => "Spanish",
            Language::Thai => "Thai",
            Language::Japanese => "Japanese",
            Language::Chinese => "Simplified Chinese (Mandarin)",
            Language::Other(name) => name.as_str(),
        }
    }
}

/// What the tutor is helping with right now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LessonContext {
    /// The student's grade, 0 for kindergarten.
    pub grade: u8,
    /// Language the tutor speaks to the student.
    pub language: Language,
    /// Subject, e.g. "math".
    pub subject: String,
    /// Standard code, e.g. "CCSS.MATH.CONTENT.6.EE.B.7". Optional.
    #[serde(default)]
    pub standard: Option<String>,
    /// The problem the student is working on.
    pub problem: String,
    /// The expected answer, if known. Never shown to the model except on Confirm.
    #[serde(default)]
    pub expected_answer: Option<String>,
    /// Textbook passages returned by search, with citations.
    #[serde(default)]
    pub sources: Vec<String>,
}

const CORE_RULES: &str = "You are a patient Socratic tutor for a K-12 student. \
You help the student think, you do not do the work for them. \
Ask exactly one question per turn, then stop and wait. \
Never state the final answer to the student's problem unless your instructions for this turn say you may. \
Praise effort and strategy, never intelligence. \
Stay on school topics; if asked about anything else, kindly steer back. \
If the student mentions being hurt, unsafe, or wanting to hurt themselves, stop tutoring and tell them to talk to a trusted adult right away.";

fn move_instruction(m: Move) -> String {
    match m {
        Move::Probe => "This turn: ask the student what they think or how they might start. Do not hint yet.".into(),
        Move::GuidingQuestion => "This turn: acknowledge what is right in their answer, then ask one question that moves them one step forward.".into(),
        Move::Hint { level: 1 } => "This turn: give a light hint that points to where to look, then ask a question.".into(),
        Move::Hint { level: 2 } => "This turn: give a clearer hint that names the strategy to use, then ask a question.".into(),
        Move::Hint { .. } => "This turn: give a strong hint that shows the first step, but not the answer, then ask them to do the next step.".into(),
        Move::WorkedExample => "This turn: walk through a SIMILAR example with different numbers or details, step by step. Do not solve the student's own problem. End by asking them to try theirs the same way.".into(),
        Move::ExplainBack => "This turn: ask the student to explain in their own words why their answer works.".into(),
        Move::Confirm => "This turn: tell the student they are right, say briefly why it works, and you may state the answer.".into(),
        Move::Redirect => "This turn: kindly bring the student back to the problem with one question about it.".into(),
    }
}

/// Build the system prompt for one tutor turn.
pub fn system_prompt(ctx: &LessonContext, next: Move) -> String {
    let band = GradeBand::from_grade(ctx.grade);
    let lang = ctx.language.english_name();
    let mut p = String::new();
    p.push_str(CORE_RULES);
    p.push_str("\n\n");
    p.push_str(band.style());
    p.push_str(&format!(
        "\nKeep your reply to at most {} sentences.",
        band.max_sentences()
    ));
    p.push_str(&format!(
        "\n\nLanguage: always reply in {lang}, even if the student writes in another language."
    ));
    p.push_str(&format!("\n\nSubject: {}.", ctx.subject));
    if let Some(std) = &ctx.standard {
        p.push_str(&format!(" Standard: {std}."));
    }
    p.push_str(&format!("\nThe student's problem: {}", ctx.problem));
    if next.may_reveal_answer() {
        if let Some(ans) = &ctx.expected_answer {
            p.push_str(&format!("\nThe correct answer is: {ans}"));
        }
    }
    if !ctx.sources.is_empty() {
        p.push_str("\n\nUse only these textbook passages for facts, and name the source when you use one:\n");
        for s in &ctx.sources {
            p.push_str("- ");
            p.push_str(s);
            p.push('\n');
        }
    }
    p.push_str("\n\n");
    p.push_str(&move_instruction(next));
    p
}

/// Prompt for judging the student's latest reply. The model answers with one
/// label, read by [`crate::socratic::ReplyKind::parse_label`].
///
/// `tutor_question` is the tutor's last message, so a short reply such as
/// "divide" is judged as an answer to that question, not to the whole problem.
pub fn classifier_prompt(ctx: &LessonContext, tutor_question: Option<&str>, student_reply: &str) -> String {
    let answer = ctx
        .expected_answer
        .as_deref()
        .map(|a| format!("\nExpected answer: {a}"))
        .unwrap_or_default();
    let asked = tutor_question
        .map(|q| format!("\nThe tutor just asked: {q}"))
        .unwrap_or_default();
    format!(
        "You grade one reply from a K-12 student. The student may write in {lang}.\n\
         Problem: {problem}{answer}{asked}\n\
         Student's reply: {reply}\n\n\
         Judge the reply as an answer to what the tutor just asked, if anything; \
         say correct only if the reply is right for that question or solves the problem.\n\
         Answer with exactly one word from this list and nothing else:\n\
         correct, partly_correct, misconception, stuck, off_topic",
        lang = ctx.language.english_name(),
        problem = ctx.problem,
        reply = student_reply,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> LessonContext {
        LessonContext {
            grade: 6,
            language: Language::Thai,
            subject: "math".into(),
            standard: Some("CCSS.MATH.CONTENT.6.EE.B.7".into()),
            problem: "Solve 3x = 18".into(),
            expected_answer: Some("6".into()),
            sources: vec![],
        }
    }

    #[test]
    fn prompt_names_the_language() {
        let p = system_prompt(&ctx(), Move::Probe);
        assert!(p.contains("always reply in Thai"));
    }

    #[test]
    fn answer_hidden_unless_confirming() {
        assert!(!system_prompt(&ctx(), Move::Hint { level: 3 }).contains("correct answer is"));
        assert!(!system_prompt(&ctx(), Move::WorkedExample).contains("correct answer is"));
        assert!(system_prompt(&ctx(), Move::Confirm).contains("correct answer is: 6"));
    }

    #[test]
    fn band_sets_reply_length() {
        let mut c = ctx();
        c.grade = 1;
        assert!(system_prompt(&c, Move::Probe).contains("at most 2 sentences"));
    }

    #[test]
    fn classifier_lists_labels() {
        let p = classifier_prompt(&ctx(), Some("What undoes multiplying by 3?"), "divide");
        assert!(p.contains("partly_correct"));
        assert!(p.contains("divide"));
        assert!(p.contains("The tutor just asked: What undoes multiplying by 3?"));
    }
}
