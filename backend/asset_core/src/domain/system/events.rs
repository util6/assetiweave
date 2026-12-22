#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboxEnvelope {
    pub event_id: String,
    pub event_type: String,
    pub source_id: Option<String>,
    pub revision_start: Option<i64>,
    pub revision_end: Option<i64>,
    pub payload: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboxRecord {
    pub seq: i64,
    pub event_id: String,
    pub event_type: String,
    pub source_id: Option<String>,
    pub revision_start: Option<i64>,
    pub revision_end: Option<i64>,
    pub payload: String,
}
