use super::*;
use crate::backend::domain::mounting::{ProfileSafety, RuleSet, TargetProfile};
use crate::backend::domain::{AssetFormat, AssetKind, DeploymentStrategy};
use std::cell::RefCell;

fn simulated_unprivileged_windows_symlink_error() -> String {
    format!(
        "Windows symlink creation requires Developer Mode or elevated permissions: {}",
        std::io::Error::from_raw_os_error(1314)
    )
}

#[derive(Default)]
struct FakeMountState {
    link_source: Option<PathBuf>,
    link_kind: Option<SymlinkKind>,
    creates: Vec<PathBuf>,
    rollbacks: Vec<(PathBuf, SymlinkKind)>,
    removes: Vec<PathBuf>,
    fail_next_create: Option<String>,
}

struct FakeMountLinkFs {
    state: RefCell<FakeMountState>,
}

impl FakeMountLinkFs {
    fn with_previous_link(previous: &Path, kind: SymlinkKind) -> Self {
        Self {
            state: RefCell::new(FakeMountState {
                link_source: Some(previous.to_path_buf()),
                link_kind: Some(kind),
                ..FakeMountState::default()
            }),
        }
    }

    fn fail_next_create_with_unprivileged_error(&self) {
        self.state.borrow_mut().fail_next_create =
            Some(simulated_unprivileged_windows_symlink_error());
    }

    fn with_unprivileged_failure() -> Self {
        Self {
            state: RefCell::new(FakeMountState {
                fail_next_create: Some(simulated_unprivileged_windows_symlink_error()),
                ..FakeMountState::default()
            }),
        }
    }

    fn link(&self) -> (Option<PathBuf>, Option<SymlinkKind>) {
        let state = self.state.borrow();
        (state.link_source.clone(), state.link_kind)
    }

    fn creates(&self) -> Vec<PathBuf> {
        self.state.borrow().creates.clone()
    }

    fn rollbacks(&self) -> Vec<(PathBuf, SymlinkKind)> {
        self.state.borrow().rollbacks.clone()
    }

    fn removes(&self) -> Vec<PathBuf> {
        self.state.borrow().removes.clone()
    }
}

impl MountLinkFs for FakeMountLinkFs {
    fn read_link(&self, _path: &Path) -> AppResult<PathBuf> {
        self.state
            .borrow()
            .link_source
            .clone()
            .ok_or_else(|| AppError::external("missing fake symlink"))
    }

    fn symlink_kind(&self, _path: &Path) -> AppResult<SymlinkKind> {
        self.state
            .borrow()
            .link_kind
            .ok_or_else(|| AppError::external("missing fake symlink kind"))
    }

    fn is_symlink(&self, _path: &Path) -> AppResult<bool> {
        Ok(self.state.borrow().link_source.is_some())
    }

    fn remove_symlink(&self, path: &Path) -> AppResult<()> {
        let mut state = self.state.borrow_mut();
        state.removes.push(path.to_path_buf());
        state.link_source = None;
        state.link_kind = None;
        Ok(())
    }

    fn create_symlink(&self, source: &Path, target: &Path) -> AppResult<()> {
        let mut state = self.state.borrow_mut();
        state.creates.push(target.to_path_buf());
        if let Some(message) = state.fail_next_create.take() {
            return Err(AppError::External(message));
        }
        state.link_source = Some(source.to_path_buf());
        state.link_kind = Some(SymlinkKind::Directory);
        Ok(())
    }

    fn create_symlink_with_kind(
        &self,
        source: &Path,
        target: &Path,
        kind: SymlinkKind,
    ) -> AppResult<()> {
        let mut state = self.state.borrow_mut();
        state.rollbacks.push((target.to_path_buf(), kind));
        state.link_source = Some(source.to_path_buf());
        state.link_kind = Some(kind);
        Ok(())
    }
}

fn test_target_path(tag: &str) -> PathBuf {
    PathBuf::from(format!(r"C:\Users\Alice\.codex\skills\{tag}"))
}

#[test]
fn repair_restores_previous_directory_link_when_unprivileged_windows_create_fails() {
    let target = test_target_path("skill-a");
    let previous = Path::new(r"C:\legacy\skill-a");
    let expected = Path::new(r"C:\sources\skill-a");
    let fake = FakeMountLinkFs::with_previous_link(previous, SymlinkKind::Directory);
    fake.fail_next_create_with_unprivileged_error();

    let error = replace_mounted_symlink_with(
        &fake,
        &target,
        expected,
        previous,
        SymlinkKind::Directory,
        || Ok(true),
    )
    .expect_err("unprivileged symlink creation must fail");

    let message = error.to_string();
    assert!(
        message.contains("Developer Mode") && message.contains("elevated permissions"),
        "unprivileged Windows error must guide Developer Mode / elevation: {message}"
    );
    assert_eq!(
        fake.link(),
        (Some(previous.to_path_buf()), Some(SymlinkKind::Directory)),
        "failed repair must restore the previous directory link"
    );
    assert_eq!(fake.creates(), vec![target.clone()]);
    assert_eq!(
        fake.rollbacks(),
        vec![(target.clone(), SymlinkKind::Directory)]
    );
    assert_eq!(fake.removes(), vec![target]);
}

#[test]
fn repair_removes_new_link_and_restores_previous_when_verification_fails() {
    let target = test_target_path("skill-b");
    let previous = Path::new(r"C:\legacy\skill-b");
    let expected = Path::new(r"C:\sources\skill-b");
    let fake = FakeMountLinkFs::with_previous_link(previous, SymlinkKind::Directory);

    let error = replace_mounted_symlink_with(
        &fake,
        &target,
        expected,
        previous,
        SymlinkKind::Directory,
        || Ok(false),
    )
    .expect_err("failed verification must roll back");

    assert!(matches!(error, AppError::Conflict(_)));
    assert!(error
        .to_string()
        .contains("ghost symlink repair verification failed"));
    assert_eq!(
        fake.link(),
        (Some(previous.to_path_buf()), Some(SymlinkKind::Directory)),
        "verification failure must restore the previous link"
    );
    assert_eq!(fake.removes(), vec![target.clone(), target]);
    assert_eq!(fake.rollbacks().len(), 1);
}

#[test]
fn repair_restores_previous_link_when_verification_returns_error() {
    let target = test_target_path("skill-c");
    let previous = Path::new(r"C:\legacy\skill-c");
    let expected = Path::new(r"C:\sources\skill-c");
    let fake = FakeMountLinkFs::with_previous_link(previous, SymlinkKind::Directory);

    let error = replace_mounted_symlink_with(
        &fake,
        &target,
        expected,
        previous,
        SymlinkKind::Directory,
        || Err(AppError::external("inspection failed")),
    )
    .expect_err("verification errors must propagate");

    assert_eq!(error.to_string(), "inspection failed");
    assert_eq!(
        fake.link(),
        (Some(previous.to_path_buf()), Some(SymlinkKind::Directory))
    );
    assert_eq!(fake.removes(), vec![target.clone(), target]);
}

#[test]
fn repair_keeps_expected_link_when_verification_succeeds() {
    let target = test_target_path("skill-d");
    let previous = Path::new(r"C:\legacy\skill-d");
    let expected = Path::new(r"C:\sources\skill-d");
    let fake = FakeMountLinkFs::with_previous_link(previous, SymlinkKind::Directory);

    replace_mounted_symlink_with(
        &fake,
        &target,
        expected,
        previous,
        SymlinkKind::Directory,
        || Ok(true),
    )
    .expect("successful repair");

    assert_eq!(
        fake.link(),
        (Some(expected.to_path_buf()), Some(SymlinkKind::Directory))
    );
    assert_eq!(fake.creates(), vec![target.clone()]);
    assert!(fake.rollbacks().is_empty());
    assert_eq!(fake.removes(), vec![target]);
}

#[test]
fn failed_unprivileged_deploy_leaves_no_broken_target_state() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-mount-unprivileged-{}",
        uuid::Uuid::new_v4()
    ));
    let source_dir = root.join("sources").join("skill-a");
    let target_root = root.join("target");
    fs::create_dir_all(&source_dir).expect("create source skill dir");
    fs::create_dir_all(&target_root).expect("create target root");
    let target_path = target_root.join("skill-a");

    let asset = test_asset("skill-a", &source_dir);
    let profile = test_profile(&target_root);
    let fake = FakeMountLinkFs::with_unprivileged_failure();

    let error = create_mount_symlink_with_fs(&fake, &asset, &profile, &target_path)
        .expect_err("unprivileged symlink creation must fail");

    assert!(error.to_string().contains("Developer Mode"));
    assert!(error.to_string().contains("elevated permissions"));
    assert!(
        fs::symlink_metadata(&target_path).is_err(),
        "failed deploy must not leave a link or broken target entry"
    );
    assert_eq!(fake.link(), (None, None));
    assert_eq!(fake.creates(), vec![target_path]);
    assert!(fake.rollbacks().is_empty());

    fs::remove_dir_all(root).ok();
}

#[test]
fn cleanup_paths_delegate_to_symlink_removal_and_tolerate_absent_targets() {
    let target = test_target_path("skill-e");
    let previous = Path::new(r"C:\legacy\skill-e");
    let fake = FakeMountLinkFs::with_previous_link(previous, SymlinkKind::Directory);

    remove_mounted_symlink_with_fs(&fake, &target).expect("remove mounted symlink");
    assert!(fake.removes().contains(&target));
    assert_eq!(fake.link(), (None, None));

    // Removing a created link that never materialized is a harmless no-op.
    remove_created_mount_symlink_with_fs(&fake, &target)
        .expect("absent created link cleanup must be tolerated");
    assert_eq!(fake.removes().len(), 1);
}

#[cfg(windows)]
#[test]
fn windows_mount_symlink_creation_degrades_or_cleans_up_without_admin() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-windows-mount-unprivileged-{}",
        uuid::Uuid::new_v4()
    ));
    let source = root.join("source");
    let target = root.join("target-link");
    fs::create_dir_all(&source).expect("create source directory");
    let filesystem = HostFilesystem::current();

    match filesystem.create_symlink(&source, &target) {
        Ok(()) => {
            filesystem
                .remove_symlink(&target)
                .expect("cleanup elevated-created directory symlink");
            assert!(fs::symlink_metadata(&target).is_err());
        }
        Err(error) => {
            let message = error.to_string();
            assert!(
                message.contains("Developer Mode") && message.contains("elevated permissions"),
                "unprivileged Windows symlink error must be actionable: {message}"
            );
            assert!(
                fs::symlink_metadata(&target).is_err(),
                "failed unprivileged link creation must leave no broken target"
            );
        }
    }

    fs::remove_dir_all(root).ok();
}

fn test_asset(name: &str, dir: &Path) -> Asset {
    Asset {
        id: format!("asset-{name}"),
        source_id: "source-a".to_string(),
        slug: name.to_string(),
        name: name.to_string(),
        kind: AssetKind::Skill,
        detector_id: "test".to_string(),
        detector_version: 1,
        format: AssetFormat::Directory,
        relative_path: name.to_string(),
        stored_path: dir.to_string_lossy().to_string(),
        entry_file: Some(format!("{name}/SKILL.md")),
        description: None,
        invocation_mode: Default::default(),
        content_hash: None,
        metadata: Default::default(),
        discovered_at: "2026-01-01T00:00:00Z".to_string(),
        updated_at: "2026-01-01T00:00:00Z".to_string(),
    }
}

fn test_profile(target_root: &Path) -> TargetProfile {
    TargetProfile {
        id: "codex".to_string(),
        name: "Codex".to_string(),
        app_kind: None,
        target_provider_id: "fixture".to_string(),
        scope: crate::backend::domain::TargetScope::Global,
        workspace_root: None,
        target_paths: vec![target_root.to_string_lossy().to_string()],
        display_target_paths: Vec::new(),
        supported_kinds: vec![AssetKind::Skill],
        deployment_strategy: DeploymentStrategy::SymlinkToSource,
        manifest_path: None,
        projection_path: None,
        last_reconciled_at: None,
        last_reconcile_status: None,
        enabled: true,
        include: RuleSet {
            kinds: vec![AssetKind::Skill],
            tags: vec![],
            groups: vec![],
            sources: vec![],
            path_patterns: vec![],
        },
        exclude: RuleSet {
            kinds: vec![],
            tags: vec![],
            groups: vec![],
            sources: vec![],
            path_patterns: vec![],
        },
        safety: ProfileSafety {
            allow_remove: false,
            allow_overwrite: false,
        },
    }
}
