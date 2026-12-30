use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleViolation {
    pub rule: &'static str,
    pub file: String,
    pub line: usize,
    pub message: String,
}

impl fmt::Display for RuleViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "[{}] {}:{}: {}",
            self.rule, self.file, self.line, self.message
        )
    }
}

#[derive(Debug, Default)]
pub struct RuleReport {
    pub scanned_files: usize,
    pub detail: Option<String>,
    pub violations: Vec<RuleViolation>,
}
