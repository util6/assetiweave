import type { ModelTagDefinition, ModelTagTone } from "./usage";

export type { ModelTagDefinition, ModelTagTone };

export type AssetKind =
  | "prompt"
  | "rule"
  | "memory"
  | "skill"
  | "mcp"
  | "agent"
  | "command"
  | "workflow"
  | "profile"
  | "custom"
  | "unclassified";

export type AssetFormat =
  | "markdown"
  | "json"
  | "yaml"
  | "toml"
  | "directory"
  | "script"
  | "sqlite"
  | "unknown";

export type SkillInvocationMode = "auto" | "manual_only" | "model_only";

export interface SkillMetadata {
  entry_bytes: number;
  entry_lines: number;
  exceeds_line_budget: boolean;
  exceeds_byte_budget: boolean;
  exceeds_preload_budget: boolean;
  has_scripts: boolean;
  has_references: boolean;
}

export interface Asset {
  id: string;
  source_id: string;
  slug?: string;
  name: string;
  kind: AssetKind;
  format: AssetFormat;
  relative_path: string;
  stored_path: string;
  display_path?: string;
  entry_file?: string | null;
  description?: string | null;
  invocation_mode?: SkillInvocationMode;
  content_hash?: string | null;
  metadata?: SkillMetadata;
  discovered_at: string;
  updated_at: string;
  repository?: GitRepositoryInfo | null;
  backup_status?: SkillBackupAssetStatus | null;
}

export interface GitRepositoryInfo {
  root_path: string;
  display_root_path?: string;
  remote_url?: string | null;
  web_url?: string | null;
}

export type SkillBackupState = "backed_up" | "downloaded";

export interface SkillBackupAssetStatus {
  state: SkillBackupState;
  backup_path?: string | null;
  display_backup_path?: string | null;
  hidden_asset_ids: string[];
}

export interface SkillBackupSettings {
  root_path: string;
  expanded_root_path: string;
  default_root_path: string;
  display_root_path?: string;
  display_default_root_path?: string;
  is_default_root: boolean;
  exists: boolean;
}

export interface SkillSearchCandidate {
  name: string;
  description?: string | null;
  match_reason?: string | null;
  url: string;
  path?: string | null;
  clone_url?: string | null;
  default_branch?: string | null;
  stars?: number | null;
  acquire_command: string;
}

export interface SkillSearchResult {
  query: string;
  provider: string;
  candidates: SkillSearchCandidate[];
  warnings: string[];
}

export type SkillRemoteSourceStatus =
  "unknown" | "current" | "changed" | "error";

export interface SkillRemoteSource {
  asset_id: string;
  provider: string;
  source_url: string;
  repo_url: string;
  branch: string;
  path?: string | null;
  acquired_at: string;
  acquired_tree_sha?: string | null;
  local_content_hash?: string | null;
  last_checked_at?: string | null;
  latest_tree_sha?: string | null;
  status: SkillRemoteSourceStatus;
  message?: string | null;
}

export interface AppErrorView {
  code: string;
  message: string;
  retryable: boolean;
  details?: unknown;
}

export interface SkillAcquireResult {
  dry_run: boolean;
  provider: string;
  url: string;
  repo_url: string;
  branch?: string | null;
  path?: string | null;
  name: string;
  staging_path: string;
  skill_path: string;
  security_notice?: string | null;
  import?: {
    dry_run: boolean;
    asset?: Asset;
  };
  remote_source?: SkillRemoteSource;
  staging_cleaned?: boolean;
}

export type RemoteSkillAcquireTaskStatus =
  "running" | "cancelling" | "completed" | "failed" | "cancelled";

export interface RemoteSkillAcquireTaskSnapshot {
  id: string;
  status: RemoteSkillAcquireTaskStatus;
  url: string;
  branch?: string | null;
  path?: string | null;
  name?: string | null;
  dry_run: boolean;
  phase: string;
  started_at: string;
  finished_at?: string | null;
  result?: SkillAcquireResult | null;
  error?: {
    code: string;
    message: string;
    retryable: boolean;
    details?: unknown;
  } | null;
}

export interface GitSourcePullItemResult {
  source_id: string;
  source_name: string;
  success: boolean;
  changed: boolean;
  message: string;
}

export interface GitSourcePullTaskProgress {
  phase: string;
  completed: number;
  total: number;
  current_source_name?: string | null;
  latest_item_result?: GitSourcePullItemResult | null;
}

export interface GitSourcePullTaskSnapshot {
  id: string;
  status: "running" | "cancelling" | "completed" | "failed" | "cancelled";
  progress: GitSourcePullTaskProgress;
  started_at: string;
  finished_at?: string | null;
  results: GitSourcePullItemResult[];
  error?: AppErrorView | null;
}

export interface AppOverview {
  source_count: number;
  asset_count: number;
  profile_count: number;
  last_scan_status: string;
}

export type SourceKind = "local" | "git_checkout" | "import" | "custom";
export type SourceScannerKind =
  "skill" | "mcp" | "prompt" | "rule" | "mixed" | "custom";
export type SourceOrigin =
  | "git_repo"
  | "local_folder"
  | "app_target"
  | "app_local"
  | "assetiweave_library"
  | "assetiweave_system"
  | "custom";

export type GitSyncStatus =
  | "clean"
  | "dirty"
  | "ahead"
  | "behind"
  | "diverged"
  | "unreachable"
  | "missing_local";

export interface Source {
  id: string;
  name: string;
  kind: SourceKind;
  root_path: string;
  scanner_kind: SourceScannerKind;
  source_origin: SourceOrigin;
  repo_root?: string | null;
  scan_root: string;
  git_remote_url?: string | null;
  git_branch?: string | null;
  git_commit_sha?: string | null;
  git_last_fetched_at?: string | null;
  git_sync_status?: GitSyncStatus | null;
  origin_app_kind?: AppKind | null;
  include_globs: string[];
  exclude_globs: string[];
  default_kind?: AssetKind | null;
  enabled: boolean;
  priority: number;
  last_scanned_at?: string | null;
  last_scan_status?: string | null;
}

export interface SourceInput {
  id?: string;
  name: string;
  kind: SourceKind;
  root_path: string;
  scanner_kind?: SourceScannerKind;
  source_origin?: SourceOrigin;
  repo_root?: string | null;
  scan_root?: string;
  origin_app_kind?: AppKind | null;
  include_globs: string[];
  exclude_globs: string[];
  default_kind?: AssetKind | null;
  enabled: boolean;
  priority: number;
}

export interface SourceProbeCandidate {
  name: string;
  path: string;
  relative_path: string;
  is_git_repo: boolean;
  remote_url: string | null;
  skill_count: number;
}

export interface SourceProbeResult {
  root_path: string;
  is_container: boolean;
  default_source_origin: SourceOrigin;
  candidates: SourceProbeCandidate[];
}

export type AppKind =
  | "codex"
  | "claude"
  | "cursor"
  | "opencode"
  | "gemini"
  | "antigravity"
  | "openclaw"
  | "kiro"
  | "zcode"
  | "qoder"
  | "hermes"
  | "codebuddy"
  | "workbuddy"
  | "custom";

export type ConversationAdapterKind = "external";
export type ConversationSourceKind =
  "live" | "file" | "directory" | "sqlite" | "custom";
export type ConversationAdapterTrustState =
  "built_in" | "trusted" | "changed" | "untrusted";
export type ConversationAdapterPackageRecordKind = "session" | "web";
export type ConversationAdapterPackageOrigin =
  | "built_in"
  | "managed_release"
  | "local_directory"
  | "git_ref"
  | "legacy_external"
  | "dev_override";
/**
 * 插件安装来源三态（票 339）。
 *
 * 后端市场读路径直接给出结果，前端不再从 `origin` / `source.type` 自行猜测
 * 「这是不是开发者来源」。
 */
export type ConversationInstallSourceKind = "registry" | "developer" | "custom";
/**
 * 四态更新判定（票 339），后端 `plugin_manager::UpdateStatus` 的 tagged envelope。
 *
 * 信封自带 `state`，内层字段 camelCase；四种状态之外没有第五种，缺字段时
 * 对应 `null` 由派生层归一，不做静默兜底。
 */
export type ConversationUpdateStatus =
  | { state: "upToDate" }
  | { state: "updateAvailable"; latest: string }
  | { state: "aheadOfRemote"; local: string }
  | { state: "offline"; cachedAt: string };
export type ConversationAdapterRuntimeGateStatus =
  | "ready"
  | "runtime_missing"
  | "hash_mismatch"
  | "manifest_invalid"
  | "core_incompatible";
export type ConversationPackageUpdatePolicy =
  "manual" | "follow_stable" | "follow_beta" | "pin_exact";
export type ConversationPartRole = "user" | "assistant" | "tool" | "system";
export type ConversationPartKind =
  | "text"
  | "code_block"
  | "command"
  | "tool"
  | "file_change"
  | "subagent"
  | "metadata";
export interface ConversationAdapter {
  id: string;
  name: string;
  kind: ConversationAdapterKind;
  version: string;
  enabled: boolean;
  manifest_path?: string | null;
  executable_path?: string | null;
  content_hash?: string | null;
  trusted_hash?: string | null;
  trust_state: ConversationAdapterTrustState;
  protocol_version?: number | null;
  capabilities: string[];
  input_kinds: ConversationSourceKind[];
  card_contract_version?: number | null;
  card_kinds?: ConversationCardKindDefinition[];
  /** 适配器清单自声明的品牌归属，未声明时为 null/缺省。 */
  app_kind?: string | null;
  created_at: string;
  updated_at: string;
}

export interface ConversationCardKindDefinition {
  id: string;
  semantic_role?: string | null;
  label: string;
  /** Adapter-declared per-locale labels, keyed by locale subtag (`zh`, `en`). */
  labels?: Record<string, string | null | undefined> | null;
  default_renderer: ConversationCardRenderer;
  allowed_renderers: ConversationCardRenderer[];
  icon_hint?: string | null;
}

export interface ConversationAdapterPackage {
  package_id: string;
  adapter_id: string;
  name: string;
  version: string;
  record_kind: ConversationAdapterPackageRecordKind;
  install_dir: string;
  manifest_path: string;
  adapter_manifest_path: string;
  runtime_protocol: string;
  runtime_ready: boolean;
  origin: ConversationAdapterPackageOrigin;
  source_url?: string | null;
  git_ref?: string | null;
  git_commit?: string | null;
  catalog_url?: string | null;
  update_policy: ConversationPackageUpdatePolicy;
  latest_version?: string | null;
  last_checked_at?: string | null;
  runtime_gate_status: ConversationAdapterRuntimeGateStatus;
  runtime_validated_at?: string | null;
  installed_content_hash?: string | null;
  trusted_package_hash?: string | null;
  error_message?: string | null;
  created_at: string;
  updated_at: string;
}

export interface ConversationAffectedSource {
  id: string;
  adapter_id: string;
  name: string;
  kind: ConversationSourceKind;
  location: string;
}

export interface ConversationSession {
  id: string;
  source_id: string;
  adapter_id: string;
  external_id: string;
  title: string;
  project_path?: string | null;
  started_at?: string | null;
  updated_at?: string | null;
  source_locator?: string | null;
  source_fingerprint?: string | null;
  missing: boolean;
  created_at: string;
  imported_at: string;
  execution_origin?: string;
  execution_purpose?: string | null;
  user_visible?: boolean;
  last_cwd?: string | null;
}

/** 会话列表中聚合出的模型标签摘要（按词典优先级排序）。 */
export interface SessionModelTagSummary {
  id: string;
  name: string;
  colorTone: ModelTagTone;
  turnCount: number;
  matchedModels?: string[];
}

export interface ConversationSessionListItem extends ConversationSession {
  short_id?: string;
  turn_count: number;
  latest_prompt?: string | null;
  /** 命中该会话的模型标签；未打标模型的租户不返回该字段。 */
  model_tags?: SessionModelTagSummary[];
}

export interface ConversationTurn {
  id: string;
  session_id: string;
  /** 会话内连续序号，轮次身份由 session_id + turn_index 唯一决定。 */
  turn_index: number;
  prompt: string;
  process?: string | null;
  response?: string | null;
  title?: string | null;
  /** 该轮交互真实发生时刻，落库强制非空。 */
  started_at: string;
  ended_at?: string | null;
  model?: string | null;
  turn_kind?: "user" | "subagent" | "continuation" | string | null;
  agent_role?: string | null;
  parent_turn_id?: string | null;
  imported_at: string;
  /** 系统触发轮标记；普通用户轮与子代理委派轮保持缺省。 */
  prompt_kind?: "system" | null;
  /** 系统触发的根标签名（如 `task-notification`）。 */
  prompt_tag?: string | null;
}

export interface ConversationPart {
  id: string;
  turn_id: string;
  part_index: number;
  role: ConversationPartRole;
  kind: ConversationPartKind;
  text?: string | null;
  language?: string | null;
  command?: string | null;
  cwd?: string | null;
  status?: string | null;
  exit_code?: number | null;
  command_label?: string | null;
  content_card?: ConversationContentCardDescriptor | null;
  /**
   * 原始事件归档。普通零件不参与 UI 呈现；唯一例外是 `kind = "subagent"`
   * 的委派锚点——子会话主键、角色、标题、状态与汇报摘要只存在于这里
   * （ADR-0022：锚点语义存 `attrs_json`，后端读取时回填本字段）。
   */
  metadata_json?: string | null;
  translated_text?: string | null;
  source_execution_id?: string | null;
  signal?: string | null;
  tool_name?: string | null;
  file_path?: string | null;
}

export interface ConversationContentCardDescriptor {
  schema_version: number;
  kind: string;
  semantic_role?: string | null;
  renderer?: ConversationCardRenderer | null;
}

export type ConversationCardRenderer =
  | "markdown"
  | "plain"
  | "path"
  | "json"
  | "code"
  | "command"
  | "terminal_output"
  | "diff"
  | "compact_action"
  | "subagent_tree"
  | "subagent_portal"
  | "accordion";

export interface ConversationContentNodeLocator {
  turn_id: string;
  part_id: string;
  node_order: number;
}

export interface ConversationContentNode {
  node_id: string;
  locator: ConversationContentNodeLocator;
  turn_id: string;
  part_id: string;
  turn_order: number;
  part_order: number;
  node_order: number;
  node_type: string;
  semantic_role?: string | null;
  renderer: ConversationCardRenderer;
  role: ConversationPartRole;
  content: string;
  language?: string | null;
  cwd?: string | null;
  status?: string | null;
  exit_code?: number | null;
  source_execution_id?: string | null;
  command_label?: string | null;
  translated_content?: string | null;
  legacy_anchor_ids: string[];
  signal?: string | null;
  tool_name?: string | null;
  file_path?: string | null;
}

export type SkillInvocationResolutionStatus =
  | "resolved"
  | "ambiguous_multi_source"
  | "needs_remapping"
  | "unmatched";

export interface ResolvedSkillCandidate {
  skill_id: string;
  skill_name: string;
  slug: string;
  source_id: string;
  source_name: string;
  origin_type: string;
  display_path: string;
}

export interface ResolvedSkillInvocation {
  turn_index: number;
  occurrence_index: number;
  char_start?: number | null;
  char_end?: number | null;
  skill_slug: string;
  syntax_kind: string;
  raw_token: string;
  raw_skill_path?: string | null;
  status: SkillInvocationResolutionStatus;
  skill_id?: string | null;
  skill_name?: string | null;
  source_id?: string | null;
  source_name?: string | null;
  origin_type?: string | null;
  display_path?: string | null;
  candidates?: ResolvedSkillCandidate[];
}

export interface ConversationTurnDetail {
  turn: ConversationTurn;
  parts: ConversationPart[];
  projected_content_nodes: ConversationContentNode[];
  resolved_skill_mentions?: ResolvedSkillInvocation[];
}

export interface ConversationSessionDetail {
  session: ConversationSession;
  short_id?: string;
  turns: ConversationTurnDetail[];
  /** 按轮次模型名去重后的标签字典，键为去除首尾空白的原始模型名。 */
  resolved_model_tags?: Record<string, ModelTagDefinition[]>;
}

export type ConversationRecordKind = "session" | "web";

export type ConversationContentType = string;

export type ConversationContentVisibility = Record<
  ConversationContentType,
  boolean
>;

/**
 * Store-side explicit visibility overrides, keyed by aggregate card key (see
 * `conversationContentVisibilityKey`). Start empty: a node stays visible until
 * its type is hidden by a session override or the global default visibility.
 */
export const DEFAULT_CONVERSATION_CONTENT_VISIBILITY: ConversationContentVisibility =
  {};

export type ConversationSyncPhase =
  "preparing" | "importing" | "refreshing" | "completed" | "failed";

export interface ConversationSyncFailureItem {
  message: string;
  source: string;
}

export interface ConversationSyncProgressState {
  advice?: string;
  failureItems?: ConversationSyncFailureItem[];
  phase: ConversationSyncPhase;
  sourceLabel: string;
  failedStep?: 1 | 2 | 3;
  summary?: string;
  taskId?: string;
}

export type ConversationSearchCardType = string;

export interface ConversationSearchScope {
  record_kind: ConversationRecordKind;
  adapter_id?: string | null;
  source_id?: string | null;
  project_path?: string | null;
  query: string;
  content_types: ConversationSearchCardType[];
  card_kinds: string[];
  semantic_roles: string[];
  include_prompts: boolean;
  include_cards: boolean;
  include_answers?: boolean;
  since?: string | null;
  until?: string | null;
  timeline: boolean;
  limit: number;
  offset: number;
}

export interface ConversationSearchHit {
  session: ConversationSessionListItem;
  turn_id: string;
  turn_index: number;
  prompt_title: string;
  part_id?: string | null;
  block_id: string;
  card_type: ConversationSearchCardType;
  snippet: string;
  score: number;
  highlight_segments?: Array<{ text: string; matched: boolean }>;
  /** 命中的系统触发轮 Prompt 标记。 */
  prompt_kind?: "system" | null;
}

export interface ConversationSearchResult {
  query: string;
  record_kind: ConversationRecordKind;
  scope?: ConversationSearchScope;
  total_count: number;
  hits: ConversationSearchHit[];
  backend?: "id_lookup" | "tantivy" | "legacy_scan";
  content_type_counts?: Partial<Record<ConversationSearchCardType, number>>;
  semantic_role_counts?: Partial<Record<string, number>>;
}

export type DeploymentStrategy =
  | "manifest_reference"
  | "symlink_to_source"
  | "copy_to_target"
  | "render"
  | "append"
  | "config_merge";

export type TargetScope = "global" | "workspace";

export interface TargetProfileDescriptor {
  id: string;
  name: string;
  app_kind_compat?: AppKind | null;
  supported_kinds: AssetKind[];
  deployment_strategy: DeploymentStrategy;
  supported_strategies?: DeploymentStrategy[];
  manifest_path?: string | null;
  projection_path?: string | null;
  legacy_paths?: string[];
  icon?: string | null;
}

export interface TargetProfileRuleSet {
  kinds: AssetKind[];
  tags: string[];
  groups: string[];
  sources: string[];
  path_patterns: string[];
}

export interface ProfileSafety {
  allow_remove: boolean;
  allow_overwrite: boolean;
}

export interface TargetProfile {
  id: string;
  name: string;
  app_kind: AppKind;
  target_provider_id?: string;
  scope?: TargetScope;
  workspace_root?: string | null;
  target_paths: string[];
  display_target_paths?: string[];
  supported_kinds: AssetKind[];
  deployment_strategy: DeploymentStrategy;
  manifest_path?: string | null;
  projection_path?: string | null;
  last_reconciled_at?: string | null;
  last_reconcile_status?: string | null;
  enabled: boolean;
  include: TargetProfileRuleSet;
  exclude: TargetProfileRuleSet;
  safety: ProfileSafety;
}

export interface TargetProfileInput {
  id?: string;
  name: string;
  app_kind?: AppKind;
  target_provider_id?: string;
  scope?: TargetScope;
  workspace_root?: string | null;
  target_paths?: string[];
  supported_kinds?: AssetKind[];
  deployment_strategy?: DeploymentStrategy;
  manifest_path?: string | null;
  projection_path?: string | null;
  enabled?: boolean;
  include?: TargetProfileRuleSet;
  exclude?: TargetProfileRuleSet;
  safety?: ProfileSafety;
}

export interface AppShortcutIconPath {
  clipRule?: "evenodd" | "nonzero";
  d: string;
  fillRule?: "evenodd" | "nonzero";
}

/**
 * 白名单几何图元节点（#391 安全 React SVG AST）。`attrs` 保留原始 SVG 属性名
 * （kebab-case），由渲染器按白名单映射成 React props。
 */
export interface AppShortcutIconShape {
  attrs: Record<string, string>;
  children: AppShortcutIconShape[];
  tag:
    | "circle"
    | "ellipse"
    | "g"
    | "line"
    | "path"
    | "polygon"
    | "polyline"
    | "rect";
}

export interface AppShortcutIconSvg {
  paths: AppShortcutIconPath[];
  /** 根 `<svg>` 上的白名单呈现属性（`fill` / `stroke` 系列 / `opacity`）。 */
  rootAttrs?: Record<string, string>;
  /** 完整白名单图元树；缺省时渲染器回落到历史 `paths` 结构。 */
  shapes?: AppShortcutIconShape[];
  viewBox?: string;
}

export interface AppShortcut {
  profileId: string;
  profileName: string;
  appKind: AppKind;
  displayIcon: string;
  iconSvg?: AppShortcutIconSvg | null;
  accentColor: string;
  enabled: boolean;
}

export interface AssetMount {
  asset_id: string;
  profile_id: string;
  enabled: boolean;
  strategy: DeploymentStrategy;
  created_at: string;
  updated_at: string;
}

export type PhysicalMountState =
  "mounted" | "not_mounted" | "conflict" | "broken";

export interface AssetMountStatus {
  asset_id: string;
  profile_id: string;
  target_dir: string;
  target_path: string;
  display_target_dir?: string;
  display_target_path?: string;
  display_linked_source?: string | null;
  state: PhysicalMountState;
  linked_source?: string | null;
  drift_reason?: string | null;
}

export interface TargetReconcileResult {
  target_id: string;
  strategy: DeploymentStrategy;
  dry_run: boolean;
  manifest_path?: string | null;
  projection_path?: string | null;
  applied_count: number;
  removed_count: number;
  skipped_conflicts: string[];
  changed: boolean;
}

export interface MigrateTargetToManifestResult {
  target_id: string;
  dry_run: boolean;
  manifest_path: string;
  projection_path: string;
  migrated_skills: string[];
  removed_symlinks: string[];
  skipped_entries: string[];
  verified: boolean;
}

export type RehydrateMode = "branch" | "commit_sha";

export interface RehydrateParams {
  sourceId?: string | null;
  mode?: RehydrateMode;
  dryRun?: boolean;
  reconcile?: boolean;
}

export interface RehydrateSourceOutcome {
  sourceId: string;
  sourceName: string;
  rootPath: string;
  repoRoot?: string | null;
  remoteUrl?: string | null;
  action: string;
  checkedOutSha?: string | null;
  error?: string | null;
}

export interface RehydrateUpstreamOutcome {
  skillId: string;
  repoUrl: string;
  branch: string;
  subpath?: string | null;
  action: string;
  error?: string | null;
}

export interface RehydrateResult {
  dryRun: boolean;
  mode: RehydrateMode;
  sources: RehydrateSourceOutcome[];
  upstreams: RehydrateUpstreamOutcome[];
  rescannedSkillCount: number;
  reconcileResults: TargetReconcileResult[];
}

export interface SkillDoctorIssue {
  category: string;
  severity: string;
  targetId?: string | null;
  sourceId?: string | null;
  skillId?: string | null;
  path?: string | null;
  message: string;
  remediation: string;
}

export interface SkillDoctorReport {
  healthy: boolean;
  issueCount: number;
  errorCount: number;
  warningCount: number;
  checkedTargets: number;
  checkedSources: number;
  checkedSkills: number;
  issues: SkillDoctorIssue[];
}

export interface AssetMountUpdateResult {
  mount: AssetMount;
  status: AssetMountStatus;
}

export interface AssetGroupRules {
  source_ids: string[];
  relative_path_globs: string[];
  name_contains: string | null;
}

export interface AssetGroupIconSvg {
  paths: AssetGroupIconPath[];
  view_box?: string;
}

export interface AssetGroupIconPath {
  clip_rule?: "evenodd" | "nonzero";
  d: string;
  fill_rule?: "evenodd" | "nonzero";
}

export interface AssetGroup {
  id: string;
  name: string;
  description: string | null;
  color: string;
  asset_kind: AssetKind;
  display_icon?: string | null;
  icon_svg?: AssetGroupIconSvg | null;
  enabled: boolean;
  sort_order: number;
  rules: AssetGroupRules;
  created_at: string;
  updated_at: string;
}

export type AssetGroupMemberOrigin = "manual" | "rule" | "manual_and_rule";

export interface AssetGroupResolvedMember {
  asset_id: string;
  origin: AssetGroupMemberOrigin;
}

export interface AssetGroupDetail {
  group: AssetGroup;
  members: AssetGroupResolvedMember[];
  manual_asset_ids: string[];
}

export interface AssetGroupInput {
  id?: string;
  name: string;
  description?: string | null;
  color?: string | null;
  display_icon?: string | null;
  icon_svg?: AssetGroupIconSvg | null;
  enabled?: boolean;
  sort_order?: number;
  rules?: AssetGroupRules;
}

export interface AssetGroupMountError {
  asset_id: string;
  message: string;
}

export interface ApplyAssetGroupMountResult {
  group_id: string;
  profile_id: string;
  enabled: boolean;
  requested_count: number;
  updated_count: number;
  error_count: number;
  mounts: AssetMount[];
  statuses: AssetMountStatus[];
  errors: AssetGroupMountError[];
}

export interface SkillGroupExclusiveMountInput {
  group_ids: string[];
  profile_id: string;
  mount_selected: true;
  dry_run: boolean;
}

export interface SkillGroupExclusiveMountItem {
  asset_id: string;
  name: string;
}

export interface SkillGroupExclusiveMountSkippedItem extends SkillGroupExclusiveMountItem {
  reason: string;
}

export interface SkillGroupExclusiveMountPreview {
  profile_id: string;
  group_ids: string[];
  selected_skill_ids: string[];
  keep: SkillGroupExclusiveMountItem[];
  mount: SkillGroupExclusiveMountItem[];
  unmount: SkillGroupExclusiveMountItem[];
  skipped: SkillGroupExclusiveMountSkippedItem[];
  keep_count: number;
  mount_count: number;
  unmount_count: number;
  skipped_count: number;
}

export interface SkillGroupExclusiveMountError extends SkillGroupExclusiveMountItem {
  message: string;
}

export interface ApplySkillGroupExclusiveMountResult extends SkillGroupExclusiveMountPreview {
  statuses: AssetMountStatus[];
  errors: SkillGroupExclusiveMountError[];
}

export * from "./accounts";
export * from "./taskCenter";
