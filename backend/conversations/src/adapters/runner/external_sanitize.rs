pub fn sanitize_progress_text(text: &str, max_len: usize) -> String {
    let sanitized: String = text
        .chars()
        .filter(|c| !c.is_control() && *c != '<' && *c != '>')
        .take(max_len)
        .collect();
    sanitized.trim().to_string()
}

pub fn sanitize_progress_path(path_str: &str, max_len: usize) -> String {
    let sanitized: String = path_str
        .chars()
        .filter(|c| !c.is_control() && *c != '<' && *c != '>')
        .take(max_len)
        .collect();
    let trimmed = sanitized.trim();
    trimmed.replace('\\', "/")
}
