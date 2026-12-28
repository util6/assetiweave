//! Engine 命令注册表：Conversations / Sessions

use super::super::types::*;

pub(super) const COMMANDS: &[CommandSpec] = &[
    command!(
        "conversation.sync",
        "conversation.sync",
        "Synchronize conversations from installed adapters",
        Write,
        Friendly,
        true,
        asset_service::conversations::ConversationSyncParams,
        ServiceAsync => |service, params| service.conversations().sync_conversations(params).await,
        &[
            param!("source_id", "Optional source identifier", ["sourceId"]),
            param!("adapter_id", "Optional adapter identifier", ["adapterId"]),
            param!("record_kind", "Conversation record kind", ["recordKind"]),
            param!("mode", "Synchronization strategy: incremental or full"),
            param!("dry_run", "Preview without importing", ["dryRun"]),
        ],
        Some("aiwc conversation sync")
    ),
    command!(
        "conversation.data.audit",
        "conversation.data.audit",
        "Audit conversation membership, source facts, and search index consistency",
        Read,
        Friendly,
        false,
        asset_service::conversations::ConversationDataAuditParams,
        ServiceAsync => |service, params| service.conversations().audit_conversation_data(params).await,
        &[
            param!("source_id", "Optional source identifier", ["sourceId"]),
            param!("record_kind", "Optional conversation record kind", ["recordKind"]),
            param!("include_resolved", "Include resolved audit records", ["includeResolved"]),
        ],
        Some("aiwc conversation data audit")
    ),
    command!(
        "conversation.data.repair",
        "conversation.data.repair",
        "Repair safe conversation data issues and rebuild conversation search",
        HighRiskWrite,
        Friendly,
        true,
        asset_service::conversations::ConversationDataRepairParams,
        ServiceAsync => |service, params| service.conversations().repair_conversation_data(params).await,
        &[
            param!("source_id", "Optional source identifier", ["sourceId"]),
            param!("record_kind", "Optional conversation record kind", ["recordKind"]),
            param!("dry_run", "Preview repairs without writing", ["dryRun"]),
            param!("yes", "Confirm applying repairs"),
            param!("resync", "Run a full source resync before applying safe repairs"),
        ],
        Some("aiwc conversation data repair")
    ),
    command!(
        "conversation.data.rollback",
        "conversation.data.rollback",
        "Restore the database from a conversation maintenance backup; restart afterward",
        HighRiskWrite,
        Friendly,
        true,
        asset_service::conversations::ConversationDataRollbackParams,
        ServiceAsync => |service, params| service.conversations().rollback_conversation_data(params).await,
        &[
            param!("backup_path", "Verified database backup path", ["backupPath"]),
            param!("dry_run", "Preview rollback without replacing the database", ["dryRun"]),
            param!("yes", "Confirm restoring the backup"),
        ],
        Some("aiwc conversation data rollback")
    ),
    command!(
        "conversation.session.list",
        "conversation.session.list",
        "List imported conversation sessions",
        Read,
        Friendly,
        false,
        asset_service::conversations::ConversationSessionListParams,
        ServiceAsync => |service, params| service.conversations().list_conversation_sessions(params).await,
        &[
            param!("adapter_id", "Optional adapter filter", ["adapterId"]),
            param!("source_id", "Optional source filter", ["sourceId"]),
            param!("query", "Search query"),
            param!("limit", "Maximum number of sessions"),
            param!("offset", "Pagination offset"),
            param!("skill_ids", "Optional tracked Skill ID filter", ["skillIds"]),
        ],
        Some("aiwc conversation session list")
    ),
    command!(
        "conversation.command_projection.project",
        "conversation.command_projection.project",
        "Project one stored command block into display command parts",
        Read,
        Friendly,
        false,
        asset_service::conversations::ConversationCommandProjectionParams,
        ServiceAsync => |service, params| service.conversations().project_conversation_command_parts(params).await,
        &[
            param!("adapter_id", "Source conversation adapter identifier", ["adapterId"]),
            param!("parts", "Stored raw command blocks to project"),
        ],
        None
    ),
    command!(
        "conversation.session.get",
        "conversation.session.get",
        "Get one conversation session with question groups",
        Read,
        Friendly,
        false,
        asset_service::conversations::ConversationSessionGetParams,
        ServiceAsync => |service, params| service.conversations().get_conversation_session(params).await,
        &[
            param!("session_id", "Session identifier", ["sessionId"]),
            param!("roles", "Filter cards by roles or kinds", ["roles"]),
        ],
        Some("aiwc conversation session get <session-id>")
    ),
    command!(
        "conversation.session.outline",
        "conversation.session.outline",
        "Get compact conversation session outline tree with consecutive card run folding",
        Read,
        Friendly,
        false,
        asset_service::conversations::ConversationSessionOutlineParams,
        ServiceAsync => |service, params| service.conversations().get_conversation_session_outline(params).await,
        &[param!("id", "Session, question, turn, or card identifier", ["anyId"])],
        Some("aiwc conversation session outline <any-id>")
    ),
    command!(
        "conversation.session.export",
        "conversation.session.export",
        "Export one conversation session as rendered Markdown or raw JSON facts",
        Write,
        Friendly,
        true,
        asset_service::conversations::ConversationSessionExportParams,
        ServiceAsync => |service, params| service.conversations().export_conversation_session(params).await,
        &[
            param!("session_id", "Session identifier", ["sessionId"]),
            param!("output_root", "Output root directory", ["outputRoot"]),
            param!(
                "turn_ids",
                "Optional turn identifiers to export instead of the full session",
                ["turnIds", "questionIds"]
            ),
            param!(
                "content_filter",
                "Optional content categories to include in Markdown export",
                ["contentFilter"]
            ),
            param!(
                "format",
                "Export representation: rendered Markdown or raw JSON facts",
                ["exportFormat"]
            ),
            param!("dry_run", "Preview without writing", ["dryRun"]),
        ],
        Some("aiwc conversation session export <session-id> --output-root <dir>")
    ),
    command!(
        "replay_conversation_session_projection",
        "conversation.session.reproject",
        "Replay and reproject materialized cards and links for a conversation session",
        Write,
        App,
        true,
        asset_service::conversations::ConversationSessionGetParams,
        ServiceAsync => |service, params| service.conversations().replay_conversation_session_projection(&params.session_id).await,
        &[param!("session_id", "Session identifier", ["sessionId"])],
        None
    ),
    command!(
        "conversation.web-record.list",
        "conversation.web-record.list",
        "List imported web conversation records",
        Read,
        Friendly,
        false,
        asset_service::conversations::ConversationSessionListParams,
        ServiceAsync => |service, params| service.conversations().list_web_record_sessions(params).await,
        &[
            param!("adapter_id", "Optional adapter filter", ["adapterId"]),
            param!("source_id", "Optional source filter", ["sourceId"]),
            param!("query", "Search query"),
            param!("limit", "Maximum number of web records"),
            param!("offset", "Pagination offset"),
        ],
        Some("aiwc conversation web-record list")
    ),
    command!(
        "conversation.web-record.get",
        "conversation.web-record.get",
        "Get one web conversation record with question groups",
        Read,
        Friendly,
        false,
        asset_service::conversations::ConversationSessionGetParams,
        ServiceAsync => |service, params| service.conversations().get_web_record_session(params).await,
        &[param!("session_id", "Web record identifier", ["sessionId"])],
        Some("aiwc conversation web-record get <record-id>")
    ),
    command!(
        "conversation.web-record.export",
        "conversation.web-record.export",
        "Export one web conversation record as rendered Markdown or raw JSON facts",
        Write,
        Friendly,
        true,
        asset_service::conversations::ConversationSessionExportParams,
        ServiceAsync => |service, params| service.conversations().export_web_record_session(params).await,
        &[
            param!("session_id", "Web record identifier", ["sessionId"]),
            param!("output_root", "Output root directory", ["outputRoot"]),
            param!(
                "turn_ids",
                "Optional turn identifiers to export instead of the full record",
                ["turnIds", "questionIds"]
            ),
            param!(
                "content_filter",
                "Optional content categories to include in Markdown export",
                ["contentFilter"]
            ),
            param!(
                "format",
                "Export representation: rendered Markdown or raw JSON facts",
                ["exportFormat"]
            ),
            param!("dry_run", "Preview without writing", ["dryRun"]),
        ],
        Some("aiwc conversation web-record export <record-id> --output-root <dir>")
    ),
    command!(
        "conversation.turn.list",
        "conversation.turn.list",
        "List turns in a conversation session",
        Read,
        Friendly,
        false,
        asset_service::conversations::ConversationTurnListParams,
        ServiceAsync => |service, params| service.conversations().list_conversation_turns(params).await,
        &[
            param!("session_id", "Session identifier", ["sessionId"]),
            param!("query", "Search query"),
            param!("limit", "Maximum number of turns"),
            param!("offset", "Pagination offset"),
        ],
        Some("aiwc conversation outline <session-id>")
    ),
    command!(
        "conversation.turn.get",
        "conversation.turn.get",
        "Get one conversation turn",
        Read,
        Friendly,
        false,
        asset_service::conversations::ConversationTurnGetParams,
        ServiceAsync => |service, params| service.conversations().get_conversation_turn(params).await,
        &[param!("turn_id", "Turn identifier", ["turnId", "questionId"])],
        Some("aiwc conversation outline <turn-id>")
    ),
    command!(
        "conversation.block.list",
        "conversation.block.list",
        "List content block locators for one question without reading block content",
        Read,
        Friendly,
        false,
        asset_service::conversations::ConversationBlockListParams,
        ServiceAsync => |service, params| service.conversations().list_conversation_blocks(params).await,
        &[param!("turn_id", "Turn identifier", ["turnId", "questionId"])],
        Some("aiwc conversation block list <question-id>")
    ),
    command!(
        "conversation.block.get",
        "conversation.block.get",
        "Get exact content for one conversation block",
        Read,
        Friendly,
        false,
        asset_service::conversations::ConversationBlockGetParams,
        ServiceAsync => |service, params| service.conversations().get_conversation_block(params).await,
        &[param!("block_id", "Block identifier", ["blockId"])],
        Some("aiwc conversation block get <block-id>")
    ),
    command!(
        "translate_conversation_card",
        "conversation.card.translation.run",
        "Translate a conversation content card with placeholder protection and optional server-side persistence",
        Write,
        App,
        false,
        asset_service::ai_orchestration::CardTranslationInput,
        ServiceAsync => |service, params| service.ai_orchestration().run_card_translation(params).await,
        &[
            param!("text", "Original card text to translate", ["prompt"]),
            param!("targetLanguage", "Target language override", ["target_language"]),
            param!("customInstructions", "Optional user instruction override", ["custom_instructions"]),
            param!("partId", "Target conversation part id when persist=true", ["part_id"]),
            param!("recordKind", "Target record kind (session/web) when persist=true", ["record_kind"]),
            param!("persist", "Whether to persist directly in SQLite")
        ],
        None
    ),
    command!(
        "sync_conversations",
        "conversation.sync",
        "Synchronize conversations from installed adapters",
        Write,
        App,
        false,
        asset_service::conversations::ConversationSyncParams,
        ServiceAsync => |service, params| service.conversations().sync_conversations(params).await,
        &[
            param!("source_id", "Optional source identifier", ["sourceId"]),
            param!("adapter_id", "Optional adapter identifier", ["adapterId"]),
            param!("record_kind", "Conversation record kind", ["recordKind"]),
            param!("mode", "Synchronization strategy: incremental or full"),
            param!("dry_run", "Preview without importing", ["dryRun"]),
        ],
        None
    ),
    command!(
        "audit_conversation_data",
        "conversation.data.audit",
        "Audit conversation membership, source facts, and search index consistency",
        Read,
        App,
        false,
        asset_service::conversations::ConversationDataAuditParams,
        ServiceAsync => |service, params| service.conversations().audit_conversation_data(params).await,
        &[
            param!("source_id", "Optional source identifier", ["sourceId"]),
            param!("record_kind", "Optional conversation record kind", ["recordKind"]),
            param!("include_resolved", "Include resolved audit records", ["includeResolved"]),
        ],
        None
    ),
    command!(
        "repair_conversation_data",
        "conversation.data.repair",
        "Repair safe conversation data issues and rebuild conversation search",
        HighRiskWrite,
        App,
        false,
        asset_service::conversations::ConversationDataRepairParams,
        ServiceAsync => |service, params| service.conversations().repair_conversation_data(params).await,
        &[
            param!("source_id", "Optional source identifier", ["sourceId"]),
            param!("record_kind", "Optional conversation record kind", ["recordKind"]),
            param!("dry_run", "Preview repairs without writing", ["dryRun"]),
            param!("yes", "Confirm applying repairs"),
            param!("resync", "Run a full source resync before applying safe repairs"),
        ],
        None
    ),
    command!(
        "rollback_conversation_data",
        "conversation.data.rollback",
        "Restore the database from a conversation maintenance backup; restart afterward",
        HighRiskWrite,
        App,
        false,
        asset_service::conversations::ConversationDataRollbackParams,
        ServiceAsync => |service, params| service.conversations().rollback_conversation_data(params).await,
        &[
            param!("backup_path", "Verified database backup path", ["backupPath"]),
            param!("dry_run", "Preview rollback without replacing the database", ["dryRun"]),
            param!("yes", "Confirm restoring the backup"),
        ],
        None
    ),
    command!(
        "list_conversation_sessions",
        "conversation.session.list",
        "List imported conversation sessions",
        Read,
        App,
        false,
        asset_service::conversations::ConversationSessionListParams,
        ServiceAsync => |service, params| service.conversations().list_conversation_sessions(params).await,
        &[
            param!("adapter_id", "Optional adapter filter", ["adapterId"]),
            param!("source_id", "Optional source filter", ["sourceId"]),
            param!("query", "Search query"),
            param!("limit", "Maximum number of sessions"),
            param!("offset", "Pagination offset"),
        ],
        None
    ),
    command!(
        "project_conversation_command_parts",
        "conversation.command_projection.project",
        "Project one stored command block into display command parts",
        Read,
        App,
        false,
        asset_service::conversations::ConversationCommandProjectionParams,
        ServiceAsync => |service, params| service.conversations().project_conversation_command_parts(params).await,
        &[
            param!("adapter_id", "Source conversation adapter identifier", ["adapterId"]),
            param!("parts", "Stored raw command blocks to project"),
        ],
        None
    ),
    command!(
        "get_conversation_session",
        "conversation.session.get",
        "Get one conversation session with question groups",
        Read,
        App,
        false,
        asset_service::conversations::ConversationSessionGetParams,
        ServiceAsync => |service, params| service.conversations().get_conversation_session(params).await,
        &[
            param!("session_id", "Session identifier", ["sessionId"]),
            param!("roles", "Filter cards by roles or kinds", ["roles"]),
        ],
        None
    ),
    command!(
        "get_conversation_session_outline",
        "conversation.session.outline",
        "Get compact conversation session outline tree with consecutive card run folding",
        Read,
        App,
        false,
        asset_service::conversations::ConversationSessionOutlineParams,
        ServiceAsync => |service, params| service.conversations().get_conversation_session_outline(params).await,
        &[param!("id", "Session, question, turn, or card identifier", ["anyId"])],
        None
    ),
    command!(
        "export_conversation_session",
        "conversation.session.export",
        "Export one conversation session as rendered Markdown or raw JSON facts",
        Write,
        App,
        false,
        asset_service::conversations::ConversationSessionExportParams,
        ServiceAsync => |service, params| service.conversations().export_conversation_session(params).await,
        &[
            param!("session_id", "Session identifier", ["sessionId"]),
            param!("output_root", "Output root directory", ["outputRoot"]),
            param!(
                "turn_ids",
                "Optional turn identifiers to export instead of the full session",
                ["turnIds", "questionIds"]
            ),
            param!(
                "content_filter",
                "Optional content categories to include in Markdown export",
                ["contentFilter"]
            ),
            param!(
                "format",
                "Export representation: rendered Markdown or raw JSON facts",
                ["exportFormat"]
            ),
            param!("dry_run", "Preview without writing", ["dryRun"]),
        ],
        None
    ),
    command!(
        "list_web_record_sessions",
        "conversation.web-record.list",
        "List imported web conversation records",
        Read,
        App,
        false,
        asset_service::conversations::ConversationSessionListParams,
        ServiceAsync => |service, params| service.conversations().list_web_record_sessions(params).await,
        &[
            param!("adapter_id", "Optional adapter filter", ["adapterId"]),
            param!("source_id", "Optional source filter", ["sourceId"]),
            param!("query", "Search query"),
            param!("limit", "Maximum number of web records"),
            param!("offset", "Pagination offset"),
        ],
        None
    ),
    command!(
        "get_web_record_session",
        "conversation.web-record.get",
        "Get one web conversation record with question groups",
        Read,
        App,
        false,
        asset_service::conversations::ConversationSessionGetParams,
        ServiceAsync => |service, params| service.conversations().get_web_record_session(params).await,
        &[param!("session_id", "Web record identifier", ["sessionId"])],
        None
    ),
    command!(
        "export_web_record_session",
        "conversation.web-record.export",
        "Export one web conversation record as rendered Markdown or raw JSON facts",
        Write,
        App,
        false,
        asset_service::conversations::ConversationSessionExportParams,
        ServiceAsync => |service, params| service.conversations().export_web_record_session(params).await,
        &[
            param!("session_id", "Web record identifier", ["sessionId"]),
            param!("output_root", "Output root directory", ["outputRoot"]),
            param!(
                "turn_ids",
                "Optional turn identifiers to export instead of the full record",
                ["turnIds", "questionIds"]
            ),
            param!(
                "content_filter",
                "Optional content categories to include in Markdown export",
                ["contentFilter"]
            ),
            param!(
                "format",
                "Export representation: rendered Markdown or raw JSON facts",
                ["exportFormat"]
            ),
            param!("dry_run", "Preview without writing", ["dryRun"]),
        ],
        None
    ),
    command!(
        "list_conversation_turns",
        "conversation.turn.list",
        "List turns in a conversation session",
        Read,
        App,
        false,
        asset_service::conversations::ConversationTurnListParams,
        ServiceAsync => |service, params| service.conversations().list_conversation_turns(params).await,
        &[
            param!("session_id", "Session identifier", ["sessionId"]),
            param!("query", "Search query"),
            param!("limit", "Maximum number of turns"),
            param!("offset", "Pagination offset"),
        ],
        None
    ),
    command!(
        "get_conversation_turn",
        "conversation.turn.get",
        "Get one conversation turn",
        Read,
        App,
        false,
        asset_service::conversations::ConversationTurnGetParams,
        ServiceAsync => |service, params| service.conversations().get_conversation_turn(params).await,
        &[param!("turn_id", "Turn identifier", ["turnId", "questionId"])],
        None
    ),
    command!(
        "list_conversation_blocks",
        "conversation.block.list",
        "List content block locators for one question without reading block content",
        Read,
        App,
        false,
        asset_service::conversations::ConversationBlockListParams,
        ServiceAsync => |service, params| service.conversations().list_conversation_blocks(params).await,
        &[param!("turn_id", "Turn identifier", ["turnId", "questionId"])],
        None
    ),
    command!(
        "get_conversation_block",
        "conversation.block.get",
        "Get exact content for one conversation block",
        Read,
        App,
        false,
        asset_service::conversations::ConversationBlockGetParams,
        ServiceAsync => |service, params| service.conversations().get_conversation_block(params).await,
        &[param!("block_id", "Block identifier", ["blockId"])],
        None
    ),
];
