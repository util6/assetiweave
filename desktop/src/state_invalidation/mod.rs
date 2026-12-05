//! Cross-process state-sync host (#350 / T20, Spec 02 #331).
//!
//! The resident desktop instance is an *observer* of state changes that other
//! processes make. It never polls business tables and never appends to the
//! persisted event log (`domain_event_outbox`); it publishes one aggregated
//! `state-invalidated` event and lets the frontend decide what to refetch.
//!
//! Two independent channels:
//!
//! | channel | signal | payload domains |
//! |---|---|---|
//! | [`config_channel`] | OS file notification on `plugins.json` + its parent dir | `["plugins", "adapters"]` |
//! | [`pump`] | `PRAGMA data_version` on one dedicated read-only connection, plus window focus | the `state_revisions` domains that truly advanced |
//!
//! Module layout is deliberate: [`detector`], [`bell`], [`config_channel`] and
//! [`pump`] contain no Tauri types and are unit tested directly; [`host`] is the
//! only file that knows about `AppHandle` and the event emitter.

mod bell;
mod config_channel;
mod detector;
mod host;
mod payload;
mod pump;

pub(crate) use host::{focus_signal, spawn};
