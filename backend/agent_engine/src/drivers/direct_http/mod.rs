//! First-class OpenAI-family Direct HTTP API driver (`DriverKind::DirectHttp`).
//!
//! Speaks standard OpenAI HTTP endpoints with zero child processes, zero `cwd`, and zero
//! local session files:
//! - `GET  {base_url}/models` — live model catalog discovery & auth probe
//! - `POST {base_url}/chat/completions` — OpenAI Chat Completions (SSE + JSON fallback)
//! - `POST {base_url}/responses` — OpenAI Responses API (SSE + JSON fallback)
//!
//! `open_session` intentionally keeps the contract default `UnsupportedCapability` error:
//! a stateless HTTP endpoint never pretends to be a stateful workspace agent session.

pub mod config;
pub mod driver;
pub mod http_errors;
pub mod openai_chat;
pub mod openai_responses;

pub use config::{DirectHttpConfig, DEFAULT_OPENAI_BASE_URL};
pub use driver::DirectHttpDriver;
