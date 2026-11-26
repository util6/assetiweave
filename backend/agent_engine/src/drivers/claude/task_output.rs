//! Reads live output files Claude Code writes for background tasks.

use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

/// Maximum bytes read from a task output file in one tail pass.
pub const MAX_TAIL_BYTES: u64 = 256 * 1024;

/// Claude Code's per-user task output root (`<tmp>/claude-<uid>`).
pub fn task_output_root(
    environment: &std::collections::HashMap<String, String>,
    cwd: &str,
) -> PathBuf {
    let uid = current_uid().unwrap_or(0);
    let base = environment
        .get("CLAUDE_CODE_TMPDIR")
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .or_else(|| {
            if cfg!(target_os = "macos") {
                Some("/tmp".to_string())
            } else {
                environment
                    .get("TMPDIR")
                    .or_else(|| environment.get("TMP"))
                    .or_else(|| environment.get("TEMP"))
                    .cloned()
                    .or_else(|| Some("/tmp".to_string()))
            }
        })
        .unwrap_or_else(|| "/tmp".to_string());
    let base_path = PathBuf::from(base);
    let base_path = if base_path.is_absolute() {
        base_path
    } else {
        Path::new(cwd).join(base_path)
    };
    base_path.join(format!("claude-{uid}"))
}

#[cfg(unix)]
fn current_uid() -> Option<u32> {
    Some(unsafe { libc::getuid() })
}

#[cfg(not(unix))]
fn current_uid() -> Option<u32> {
    None
}

/// Locates `<root>/<project>/<session>/tasks/<task>.output` without assuming the project folder.
pub fn locate_task_output(root: &Path, session_id: &str, task_id: &str) -> Option<PathBuf> {
    let projects = fs::read_dir(root).ok()?;
    for project in projects.flatten() {
        let candidate = project
            .path()
            .join(session_id)
            .join("tasks")
            .join(format!("{task_id}.output"));
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Reads new bytes after `offset`, returning the decoded chunk and the next offset.
///
/// A file that shrank is read from the beginning. When more than [`MAX_TAIL_BYTES`] is pending,
/// the reader skips ahead and prefixes a newline so truncated lines do not splice together.
pub fn read_task_output_delta(path: &Path, offset: u64) -> Result<(String, u64), std::io::Error> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    if size < offset {
        return read_task_output_delta(path, 0);
    }
    if size == offset {
        return Ok((String::new(), offset));
    }
    let start = if size - offset > MAX_TAIL_BYTES {
        size - MAX_TAIL_BYTES
    } else {
        offset
    };
    let skipped = start > offset;
    file.seek(SeekFrom::Start(start))?;
    let mut buffer = Vec::with_capacity((size - start) as usize);
    file.read_to_end(&mut buffer)?;
    let mut start_index = 0;
    if skipped {
        // Drop the remainder of a UTF-8 code point the cut landed inside.
        while buffer
            .get(start_index)
            .is_some_and(|byte| (byte & 0xc0) == 0x80)
        {
            start_index += 1;
        }
    }
    let text = String::from_utf8_lossy(&buffer[start_index..]).to_string();
    let text = if skipped && !text.is_empty() {
        format!("\n{text}")
    } else {
        text
    };
    Ok((text, size))
}

#[cfg(test)]
#[path = "task_output_tests.rs"]
mod tests;
