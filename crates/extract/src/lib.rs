//! Gemini extraction: request building, response parsing, error classification,
//! API key pool, and the retry/rotation engine that reports live status events.

mod classify;
mod engine;
mod gemini;
mod keys;
mod parse;
mod prompt;

pub use classify::{classify, is_daily_limit, Failure, HttpError};
pub use engine::{
    ChipStatus, Control, Engine, EngineConfig, Event, Hooks, KeyChange, KeyChip, Outcome, Request, SwitchReason, Transport,
};
pub use gemini::GeminiTransport;
pub use keys::{next_daily_reset, KeyEntry, KeyPool};
pub use parse::{parse_response, response_schema, ParseError};
pub use prompt::build_system_prompt;
