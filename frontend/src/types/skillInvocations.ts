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
