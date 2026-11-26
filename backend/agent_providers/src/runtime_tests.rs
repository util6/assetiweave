use std::sync::{Arc, Mutex};

use agent_contracts::DriverKind;

use super::*;

#[tokio::test]
async fn copy_installer_materializes_a_managed_binary() {
    let dir = tempfile::tempdir().expect("temp dir");
    let source = dir.path().join("codex");
    std::fs::write(&source, b"#!/bin/sh\necho hi\n").expect("source");
    let destination = dir.path().join("runtimes").join("codex");
    let progress_frames = Arc::new(Mutex::new(Vec::new()));
    let progress = {
        let frames = Arc::clone(&progress_frames);
        Arc::new(move |frame: ProviderProgress| {
            frames.lock().expect("frames").push(frame);
        }) as ProgressCallback
    };

    let installed = CopyRuntimeInstaller
        .install(
            &DriverKind::Codex,
            &destination,
            &ManagedRuntimeSource {
                binary_path: source.clone(),
                version: Some("1.0.0".to_string()),
            },
            Some(&progress),
        )
        .await
        .expect("install");
    assert_eq!(installed, destination.join("codex"));
    assert_eq!(
        std::fs::read(&installed).expect("installed"),
        std::fs::read(&source).expect("source")
    );
    let phases: Vec<String> = progress_frames
        .lock()
        .expect("frames")
        .iter()
        .map(|frame| frame.phase.clone())
        .collect();
    assert_eq!(phases, vec!["preparing", "copying", "finalizing"]);
}

#[test]
fn generic_acp_has_no_implicit_system_binary() {
    assert!(SystemRuntimeProbe.locate(&DriverKind::GenericAcp).is_none());
}
