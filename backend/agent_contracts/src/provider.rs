use std::{collections::BTreeMap, fmt};

use chrono::{DateTime, Utc};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    error::ContractValidationError,
    extensions::StorageLayout,
    ids::{DriverKind, PortablePath, ProviderInstanceId},
};

/// Sentinel value representing "keep provider's current/default model"; never sent literally over wire protocols.
pub const DEFAULT_MODEL_SENTINEL: &str = "Default";

/// Returns true if the requested model ID is the `"Default"` sentinel (case-insensitive).
pub fn is_default_model_sentinel(model: &str) -> bool {
    model.trim().eq_ignore_ascii_case(DEFAULT_MODEL_SENTINEL)
}

/// Native permission/runtime enforcement mode exposed only when the provider natively enforces it.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    Deserialize,
    Eq,
    Hash,
    JsonSchema,
    Ord,
    PartialEq,
    PartialOrd,
    Serialize,
)]
#[serde(rename_all = "snake_case")]
pub enum PermissionMode {
    /// Prompt the user for tool/file approvals (`approval-required` / Supervised).
    #[default]
    #[serde(alias = "approval-required", alias = "approval_required")]
    Supervised,
    /// Automatically approve file edits while asking for risky commands (`auto-accept-edits`).
    #[serde(alias = "auto-accept-edits")]
    AutoAcceptEdits,
    /// Provider-managed autonomous policy (`auto`).
    Auto,
    /// Full autonomous access without interactive prompts (`full-access`).
    #[serde(alias = "full-access")]
    FullAccess,
}

impl PermissionMode {
    /// Numeric privilege rank used for mode-ceiling intersection checks.
    pub const fn rank(self) -> u8 {
        match self {
            Self::Supervised => 0,
            Self::AutoAcceptEdits => 1,
            Self::Auto => 2,
            Self::FullAccess => 3,
        }
    }

    /// Returns true if `self` grants broader access than `ceiling`.
    pub const fn exceeds_ceiling(self, ceiling: Option<Self>) -> bool {
        match ceiling {
            Some(max_allowed) => self.rank() > max_allowed.rank(),
            None => false,
        }
    }

    /// Clamps `self` to `ceiling` when `self` exceeds it.
    pub const fn clamp_to_ceiling(self, ceiling: Option<Self>) -> Self {
        match ceiling {
            Some(max_allowed) if self.rank() > max_allowed.rank() => max_allowed,
            _ => self,
        }
    }

    /// Falls back to [`PermissionMode::Supervised`] when `self` is not offered natively by a provider.
    pub fn fallback_if_unoffered(self, supported: &[Self]) -> Self {
        if supported.contains(&self) {
            self
        } else {
            Self::Supervised
        }
    }
}

/// Turn interaction style.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InteractionMode {
    #[default]
    Default,
    Plan,
}

/// Declarative capability flags advertised by a provider driver/instance.
///
/// Orchestration, UI, and clients must inspect these capabilities rather than branching on [`DriverKind`].
#[derive(Clone, Debug, Default, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", default)]
pub struct ProviderCapabilities {
    /// Emits incremental assistant text deltas during a turn.
    pub supports_streaming: bool,
    /// Emits incremental reasoning/thinking deltas.
    pub supports_reasoning_stream: bool,
    /// Emits incremental tool output chunks (terminal/command streaming).
    pub supports_tool_output_stream: bool,
    /// Supports interactive command/tool execution approval requests.
    pub supports_tool_approval: bool,
    /// Supports interactive file-read approval requests.
    pub supports_file_read_approval: bool,
    /// Supports interactive file-change/patch approval requests.
    pub supports_file_change_approval: bool,
    /// Supports interactive structured user-input questionnaires/elicitations.
    pub supports_structured_questions: bool,
    /// Can resume an existing native session/thread across restarts.
    pub supports_native_resume: bool,
    /// Can resume an interrupted turn without requiring a new user prompt.
    pub supports_promptless_resume: bool,
    /// Can list existing native sessions/threads owned by the instance.
    pub supports_native_session_list: bool,
    /// Can delete or archive native sessions owned by the instance.
    pub supports_native_session_delete: bool,
    /// Can read historical transcript snapshots from the native thread.
    pub supports_thread_snapshot: bool,
    /// Can synchronously roll back native conversation state alongside workspace checkpoints.
    pub supports_conversation_rollback: bool,
    /// Can natively fork a thread/session at a target turn.
    pub supports_native_fork: bool,
    /// Supports isolated Git worktree cwd execution.
    pub supports_worktree_isolation: bool,
    /// Exposes native subagent lifecycle/batch observations.
    pub supports_native_subagents: bool,
    /// True when observed native subagents are read-only (no direct message injection).
    pub subagents_read_only: bool,
    /// Provider can report pending background tasks/subagents that outlive a turn.
    pub supports_background_work_wait: bool,
    /// Supports querying account usage limits / quota windows.
    pub supports_usage_query: bool,
    /// Emits per-turn token usage telemetry ([`crate::events::TurnUsage`]).
    pub supports_turn_token_usage: bool,
    /// Supports plan interaction mode and produces structured proposed-plan cards.
    pub supports_plan_mode: bool,
    /// Emits proposed-plan artifacts.
    pub emits_proposed_plan: bool,
    /// Supports interrupting an active turn cleanly.
    pub supports_interrupt: bool,
    /// Supports steering an active turn in-flight without restarting.
    pub supports_active_steering: bool,
    /// Supports steering via interrupt-and-restart when active steering is absent.
    pub supports_steering_by_restart: bool,
    /// Supports one-shot application text generation (translation, memory, prompt optimization).
    pub supports_text_generation: bool,
    /// Supports native stateless structured inference (zero `cwd`, zero thread lifecycle).
    pub supports_stateless_inference: bool,
    /// Supports passing an explicit native system instruction channel.
    pub supports_native_system_instruction: bool,
    /// Supports native wire-level `json_schema` / `json_object` structured output.
    ///
    /// Defaults conservatively to `false` until confirmed by probe or model verification
    /// so third-party OpenAI-compatible gateways do not reject requests with HTTP 400.
    pub supports_native_structured_output: bool,
    /// Supports stateful workspace agent sessions (`open_session`).
    pub supports_agent_session: bool,
    /// Supports host-injected MCP tool servers.
    pub supports_mcp_tools: bool,
    /// Can run a single turn without leaving any session residue behind.
    ///
    /// This is the admission key for the stateless-ephemeral workload class. A dedicated
    /// driver satisfies it through its own native traceless mode (Codex `thread/start
    /// { ephemeral: true }`, Claude `--no-session-persistence`); an ACP agent satisfies it
    /// **iff** its `initialize` handshake advertised `sessionCapabilities.delete`.
    pub supports_ephemeral_session: bool,
    /// Accepts image content blocks as prompt context (`promptCapabilities.image`).
    pub supports_image_input: bool,
    /// Accepts audio content blocks as prompt context (`promptCapabilities.audio`).
    pub supports_audio_input: bool,
    /// Accepts embedded context / resource blocks as prompt context
    /// (`promptCapabilities.embeddedContext`).
    pub supports_embedded_context: bool,
    /// True when the provider natively enforces [`PermissionMode`] rather than client-boundary hints.
    pub native_permission_enforcement: bool,
    /// Native permission modes enforced by this provider.
    pub supported_permission_modes: Vec<PermissionMode>,
    /// Optional provider-recommended cap for inline handoff context size in characters.
    pub max_recommended_handoff_chars: Option<u32>,
    /// How trustworthy this capability set currently is.
    ///
    /// The state travels *with* the capabilities so it can never be separated from them: a
    /// snapshot that was never observed, or that belongs to an older binary, must never be
    /// read as current truth. Capability gating reads this field instead of branching on
    /// [`crate::DriverKind`] or any runtime name.
    pub probe_state: CapabilityProbeState,
}

/// The only accepted shape of a provider environment variable name.
///
/// This is the single source of truth: the contract validation, the control-plane
/// write path and the detail panel all describe the same `[A-Za-z_][A-Za-z0-9_]*`
/// rule, because a name the launcher silently drops (`FOO BAR`, `1FOO`) is a
/// configuration bug the user cannot see.
pub fn is_valid_env_var_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|first| {
        (first.is_ascii_alphabetic() || first == '_')
            && chars.all(|rest| rest.is_ascii_alphanumeric() || rest == '_')
    })
}

/// Lowest accepted Claude `driver_config.autoCompactAfter` token threshold.
pub const CLAUDE_AUTO_COMPACT_MIN_TOKENS: u64 = 100_000;
/// Highest accepted Claude `driver_config.autoCompactAfter` token threshold.
pub const CLAUDE_AUTO_COMPACT_MAX_TOKENS: u64 = 1_000_000;
/// Accepted values for `driver_config.distributionPreference` on generic ACP instances.
pub const DISTRIBUTION_PREFERENCE_VALUES: [&str; 4] = ["auto", "binary", "npx", "uvx"];

/// Environment variable override bound to a [`ProviderInstanceConfig`].
#[derive(Clone, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct ProviderEnvVar {
    /// Environment variable name (e.g., `ANTHROPIC_BASE_URL`).
    pub name: String,
    /// Literal value (empty when stored indirectly via [`Self::secret_ref`]).
    #[serde(default)]
    pub value: String,
    /// Marks value as sensitive so debug output and logs redact it.
    #[serde(default)]
    pub sensitive: bool,
    /// Optional secret store reference key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_ref: Option<String>,
}

impl fmt::Debug for ProviderEnvVar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProviderEnvVar")
            .field("name", &self.name)
            .field(
                "value",
                if self.sensitive {
                    &"<redacted>"
                } else {
                    &self.value
                },
            )
            .field("sensitive", &self.sensitive)
            .field("secret_ref", &self.secret_ref)
            .finish()
    }
}

/// Complete configuration view of a multi-account provider instance.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct ProviderInstanceConfig {
    /// Unique account-scoped instance identifier.
    pub instance_id: ProviderInstanceId,
    /// Underlying driver family.
    pub driver: DriverKind,
    /// User-facing display label (e.g., "Antigravity Work").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    /// Whether this instance is enabled for selection and health probes.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Directory isolation layout strategy (defaults to [`StorageLayout::AuthOverlay`]).
    #[serde(default)]
    pub storage_layout: StorageLayout,
    /// Authentication method identifier (e.g., `oauth`, `api_key`, `cli`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_method: Option<String>,
    /// Account identity label (email, workspace, or profile subject).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_identifier: Option<String>,
    /// Instance-scoped isolated data/home directory stored as an ADR-0020 portable anchor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub isolated_dir: Option<PortablePath>,
    /// Optional shared home directory (e.g., shared `CODEX_HOME` or `CLAUDE_CONFIG_DIR`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_home_dir: Option<PortablePath>,
    /// Optional custom executable override stored as a portable anchor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binary_override_path: Option<PortablePath>,
    /// Extra CLI launch arguments appended when spawning this instance.
    #[serde(default)]
    pub launch_args: Vec<String>,
    /// Instance-scoped environment overrides (secrets redacted in [`fmt::Debug`]).
    #[serde(default)]
    pub env_overrides: Vec<ProviderEnvVar>,
    /// Default model slug for new threads on this instance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_model: Option<String>,
    /// Opaque reference to the instance's stored credential file (0600-scoped).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential_ref: Option<String>,
    /// Optional UI accent color token/value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent_color: Option<String>,
    /// Forward-compatible driver-specific configuration payload.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub driver_config: Option<serde_json::Value>,
    /// Free-form note describing what this account is for (role, cost centre, owner).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role_notes: Option<String>,
    /// Identifier of the compatible-gateway template this instance is bound to, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gateway_template_id: Option<String>,
    /// Neutral provenance digest written by the external account importer.
    ///
    /// Never a credential: it is a `kind:fingerprint` pair that lets a later import tell an
    /// unchanged account from one whose upstream snapshot moved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub import_source: Option<String>,
    /// Endpoint region this account routes to (for example `china` / `international`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    /// Free-text subscription or plan label (pure display tag; never a closed enum or gate).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_label: Option<String>,
    /// Internal provenance for `plan_label` (`probe` | `import` | `manual`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_label_source: Option<String>,
}

const fn default_true() -> bool {
    true
}

impl ProviderInstanceConfig {
    /// Creates a minimal enabled [`ProviderInstanceConfig`] with [`StorageLayout::AuthOverlay`].
    pub fn new(instance_id: ProviderInstanceId, driver: DriverKind) -> Self {
        Self {
            instance_id,
            driver,
            display_name: None,
            enabled: true,
            storage_layout: StorageLayout::AuthOverlay,
            auth_method: None,
            account_identifier: None,
            isolated_dir: None,
            shared_home_dir: None,
            binary_override_path: None,
            launch_args: Vec::new(),
            env_overrides: Vec::new(),
            default_model: None,
            credential_ref: None,
            accent_color: None,
            driver_config: None,
            role_notes: None,
            gateway_template_id: None,
            import_source: None,
            region: None,
            plan_label: None,
            plan_label_source: None,
        }
    }

    /// Validates configuration invariants without performing any filesystem I/O.
    pub fn validate(&self) -> Result<(), ContractValidationError> {
        for (idx, arg) in self.launch_args.iter().enumerate() {
            if arg.contains('\0') {
                return Err(ContractValidationError::InvalidField {
                    field: "launch_args".to_string(),
                    detail: format!("argument at index {idx} contains NUL"),
                });
            }
        }
        for var in &self.env_overrides {
            // Environment variable names must be shell-portable identifiers. A name
            // such as `FOO BAR`, `FOO=BAR` or `1FOO` would be dropped (or mangled) by
            // the child process launcher without any diagnostic, so reject it here.
            if !is_valid_env_var_name(&var.name) {
                return Err(ContractValidationError::InvalidField {
                    field: "env_overrides".to_string(),
                    detail: format!(
                        "env var '{}' is not a valid identifier ([A-Za-z_][A-Za-z0-9_]*)",
                        var.name
                    ),
                });
            }
            if var.value.contains('\0') {
                return Err(ContractValidationError::InvalidField {
                    field: "env_overrides".to_string(),
                    detail: format!("env var '{}' value contains NUL", var.name),
                });
            }
        }
        if let Some(model) = self.default_model.as_deref() {
            if model.trim().is_empty() || model.contains(['\n', '\r', '\0']) {
                return Err(ContractValidationError::InvalidField {
                    field: "default_model".to_string(),
                    detail: "default_model must be non-empty without control characters"
                        .to_string(),
                });
            }
        }
        Ok(())
    }
}

/// Selectable choice within a [`ProviderOptionDescriptor`].
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct ProviderOptionChoice {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default)]
    pub is_default: bool,
}

/// Model-scoped or workspace-scoped option advertised dynamically by a provider.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ProviderOptionDescriptor {
    Select {
        id: String,
        label: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        description: Option<String>,
        options: Vec<ProviderOptionChoice>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        current_value: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        role: Option<String>,
    },
    Boolean {
        id: String,
        label: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        description: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        current_value: Option<bool>,
    },
}

/// User-selected value for a provider option.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(untagged)]
pub enum ProviderOptionSelection {
    Text(String),
    Flag(bool),
}

/// Model and instance selection attached to a thread or turn.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct ModelSelection {
    pub instance_id: ProviderInstanceId,
    pub model: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub options: BTreeMap<String, ProviderOptionSelection>,
}

/// Model metadata entry advertised by static manifests or dynamic provider probes.
#[derive(Clone, Debug, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct ModelDescriptor {
    pub slug: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub_provider: Option<String>,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge: Option<String>,
    #[serde(default)]
    pub is_custom: bool,
    #[serde(default)]
    pub is_default: bool,
    #[serde(default)]
    pub is_legacy: bool,
    #[serde(default = "default_true")]
    pub supports_text_generation: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u32>,
    /// Optional 3-state narrowing for strict `json_schema` support (`None` = unobserved).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structured_json_schema: Option<bool>,
    /// Optional 3-state narrowing for `temperature` support (`None` = unobserved).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temperature: Option<bool>,
    #[serde(default)]
    pub option_descriptors: Vec<ProviderOptionDescriptor>,
}

impl ModelDescriptor {
    /// Creates a minimal [`ModelDescriptor`] with `supports_text_generation = true`.
    pub fn simple(slug: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            slug: slug.into(),
            name: name.into(),
            short_name: None,
            sub_provider: None,
            aliases: Vec::new(),
            badge: None,
            is_custom: false,
            is_default: false,
            is_legacy: false,
            supports_text_generation: true,
            context_window: None,
            structured_json_schema: None,
            temperature: None,
            option_descriptors: Vec::new(),
        }
    }
}

/// Per-slug model preference entry persisted by the control plane.
///
/// The order of [`InstanceModelPreferences::models`] is the user's explicit
/// ordering; slugs absent from the list keep their discovered order after the
/// listed ones.
#[derive(Clone, Debug, Default, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct ModelPreference {
    pub slug: String,
    /// Pinned to the top of every model selector.
    #[serde(default)]
    pub favorite: bool,
    /// Removed from selectors while staying manageable in the detail panel.
    #[serde(default)]
    pub hidden: bool,
}

/// Complete per-instance model preference payload.
#[derive(Clone, Debug, Default, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct InstanceModelPreferences {
    /// Ordered preference entries; list order is the authoritative display order
    /// for the slugs it contains.
    #[serde(default)]
    pub models: Vec<ModelPreference>,
}

impl InstanceModelPreferences {
    /// Drops empty slugs and deduplicates by slug, keeping the first occurrence.
    pub fn normalized(mut self) -> Self {
        let mut seen = std::collections::HashSet::new();
        self.models
            .retain(|entry| !entry.slug.trim().is_empty() && seen.insert(entry.slug.clone()));
        self
    }
}

/// Time window classification for provider usage limits.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageWindowKind {
    Session,
    Weekly,
    Monthly,
    Other,
}

/// Usage quota window reported by a provider instance or external HTTP quota source.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct UsageLimitWindow {
    pub id: String,
    pub kind: UsageWindowKind,
    pub label: String,
    #[serde(default)]
    pub model_ids: Vec<String>,
    pub used_percent: f64,
    #[schemars(with = "Option<String>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets_at: Option<DateTime<Utc>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_duration_mins: Option<u32>,
}

impl UsageLimitWindow {
    /// Validates percentage bounds (`0.0..=100.0`, finite).
    pub fn validate(&self) -> Result<(), ContractValidationError> {
        if !self.used_percent.is_finite() || !(0.0..=100.0).contains(&self.used_percent) {
            return Err(ContractValidationError::InvalidField {
                field: "used_percent".to_string(),
                detail: format!("must be finite within 0..=100, got {}", self.used_percent),
            });
        }
        if self.id.trim().is_empty() {
            return Err(ContractValidationError::EmptyId {
                target: "UsageLimitWindow.id".to_string(),
            });
        }
        Ok(())
    }

    /// Returns clamped remaining quota percentage in `[0.0, 100.0]`.
    pub fn remaining_percent(&self) -> f64 {
        (100.0 - self.used_percent).clamp(0.0, 100.0)
    }
}

/// Reason a usage limit probe could not return windows.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UsageUnavailableReason {
    Unsupported,
    ProbeFailed,
}

/// Complete usage limits snapshot for an instance.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct UsageLimitsSnapshot {
    #[schemars(with = "String")]
    pub checked_at: DateTime<Utc>,
    #[serde(default)]
    pub windows: Vec<UsageLimitWindow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zero_spend_cap: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unavailable_reason: Option<UsageUnavailableReason>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unavailable_message: Option<String>,
    /// Free-text plan or subscription label observed during quota/probe refresh.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan_label: Option<String>,
}

/// High-level readiness state for a provider instance.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderHealthState {
    Ready,
    Warning,
    Error,
    #[default]
    Disabled,
}

/// Authentication state reported for a provider instance.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderAuthStatus {
    Authenticated,
    Unauthenticated,
    #[default]
    Unknown,
}

/// Health probe intensity level (background checks must stay [`ProbeMode::Passive`]).
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProbeMode {
    #[default]
    Passive,
    ActiveRefresh,
}

/// How trustworthy the capability snapshot attached to a status row currently is.
///
/// The capability fields alone cannot say whether they were observed from a real protocol
/// handshake or merely declared by a driver for a binary version that has since been
/// upgraded. This state is the second half of that answer and is what capability gating
/// reads instead of branching on [`DriverKind`] or any runtime name.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityProbeState {
    /// No handshake has ever confirmed these capabilities: every optional capability must
    /// be read as "待探活确认", never as a supported badge.
    #[default]
    Unprobed,
    /// A real `initialize` handshake (or a native driver's own declaration for the detected
    /// binary version) produced these capabilities.
    Confirmed,
    /// The capabilities were confirmed for an older runtime version than the one now
    /// detected on disk, so any negative verdict in them is stale and must be re-probed.
    VersionChangedNeedsRevalidation,
    /// Connection-affecting instance configuration (endpoint, credentials, env, launch args,
    /// driver config, etc.) changed after the last probe, so cached verdicts must be re-probed.
    ConfigChangedNeedsRevalidation,
}

impl CapabilityProbeState {
    /// Returns true when the snapshot may be used to admit a capability-gated workload.
    pub const fn is_confirmed(self) -> bool {
        matches!(self, Self::Confirmed)
    }

    /// Returns true when a re-probe is required before the snapshot can be trusted again.
    pub const fn needs_revalidation(self) -> bool {
        matches!(
            self,
            Self::VersionChangedNeedsRevalidation | Self::ConfigChangedNeedsRevalidation
        )
    }
}

/// Result of a lightweight capability handshake that creates no session.
///
/// Drivers that can negotiate capabilities over a bare `initialize` return this from
/// [`crate::adapter::ProviderAdapter::probe_capabilities`]; the control plane then persists
/// it as [`ProviderStatusSnapshot::capabilities`] plus [`ProviderStatusSnapshot::probed_version`]
/// with [`CapabilityProbeState::Confirmed`].
#[derive(Clone, Debug, Default, Deserialize, Eq, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct CapabilityProbe {
    /// Capabilities observed in the handshake response.
    #[serde(default)]
    pub capabilities: ProviderCapabilities,
    /// Runtime version reported by the agent (`agentInfo.version`), when advertised.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probed_version: Option<String>,
    /// First authentication method the agent advertised, when any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_method: Option<String>,
}

/// Cached or freshly probed status snapshot for a single [`ProviderInstanceId`].
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub struct ProviderStatusSnapshot {
    pub instance_id: ProviderInstanceId,
    pub driver: DriverKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    pub enabled: bool,
    pub installed: bool,
    pub available: bool,
    pub state: ProviderHealthState,
    pub auth_status: ProviderAuthStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_identifier: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Runtime version the capability snapshot was confirmed against.
    ///
    /// This is deliberately separate from [`Self::version`], which is whatever the control
    /// plane currently detects on disk. When the two diverge the cached capability verdicts
    /// belong to an older binary and must be re-validated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probed_version: Option<String>,
    /// Deterministic SHA-256 fingerprint of connection-critical instance configuration observed
    /// during the last confirmed probe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probed_config_fingerprint: Option<String>,
    #[serde(default)]
    pub capabilities: ProviderCapabilities,
    #[serde(default)]
    pub models: Vec<ModelDescriptor>,
    #[serde(default)]
    pub models_retained: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage_limits: Option<UsageLimitsSnapshot>,
    #[schemars(with = "String")]
    pub checked_at: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Whether the most recent probe or runtime failure is retryable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retryable: Option<bool>,
    /// Optional cooldown expiry timestamp (e.g. from `ProviderError::UsageLimit::resets_at`).
    #[schemars(with = "Option<String>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cooldown_until: Option<DateTime<Utc>>,
    /// Persisted per-model verification outcomes keyed by model slug.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub model_verifications: BTreeMap<String, crate::connectivity::ModelVerificationRecord>,
    /// Structured receipt for the most recent native session created by probing or verification.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_probe_session: Option<crate::connectivity::ProbeSessionReceipt>,
}

#[cfg(test)]
#[path = "provider_tests.rs"]
mod tests;
