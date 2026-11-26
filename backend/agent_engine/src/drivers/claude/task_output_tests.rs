use std::{fs, io::Write};

use tempfile::tempdir;

use super::*;

#[test]
fn locates_and_tails_task_output_incrementally() {
    let temp = tempdir().expect("temp");
    let root = temp.path().join("claude-501");
    let tasks = root.join("project-a").join("session-1").join("tasks");
    fs::create_dir_all(&tasks).expect("tasks");
    let output = tasks.join("task-1.output");
    fs::write(&output, "first line\n").expect("seed");

    let located = locate_task_output(&root, "session-1", "task-1").expect("located");
    assert_eq!(located, output);

    let (chunk, offset) = read_task_output_delta(&located, 0).expect("read");
    assert_eq!(chunk, "first line\n");
    assert_eq!(offset, "first line\n".len() as u64);

    let mut file = fs::OpenOptions::new()
        .append(true)
        .open(&output)
        .expect("open");
    writeln!(file, "second line").expect("append");
    let (chunk, offset) = read_task_output_delta(&located, offset).expect("read");
    assert_eq!(chunk, "second line\n");
    assert_eq!(offset, "first line\nsecond line\n".len() as u64);

    fs::write(&output, "reset\n").expect("shrink");
    let (chunk, _) = read_task_output_delta(&located, offset).expect("read");
    assert_eq!(chunk, "reset\n");
}

#[test]
fn missing_task_file_is_not_an_error() {
    let temp = tempdir().expect("temp");
    let root = temp.path().join("claude-501");
    fs::create_dir_all(root.join("project").join("session").join("tasks")).expect("dirs");
    assert!(locate_task_output(&root, "session", "missing").is_none());
}

#[test]
fn root_honours_claude_code_tmpdir() {
    let env = std::collections::HashMap::from([(
        "CLAUDE_CODE_TMPDIR".to_string(),
        "/custom/tmp".to_string(),
    )]);
    let root = task_output_root(&env, "/workspace");
    assert!(root.starts_with("/custom/tmp"));
    assert!(root
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with("claude-")));
}
