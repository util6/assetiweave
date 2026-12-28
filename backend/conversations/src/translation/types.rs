use serde::Serialize;

/// Availability of one AI business slot.
///
/// `agent_id` is the bound **instance** id; it is `null` whenever the binding needs repair,
/// because an unusable binding must never be reported as available.
#[derive(Debug, Serialize)]
pub struct ActionAvailability {
    pub available: bool,
    pub agent_id: Option<String>,
    pub installed: bool,
    pub version: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ConversationTranslationModelsResult {
    pub models: Vec<String>,
    pub error: Option<String>,
}
