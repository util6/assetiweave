use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConversationAdapterKind {
    #[serde(
        rename = "external",
        alias = "codex",
        alias = "claude_code",
        alias = "opencode",
        alias = "open_code"
    )]
    External,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConversationSourceKind {
    Live,
    File,
    Directory,
    Sqlite,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConversationAdapterTrustState {
    BuiltIn,
    Trusted,
    Changed,
    Untrusted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConversationAdapterPackageRecordKind {
    Session,
    Web,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConversationAdapterPackageOrigin {
    BuiltIn,
    ManagedRelease,
    LocalDirectory,
    GitRef,
    LegacyExternal,
    DevOverride,
}

/// 插件安装来源三态（#339）。
///
/// 前端此前只能从 `local_directory` / `dev_override` 之类的安装记录里猜「这是不是
/// 开发者来源」。三态把这个判断固化在后端：市场读路径直接给出结果，前端不再推导。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum InstallSourceKind {
    /// 从市场（发布目录）安装的正式包。
    Registry,
    /// 开发者工作区来源：本地目录注册 / 开发态升级 / 历史 dev_override 行。
    Developer,
    /// 外部本地导入：Git 跟踪的目录与 legacy 外部包。
    Custom,
}

impl InstallSourceKind {
    /// 由安装记录里的 origin 推导三态。
    ///
    /// 这是唯一映射点：`managed_release` 与内置包属于市场侧，`local_directory`
    /// 与 `dev_override` 属于开发者工作区，`git_ref` 与 `legacy_external` 属于
    /// 外部导入的三类来源。
    pub fn from_origin(origin: ConversationAdapterPackageOrigin) -> Self {
        match origin {
            ConversationAdapterPackageOrigin::ManagedRelease
            | ConversationAdapterPackageOrigin::BuiltIn => Self::Registry,
            ConversationAdapterPackageOrigin::LocalDirectory
            | ConversationAdapterPackageOrigin::DevOverride => Self::Developer,
            ConversationAdapterPackageOrigin::GitRef
            | ConversationAdapterPackageOrigin::LegacyExternal => Self::Custom,
        }
    }

    /// 该来源的「上游」是否为受管工作区。
    ///
    /// 只有这类来源的待晋升本地内容才构成用户动作；市场安装的包以发布目录为准，
    /// 受管目录里残留的同 id 副本不得凭空造出更新。
    pub fn promotes_from_workspace(self) -> bool {
        matches!(self, Self::Developer)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConversationAdapterRuntimeGateStatus {
    Ready,
    RuntimeMissing,
    HashMismatch,
    ManifestInvalid,
    CoreIncompatible,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConversationPackageUpdatePolicy {
    Manual,
    FollowStable,
    FollowBeta,
    PinExact,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConversationAdapterPackageChangeAction {
    Register,
    Unregister,
    Install,
    Update,
    Uninstall,
    SwitchVersion,
    Rollback,
    DeleteVersion,
    Revalidate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConversationAdapterPackageChangeRisk {
    ReadOnly,
    Write,
    HighRiskWrite,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ConversationAdapter {
    pub id: String,
    pub name: String,
    pub kind: ConversationAdapterKind,
    pub version: String,
    pub enabled: bool,
    pub manifest_path: Option<String>,
    pub executable_path: Option<String>,
    pub content_hash: Option<String>,
    pub trusted_hash: Option<String>,
    pub trust_state: ConversationAdapterTrustState,
    pub protocol_version: Option<u32>,
    pub capabilities: Vec<String>,
    pub input_kinds: Vec<ConversationSourceKind>,
    pub card_contract_version: Option<u32>,
    pub card_kinds: Vec<ConversationCardKindDefinition>,
    #[serde(default, alias = "projectionVersion")]
    pub projection_version: Option<u32>,
    /// 适配器清单自声明的品牌归属（如 `claude`、`chatgpt`）。
    ///
    /// 未声明时保持 `None`，对存量与第三方清单完全向后兼容。
    #[serde(default, alias = "appKind")]
    pub app_kind: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// 卡片种类自声明的本地化标签。
///
/// `zh` / `en` 之外的键刻意保持宽容（不做 `deny_unknown_fields`）：未来清单再多一种
/// 语言时，旧核心不应因此整份清单拒绝加载，未识别的语言由
/// [`ConversationCardKindDefinition::label_for`] 统一回退到 `label`。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ConversationCardKindLabels {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zh: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub en: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ConversationCardKindDefinition {
    pub id: String,
    #[serde(default, alias = "semanticRole")]
    pub semantic_role: Option<String>,
    pub label: String,
    #[serde(alias = "defaultRenderer")]
    pub default_renderer: String,
    #[serde(alias = "allowedRenderers")]
    pub allowed_renderers: Vec<String>,
    #[serde(default, alias = "iconHint")]
    pub icon_hint: Option<String>,
    /// 可选本地化标签；缺省时整份清单仍按单一 `label` 工作。
    #[serde(default)]
    pub labels: Option<ConversationCardKindLabels>,
}

impl ConversationCardKindDefinition {
    /// 按语言取展示标签：确定性优先级为 `zh`/`en` 精确命中 → `label` 回退。
    ///
    /// 语言标识只取主标签并忽略大小写（`zh-CN`、`zh_Hans` 都归入 `zh`），
    /// 空白标签视同未声明，绝不让空字符串覆盖可读的 `label`。
    pub fn label_for(&self, locale: &str) -> &str {
        let primary = locale
            .split(['-', '_'])
            .next()
            .unwrap_or(locale)
            .trim()
            .to_ascii_lowercase();
        let localized = self
            .labels
            .as_ref()
            .and_then(|labels| match primary.as_str() {
                "zh" => labels.zh.as_deref(),
                "en" => labels.en.as_deref(),
                _ => None,
            });
        localized
            .map(str::trim)
            .filter(|label| !label.is_empty())
            .unwrap_or(self.label.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ConversationAdapterPackage {
    pub package_id: String,
    pub adapter_id: String,
    pub name: String,
    pub version: String,
    pub record_kind: ConversationAdapterPackageRecordKind,
    pub install_dir: String,
    pub manifest_path: String,
    pub adapter_manifest_path: String,
    pub runtime_protocol: String,
    pub runtime_ready: bool,
    pub origin: ConversationAdapterPackageOrigin,
    pub source_url: Option<String>,
    pub git_ref: Option<String>,
    pub git_commit: Option<String>,
    pub catalog_url: Option<String>,
    pub update_policy: ConversationPackageUpdatePolicy,
    pub latest_version: Option<String>,
    pub last_checked_at: Option<String>,
    pub runtime_gate_status: ConversationAdapterRuntimeGateStatus,
    pub runtime_validated_at: Option<String>,
    pub installed_content_hash: Option<String>,
    pub trusted_package_hash: Option<String>,
    pub error_message: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ConversationAdapterPackageVersion {
    pub package_id: String,
    pub version: String,
    pub install_dir: String,
    pub artifact_hash: Option<String>,
    pub content_hash: String,
    pub runtime_gate_status: ConversationAdapterRuntimeGateStatus,
    pub installed_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConversationAdapterReleaseChannel {
    Stable,
    Beta,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ConversationAdapterCatalogRelease {
    pub catalog_url: String,
    pub package_id: String,
    pub adapter_id: String,
    pub name: String,
    pub publisher: String,
    pub version: String,
    pub channel: ConversationAdapterReleaseChannel,
    pub released_at: Option<String>,
    pub core_compatibility: String,
    pub artifact_url: String,
    pub artifact_size: Option<i64>,
    pub artifact_sha256: String,
    pub changelog_markdown: String,
    pub breaking_change: bool,
    pub runtime_protocol: String,
    pub record_kind: ConversationAdapterPackageRecordKind,
    pub package_manifest_file: String,
    pub adapter_manifest_file: String,
    pub adapter_manifest_json: Option<String>,
    pub source_json: Option<String>,
    pub etag: Option<String>,
    pub fetched_at: String,
    /// #339：该包在此次读取时的四态判定。
    ///
    /// 由市场读路径填充（唯一实现为 `decide_market_update`），不进入数据库：
    /// 同一份发布记录在不同安装状态下会有不同的判定。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_status: Option<plugin_manager::UpdateStatus>,
    /// #339：该包当前安装来源三态；未安装时为 `None`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install_source: Option<InstallSourceKind>,
}
