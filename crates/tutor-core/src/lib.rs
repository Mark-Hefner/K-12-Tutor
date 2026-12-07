//! Engine for the offline K-12 Socratic tutor.
//!
//! Everything here runs on the student's computer. The only network client
//! ([`llm::LlamaServer`]) refuses addresses that are not local.

pub mod grade_band;
pub mod hardware;
pub mod llm;
pub mod model_search;
pub mod models;
pub mod prompt;
pub mod safety;
pub mod socratic;
pub mod tutor;
