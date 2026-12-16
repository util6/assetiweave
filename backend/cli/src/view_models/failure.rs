//! Shared partial-failure error envelope construction for command view models.

use crate::error::CliError;
use serde::Serialize;
use serde_json::Value;

pub(crate) fn partial_failure_error<T: Serialize>(
    error_count: usize,
    message: String,
    payload: &T,
) -> Option<CliError> {
    if error_count == 0 {
        return None;
    }
    Some(
        CliError::new("PARTIAL_FAILURE", message)
            .with_hint("review the reported errors and retry")
            .with_details(serde_json::to_value(payload).unwrap_or(Value::Null)),
    )
}
