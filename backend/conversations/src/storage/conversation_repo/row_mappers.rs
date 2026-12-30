use crate::model::ConversationAdapter;
use crate::model::ConversationAdapterPackage;
use crate::model::ConversationPart;
use crate::model::ConversationSession;
use crate::model::ConversationStream;
use crate::model::ConversationTurn;
use crate::model::{
    ConversationAdapterPackageOrigin, ConversationAdapterPackageRecordKind,
    ConversationAdapterRuntimeGateStatus, ConversationPackageUpdatePolicy,
};
use crate::pricing::usage::TurnUsage;
use asset_core::db::codec::decode_enum;
use asset_core::db::codec::decode_json;
use asset_core::db::StoreError;
use asset_core::db::StoreResult;
use serde::Deserialize;
use sqlx::sqlite::SqliteRow;
use sqlx::FromRow;
use sqlx::Row;

#[derive(Debug, FromRow)]
pub(crate) struct ConversationAdapterRow {
    id: String,
    name: String,
    kind: String,
    version: String,
    enabled: i64,
    manifest_path: Option<String>,
    executable_path: Option<String>,
    content_hash: Option<String>,
    trusted_hash: Option<String>,
    trust_state: String,
    protocol_version: Option<i64>,
    capabilities: String,
    input_kinds: String,
    card_contract_version: Option<i64>,
    card_kinds_json: String,
    projection_version: Option<i64>,
    app_kind: Option<String>,
    created_at: String,
    updated_at: String,
}

impl ConversationAdapterRow {
    fn into_domain(self) -> StoreResult<ConversationAdapter> {
        let protocol_version = self
            .protocol_version
            .map(|value| {
                u32::try_from(value)
                    .map_err(|_| StoreError::external(format!("invalid protocol_version: {value}")))
            })
            .transpose()?;
        let card_contract_version = self
            .card_contract_version
            .map(|value| {
                u32::try_from(value).map_err(|_| {
                    StoreError::external(format!("invalid card_contract_version: {value}"))
                })
            })
            .transpose()?;
        let projection_version = self
            .projection_version
            .map(|value| {
                u32::try_from(value).map_err(|_| {
                    StoreError::external(format!("invalid projection_version: {value}"))
                })
            })
            .transpose()?;
        Ok(ConversationAdapter {
            id: self.id,
            name: self.name,
            kind: decode_enum(self.kind)?,
            version: self.version,
            enabled: self.enabled == 1,
            manifest_path: self.manifest_path,
            executable_path: self.executable_path,
            content_hash: self.content_hash,
            trusted_hash: self.trusted_hash,
            trust_state: decode_enum(self.trust_state)?,
            protocol_version,
            capabilities: decode_json(self.capabilities)?,
            input_kinds: decode_json(self.input_kinds)?,
            card_contract_version,
            card_kinds: decode_json(self.card_kinds_json)?,
            projection_version,
            app_kind: self.app_kind,
            created_at: self.created_at,
            updated_at: self.updated_at,
        })
    }
}

pub(crate) fn map_sqlx_conversation_adapter(row: &SqliteRow) -> StoreResult<ConversationAdapter> {
    ConversationAdapterRow::from_row(row)
        .map_err(StoreError::external)?
        .into_domain()
}

pub(crate) fn deserialize_bool_flexible<'de, D>(deserializer: D) -> Result<bool, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct BoolVisitor;
    impl<'de> serde::de::Visitor<'de> for BoolVisitor {
        type Value = bool;
        fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
            formatter.write_str("a boolean or an integer 0/1")
        }
        fn visit_bool<E>(self, v: bool) -> Result<bool, E> {
            Ok(v)
        }
        fn visit_i64<E>(self, v: i64) -> Result<bool, E> {
            Ok(v != 0)
        }
        fn visit_u64<E>(self, v: u64) -> Result<bool, E> {
            Ok(v != 0)
        }
        fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<bool, E> {
            match v {
                "true" | "1" => Ok(true),
                "false" | "0" => Ok(false),
                _ => Err(E::custom(format!("invalid boolean string: {v}"))),
            }
        }
    }
    deserializer.deserialize_any(BoolVisitor)
}

pub(crate) fn deserialize_optional_json_string_flexible<'de, D>(
    deserializer: D,
) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value: Option<serde_json::Value> = Option::deserialize(deserializer)?;
    match value {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(serde_json::Value::String(text)) => Ok(Some(text)),
        Some(other) => serde_json::to_string(&other)
            .map(Some)
            .map_err(serde::de::Error::custom),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct ConversationAdapterCapabilityMeta {
    pub record_kind: ConversationAdapterPackageRecordKind,
    pub manifest_path: String,
    pub adapter_manifest_path: String,
    pub runtime_protocol: String,
    #[serde(deserialize_with = "deserialize_bool_flexible")]
    pub runtime_ready: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installed_content_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trusted_package_hash: Option<String>,
    pub origin: ConversationAdapterPackageOrigin,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog_url: Option<String>,
    pub update_policy: ConversationPackageUpdatePolicy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_checked_at: Option<String>,
    pub runtime_gate_status: ConversationAdapterRuntimeGateStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_validated_at: Option<String>,
}

pub(crate) fn map_sqlx_conversation_adapter_package(
    row: &SqliteRow,
) -> StoreResult<ConversationAdapterPackage> {
    let package_id: String = row.get("extension_id");
    let adapter_id: String = row.get("target_id");
    let name: String = row.get("display_name");
    let version: String = row.get("active_version");
    let install_dir: String = row
        .get::<Option<String>, _>("install_dir")
        .unwrap_or_default();
    let error_message: Option<String> = row.get("error_message");
    let created_at: String = row.get("installed_at");
    let updated_at: String = row.get("updated_at");
    let meta_json: String = row.get("capability_meta_json");
    let meta: ConversationAdapterCapabilityMeta =
        serde_json::from_str(&meta_json).map_err(|e| {
            StoreError::external(format!(
                "failed to parse conversation adapter capability meta: {e}"
            ))
        })?;

    Ok(ConversationAdapterPackage {
        package_id,
        adapter_id,
        name,
        version,
        record_kind: meta.record_kind,
        install_dir,
        manifest_path: meta.manifest_path,
        adapter_manifest_path: meta.adapter_manifest_path,
        runtime_protocol: meta.runtime_protocol,
        runtime_ready: meta.runtime_ready,
        origin: meta.origin,
        source_url: meta.source_url,
        git_ref: meta.git_ref,
        git_commit: meta.git_commit,
        catalog_url: meta.catalog_url,
        update_policy: meta.update_policy,
        latest_version: meta.latest_version,
        last_checked_at: meta.last_checked_at,
        runtime_gate_status: meta.runtime_gate_status,
        runtime_validated_at: meta.runtime_validated_at,
        installed_content_hash: meta.installed_content_hash,
        trusted_package_hash: meta.trusted_package_hash,
        error_message,
        created_at,
        updated_at,
    })
}

#[derive(Debug, FromRow)]
pub(crate) struct ConversationStreamRow {
    id: String,
    adapter_id: String,
    name: String,
    kind: String,
    location: String,
    config_json: Option<String>,
    created_at: String,
    updated_at: String,
}

impl ConversationStreamRow {
    fn into_domain(self) -> StoreResult<ConversationStream> {
        Ok(ConversationStream {
            id: self.id,
            adapter_id: self.adapter_id,
            name: self.name,
            kind: decode_enum(self.kind)?,
            location: self.location,
            config_json: self.config_json,
            created_at: self.created_at,
            updated_at: self.updated_at,
        })
    }
}

pub(crate) fn map_sqlx_conversation_stream(row: &SqliteRow) -> StoreResult<ConversationStream> {
    ConversationStreamRow::from_row(row)
        .map_err(StoreError::external)?
        .into_domain()
}

#[derive(Debug, FromRow)]
pub(crate) struct ConversationSessionRow {
    id: String,
    source_id: String,
    adapter_id: String,
    external_id: String,
    title: String,
    project_path: Option<String>,
    started_at: Option<String>,
    updated_at: Option<String>,
    source_locator: Option<String>,
    source_fingerprint: Option<String>,
    missing: i64,
    created_at: String,
    imported_at: String,
    #[sqlx(default)]
    execution_origin: Option<String>,
    #[sqlx(default)]
    execution_purpose: Option<String>,
    #[sqlx(default)]
    user_visible: Option<i64>,
    #[sqlx(default)]
    last_cwd: Option<String>,
}

impl ConversationSessionRow {
    fn into_domain(self) -> ConversationSession {
        ConversationSession {
            id: self.id,
            source_id: self.source_id,
            adapter_id: self.adapter_id,
            external_id: self.external_id,
            title: self.title,
            project_path: self.project_path,
            started_at: self.started_at,
            updated_at: self.updated_at,
            source_locator: self.source_locator,
            source_fingerprint: self.source_fingerprint,
            missing: self.missing == 1,
            created_at: self.created_at,
            imported_at: self.imported_at,
            execution_origin: self.execution_origin.unwrap_or_else(|| "user".to_string()),
            execution_purpose: self.execution_purpose,
            user_visible: self.user_visible.map(|v| v != 0).unwrap_or(true),
            last_cwd: self.last_cwd,
        }
    }
}

pub fn map_sqlx_conversation_session(row: &SqliteRow) -> StoreResult<ConversationSession> {
    Ok(ConversationSessionRow::from_row(row)
        .map_err(StoreError::external)?
        .into_domain())
}

#[derive(Debug, Default, Deserialize)]
#[allow(dead_code)]
struct TurnProcessSparseMeta {
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    turn_kind: Option<String>,
    #[serde(default)]
    agent_role: Option<String>,
    #[serde(default)]
    parent_turn_id: Option<String>,
    #[serde(default)]
    prompt_kind: Option<String>,
    #[serde(default)]
    prompt_tag: Option<String>,
}

#[derive(Debug, Clone, FromRow)]
#[allow(dead_code)]
pub(crate) struct ConversationTurnRow {
    id: String,
    session_id: String,
    turn_index: i64,
    prompt: String,
    process: Option<String>,
    response: Option<String>,
    started_at: String,
    ended_at: Option<String>,
    imported_at: String,
    model: Option<String>,
    /// 只有 `conversation_turns` 带该列；`web_record_turns` 的既有 SELECT 不带，
    /// 因此必须 `sqlx(default)` 才能复用同一个映射器。
    #[sqlx(default)]
    usage_json: Option<String>,
}

impl ConversationTurnRow {
    #[allow(dead_code)]
    fn into_domain(self) -> ConversationTurn {
        let (title, turn_kind, agent_role, parent_turn_id, prompt_kind, prompt_tag) = self
            .process
            .as_deref()
            .and_then(|s| serde_json::from_str::<TurnProcessSparseMeta>(s).ok())
            .map(|m| {
                (
                    m.title,
                    m.turn_kind,
                    m.agent_role,
                    m.parent_turn_id,
                    m.prompt_kind,
                    m.prompt_tag,
                )
            })
            .unwrap_or_default();

        ConversationTurn {
            id: self.id,
            session_id: self.session_id,
            turn_index: self.turn_index,
            prompt: self.prompt,
            title,
            started_at: self.started_at,
            ended_at: self.ended_at,
            imported_at: self.imported_at,
            model: self.model,
            process: self.process,
            response: self.response,
            turn_kind,
            agent_role,
            parent_turn_id,
            usage: self.usage_json.as_deref().and_then(TurnUsage::decode_json),
            prompt_kind,
            prompt_tag,
        }
    }
}

#[allow(dead_code)]
pub fn map_sqlx_conversation_turn(row: &SqliteRow) -> StoreResult<ConversationTurn> {
    Ok(ConversationTurnRow::from_row(row)
        .map_err(StoreError::external)?
        .into_domain())
}

#[derive(Debug, FromRow)]
#[allow(dead_code)]
pub(crate) struct ConversationPartRow {
    pub(crate) turn_id: String,
    pub(crate) part_index: i64,
    pub(crate) kind: String,
    pub(crate) content: Option<String>,
    pub(crate) attrs_json: Option<String>,
    pub(crate) translated_text: Option<String>,
}

impl ConversationPartRow {
    #[allow(dead_code)]
    pub(crate) fn into_domain(self) -> StoreResult<ConversationPart> {
        let triad_part = crate::model::triad::TriadPart {
            part_index: self.part_index,
            kind: self.kind,
            content: self.content,
            attrs_json: self.attrs_json,
            translated_text: self.translated_text,
        };
        let prefix = if self.turn_id.starts_with("web-record-") {
            "web-record-part"
        } else {
            "conversation-part"
        };
        let restored = crate::model::triad::merge_turn_triad(
            "codex",
            prefix,
            &self.turn_id,
            "",
            None,
            None,
            &[triad_part],
        );
        restored
            .into_iter()
            .next()
            .ok_or_else(|| StoreError::external("failed to restore conversation part from row"))
    }
}

#[allow(dead_code)]
pub fn map_sqlx_conversation_part(row: &SqliteRow) -> StoreResult<ConversationPart> {
    ConversationPartRow::from_row(row)
        .map_err(StoreError::external)?
        .into_domain()
}
