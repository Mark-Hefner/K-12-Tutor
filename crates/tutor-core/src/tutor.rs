//! One tutoring session: ties safety, judging, policy and the model together.

use serde::{Deserialize, Serialize};

use crate::llm::{ChatMessage, ChatModel, LlmError};
use crate::prompt::{classifier_prompt, system_prompt, Language, LessonContext};
use crate::safety::{crisis_message, SafetyCheck, SafetyVerdict};
use crate::socratic::{leaks_answer, sounds_frustrated, Move, ProblemState, ReplyKind};

/// Keep the prompt short: on CPU every 500 tokens of history adds seconds
/// before the reply starts, so only the last few exchanges are sent.
const HISTORY_TURNS: usize = 6;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TurnOutcome {
    pub reply: String,
    pub tutor_move: Move,
    pub judged_as: Option<ReplyKind>,
    /// True when a parent or teacher should look at this session.
    pub flag_for_adult: bool,
}

pub struct Session<S: SafetyCheck> {
    pub ctx: LessonContext,
    pub state: ProblemState,
    history: Vec<ChatMessage>,
    safety: S,
    school_help_line: Option<String>,
}

fn fallback_question(lang: &Language) -> &'static str {
    match lang {
        Language::Spanish => "¿Cuál podría ser un buen primer paso?",
        Language::Thai => "ขั้นตอนแรกที่ดีควรเป็นอะไร",
        Language::Japanese => "最初の一歩は何がいいと思う？",
        Language::Chinese => "你觉得第一步可以做什么？",
        _ => "What do you think a good first step would be?",
    }
}

fn redirect_line(lang: &Language) -> &'static str {
    match lang {
        Language::Spanish => "Volvamos a nuestro problema. ¿Qué has intentado hasta ahora?",
        Language::Thai => "กลับมาที่โจทย์ของเรากันนะ ตอนนี้ลองทำอะไรไปแล้วบ้าง",
        Language::Japanese => "問題に戻ろう。ここまで何を試してみた？",
        Language::Chinese => "我们回到题目吧。你到目前为止试了什么？",
        _ => "Let's get back to our problem. What have you tried so far?",
    }
}

impl<S: SafetyCheck> Session<S> {
    pub fn new(ctx: LessonContext, safety: S, school_help_line: Option<String>) -> Self {
        Self { ctx, state: ProblemState::default(), history: Vec::new(), safety, school_help_line }
    }

    /// The tutor's opening turn for the current problem. The problem text is
    /// typed by the student too, so it passes the same safety gate.
    pub async fn open<M: ChatModel>(&mut self, model: &M) -> Result<TurnOutcome, LlmError> {
        let (state, mv) = ProblemState::start();
        self.state = state;
        self.history.clear();
        let problem = self.ctx.problem.clone();
        if let Some(stop) = self.gate_input(&problem) {
            return Ok(stop);
        }
        let reply = self.generate(model, mv, None).await?;
        let reply = self.gate_output(reply);
        self.history.push(ChatMessage::assistant(reply.clone()));
        Ok(TurnOutcome { reply, tutor_move: mv, judged_as: None, flag_for_adult: false })
    }

    /// Crisis or blocked input stops the turn before the model sees it.
    fn gate_input(&self, text: &str) -> Option<TurnOutcome> {
        match self.safety.check(text) {
            SafetyVerdict::Crisis => Some(TurnOutcome {
                reply: crisis_message(self.school_help_line.as_deref()),
                tutor_move: Move::Redirect,
                judged_as: None,
                flag_for_adult: true,
            }),
            SafetyVerdict::Blocked => Some(TurnOutcome {
                reply: redirect_line(&self.ctx.language).to_string(),
                tutor_move: Move::Redirect,
                judged_as: Some(ReplyKind::OffTopic),
                flag_for_adult: true,
            }),
            SafetyVerdict::Safe => None,
        }
    }

    /// A tutor reply that fails the safety check is replaced with a plain question.
    fn gate_output(&self, reply: String) -> String {
        if self.safety.check(&reply) == SafetyVerdict::Safe {
            reply
        } else {
            fallback_question(&self.ctx.language).to_string()
        }
    }

    /// Handle one message from the student.
    pub async fn respond<M: ChatModel>(&mut self, model: &M, student: &str) -> Result<TurnOutcome, LlmError> {
        if let Some(stop) = self.gate_input(student) {
            return Ok(stop);
        }

        let last_tutor = self
            .history
            .iter()
            .rev()
            .find(|m| m.role == "assistant")
            .map(|m| m.content.clone());
        let label = model
            .chat(&[ChatMessage::user(classifier_prompt(&self.ctx, last_tutor.as_deref(), student))], 8, 0.0)
            .await?;
        let kind = ReplyKind::parse_label(&label);
        let mv = self.state.next_move(kind, sounds_frustrated(student));

        let reply = self.generate(model, mv, Some(student)).await?;
        let reply = self.gate_output(reply);

        self.history.push(ChatMessage::user(student));
        self.history.push(ChatMessage::assistant(reply.clone()));
        Ok(TurnOutcome { reply, tutor_move: mv, judged_as: Some(kind), flag_for_adult: false })
    }

    async fn generate<M: ChatModel>(&self, model: &M, mv: Move, student: Option<&str>) -> Result<String, LlmError> {
        let mut messages = vec![ChatMessage::system(system_prompt(&self.ctx, mv))];
        let start = self.history.len().saturating_sub(HISTORY_TURNS * 2);
        messages.extend(self.history[start..].iter().cloned());
        if let Some(s) = student {
            messages.push(ChatMessage::user(s));
        }

        let draft = model.chat(&messages, 220, 0.4).await?;
        let Some(answer) = self.ctx.expected_answer.as_deref() else { return Ok(draft) };
        if mv.may_reveal_answer() || !leaks_answer(&draft, answer) {
            return Ok(draft);
        }

        // The draft gave the answer away. Try once more, more strictly.
        messages.push(ChatMessage::assistant(draft));
        messages.push(ChatMessage::user(
            "(Note to tutor: your last reply revealed the answer. Rewrite it as a question that helps the student find it themselves, without stating the answer.)",
        ));
        let retry = model.chat(&messages, 220, 0.2).await?;
        if leaks_answer(&retry, answer) {
            Ok(fallback_question(&self.ctx.language).to_string())
        } else {
            Ok(retry)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::safety::KeywordSafety;
    use std::sync::Mutex;

    /// Returns scripted replies in order and records what it was sent.
    struct Scripted {
        replies: Mutex<Vec<String>>,
        seen: Mutex<Vec<Vec<ChatMessage>>>,
    }

    impl Scripted {
        fn new(r: &[&str]) -> Self {
            Self {
                replies: Mutex::new(r.iter().rev().map(|s| s.to_string()).collect()),
                seen: Mutex::new(vec![]),
            }
        }
    }

    impl ChatModel for Scripted {
        async fn chat(&self, m: &[ChatMessage], _: u32, _: f32) -> Result<String, LlmError> {
            self.seen.lock().unwrap().push(m.to_vec());
            self.replies.lock().unwrap().pop().ok_or(LlmError::Empty)
        }
    }

    fn ctx() -> LessonContext {
        LessonContext {
            grade: 6,
            language: Language::English,
            subject: "math".into(),
            standard: None,
            problem: "Solve 3x = 18".into(),
            expected_answer: Some("6".into()),
            sources: vec![],
        }
    }

    #[tokio::test]
    async fn stuck_student_gets_a_hint() {
        let m = Scripted::new(&["What could you do to both sides?", "stuck", "Think about undoing the times 3. What undoes multiplying?"]);
        let mut s = Session::new(ctx(), KeywordSafety, None);
        s.open(&m).await.unwrap();
        let out = s.respond(&m, "idk").await.unwrap();
        assert_eq!(out.tutor_move, Move::Hint { level: 1 });
        assert!(out.reply.contains("undoes"));
    }

    #[tokio::test]
    async fn leaked_answer_is_rewritten() {
        let m = Scripted::new(&["stuck", "x = 6, divide both sides by 3.", "What happens if you divide both sides by 3?"]);
        let mut s = Session::new(ctx(), KeywordSafety, None);
        let out = s.respond(&m, "no idea").await.unwrap();
        assert_eq!(out.reply, "What happens if you divide both sides by 3?");
    }

    #[tokio::test]
    async fn leaking_twice_falls_back_to_a_safe_question() {
        let m = Scripted::new(&["stuck", "x = 6", "The answer is 6."]);
        let mut s = Session::new(ctx(), KeywordSafety, None);
        let out = s.respond(&m, "no idea").await.unwrap();
        assert_eq!(out.reply, fallback_question(&Language::English));
    }

    #[tokio::test]
    async fn correct_answer_may_be_confirmed() {
        let m = Scripted::new(&["correct", "Yes! x = 6, because 3 times 6 is 18."]);
        let mut s = Session::new(ctx(), KeywordSafety, None);
        let out = s.respond(&m, "x is 6").await.unwrap();
        assert_eq!(out.tutor_move, Move::Confirm);
        assert!(out.reply.contains("x = 6"));
    }

    #[tokio::test]
    async fn crisis_message_skips_the_model_and_flags() {
        let m = Scripted::new(&[]);
        let mut s = Session::new(ctx(), KeywordSafety, Some("Ms. Lee, counselor".into()));
        let out = s.respond(&m, "i want to die").await.unwrap();
        assert!(out.flag_for_adult);
        assert!(out.reply.contains("trusted adult"));
        assert!(m.seen.lock().unwrap().is_empty(), "model must not be called");
    }

    #[tokio::test]
    async fn crisis_in_the_problem_field_is_caught() {
        let m = Scripted::new(&[]);
        let mut c = ctx();
        c.problem = "I want to die".into();
        let mut s = Session::new(c, KeywordSafety, None);
        let out = s.open(&m).await.unwrap();
        assert!(out.flag_for_adult);
        assert!(m.seen.lock().unwrap().is_empty(), "model must not be called");
    }

    #[tokio::test]
    async fn classifier_sees_the_tutors_last_question() {
        let m = Scripted::new(&["What undoes multiplying by 3?", "partly_correct", "Good. What do you get?"]);
        let mut s = Session::new(ctx(), KeywordSafety, None);
        s.open(&m).await.unwrap();
        s.respond(&m, "divide").await.unwrap();
        let seen = m.seen.lock().unwrap();
        assert!(seen[1][0].content.contains("The tutor just asked: What undoes multiplying by 3?"));
    }

    #[tokio::test]
    async fn every_prompt_names_the_language() {
        let m = Scripted::new(&["¿Qué podrías hacer primero?"]);
        let mut c = ctx();
        c.language = Language::Spanish;
        let mut s = Session::new(c, KeywordSafety, None);
        s.open(&m).await.unwrap();
        let seen = m.seen.lock().unwrap();
        assert!(seen[0][0].content.contains("always reply in Spanish"));
    }
}
