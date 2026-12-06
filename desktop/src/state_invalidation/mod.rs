//! Cross-process state-sync host (#350 / T20, Spec 02 #331).
//!
//! The resident desktop instance is an *observer* of state changes that other
//! processes make. It never polls business tables and never appends to the
//! persisted event log (`domain_event_outbox`); it publishes one aggregated
//! `state-invalidated` event and lets the frontend decide what to refetch.
//!
//! Two independent SQLite doorbell channels (app.db `state_revisions` + #378
//! `control_plane.sqlite` `providers`):
//!
//! - [`pump`] watches `PRAGMA data_version` on one dedicated read-only connection
//!   while the window is visible, and checks immediately on window focus,
//!   emitting only the `state_revisions` domains that truly advanced.
//!
//! Module layout is deliberate: [`detector`], [`bell`] and [`pump`] contain no
//! Tauri types and are unit tested directly; [`host`] is the only file that
//! knows about `AppHandle` and the event emitter.

mod bell;
mod detector;
mod host;
mod payload;
mod provider_pump;
mod pump;

pub(crate) use host::{focus_signal, spawn, spawn_provider};
