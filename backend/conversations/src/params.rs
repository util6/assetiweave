pub use crate::model::ConversationSyncMode;
use crate::model::{
    ConversationAdapterPackageChangeAction, ConversationAdapterPackageOrigin,
    ConversationPackageUpdatePolicy,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ConversationAdapterUnregisterParams {
    #[serde(alias = "adapterId")]
    pub adapter_id: String,
    #[serde(default, alias = "dryRun")]
    pub dry_run: bool,
    #[serde(default)]
    pub yes: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ConversationAdapterToggleParams {
    #[serde(alias = "adapterId")]
    pub adapter_id: String,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ConversationScriptCatalogParams {
    #[serde(default, alias = "catalogUrl")]
    pub catalog_url: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ConversationScriptInstallParams {
    #[serde(default, alias = "catalogUrl")]
    pub catalog_url: Option<String>,
    #[serde(alias = "itemId")]
    pub item_id: String,
    #[serde(default, alias = "dryRun")]
    pub dry_run: bool,
    #[serde(default)]
    pub yes: bool,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ConversationAdapterPackageCatalogParams {
    #[serde(default, alias = "catalogUrl")]
    pub catalog_url: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ConversationAdapterPackageInstallParams {
    #[serde(default, alias = "catalogUrl")]
    pub catalog_url: Option<String>,
    /// 开发态本地插件源码目录：作为目录源优先于 `catalog_url` 的环境变量兜底，
    /// 内含 `index.json` 与相对 `history_url`（#337）。
    #[serde(default, alias = "sourceDir")]
    pub source_dir: Option<String>,
    #[serde(alias = "packageId", alias = "itemId")]
    pub package_id: String,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default, alias = "dryRun")]
    pub dry_run: bool,
    #[serde(default)]
    pub yes: bool,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ConversationAdapterPackageUninstallParams {
    #[serde(alias = "packageId")]
    pub package_id: String,
    #[serde(default, alias = "dryRun")]
    pub dry_run: bool,
    #[serde(default)]
    pub yes: bool,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ConversationAdapterPackageVersionChangeParams {
    #[serde(alias = "packageId")]
    pub package_id: String,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default, alias = "dryRun")]
    pub dry_run: bool,
    #[serde(default)]
    pub yes: bool,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ConversationAdapterPackageReleaseListParams {
    #[serde(default, alias = "catalogUrl")]
    pub catalog_url: Option<String>,
    /// 开发态本地插件源码目录：作为目录源优先于 `catalog_url` 的环境变量兜底，
    /// 内含 `index.json` 与相对 `history_url`（#337）。
    #[serde(default, alias = "sourceDir")]
    pub source_dir: Option<String>,
    #[serde(alias = "packageId")]
    pub package_id: String,
    #[serde(default)]
    pub refresh: bool,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ConversationAdapterCatalogRefreshParams {
    #[serde(default, alias = "catalogUrl")]
    pub catalog_url: Option<String>,
    /// 开发态本地插件源码目录：作为目录源优先于 `catalog_url` 的环境变量兜底，
    /// 内含 `index.json` 与相对 `history_url`（#337）。
    #[serde(default, alias = "sourceDir")]
    pub source_dir: Option<String>,
    #[serde(default)]
    pub force: bool,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ConversationAdapterPackageUpdateCheckParams {
    #[serde(default, alias = "catalogUrl")]
    pub catalog_url: Option<String>,
    /// 开发态本地插件源码目录：作为目录源优先于 `catalog_url` 的环境变量兜底，
    /// 内含 `index.json` 与相对 `history_url`（#337）。
    #[serde(default, alias = "sourceDir")]
    pub source_dir: Option<String>,
    #[serde(default)]
    pub force: bool,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ConversationAdapterPackageUpdatePolicyParams {
    #[serde(alias = "packageId")]
    pub package_id: String,
    pub update_policy: ConversationPackageUpdatePolicy,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ConversationAdapterPackageInspectParams {
    #[serde(default, alias = "packageId")]
    pub package_id: Option<String>,
    #[serde(default, alias = "adapterId")]
    pub adapter_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ConversationAdapterPackageChangeParams {
    pub action: ConversationAdapterPackageChangeAction,
    #[serde(default, alias = "packageId")]
    pub package_id: Option<String>,
    #[serde(default, alias = "adapterId")]
    pub adapter_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ConversationAdapterLocalRegisterParams {
    #[serde(alias = "packageDir")]
    pub package_dir: String,
    pub origin: ConversationAdapterPackageOrigin,
    #[serde(default, alias = "sourceUrl")]
    pub source_url: Option<String>,
    #[serde(default, alias = "gitRef")]
    pub git_ref: Option<String>,
    #[serde(default, alias = "gitCommit")]
    pub git_commit: Option<String>,
    #[serde(default, alias = "dryRun")]
    pub dry_run: bool,
    #[serde(default)]
    pub yes: bool,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ConversationAdapterWorkspaceUpgradeParams {
    #[serde(default, alias = "packageDir")]
    pub package_dir: Option<String>,
    /// 显式指定的插件源码根目录（#337）。
    ///
    /// 接受三种形态：仓库根（含 `builtin-assets/adapters`）、`builtin-assets`
    /// 目录（含 `adapters`）、或 `adapters` 目录本身。设置后**优先于**从当前
    /// 工作目录逐级 `ancestors()` 探测，开发者因此可以在任意目录下对任意
    /// checkout 执行升级与市场浏览。
    #[serde(default, alias = "sourceDir")]
    pub source_dir: Option<String>,
    #[serde(default)]
    pub developer: bool,
    #[serde(default, alias = "dryRun")]
    pub dry_run: bool,
    // #322：用户模式下全新适配器必须显式确认才允许原子落盘。
    //
    // 缺省 `false` 让桌面端与历史 RPC JSON 保持向后兼容：既有适配器的正常
    // 迭代升级不需要它，只有「从未安装过」的适配器会被拦截并提示先预检。
    //
    // 这里刻意用普通注释而非文档注释：schemars 会把文档注释同时吐成 title 与
    // description，让同一个语义在契约里多出一份冗长文案。描述统一对齐注册表
    // 为高风险命令合成 `yes` 属性时使用的文案。
    #[serde(default)]
    #[schemars(description = "Confirm the high-risk operation")]
    pub yes: bool,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ConversationSyncParams {
    #[serde(alias = "sourceId")]
    pub source_id: Option<String>,
    #[serde(alias = "adapterId")]
    pub adapter_id: Option<String>,
    #[serde(default, alias = "recordKind")]
    pub record_kind: Option<String>,
    /// Synchronization strategy. Incremental is the default; full reparses every discoverable record.
    #[serde(default)]
    pub mode: ConversationSyncMode,
    #[serde(default, alias = "dryRun")]
    pub dry_run: bool,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct ConversationDataAuditParams {
    #[serde(default, alias = "sourceId")]
    pub source_id: Option<String>,
    #[serde(default, alias = "recordKind")]
    pub record_kind: Option<String>,
    #[serde(default, alias = "includeResolved")]
    pub include_resolved: bool,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct ConversationDataRepairParams {
    #[serde(default, alias = "sourceId")]
    pub source_id: Option<String>,
    #[serde(default, alias = "recordKind")]
    pub record_kind: Option<String>,
    #[serde(default, alias = "dryRun")]
    pub dry_run: bool,
    #[serde(default)]
    pub yes: bool,
    #[serde(default)]
    pub resync: bool,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct ConversationDatabaseMergeParams {
    #[serde(alias = "peerDbPath")]
    pub peer_db_path: String,
    #[serde(default, alias = "dryRun")]
    pub dry_run: bool,
    #[serde(default)]
    pub yes: bool,
}

/// 对话清理候选与受控清理共享的噪声 / 宽限期判定参数。
///
/// 两个入口（`data candidates` 与 `data cleanup --category`）的分类判定必须完全
/// 一致，因此把字段集中在这里，由两个 Params 各嵌一份并用 `#[serde(flatten)]`
/// 保持 JSON 形状不变。
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct ConversationNoisePolicyParams {
    /// 已被 T3 线程认领的原生会话标识集合，用于识别 `missing_migrated`。
    #[serde(default, alias = "claimedNativeIds")]
    pub claimed_native_ids: Vec<String>,
    /// `missing` 保留宽限期（天），默认见 `DEFAULT_STALE_GRACE_DAYS`。
    #[serde(default, alias = "staleGraceDays")]
    pub stale_grace_days: Option<u32>,
    /// 低价值判定允许的最大轮次数。
    #[serde(default, alias = "lowValueMaxTurns")]
    pub low_value_max_turns: Option<i64>,
    /// 低价值判定允许的最大首轮字符数（严格小于才命中）。
    #[serde(default, alias = "lowValueMaxChars")]
    pub low_value_max_chars: Option<usize>,
    /// 低价值判定的产出体积上限（字节）；达到或超过即不判噪声。
    #[serde(default, alias = "lowValueMaxBytes")]
    pub low_value_max_bytes: Option<i64>,
    /// 覆盖内置探活词表；空表示使用默认保守词表。
    #[serde(default, alias = "lowValueKeywords")]
    pub low_value_keywords: Vec<String>,
}

/// 对话清理候选盘点参数（严格只读）。
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct ConversationCleanupCandidateParams {
    #[serde(default, alias = "sourceId")]
    pub source_id: Option<String>,
    /// 分类筛选；空表示三类全要。未知分类会以校验错误拒绝。
    #[serde(default)]
    pub categories: Vec<String>,
    /// 共享噪声 / 宽限期判定参数（JSON 中仍是扁平字段）。
    #[serde(flatten)]
    pub noise: ConversationNoisePolicyParams,
    /// 返回条数上限；`None` 或 `0` 表示不截断。
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub offset: Option<usize>,
}

/// 受控对话清理参数。
///
/// 目标二选一：`session_ids`（完整或短 ID）与 `categories`（复用候选分类判定）。
/// 写入条件是 `confirm && !dry_run`，其余情况都是只读干跑，零写入（含墓碑与修订号）。
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct ConversationCleanupParams {
    /// 显式点名的会话标识，支持完整 `conversation-session-<hash>` 或 8 位短 ID。
    #[serde(default, alias = "sessionIds")]
    pub session_ids: Vec<String>,
    /// 按候选分类清理；与 `session_ids` 互斥。未知分类会以校验错误拒绝。
    #[serde(default)]
    pub categories: Vec<String>,
    #[serde(default, alias = "sourceId")]
    pub source_id: Option<String>,
    /// 共享噪声 / 宽限期判定参数（与 `data candidates` 完全一致）。
    #[serde(flatten)]
    pub noise: ConversationNoisePolicyParams,
    /// 显式干跑同义词：即使 `confirm` 为真也不写入。
    #[serde(default, alias = "dryRun")]
    pub dry_run: bool,
    /// `--yes` 语义：为假时绝不写入。
    #[serde(default)]
    pub confirm: bool,
    /// 允许删除被记忆锚点引用的会话（默认跳过）。
    #[serde(default, alias = "forceReferenced")]
    pub force_referenced: bool,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ConversationDataRollbackParams {
    #[serde(alias = "backupPath")]
    pub backup_path: String,
    #[serde(default, alias = "dryRun")]
    pub dry_run: bool,
    #[serde(default)]
    pub yes: bool,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct ConversationSessionListParams {
    #[serde(alias = "adapterId")]
    pub adapter_id: Option<String>,
    #[serde(alias = "sourceId")]
    pub source_id: Option<String>,
    pub query: Option<String>,
    pub limit: Option<usize>,
    pub offset: Option<usize>,
    #[serde(default, alias = "projectPath")]
    pub project_path: Option<String>,
    #[serde(default)]
    pub since: Option<String>,
    #[serde(default)]
    pub until: Option<String>,
    #[serde(default)]
    pub window: Option<String>,
    #[serde(default)]
    pub range: Option<String>,
    /// 传入父会话 ID（完整或 8 位短 ID）时，改为列出该父会话名下的子代理会话。
    #[serde(default, alias = "parentSessionId")]
    pub parent_session_id: Option<String>,
    #[serde(default, alias = "orderAsc")]
    pub order_asc: bool,
    /// 多选模型标签过滤（OR 语义）；为空或缺省表示不过滤。
    #[serde(default, alias = "modelTagIds")]
    pub model_tag_ids: Option<Vec<String>>,
    /// 多选受管 Skill ID 过滤（OR 语义，与模型标签之间为 AND 语义）；为空或缺省表示不过滤。
    #[serde(default, alias = "skillIds")]
    pub skill_ids: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct ConversationSkillInvocationOverviewParams {
    #[serde(default)]
    pub query: Option<String>,
    /// `all` | `invoked` | `unused` | `needs_remapping`
    #[serde(default)]
    pub filter: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct ConversationSkillInvocationSessionsParams {
    #[serde(default, alias = "skillId")]
    pub skill_id: Option<String>,
    #[serde(default, alias = "rawPathKey")]
    pub raw_path_key: Option<String>,
    #[serde(default = "default_true", alias = "includeAmbiguous")]
    pub include_ambiguous: bool,
    #[serde(default)]
    pub query: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub offset: Option<usize>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ConversationSessionGetParams {
    #[serde(alias = "sessionId")]
    pub session_id: String,
    #[serde(default, alias = "roles")]
    pub roles: Option<Vec<String>>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ConversationSessionOutlineParams {
    #[serde(alias = "anyId")]
    pub id: String,
    #[serde(default)]
    pub detail_level: crate::model::ConversationOutlineDetailLevel,
}

impl ConversationSessionOutlineParams {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            detail_level: Default::default(),
        }
    }
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ConversationOutlineParams {
    #[serde(alias = "anyId")]
    pub id: String,
    #[serde(default)]
    pub detail_level: crate::model::ConversationOutlineDetailLevel,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer: Option<String>,
}

impl ConversationOutlineParams {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            detail_level: Default::default(),
            layer: None,
        }
    }

    pub fn with_layer(mut self, layer: impl Into<String>) -> Self {
        self.layer = Some(layer.into());
        self
    }
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ConversationCardGetParams {
    #[serde(alias = "cardId")]
    pub card_id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ConversationSessionExportParams {
    #[serde(alias = "sessionId")]
    pub session_id: String,
    #[serde(alias = "outputRoot")]
    pub output_root: String,
    #[serde(default, alias = "turnIds", alias = "questionIds")]
    pub turn_ids: Vec<String>,
    #[serde(default, alias = "contentFilter")]
    pub content_filter: crate::model::ConversationExportContentFilter,
    #[serde(default, alias = "exportFormat")]
    pub format: crate::model::ConversationExportFormat,
    #[serde(default, alias = "dryRun")]
    pub dry_run: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ConversationTurnListParams {
    #[serde(alias = "sessionId")]
    pub session_id: String,
    pub query: Option<String>,
    pub limit: Option<usize>,
    pub offset: Option<usize>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ConversationSearchParams {
    #[serde(default, alias = "recordKind")]
    pub record_kind: Option<String>,
    #[serde(alias = "adapterId")]
    pub adapter_id: Option<String>,
    #[serde(alias = "sourceId")]
    pub source_id: Option<String>,
    #[serde(alias = "projectPath")]
    pub project_path: Option<String>,
    pub query: String,
    #[serde(default, alias = "contentTypes")]
    pub content_types: Vec<crate::model::ConversationSearchCardType>,
    #[serde(default, alias = "cardKinds")]
    pub card_kinds: Vec<String>,
    #[serde(default, alias = "semanticRoles")]
    pub semantic_roles: Vec<String>,
    #[serde(default, alias = "includePrompts")]
    pub include_prompts: Option<bool>,
    #[serde(default, alias = "includeCards")]
    pub include_cards: Option<bool>,
    /// 与 `include_prompts` 对称：`false` 只排除轮次最终回答，缺省视为包含。
    #[serde(default, alias = "includeAnswers")]
    pub include_answers: Option<bool>,
    pub since: Option<String>,
    pub until: Option<String>,
    #[serde(default)]
    pub timeline: bool,
    pub limit: Option<usize>,
    pub offset: Option<usize>,
    #[serde(default, alias = "searchOptions")]
    pub search_options: Option<ConversationSearchOptions>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ConversationIncrementalSearchParams {
    #[serde(default, alias = "recordKind")]
    pub record_kind: Option<String>,
    #[serde(alias = "adapterId")]
    pub adapter_id: Option<String>,
    #[serde(alias = "sourceId")]
    pub source_id: Option<String>,
    #[serde(alias = "projectPath")]
    pub project_path: Option<String>,
    pub query: String,
    #[serde(default, alias = "contentTypes")]
    pub content_types: Vec<crate::model::ConversationSearchCardType>,
    #[serde(default, alias = "cardKinds")]
    pub card_kinds: Vec<String>,
    #[serde(default, alias = "semanticRoles")]
    pub semantic_roles: Vec<String>,
    #[serde(default, alias = "includePrompts")]
    pub include_prompts: Option<bool>,
    #[serde(default, alias = "includeCards")]
    pub include_cards: Option<bool>,
    #[serde(default, alias = "includeAnswers")]
    pub include_answers: Option<bool>,
    #[serde(default, alias = "recentRuns")]
    pub recent_runs: Option<usize>,
    pub limit: Option<usize>,
    pub offset: Option<usize>,
    #[serde(default, alias = "searchOptions")]
    pub search_options: Option<ConversationSearchOptions>,
}

impl ConversationIncrementalSearchParams {
    pub fn into_search_params(self) -> ConversationSearchParams {
        ConversationSearchParams {
            record_kind: self.record_kind,
            adapter_id: self.adapter_id,
            source_id: self.source_id,
            project_path: self.project_path,
            query: self.query,
            content_types: self.content_types,
            card_kinds: self.card_kinds,
            semantic_roles: self.semantic_roles,
            include_prompts: self.include_prompts,
            include_cards: self.include_cards,
            include_answers: self.include_answers,
            since: None,
            until: None,
            timeline: false,
            limit: self.limit,
            offset: self.offset,
            search_options: self.search_options,
        }
    }
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ConversationSearchOptions {
    #[serde(default, alias = "retrievalMode")]
    pub retrieval_mode: Option<crate::model::SearchRetrievalMode>,
}

pub use crate::model::ConversationSearchResult;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ConversationSearchTaskSummary {
    pub query: String,
    pub record_kind: String,
    pub total_count: usize,
    pub hit_count: usize,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct ConversationSearchTaskResultGetParams {
    #[serde(alias = "taskId")]
    pub task_id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ConversationTurnGetParams {
    #[serde(alias = "turnId", alias = "questionId")]
    pub turn_id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ConversationBlockListParams {
    #[serde(alias = "turnId", alias = "questionId")]
    pub turn_id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ConversationBlockGetParams {
    #[serde(alias = "blockId")]
    pub block_id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ConversationPartTranslationUpdateParams {
    #[serde(default, alias = "recordKind")]
    pub record_kind: Option<String>,
    #[serde(alias = "partId")]
    pub part_id: String,
    #[serde(alias = "translatedText")]
    pub translated_text: String,
}

#[cfg(test)]
#[path = "params_tests.rs"]
mod tests;
