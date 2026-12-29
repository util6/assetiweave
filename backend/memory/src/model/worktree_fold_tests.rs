use std::fs;
use tempfile::TempDir;

use super::*;

#[test]
fn folds_live_git_worktree_file_to_main_repo_and_slug() {
    let dir = TempDir::new().expect("tempdir");
    let main_repo = dir.path().join("assetiweave");
    let worktree = dir.path().join("wt-memory-m1");
    let git_wt_admin = main_repo
        .join(".git")
        .join("worktrees")
        .join("wt-memory-m1");
    fs::create_dir_all(&git_wt_admin).expect("create admin dir");
    fs::create_dir_all(worktree.join("backend")).expect("create wt subdir");
    fs::write(
        worktree.join(".git"),
        format!("gitdir: {}\n", git_wt_admin.display()),
    )
    .expect("write .git file");

    let canonical_main_repo = fs::canonicalize(&main_repo).expect("canonicalize main repo");
    let expected = normalize_for_storage_lossy(&canonical_main_repo.to_string_lossy());
    let folded = resolve_canonical_project_path(&worktree.join("backend").to_string_lossy(), &[]);
    assert_eq!(folded, expected);
    assert_eq!(
        resolve_canonical_project_slug(&worktree.to_string_lossy(), &[]),
        project_path_to_slug(&expected)
    );

    // Relative gitdir pointer should also resolve back to the owning main repository.
    fs::write(
        worktree.join(".git"),
        "gitdir: ../assetiweave/.git/worktrees/wt-memory-m1\n",
    )
    .expect("write relative .git file");
    let folded_rel =
        resolve_canonical_project_path(&worktree.join("backend").to_string_lossy(), &[]);
    assert_eq!(folded_rel, expected);
}

#[test]
fn folds_deleted_worktree_patterns_only_when_unambiguous() {
    let known = vec![
        "~/code-space/assetiweave".to_string(),
        "~/code-space/assetiweave/".to_string(),
        "~/work/dup-repo".to_string(),
        "~/personal/dup-repo".to_string(),
        "~/code-space/assetiweave/.worktrees/ignored".to_string(),
    ];

    // Unique match for deleted ~/.t3/worktrees/<repo>/<wt>
    assert_eq!(
        resolve_canonical_project_path("~/.t3/worktrees/assetiweave/t3-abcd1234", &known),
        "~/code-space/assetiweave"
    );
    assert_eq!(
        resolve_canonical_project_slug("~/.t3/worktrees/assetiweave/t3-abcd1234", &known),
        "code-space-assetiweave"
    );

    // Ambiguous match (2 distinct repos named dup-repo) stays unchanged
    assert_eq!(
        resolve_canonical_project_path("~/.t3/worktrees/dup-repo/t3-9999", &known),
        "~/.t3/worktrees/dup-repo/t3-9999"
    );

    // Unmatched repo stays unchanged
    assert_eq!(
        resolve_canonical_project_path("~/.t3/worktrees/unknown-repo/t3-9999", &known),
        "~/.t3/worktrees/unknown-repo/t3-9999"
    );

    // Deleted <parent>/<repo>/.worktrees/<wt> folds directly
    assert_eq!(
        resolve_canonical_project_path("~/code-space/other-repo/.worktrees/spec-1", &known),
        "~/code-space/other-repo"
    );

    // Deleted <parent>/<repo>-worktrees/<wt> folds when matching known or existing repo
    let dir = TempDir::new().expect("tempdir");
    let real_repo = dir.path().join("demo");
    fs::create_dir_all(&real_repo).expect("create repo dir");
    let sibling_wt = dir.path().join("demo-worktrees").join("feat-a");
    assert_eq!(
        resolve_canonical_project_path(&sibling_wt.to_string_lossy(), &[]),
        normalize_for_storage_lossy(&real_repo.to_string_lossy())
    );
    assert_eq!(
        resolve_canonical_project_path("~/code-space/ghost-worktrees/feat-a", &[]),
        "~/code-space/ghost-worktrees/feat-a"
    );

    assert!(is_worktree_like_path("~/.t3/worktrees/assetiweave/t3-1"));
    assert!(is_worktree_like_path("~/code-space/foo/.worktrees/bar"));
    assert!(is_worktree_like_path("~/code-space/foo-worktrees/bar"));
    assert!(!is_worktree_like_path("~/code-space/assetiweave"));
}

#[test]
fn strips_windows_verbatim_prefixes_and_memoizes_batch_folding() {
    assert_eq!(
        extract_main_repo_from_gitdir(Path::new(r"\\?\C:\repo\.git\worktrees\wt-1")),
        Some(PathBuf::from("C:/repo"))
    );
    assert_eq!(
        extract_main_repo_from_gitdir(Path::new(r"\\?\UNC\srv\share\repo\.git\worktrees\wt-1")),
        Some(PathBuf::from("//srv/share/repo"))
    );

    let known = vec!["~/code-space/assetiweave".to_string()];
    let mut folder = WorktreeFolder::new(&known);
    let first = folder.resolve("~/.t3/worktrees/assetiweave/t3-cache-1");
    let second = folder.resolve("~/.t3/worktrees/assetiweave/t3-cache-1");
    let uncached = resolve_canonical_project_path("~/.t3/worktrees/assetiweave/t3-cache-1", &known);
    assert_eq!(first, "~/code-space/assetiweave");
    assert_eq!(second, first);
    assert_eq!(first, uncached);
}

#[test]
fn folds_codex_and_claude_worktrees_without_polluting_known_repo_matching() {
    let known = vec![
        "~/code-space/assetiweave".to_string(),
        "~/.codex/worktrees/47a5/assetiweave".to_string(),
        "~/.codex/worktrees/8521/assetiweave".to_string(),
        "~/.claude/worktrees/feat-x/assetiweave".to_string(),
    ];

    assert!(is_worktree_like_path("~/.codex/worktrees/47a5/assetiweave"));
    assert!(is_worktree_like_path(
        "~/.claude/worktrees/feat-x/assetiweave"
    ));

    // Codex/Claude worktrees must NOT cause ambiguity for deleted ~/.t3/worktrees/assetiweave/*
    assert_eq!(
        resolve_canonical_project_path("~/.t3/worktrees/assetiweave/t3-1", &known),
        "~/code-space/assetiweave"
    );

    // Deleted ~/.codex/worktrees/<hash>/<repo_name> folds cleanly to the unique main repo
    assert_eq!(
        resolve_canonical_project_path("~/.codex/worktrees/eab3/assetiweave", &known),
        "~/code-space/assetiweave"
    );
}
