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
  git_remote_url?: string | null;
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
  git_remote_url?: string | null;
  candidates?: ResolvedSkillCandidate[];
}

export type SkillInvocationOverviewFilter =
  | "all"
  | "invoked"
  | "unused"
  | "needs_remapping";

export interface ConversationSkillInvocationSummary {
  skill_id: string;
  skill_name: string;
  slug: string;
  source_id: string;
  source_name: string;
  origin_type: string;
  display_path: string;
  git_remote_url?: string | null;
  turn_count: number;
  session_count: number;
  ambiguous_turn_count: number;
  last_invoked_at?: string | null;
}

export interface ConversationSkillNeedsRemappingItem {
  raw_path_key: string;
  raw_skill_path: string;
  skill_slug: string;
  turn_count: number;
  session_count: number;
  last_invoked_at?: string | null;
}

export interface ConversationSkillInvocationOverview {
  skills: ConversationSkillInvocationSummary[];
  needs_remapping: ConversationSkillNeedsRemappingItem[];
  total_turn_invocations: number;
  total_invoked_skills: number;
  total_needs_remapping: number;
}

export interface SkillInvocationCountEntry {
  skill_id: string;
  turn_count: number;
  session_count: number;
  ambiguous_turn_count: number;
  last_invoked_at?: string | null;
}

export interface SkillInvocationStatsSummary {
  by_skill_id: Record<string, SkillInvocationCountEntry>;
  total_turn_invocations: number;
  total_invoked_skills: number;
}

export interface SkillLocalPathRemappingEntry {
  raw_path_key: string;
  target_skill_id: string;
}

export interface ConversationSkillInvocationTurnHit {
  turn_id: string;
  turn_index: number;
  prompt_preview: string;
  mention_count: number;
  attribution_status: SkillInvocationResolutionStatus;
  started_at: string;
  raw_skill_path?: string | null;
}

export interface ConversationSkillInvocationSessionHit {
  session_id: string;
  short_id: string;
  title: string;
  adapter_id: string;
  project_path?: string | null;
  updated_at: string;
  turn_count: number;
  matched_turns: ConversationSkillInvocationTurnHit[];
}

export interface ConversationSkillInvocationSessionsPage {
  items: ConversationSkillInvocationSessionHit[];
  total_sessions: number;
  has_more: boolean;
  next_offset?: number | null;
}
