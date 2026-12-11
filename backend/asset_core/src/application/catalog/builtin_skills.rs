use crate::backend::application::{AppError, AppResult};
use crate::backend::infrastructure::path_utils::normalize_path_for_storage;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};
use walkdir::WalkDir;

pub const SYSTEM_SKILLS_MARKER: &str = ".assetiweave-system-skills.marker";
pub const SYSTEM_SKILL_SOURCE_ID: &str = crate::backend::domain::SYSTEM_SKILL_SOURCE_ID;

#[path = "builtin_skills_assets.rs"]
mod builtin_skills_assets;
use builtin_skills_assets::*;

const FILE_OPERATION_ATTEMPTS: usize = 4;

struct EmbeddedSkill {
    directory: &'static str,
    name: &'static str,
    id: &'static str,
    skill: &'static [u8],
    manifest: &'static [u8],
}

const EMBEDDED_SKILLS: &[EmbeddedSkill] = &[
    EmbeddedSkill {
        directory: ORGANIZER_SKILL_DIR,
        name: "assetiweave-conversation-organizer",
        id: "assetiweave.conversation-organizer",
        skill: ORGANIZER_SKILL,
        manifest: ORGANIZER_MANIFEST,
    },
    EmbeddedSkill {
        directory: "assetiweave-conversation-recall",
        name: "assetiweave-conversation-recall",
        id: "assetiweave.conversation-recall",
        skill: RECALL_SKILL,
        manifest: RECALL_MANIFEST,
    },
    EmbeddedSkill {
        directory: "assetiweave-web-conversation-repair",
        name: "assetiweave-web-conversation-repair",
        id: "assetiweave.web-conversation-repair",
        skill: WEB_REPAIR_SKILL,
        manifest: WEB_REPAIR_MANIFEST,
    },
    EmbeddedSkill {
        directory: "assetiweave-memory",
        name: "assetiweave-memory",
        id: "assetiweave.memory",
        skill: MEMORY_SKILL,
        manifest: MEMORY_MANIFEST,
    },
    EmbeddedSkill {
        directory: "assetiweave-memory-generation",
        name: "assetiweave-memory-generation",
        id: "assetiweave.memory-generation",
        skill: MEMORY_GENERATION_SKILL,
        manifest: MEMORY_GENERATION_MANIFEST,
    },
    EmbeddedSkill {
        directory: "assetiweave-account-assets",
        name: "assetiweave-account-assets",
        id: "assetiweave.account-assets",
        skill: ACCOUNT_ASSETS_SKILL,
        manifest: ACCOUNT_ASSETS_MANIFEST,
    },
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltinSkillInstallResult {
    pub root: PathBuf,
    pub fingerprint: String,
    pub changed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BuiltinSkillMetadata {
    pub name: String,
    pub id: String,
    pub description: String,
}

pub fn list_builtin_skills() -> Vec<BuiltinSkillMetadata> {
    EMBEDDED_SKILLS
        .iter()
        .map(|embedded| {
            let skill_str = std::str::from_utf8(embedded.skill).unwrap_or_default();
            let description = parse_embedded_skill_frontmatter(skill_str)
                .map(|(_, desc)| desc)
                .unwrap_or_default();
            BuiltinSkillMetadata {
                name: embedded.name.to_string(),
                id: embedded.id.to_string(),
                description,
            }
        })
        .collect()
}

pub fn get_builtin_skill_markdown(name_or_id: &str) -> Option<&'static str> {
    EMBEDDED_SKILLS
        .iter()
        .find(|s| {
            s.name == name_or_id
                || s.id == name_or_id
                || s.name.strip_prefix("assetiweave-") == Some(name_or_id)
                || s.name.eq_ignore_ascii_case(name_or_id)
                || s.id.eq_ignore_ascii_case(name_or_id)
        })
        .and_then(|s| std::str::from_utf8(s.skill).ok())
}

pub fn system_skill_root() -> AppResult<PathBuf> {
    if let Ok(home) = crate::backend::infrastructure::path_utils::app_home_dir() {
        return Ok(home.join("skills").join(".system"));
    }
    let home =
        dirs::home_dir().ok_or_else(|| AppError::NotFound("无法确定用户主目录".to_string()))?;
    Ok(home.join(".assetiweave").join("skills").join(".system"))
}

pub fn install_builtin_skills() -> AppResult<BuiltinSkillInstallResult> {
    install_builtin_skills_at(&system_skill_root()?)
}

pub fn system_skill_source() -> AppResult<crate::backend::domain::Source> {
    let root = system_skill_root()?;
    let root_path = normalize_path_for_storage(&root.to_string_lossy())?;
    Ok(crate::backend::domain::system_skill_source(root_path))
}

fn install_builtin_skills_at(root: &Path) -> AppResult<BuiltinSkillInstallResult> {
    validate_embedded_skills()?;
    let fingerprint = embedded_fingerprint();
    if installed_tree_matches(root, &fingerprint)? {
        return Ok(BuiltinSkillInstallResult {
            root: root.to_path_buf(),
            fingerprint,
            changed: false,
        });
    }

    let parent = root
        .parent()
        .ok_or_else(|| format!("system Skill root has no parent: {}", root.display()))
        .map_err(AppError::external)?;
    fs::create_dir_all(parent)
        .map_err(|error| {
            format!(
                "create system Skill parent directory {}: {error}",
                parent.display()
            )
        })
        .map_err(AppError::external)?;
    let suffix = uuid::Uuid::new_v4();
    let staging = parent.join(format!(".system.install-{suffix}"));
    let previous = parent.join(format!(".system.previous-{suffix}"));
    write_embedded_tree(&staging, &fingerprint)?;

    if path_is_present(root) {
        rename_path(
            root,
            &previous,
            &format!(
                "stage existing system Skills {} for replacement",
                root.display()
            ),
        )?;
    }
    if let Err(error) = rename_path(
        &staging,
        root,
        &format!("activate system Skills {}", root.display()),
    ) {
        let rollback_error = if path_is_present(&previous) {
            rename_path(
                &previous,
                root,
                &format!("rollback system Skills {}", root.display()),
            )
            .err()
        } else {
            None
        };
        let cleanup_error = remove_path(&staging).err();
        let mut message = error.to_string();
        if let Some(rollback_error) = rollback_error {
            message.push_str(&format!("; rollback failed: {rollback_error}"));
        }
        if let Some(cleanup_error) = cleanup_error {
            message.push_str(&format!("; staging cleanup failed: {cleanup_error}"));
        }
        return Err(AppError::External(message));
    }
    if path_is_present(&previous) {
        if let Err(error) = remove_path(&previous) {
            tracing::warn!(
                target: "assetiweave.operation",
                operation = "app.startup.skills.cleanup",
                path = %previous.display(),
                error = %error,
                "failed to remove previous AssetIWeave system Skills"
            );
        }
    }

    Ok(BuiltinSkillInstallResult {
        root: root.to_path_buf(),
        fingerprint,
        changed: true,
    })
}

fn validate_embedded_skills() -> AppResult<()> {
    for embedded in EMBEDDED_SKILLS {
        let skill = std::str::from_utf8(embedded.skill)
            .map_err(|error| format!("decode {}/SKILL.md: {error}", embedded.directory))
            .map_err(AppError::external)?;
        validate_embedded_skill_frontmatter(skill, embedded.name, embedded.directory)?;
        let manifest: serde_json::Value = serde_json::from_slice(embedded.manifest)
            .map_err(|error| format!("decode {} manifest: {error}", embedded.directory))
            .map_err(AppError::external)?;
        if manifest.get("id").and_then(serde_json::Value::as_str) != Some(embedded.id)
            || manifest.get("entry").and_then(serde_json::Value::as_str) != Some("SKILL.md")
            || manifest
                .get("engine_contract")
                .and_then(serde_json::Value::as_str)
                != Some(">=3")
        {
            return Err(AppError::Validation(format!(
                "embedded Skill {} has an invalid manifest contract",
                embedded.directory
            )));
        }
    }
    Ok(())
}

pub fn parse_embedded_skill_frontmatter(skill: &str) -> Option<(String, String)> {
    let normalized = normalize_embedded_skill_text(skill);
    let frontmatter = normalized.strip_prefix("---\n").and_then(|body| {
        body.split_once("\n---\n")
            .map(|(frontmatter, _)| frontmatter)
    })?;

    let mut name = None;
    let mut description = None;
    for line in frontmatter.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        match key.trim() {
            "name" => name = Some(value.trim().to_string()),
            "description" => description = Some(value.trim().to_string()),
            _ => {}
        }
    }

    Some((name?, description?))
}

fn validate_embedded_skill_frontmatter(
    skill: &str,
    expected_name: &str,
    directory: &str,
) -> AppResult<()> {
    let Some((name, description)) = parse_embedded_skill_frontmatter(skill) else {
        return Err(AppError::Validation(format!(
            "embedded Skill {directory} has invalid frontmatter"
        )));
    };

    if name != expected_name || description.is_empty() {
        return Err(AppError::Validation(format!(
            "embedded Skill {directory} has invalid frontmatter"
        )));
    }
    Ok(())
}

fn normalize_embedded_skill_text(skill: &str) -> String {
    skill
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n")
}

fn embedded_fingerprint() -> String {
    let mut digest = Sha256::new();
    for file in EMBEDDED_FILES {
        digest.update(file.relative_path.as_bytes());
        digest.update([0]);
        digest.update(file.contents.len().to_le_bytes());
        digest.update(file.contents);
        digest.update([u8::from(file.executable)]);
    }
    format!("{:x}", digest.finalize())
}

fn installed_tree_matches(root: &Path, fingerprint: &str) -> AppResult<bool> {
    if !root.is_dir() {
        return Ok(false);
    }
    let marker = match fs::read_to_string(root.join(SYSTEM_SKILLS_MARKER)) {
        Ok(marker) => marker,
        Err(_) => return Ok(false),
    };
    if marker.trim() != fingerprint {
        return Ok(false);
    }

    let expected_paths = EMBEDDED_FILES
        .iter()
        .map(|file| file.relative_path.to_string())
        .collect::<BTreeSet<_>>();
    let mut installed_paths = BTreeSet::new();
    for entry in WalkDir::new(root).follow_links(false) {
        let entry = entry.map_err(AppError::external)?;
        if entry.depth() > 0 && entry.file_type().is_symlink() {
            return Ok(false);
        }
        if !entry.file_type().is_file() {
            continue;
        }
        let relative = entry
            .path()
            .strip_prefix(root)
            .map_err(AppError::external)?;
        let relative = relative.to_string_lossy().replace('\\', "/");
        if relative == SYSTEM_SKILLS_MARKER {
            continue;
        }
        installed_paths.insert(relative);
    }
    if installed_paths != expected_paths {
        return Ok(false);
    }
    for file in EMBEDDED_FILES {
        let path = root.join(file.relative_path);
        if fs::read(&path).map_err(AppError::external)? != file.contents
            || !executable_mode_matches(&path, file.executable)?
        {
            return Ok(false);
        }
    }
    Ok(true)
}

fn write_embedded_tree(root: &Path, fingerprint: &str) -> AppResult<()> {
    if path_is_present(root) {
        remove_path(root)?;
    }
    for file in EMBEDDED_FILES {
        let path = root.join(file.relative_path);
        let parent = path
            .parent()
            .ok_or_else(|| format!("embedded file has no parent: {}", path.display()))
            .map_err(AppError::external)?;
        fs::create_dir_all(parent).map_err(AppError::external)?;
        retry_io("write embedded system Skill file", || {
            fs::write(&path, file.contents)
        })?;
        set_executable_if_needed(&path, file.executable)?;
    }
    retry_io("write embedded system Skill marker", || {
        fs::write(root.join(SYSTEM_SKILLS_MARKER), format!("{fingerprint}\n"))
    })
}

fn path_is_present(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

fn remove_path(path: &Path) -> AppResult<()> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(AppError::External(error.to_string())),
    };
    if metadata.file_type().is_dir() && !metadata.file_type().is_symlink() {
        retry_io(&format!("remove directory {}", path.display()), || {
            fs::remove_dir_all(path)
        })
    } else {
        retry_io(&format!("remove file {}", path.display()), || {
            fs::remove_file(path)
        })
    }
}

fn rename_path(from: &Path, to: &Path, description: &str) -> AppResult<()> {
    retry_io(description, || fs::rename(from, to))
}

fn retry_io<T, F>(description: &str, mut operation: F) -> AppResult<T>
where
    F: FnMut() -> io::Result<T>,
{
    let mut last_error = None;
    for attempt in 0..FILE_OPERATION_ATTEMPTS {
        match operation() {
            Ok(value) => return Ok(value),
            Err(error) => {
                last_error = Some(error);
                if attempt + 1 < FILE_OPERATION_ATTEMPTS && cfg!(windows) {
                    std::thread::sleep(Duration::from_millis(50 * (attempt as u64 + 1)));
                }
            }
        }
    }

    Err(AppError::External(format!(
        "{description}: {}",
        last_error.expect("file operation must have an error")
    )))
}

#[cfg(unix)]
fn set_executable_if_needed(path: &Path, executable: bool) -> AppResult<()> {
    use std::os::unix::fs::PermissionsExt;
    if executable {
        let mut permissions = fs::metadata(path)
            .map_err(AppError::external)?
            .permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(path, permissions).map_err(AppError::external)?;
    }
    Ok(())
}

#[cfg(unix)]
fn executable_mode_matches(path: &Path, expected: bool) -> AppResult<bool> {
    use std::os::unix::fs::PermissionsExt;
    let executable = fs::metadata(path)
        .map_err(AppError::external)?
        .permissions()
        .mode()
        & 0o111
        != 0;
    Ok(executable == expected)
}

#[cfg(not(unix))]
fn set_executable_if_needed(_path: &Path, _executable: bool) -> AppResult<()> {
    Ok(())
}

#[cfg(not(unix))]
fn executable_mode_matches(_path: &Path, _expected: bool) -> AppResult<bool> {
    Ok(true)
}

#[cfg(test)]
#[path = "builtin_skills_tests.rs"]
mod tests;
