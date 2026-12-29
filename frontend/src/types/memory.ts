export type MemoryRecordKind = "session" | "web";
export type RecentConversationView = "project" | "time";
export type RecentMemoryEventCategory =
  | "progress"
  | "decision"
  | "research"
  | "verification"
  | "blocker"
  | "follow_up";
export type MemoryRecallSessionStatus =
  "active" | "completed" | "failed" | "cancelled" | "resume_unavailable";
export type MemoryRecallTurnStatus =
  | "queued"
  | "running"
  | "completed"
  | "failed"
  | "cancelled"
  | "resume_unavailable";
export type MemoryPublicTaskStatus =
  "pending" | "running" | "cancelling" | "succeeded" | "failed" | "cancelled";

export interface RecentMemoryEvent {
  id: string;
  category: RecentMemoryEventCategory;
  title: string;
  summary: string;
  occurred_at: string;
}

export interface RecentMemorySession {
  session: { title: string; updated_at: string | null };
  project_path: string | null;
  last_activity_at: string;
  source_agent: string;
  turn_count: number;
  recent_events: RecentMemoryEvent[];
}

export interface RecentMemoryEventTarget {
  record_kind: MemoryRecordKind;
  session_id: string;
  turn_id: string | null;
  block_id: string | null;
}

export interface MemoryScope {
  app_id: string | null;
  source_id: string | null;
  project_path: string | null;
  session_id: string | null;
}

export interface MemoryNavigationTarget {
  record_kind: MemoryRecordKind;
  source_id: string | null;
  session_id: string;
  turn_id: string | null;
  turn_index?: number | null;
  part_id: string | null;
  block_id: string | null;
}

export interface MemoryRecallSearchHit {
  record_kind: MemoryRecordKind;
  source_id: string;
  session_id: string;
  session_title: string;
  project_path: string | null;
  turn_id: string;
  turn_index: number;
  part_id: string | null;
  block_id: string;
  card_type: string;
  snippet: string;
  lexical_score: number;
  semantic_score: number;
  score: number;
  sources: string[];
}

export interface MemoryRecallSearchResult {
  query: string;
  backend: string;
  total_count: number;
  hits: MemoryRecallSearchHit[];
}

export interface MemoryRecallSessionReference {
  recordKind: MemoryRecordKind;
  sessionId: string;
  turnId: string | null;
}

export interface MemoryRecallContentReference {
  recordKind: MemoryRecordKind;
  sessionId: string;
  turnId: string;
  partId: string | null;
  blockId: string;
}

export interface MemoryRecallStructuredOutput {
  answer: string;
  sessionReferences: MemoryRecallSessionReference[];
  contentReferences: MemoryRecallContentReference[];
  followUpSuggestions: string[];
}

export interface MemoryRecallTurn {
  id: string;
  sessionId: string;
  sequence: number;
  conversationSessionId: string;
  conversationTurnId: string;
  status: MemoryRecallTurnStatus;
  userText: string;
  structuredOutput: MemoryRecallStructuredOutput | null;
  lastError: string | null;
  createdAt: string;
  updatedAt: string;
}

export interface MemoryRecallSession {
  id: string;
  status: MemoryRecallSessionStatus;
  scope: MemoryScope;
  executionContextKey: string;
  agentId: string;
  model: string | null;
  turnCount: number;
  activeTurnId: string | null;
  lastError: string | null;
  createdAt: string;
  updatedAt: string;
  turns: MemoryRecallTurn[];
}

export interface MemoryContextReference {
  kind: string;
  id: string;
  source_revision: number | null;
}

export interface MemoryContextResult {
  text: string;
  revision: string;
  generated_at: string | null;
  estimated_tokens: number;
  token_budget: number;
  references: MemoryContextReference[];
  global_version: Record<string, unknown> | null;
  project_version: Record<string, unknown> | null;
  project_sources: Record<string, unknown>[];
}

export interface MemoryProjectView {
  projectKey: string;
  projectPath: string | null;
  content?: string | null;
  items: Record<string, unknown>[];
  lastSuccessfulConsolidationAt: string | null;
  revisionHash: string;
}

export interface MemoryRebuildResult {
  accepted: boolean;
  scheduledTaskIds: string[];
  targetWatermark: string | null;
  reused: boolean;
}

export type MemoryRebuildTarget = "recent" | "project" | "global" | "all";
export type MemoryRebuildReason = "manual" | "migration" | "projection_repair";

export interface MemoryTaskProgress {
  current: number;
  total: number | null;
  note: string | null;
}

export interface MemoryTaskView {
  id: string;
  status: MemoryPublicTaskStatus;
  kind: string;
  progress: MemoryTaskProgress | null;
  started_at: string;
  finished_at: string | null;
  result: unknown;
  error: {
    code: string;
    message: string;
    retryable: boolean;
    details?: unknown;
  } | null;
  detail: Record<string, unknown>;
}

export type RecentMemoryStatus =
  "empty" | "generating" | "ready" | "update_failed";
export type RecentSnapshotPublicationKind = "generated" | "reused";
export type SourceAvailability =
  "available" | "partially_unavailable" | "unavailable";

export interface RecentMemoryErrorView {
  code: string;
  message: string;
  retryable: boolean;
}

export interface RecentSessionReferenceView {
  sourceId: string;
  sessionId: string;
  sessionTitle: string;
  sourceAgent: string;
  lastActivityAt: string;
  available: boolean;
  unavailableReason: string | null;
}

export interface RecentMemoryItemView {
  itemId: string;
  revisionId: string;
  category: string;
  status: string;
  title: string;
  summary: string;
  rationale: string;
  occurredAt: string;
  recommendationRank: number | null;
  sourceAvailability: SourceAvailability;
  sessionReferences: RecentSessionReferenceView[];
}

export type RecentNodeStatus = "completed" | "continued" | "unexplored";
export type MemoryNodeStatus = RecentNodeStatus | "dismissed";
export type MemoryNodeKind = "task" | "decision" | "pitfall";
export type TodoVerdict =
  | "unverified"
  | "actionable"
  | "already_done"
  | "obsolete";

export interface MemoryNodeTodo {
  whyPending: string;
  nextStep: string;
  verdict: TodoVerdict;
  realityNote?: string | null;
  checkedAt?: string | null;
  checkedGitHead?: string | null;
}

export interface MemoryTreeNode {
  id: string;
  parent_id: string | null;
  topic_id: string;
  summary: string;
  status: MemoryNodeStatus;
  source_session_id: string;
  turn_index: number;
  turn_started_at: string | null;
  kind?: MemoryNodeKind | null;
  context?: string | null;
  detail?: string | null;
  status_reason?: string | null;
  resolved_by_session_id?: string | null;
  todo?: {
    why_pending: string;
    next_step: string;
    verdict?: TodoVerdict;
    reality_note?: string | null;
    checked_at?: string | null;
    checked_git_head?: string | null;
  } | null;
  created_at: string;
  updated_at: string;
}

export interface RecentTreeNodeView {
  id: string;
  parentId: string | null;
  status: MemoryNodeStatus;
  label: string;
  summary: string;
  recordedAt?: string | null;
  sourceSessionId?: string | null;
  turnIndex?: number | null;
  sessionTitle?: string | null;
  sourceAgent?: string | null;
  sessionAvailable?: boolean | null;
  parentSummary?: string | null;
  kind?: MemoryNodeKind | null;
  context?: string | null;
  detail?: string | null;
  statusReason?: string | null;
  resolvedBySessionId?: string | null;
  todo?: MemoryNodeTodo | null;
}

export interface RecentTopicView {
  topicId: string;
  topic: string;
  description?: string | null;
  updatedAt: string;
  nodes: RecentTreeNodeView[];
}

export interface MemoryProjectStateView {
  projectKey: string;
  projectTitle: string;
  projectPath: string | null;
  updatedAt: string;
  watermarkCount: number;
  topics: RecentTopicView[];
}

export interface RecentProjectView {
  projectKey: string;
  projectTitle: string;
  projectPath: string | null;
  summary: string;
  noMaterialChange: boolean;
  latestActivityAt: string;
  sourceSessionCount: number;
  items: RecentMemoryItemView[];
  topics?: RecentTopicView[];
}

export interface RecentMemorySnapshotView {
  snapshotId: string;
  sequence: number;
  targetWatermark: string;
  windowStart: string;
  windowEnd: string;
  windowHours: number;
  publicationKind: RecentSnapshotPublicationKind;
  reusedFromSnapshotId: string | null;
  contentGeneratedAt: string;
  publishedAt: string;
  projects: RecentProjectView[];
}

export type LastSyncNodeAction = "created" | "updated";

export interface LastSyncNodeEntry {
  projectSlug: string;
  topicId: string;
  nodeId: string;
  action: LastSyncNodeAction;
}

export interface LastSyncReceipt {
  schemaVersion: number;
  syncedAt: string;
  scannedSessions: number;
  committedCount: number;
  nodes: LastSyncNodeEntry[];
}

export interface MemoryRecentQueryParams {
  window?: string | null;
  since?: string | null;
  until?: string | null;
  all?: boolean;
}

export interface RecentMemoryStateView {
  status: RecentMemoryStatus;
  snapshot: RecentMemorySnapshotView | null;
  latestAttemptTaskId: string | null;
  latestAttemptError: RecentMemoryErrorView | null;
  lastSync?: LastSyncReceipt | null;
}

export interface MemoryBacklogSessionPreview {
  sessionId: string;
  shortId: string;
  title: string;
  adapterId: string;
  turnCount: number;
  currentWatermark: number;
  updatedAt?: string | null;
}

export interface MemoryBacklogProjectSummary {
  projectSlug: string;
  projectTitle: string;
  projectPath?: string | null;
  pendingSessionCount: number;
  pendingTurnCount: number;
  sessions: MemoryBacklogSessionPreview[];
}

export interface MemoryCognitionBacklogView {
  totalPendingSessions: number;
  totalPendingProjects: number;
  projects: MemoryBacklogProjectSummary[];
}
