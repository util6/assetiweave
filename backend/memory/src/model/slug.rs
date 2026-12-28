//! Pure project-path -> canonical slug normalization utilities (moved from legacy workflow).

/// 项目目录 → 规范项目 Slug。
///
/// 第一步恒先折叠便携路径锚点（宿主机主目录 → `~/`），保证
/// `/Users/<user>/code-space/foo` 与 `~/code-space/foo` 永远得到同一个 slug，
/// 不会因调用方传入哪种形态而分裂成两份项目状态。
pub fn project_path_to_slug(project_path: &str) -> String {
    let normalized = asset_core::host::path_utils::normalize_path_for_storage(project_path)
        .unwrap_or_else(|_| project_path.to_string());
    slugify_path(&normalized)
}

/// 便携路径锚点折叠（`~/`）引入前的历史 slug 前缀，例如 `users-util6`。
///
/// 旧版本按宿主机绝对路径直接拼 slug，同一项目会落成
/// `<home-slug>-<canonical-slug>`（如 `users-util6-code-space-assetiweave`）。
/// 返回 `None` 表示当前主机主目录无法确定性解析，此时不做任何历史状态收敛，
/// 避免用后缀模糊匹配误伤其它项目的状态文件。
pub fn legacy_project_slug_prefix() -> Option<String> {
    let home = dirs::home_dir()?;
    let slug = slugify_path(&home.to_string_lossy());
    if slug.is_empty() || slug == "unspecified" {
        return None;
    }
    Some(slug)
}

/// 把已折叠的路径文本压成 slug（不做锚点折叠，纯字符串归一）。
fn slugify_path(path: &str) -> String {
    let trimmed = path.trim().trim_matches('/');
    if trimmed.is_empty() {
        return "unspecified".to_string();
    }
    let slug: String = trimmed
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();

    let mut clean_slug = String::new();
    let mut last_dash = false;
    for c in slug.chars() {
        if c == '-' {
            if !last_dash {
                clean_slug.push(c);
                last_dash = true;
            }
        } else {
            clean_slug.push(c);
            last_dash = false;
        }
    }
    let res = clean_slug.trim_matches('-').to_string();
    if res.is_empty() {
        "unspecified".to_string()
    } else {
        res
    }
}

#[cfg(test)]
#[path = "slug_tests.rs"]
mod tests;
