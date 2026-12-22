#![allow(clippy::disallowed_methods)]
//! Aggregated `memory` integration test suite (#508 / ADR-0029), preserving the
//! former `asset_core` adversarial memory binaries as one link unit.

#[path = "integration_tests/adversarial_memory_m1.rs"]
mod adversarial_memory_m1;

#[path = "integration_tests/adversarial_memory_m2.rs"]
mod adversarial_memory_m2;

#[path = "integration_tests/adversarial_memory_m2_challenger2.rs"]
mod adversarial_memory_m2_challenger2;
