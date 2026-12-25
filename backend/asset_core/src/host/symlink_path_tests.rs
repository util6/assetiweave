use super::*;
use std::fs;
use uuid::Uuid;

#[test]
fn normalize_path_and_git_remote_keys_handle_wrappers_separators_and_schemes() {
    assert_eq!(
        normalize_skill_path_key("  <C:\\Repos\\MySkills\\TDD\\SKILL.MD>  "),
        "c:/repos/myskills/tdd/skill.md"
    );
    assert_eq!(
        normalize_skill_path_key("/Users/alice/skills//tdd/"),
        "/users/alice/skills/tdd"
    );
    assert_eq!(
        skill_dir_key_from_path_key("/users/alice/skills/tdd/skill.md").as_deref(),
        Some("/users/alice/skills/tdd")
    );
    assert_eq!(skill_dir_key_from_path_key("/users/alice/skills/tdd"), None);

    assert_eq!(
        normalize_git_remote_key("git@github.com:Util6/My-Skills.git"),
        "github.com/util6/my-skills"
    );
    assert_eq!(
        normalize_git_remote_key("https://github.com/util6/my-skills/"),
        "github.com/util6/my-skills"
    );
    assert_eq!(
        normalize_git_remote_key("ssh://git@gitlab.com/org/repo.git"),
        "gitlab.com/org/repo"
    );
}

#[test]
fn resolve_real_path_lossy_degrades_gracefully_when_missing() {
    let missing = std::env::temp_dir()
        .join(format!("assetiweave-missing-skill-{}", Uuid::new_v4()))
        .join("SKILL.md");
    let missing_str = missing.to_string_lossy().to_string();
    let resolved = resolve_real_path_lossy(&missing_str);
    assert!(!resolved.exists_locally);
    assert!(resolved.canonical_path.is_none());
    assert!(resolved.canonical_dir.is_none());
    assert!(resolved.normalized_key.ends_with("/skill.md"));
    assert!(resolved.normalized_dir_key.is_some());
}

#[cfg(unix)]
#[test]
fn resolve_real_path_lossy_dereferences_symlinks_to_real_source() {
    use std::os::unix::fs::symlink;

    let root = std::env::temp_dir().join(format!("assetiweave-symlink-test-{}", Uuid::new_v4()));
    let real_dir = root.join("repo").join("tdd");
    let link_parent = root.join("host").join("skills");
    let link_dir = link_parent.join("tdd");
    fs::create_dir_all(&real_dir).expect("create real dir");
    fs::create_dir_all(&link_parent).expect("create link parent");
    let real_skill = real_dir.join("SKILL.md");
    fs::write(&real_skill, "# tdd\n").expect("write skill file");
    symlink(&real_dir, &link_dir).expect("create dir symlink");

    let expected_real_file = normalize_skill_path_key(&normalize_portable_string(
        &fs::canonicalize(&real_skill).unwrap().to_string_lossy(),
    ));
    let expected_real_dir = normalize_skill_path_key(&normalize_portable_string(
        &fs::canonicalize(&real_dir).unwrap().to_string_lossy(),
    ));

    let resolved_file = resolve_real_path_lossy(&link_dir.join("SKILL.md").to_string_lossy());
    assert!(resolved_file.exists_locally);
    assert_eq!(
        resolved_file
            .canonical_path
            .as_deref()
            .map(normalize_skill_path_key),
        Some(expected_real_file)
    );
    assert_eq!(
        resolved_file
            .canonical_dir
            .as_deref()
            .map(normalize_skill_path_key),
        Some(expected_real_dir)
    );

    fs::remove_dir_all(&root).ok();
}

#[test]
fn relative_path_never_probes_cwd_and_unc_prefix_is_normalized() {
    let resolved_rel = resolve_real_path_lossy("Cargo.toml");
    assert!(!resolved_rel.exists_locally);
    assert!(resolved_rel.canonical_path.is_none());

    assert_eq!(
        normalize_skill_path_key(r"\\?\UNC\server\share\Skills\SKILL.md"),
        "//server/share/skills/skill.md"
    );

    if let Some(home) = dirs::home_dir() {
        let abs = home
            .join("assetiweave-nonexistent-skill-check")
            .join("SKILL.md");
        let tilde = "~/assetiweave-nonexistent-skill-check/SKILL.md";
        assert_eq!(
            normalize_skill_path_key(&abs.to_string_lossy()),
            normalize_skill_path_key(tilde)
        );
    }
}

#[cfg(unix)]
#[test]
fn resolve_real_path_lossy_degrades_gracefully_for_dangling_symlink() {
    use std::os::unix::fs::symlink;

    let root = std::env::temp_dir().join(format!("assetiweave-dangling-test-{}", Uuid::new_v4()));
    fs::create_dir_all(&root).expect("create root");
    let target = root.join("deleted-target");
    let link = root.join("dangling-skill");
    symlink(&target, &link).expect("create dangling symlink");

    let resolved = resolve_real_path_lossy(&link.join("SKILL.md").to_string_lossy());
    assert!(!resolved.exists_locally);
    assert!(resolved.canonical_path.is_none());
    assert!(resolved
        .normalized_key
        .ends_with("/dangling-skill/skill.md"));

    fs::remove_dir_all(&root).ok();
}
