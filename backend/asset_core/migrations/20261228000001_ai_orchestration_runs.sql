-- ADR-0031 T07 (#559): Neutral micro-orchestration ledger tables in main assetiweave.db.
-- Zero tenant_id columns and zero cross-DB foreign keys (`provider_instance_id` is a logical ref only).

CREATE TABLE IF NOT EXISTS capability_runs (
    id TEXT PRIMARY KEY,
    capability_id TEXT NOT NULL,
    status TEXT NOT NULL, -- queued | running | awaiting_gate | succeeded | failed | cancelled
    trigger_kind TEXT NOT NULL, -- manual | cli | automation | internal
    provider_instance_id TEXT,
    model_id TEXT,
    summary_json TEXT NOT NULL DEFAULT '{}',
    error_code TEXT,
    error_message TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    finished_at TEXT
);

CREATE TABLE IF NOT EXISTS capability_run_tasks (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL REFERENCES capability_runs(id) ON DELETE CASCADE,
    task_key TEXT NOT NULL,
    ordinal INTEGER NOT NULL,
    status TEXT NOT NULL, -- pending | running | succeeded | failed | skipped | cancelled
    cursor_json TEXT,
    payload_json TEXT NOT NULL DEFAULT '{}',
    error_code TEXT,
    error_message TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE (run_id, task_key)
);

CREATE TABLE IF NOT EXISTS capability_run_attempts (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL REFERENCES capability_runs(id) ON DELETE CASCADE,
    task_id TEXT REFERENCES capability_run_tasks(id) ON DELETE CASCADE,
    attempt_no INTEGER NOT NULL,
    provider_instance_id TEXT,
    model_id TEXT,
    structured_output_mode TEXT,
    stop_reason TEXT,
    repair_count INTEGER NOT NULL DEFAULT 0,
    elapsed_ms INTEGER,
    usage_json TEXT,
    error_code TEXT,
    error_message TEXT,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS capability_run_gates (
    id TEXT PRIMARY KEY,
    run_id TEXT NOT NULL REFERENCES capability_runs(id) ON DELETE CASCADE,
    task_id TEXT REFERENCES capability_run_tasks(id) ON DELETE SET NULL,
    gate_kind TEXT NOT NULL,
    status TEXT NOT NULL, -- pending | approved | rejected | expired
    proposal_json TEXT NOT NULL,
    decision_note TEXT,
    idempotency_key TEXT NOT NULL UNIQUE,
    decided_at TEXT,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS capability_automations (
    id TEXT PRIMARY KEY,
    capability_id TEXT NOT NULL,
    name TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 0,
    schedule_expr TEXT,
    precheck_kind TEXT NOT NULL,
    config_json TEXT NOT NULL DEFAULT '{}',
    last_run_id TEXT REFERENCES capability_runs(id) ON DELETE SET NULL,
    last_checked_at TEXT,
    last_triggered_at TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_capability_runs_status_created
    ON capability_runs(status, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_capability_run_tasks_run_ordinal
    ON capability_run_tasks(run_id, ordinal);
CREATE INDEX IF NOT EXISTS idx_capability_run_attempts_run_task
    ON capability_run_attempts(run_id, task_id, attempt_no);
CREATE INDEX IF NOT EXISTS idx_capability_run_gates_run_status
    ON capability_run_gates(run_id, status);
CREATE INDEX IF NOT EXISTS idx_capability_automations_cap_enabled
    ON capability_automations(capability_id, enabled);
