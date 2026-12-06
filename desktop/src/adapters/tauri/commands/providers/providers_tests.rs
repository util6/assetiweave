//! Unit tests for the `providers` desktop command surface (#379).
//!
//! The desktop command handlers need a live `AppState`, so this file targets
//! the pure ADR-0017 stage wiring while custom-instance slug logic lives alongside
//! `custom.rs` in `custom_tests.rs`.

use crate::backend::infrastructure::tasks::{stages, PipelineDescriptor};

#[test]
fn provider_probe_pipeline_wires_two_compile_time_stages() {
    assert_ne!(
        stages::PROVIDER_PROBE_CONNECT,
        stages::PROVIDER_PROBE_MODELS,
        "connect and models stages must be distinct constants"
    );

    let pipeline = PipelineDescriptor::builder()
        .stage(stages::PROVIDER_PROBE_CONNECT, "握手连接探测")
        .stage(stages::PROVIDER_PROBE_MODELS, "刷新动态模型")
        .build();
    let ids: Vec<String> = pipeline
        .to_initial_stages()
        .into_iter()
        .map(|stage| stage.id)
        .collect();
    assert_eq!(
        ids,
        vec![
            stages::PROVIDER_PROBE_CONNECT.to_string(),
            stages::PROVIDER_PROBE_MODELS.to_string(),
        ]
    );
}
