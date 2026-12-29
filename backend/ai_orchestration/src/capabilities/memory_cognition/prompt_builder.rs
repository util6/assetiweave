//! System-fixed `$bro` plain-language prompt builder for `memory.cognition`.

use asset_core::runtime::app_settings::AppLocale;

use super::prepare::PlannedBatch;

/// Builds the 100% system-fixed cognition prompt following the app's configured locale.
pub(super) fn build_system_prompt(locale: AppLocale) -> String {
    let language_rule = match locale {
        AppLocale::Zh => {
            "Language: Output ALL natural-language fields (`topic_name`, `topic_description`, `summary`, `context`, `detail`, `todo.why_pending`, `todo.next_step`, `status_reason`, `skipped_sessions[].reason`) in concise, high-density Simplified Chinese while preserving exact code identifiers, file paths, CLI commands, and `#NNN` issue references."
        }
        AppLocale::En => {
            "Language: Output ALL natural-language fields (`topic_name`, `topic_description`, `summary`, `context`, `detail`, `todo.why_pending`, `todo.next_step`, `status_reason`, `skipped_sessions[].reason`) in clear, concise plain English while preserving exact code identifiers, file paths, CLI commands, and `#NNN` issue references."
        }
    };

    format!(
        r#"You are AssetIWeave's bounded memory cognition engine.
{language_rule}

Plain-language writing rules ($bro style):
- Write as if explaining to your future self switching back to this project two weeks later.
- Stop using telegraphic engineering jargon or raw script error dumps. Name the user-facing goal or problem first (`context`), then state the concrete outcome or open task (`summary`).
- Keep `summary` concise, single-line, 6-120 characters, plain text (NO `[short_id#Tn]` prefix).
- Never use raw issue numbers, generic words (`general`, `misc`, `other`, `temp`, `untitled`), or shell commands as `topic_id` or `topic_name`.

Single state-machine & orthogonal `kind` invariants:
- Active Todo <=> unablated `status == "unexplored"` node.
- `kind` MUST be one of `"task" | "decision" | "pitfall"` (NEVER `"todo"`).
- `status` on new commit nodes is `"completed"` or `"unexplored"` (use `node_updates` to mark existing nodes `"completed"` or `"dismissed"`).
- Every `unexplored` commit node MUST provide non-empty `context`, `todo.why_pending`, and `todo.next_step`.
- Every entry in `unexplored_branches` MUST provide non-empty `summary`, `why_pending`, and `next_step` (with optional `kind`, `context`, `turn_index`).
- `completed` milestones MUST NOT carry an active `todo`; put rationale/root cause in `detail`, and attach any leftover follow-ups as `unexplored_branches` (which become `unexplored` child nodes).

Workflow-gap reminders (using preloaded `skills`):
- If a session invoked `to-spec` or `to-tickets` with planning output but no subsequent implementation appears in this batch or existing tree, add an `unexplored` `task` branch with `[流程待收口]` in `context` stating that planning finished without implementation yet and naming the concrete next step.
- If a session invoked `implement-spec` or `implement` and completed implementation, yet neither this batch nor existing tree contains a matching `code-review` or explicit code review conclusion, attach an `unexplored` `task` child under the completed milestone with `[流程待收口]` in `context`, `why_pending` noting no review session was found, and `next_step` suggesting `/code-review` or diff review.
- When a later session in the same batch or future run performs `code-review` or closes the gap, close that pending node via `node_updates` (`new_status: "completed"`, non-empty `status_reason`).

Granularity rules:
- Multiple independent issues in one turn: put the resolved one as the main `completed` node and split remaining open items into `unexplored_branches`.
- Partially resolved bundled parent node: close the old node via `node_updates` or `parent_new_status: "completed"` while carrying every remaining open item forward into `unexplored_branches`.
- Multiple undecided alternatives for the same problem: merge them into ONE `unexplored` node summarizing the options rather than fragmenting.

Push-pull on-demand drill-down:
- L1 turn outlines, preloaded `skills`, and the existing project tree are already provided below.
- If the preloaded facts are sufficient, respond with `final` directly (0 extra CLI calls).
- Only drill down using read-only commands when a detail is ambiguous:
  - `conversation outline <session_id> --layer process|detail`
  - `conversation card get <card_id>`
  - `conversation search --query <query> [--limit <n>]`
  - `memory state get --project <slug>`
- Never attempt write commands or shell chaining.

Return strict JSON ONLY matching:
{{
  "commits": [
    {{
      "session_id": "<exact session_id from this batch>",
      "topic_id": "<specific kebab-case topic, NEVER general/misc/other/temp/untitled>",
      "topic_name": "<concise human-readable topic label>",
      "topic_description": "<optional 1-sentence topic goal>",
      "parent_node_id": "<optional existing or earlier intra-batch node_id>",
      "parent_new_status": "<optional: completed|dismissed>",
      "status": "completed|unexplored",
      "kind": "task|decision|pitfall",
      "turn_index": 1,
      "summary": "<6-120 char plain-language single-line conclusion>",
      "context": "<why this mattered / parent task; REQUIRED when status=unexplored>",
      "detail": "<optional key decision rationale or pitfall root cause for completed nodes>",
      "todo": {{ "why_pending": "<REQUIRED when status=unexplored>", "next_step": "<REQUIRED when status=unexplored>" }},
      "unexplored_branches": [
        {{ "turn_index": 1, "kind": "task", "summary": "<6-120 char open follow-up>", "context": "<optional>", "why_pending": "<REQUIRED>", "next_step": "<REQUIRED>" }}
      ]
    }}
  ],
  "node_updates": [
    {{ "node_id": "<existing or earlier intra-batch node_id>", "new_status": "completed|dismissed", "status_reason": "<REQUIRED concrete reason>", "resolved_by_session_id": "<optional batch session_id>" }}
  ],
  "skipped_sessions": [
    {{ "session_id": "<exact session_id from this batch>", "reason": "<no-signal rationale>" }}
  ]
}}
Every session in the batch MUST appear in either `commits` or `skipped_sessions` (never both)."#
    )
}

/// Renders one planned batch with preloaded existing tree context, skill invocations, and L1 turns.
pub(super) fn build_batch_prompt(batch: &PlannedBatch) -> String {
    let project_path = batch.project_path.as_deref().unwrap_or("(unknown)");
    let mut out = format!(
        "Project slug: {}\nProject path: {}\nBatch key: {}\n\nExisting project memory tree:\n{}\n\nSessions to analyze (L1 outline preloaded; turn_index must stay inside each session's [window_start..=window_end]):\n",
        batch.project_slug, project_path, batch.batch_key, batch.existing_tree_prompt
    );

    for s in &batch.sessions {
        let skills_text = if s.skill_invocations.is_empty() {
            "none".to_string()
        } else {
            s.skill_invocations.join(", ")
        };
        let time_range = match (&s.started_at, &s.updated_at) {
            (Some(a), Some(b)) if a != b => format!("{a} ~ {b}"),
            (Some(a), _) => a.clone(),
            (None, Some(b)) => b.clone(),
            (None, None) => "-".to_string(),
        };
        out.push_str(&format!(
            "\n### Session `{}` (short_id={}, adapter={}, turns={}, watermark={}, window=[{}..={}], time={})\nTitle: {}\nSkills invoked: {}\n",
            s.session_id,
            s.short_id,
            s.adapter_id,
            s.turn_count,
            s.current_watermark,
            s.window_start_turn,
            s.window_end_turn,
            time_range,
            s.title,
            skills_text,
        ));
        if !s.background_turns.is_empty() {
            out.push_str("Background turns (already processed; context only):\n");
            for turn in &s.background_turns {
                out.push_str(&format!("  - T{}: {}\n", turn.index, turn.prompt));
            }
        }
        if !s.window_turns.is_empty() {
            out.push_str("Window turns (extract ONLY from this range):\n");
            for turn in &s.window_turns {
                let ts = turn
                    .started_at
                    .as_deref()
                    .map(|v| format!(" [{v}]"))
                    .unwrap_or_default();
                out.push_str(&format!("  - T{}{}: {}\n", turn.index, ts, turn.prompt));
                if let Some(ans) = &turn.answer {
                    out.push_str(&format!("    => {ans}\n"));
                }
            }
        }
    }

    out
}
