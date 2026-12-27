use crate::adapters::runner::io_utils::resolve_command_path;
use crate::adapters::runner::runtime_requirements::validate_runtime_version_constraint;
use crate::adapters::runner::types::{
    ConversationAdapterManifest, ConversationAdapterRuntime, ConversationAdapterRuntimeKind,
    ExternalAdapterScaffoldParams, ExternalAdapterScaffoldResult,
    EXTERNAL_ADAPTER_PROTOCOL_VERSION,
};
use crate::model::ConversationSourceKind;
use asset_core::contracts::{InfraError, InfraResult};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};

use super::external_manifest::validate_adapter_entry_path;
use super::external_parser::example_session_detail;

pub fn scaffold_external_adapter(
    params: ExternalAdapterScaffoldParams,
) -> InfraResult<ExternalAdapterScaffoldResult> {
    let target_dir = asset_core::host::path_utils::expand_path(&params.directory)?;
    let manifest_path = target_dir.join("conversation-adapter.json");
    let request_fixture_path = target_dir
        .join("fixtures")
        .join("read-session.request.json");
    let response_fixture_path = target_dir
        .join("fixtures")
        .join("read-session.response.ndjson");
    let export_request_fixture_path = target_dir
        .join("fixtures")
        .join("export-markdown.request.json");
    let export_response_fixture_path = target_dir
        .join("fixtures")
        .join("export-markdown.response.ndjson");
    if params.dry_run {
        return Ok(ExternalAdapterScaffoldResult {
            dry_run: true,
            manifest_path: manifest_path.to_string_lossy().to_string(),
            request_fixture_path: request_fixture_path.to_string_lossy().to_string(),
            response_fixture_path: response_fixture_path.to_string_lossy().to_string(),
            export_request_fixture_path: export_request_fixture_path.to_string_lossy().to_string(),
            export_response_fixture_path: export_response_fixture_path
                .to_string_lossy()
                .to_string(),
        });
    }

    fs::create_dir_all(request_fixture_path.parent().unwrap()).map_err(InfraError::external)?;
    let runtime = scaffold_adapter_runtime(&params)?;
    let entry_path = write_scaffold_adapter_entrypoint(&target_dir, &runtime)?;
    write_scaffold_protocol_profile(&target_dir, &entry_path, &runtime.kind, &params.id)?;
    let fixture_answer_kind_json =
        serde_json::to_string(&format!("{}.answer", params.id)).map_err(InfraError::external)?;
    let manifest = ConversationAdapterManifest {
        schema_version: 1,
        id: params.id,
        name: params.name,
        version: "0.1.0".to_string(),
        protocol_version: EXTERNAL_ADAPTER_PROTOCOL_VERSION,
        command: Vec::new(),
        runtime: Some(runtime),
        capabilities: vec![
            "probe".to_string(),
            "list_sessions".to_string(),
            "read_session".to_string(),
            "export_markdown".to_string(),
        ],
        input_kinds: vec![
            ConversationSourceKind::Directory,
            ConversationSourceKind::File,
        ],
        card_contract_version: Some(1),
        projection_version: Some(1),
        app_kind: None,
        card_kinds: Vec::new(),
        target_domains: Vec::new(),
        site_url: None,
        kind: None,
        wraps: Vec::new(),
        raw_session_schema: None,
    };
    fs::write(
        &manifest_path,
        serde_json::to_string_pretty(&manifest).map_err(InfraError::external)?,
    )
    .map_err(InfraError::external)?;
    fs::write(
        &request_fixture_path,
        serde_json::to_string_pretty(&json!({
            "protocol_version": EXTERNAL_ADAPTER_PROTOCOL_VERSION,
            "request_id": "fixture-read-session",
            "method": "read_session",
            "source": { "location": "/path/to/source", "config": null },
            "params": { "session_id": "example-session" }
        }))
        .map_err(InfraError::external)?,
    )
    .map_err(InfraError::external)?;
    let response_fixture = format!(
        r#"{{"type":"item","item":{{"kind":"session","session":{{"external_id":"example-session","title":"Example session","project_path":null,"started_at":null,"updated_at":null,"source_locator":null,"source_fingerprint":null,"turns":[{{"external_id":"turn-1","turn_index":0,"prompt":"Example question","title":null,"started_at":null,"ended_at":null,"parts":[{{"role":"assistant","kind":"text","text":"Example answer","language":null,"command":null,"cwd":null,"status":null,"exit_code":null,"content_card":{{"schema_version":1,"kind":{fixture_answer_kind_json},"semantic_role":"answer","renderer":"markdown"}},"metadata_json":{{"is_final_answer":true}}}}]}}]}}}}}}
{{"type":"complete","item":{{"session_count":1,"turn_count":1}}}}
"#
    );
    fs::write(&response_fixture_path, response_fixture).map_err(InfraError::external)?;
    fs::write(
        &export_request_fixture_path,
        serde_json::to_string_pretty(&json!({
            "protocol_version": EXTERNAL_ADAPTER_PROTOCOL_VERSION,
            "request_id": "fixture-export-markdown",
            "method": "export_markdown",
            "source": { "location": "/path/to/source", "config": null },
            "params": {
                "session_detail": example_session_detail(),
                "question_ids": [],
                "content_filter": {
                    "answer": true,
                    "tool": true,
                    "command": true,
                    "code": true,
                    "result": true
                },
                "record_kind": "session",
                "default_relative_path": "example/Example-session.md"
            }
        }))
        .map_err(InfraError::external)?,
    )
    .map_err(InfraError::external)?;
    fs::write(
        &export_response_fixture_path,
        r##"{"type":"item","item":{"kind":"markdown_export","content":"# Example session\n\n## 1. Example question\n\n### Answer\n\n```markdown\nExample answer\n```\n","relative_path":"example/Example-session.md"}}
{"type":"complete","item":{"export_count":1}}
"##,
    )
    .map_err(InfraError::external)?;

    Ok(ExternalAdapterScaffoldResult {
        dry_run: false,
        manifest_path: manifest_path.to_string_lossy().to_string(),
        request_fixture_path: request_fixture_path.to_string_lossy().to_string(),
        response_fixture_path: response_fixture_path.to_string_lossy().to_string(),
        export_request_fixture_path: export_request_fixture_path.to_string_lossy().to_string(),
        export_response_fixture_path: export_response_fixture_path.to_string_lossy().to_string(),
    })
}

fn write_scaffold_adapter_entrypoint(
    target_dir: &Path,
    runtime: &ConversationAdapterRuntime,
) -> InfraResult<PathBuf> {
    let entry_path = resolve_command_path(target_dir, &runtime.entry);
    if entry_path.exists() {
        return Ok(entry_path);
    }
    if let Some(parent) = entry_path.parent() {
        fs::create_dir_all(parent).map_err(InfraError::external)?;
    }
    fs::write(
        &entry_path,
        scaffold_adapter_entrypoint_template(&runtime.kind),
    )
    .map_err(InfraError::external)?;
    #[cfg(unix)]
    if matches!(
        runtime.kind,
        ConversationAdapterRuntimeKind::Bash | ConversationAdapterRuntimeKind::Executable
    ) {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = fs::metadata(&entry_path)
            .map_err(InfraError::external)?
            .permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&entry_path, permissions).map_err(InfraError::external)?;
    }
    Ok(entry_path)
}

fn write_scaffold_protocol_profile(
    target_dir: &Path,
    entry_path: &Path,
    kind: &ConversationAdapterRuntimeKind,
    adapter_id: &str,
) -> InfraResult<()> {
    if !matches!(kind, ConversationAdapterRuntimeKind::Node) {
        return Ok(());
    }
    let profile_dir = entry_path.parent().unwrap_or(target_dir);
    let profile_path = profile_dir.join("protocol-profile.json");
    if profile_path.exists() {
        return Ok(());
    }
    fs::create_dir_all(profile_dir).map_err(InfraError::external)?;
    let host_json = serde_json::to_string(adapter_id).map_err(InfraError::external)?;
    let content = NODE_PROTOCOL_PROFILE_EXAMPLE.replace("\"example-host\"", &host_json);
    fs::write(&profile_path, content).map_err(InfraError::external)
}

fn scaffold_adapter_entrypoint_template(kind: &ConversationAdapterRuntimeKind) -> &'static str {
    match kind {
        ConversationAdapterRuntimeKind::Node => NODE_ADAPTER_STARTER,
        ConversationAdapterRuntimeKind::Python => PYTHON_ADAPTER_STARTER,
        ConversationAdapterRuntimeKind::Bash => BASH_ADAPTER_STARTER,
        ConversationAdapterRuntimeKind::Executable => EXECUTABLE_ADAPTER_STARTER,
        ConversationAdapterRuntimeKind::EmbeddedJs => NODE_ADAPTER_STARTER,
    }
}

fn scaffold_adapter_runtime(
    params: &ExternalAdapterScaffoldParams,
) -> InfraResult<ConversationAdapterRuntime> {
    let kind = params
        .runtime_type
        .clone()
        .unwrap_or(ConversationAdapterRuntimeKind::Node);
    let entry = match params.runtime_entry.as_deref() {
        Some(entry) if entry.trim().is_empty() => {
            return Err(InfraError::external(
                "adapter runtime entry must not be empty".to_string(),
            ));
        }
        Some(entry) => entry.trim().to_string(),
        None => default_scaffold_runtime_entry(&kind).to_string(),
    };
    validate_adapter_entry_path("adapter runtime entry", &entry)?;
    let version = match params.runtime_version.as_deref() {
        Some(version) if version.trim().is_empty() => {
            return Err(InfraError::external(
                "adapter runtime version must not be empty".to_string(),
            ));
        }
        Some(version) => {
            let version = version.trim().to_string();
            validate_runtime_version_constraint(&version)?;
            Some(version)
        }
        None => default_scaffold_runtime_version(&kind).map(str::to_string),
    };
    Ok(ConversationAdapterRuntime {
        kind,
        entry,
        args: Vec::new(),
        version,
    })
}

fn default_scaffold_runtime_entry(kind: &ConversationAdapterRuntimeKind) -> &'static str {
    match kind {
        ConversationAdapterRuntimeKind::Node => "adapter.mjs",
        ConversationAdapterRuntimeKind::Python => "adapter.py",
        ConversationAdapterRuntimeKind::Bash => "adapter.sh",
        ConversationAdapterRuntimeKind::Executable => "adapter-executable",
        ConversationAdapterRuntimeKind::EmbeddedJs => "driver.mjs",
    }
}

fn default_scaffold_runtime_version(kind: &ConversationAdapterRuntimeKind) -> Option<&'static str> {
    match kind {
        ConversationAdapterRuntimeKind::Node => Some(">=20"),
        ConversationAdapterRuntimeKind::Python => Some(">=3.10"),
        ConversationAdapterRuntimeKind::Bash
        | ConversationAdapterRuntimeKind::Executable
        | ConversationAdapterRuntimeKind::EmbeddedJs => None,
    }
}

const NODE_PROTOCOL_PROFILE_EXAMPLE: &str = r##"{
  "schema_version": 1,
  "host": "example-host",
  "wireRules": [
    {
      "match": { "role": "developer" },
      "plane": "harness",
      "whenIdle": "AttachToSession",
      "whenUnanswered": "AbsorbIntoActiveTurn",
      "whenAnswered": "AttachToSession"
    }
  ],
  "envelopeTags": ["environment_context"],
  "systemTags": ["task-notification", "subagent_notification"],
  "requestTags": ["user_request"],
  "markdownSectionHeaders": ["agents.md"],
  "htmlCommentMarkers": [],
  "bracketMarkers": ["Request interrupted by user"],
  "unclosedWrapperTags": ["environment_context"],
  "tagDispositions": {
    "task-notification": {
      "plane": "agent_tool",
      "whenIdle": "AttachToSession",
      "whenUnanswered": "AbsorbIntoActiveTurn",
      "whenAnswered": "AttachToSession"
    },
    "subagent_notification": {
      "plane": "subagent",
      "whenIdle": "OpenSystemTurn",
      "whenUnanswered": "AbsorbIntoActiveTurn",
      "whenAnswered": "OpenSystemTurn"
    }
  }
}
"##;

const NODE_ADAPTER_STARTER: &str = r##"#!/usr/bin/env node
// 零外部依赖、零仓库内部共享目录依赖的自包含起步模板。
// 仅允许 Node 内置模块与同目录相对资源：禁止使用 createRequire、动态 require/import 与外部绝对导入。
import fs from "node:fs";

// 声明式配置与脚本同目录：统一使用 URL + fs.readFileSync + JSON.parse 读取。
const profile = JSON.parse(fs.readFileSync(new URL("./protocol-profile.json", import.meta.url), "utf8"));
const host = typeof profile.host === "string" && profile.host.trim() ? profile.host.trim() : "example-host";

const chunks = [];
for await (const chunk of process.stdin) chunks.push(chunk);
const request = JSON.parse(Buffer.concat(chunks).toString("utf8") || "{}");
const method = request.method;
const location = typeof request.source?.location === "string" ? request.source.location : null;

function write(item) {
  process.stdout.write(`${JSON.stringify(item)}\n`);
}

if (method === "list_sessions") {
  // 增量同步水位：同一 external_id 的 version_token 未变化时无需重复 read_session。
  write({
    type: "item",
    item: {
      kind: "session_descriptor",
      external_id: `${host}-example-session`,
      updated_at: null,
      source_locator: location,
      version_token: `${host}:v1`,
    },
  });
  write({ type: "complete", item: { snapshot_complete: true, session_count: 1 } });
} else if (method === "read_session") {
  const sessionId = request.params?.session_id ?? `${host}-example-session`;
  // source_fingerprint 参与漂移检测：变化时宿主整包替换该会话快照。
  write({
    type: "item",
    item: {
      kind: "session",
      session: {
        external_id: sessionId,
        title: "Example session",
        project_path: null,
        started_at: null,
        updated_at: null,
        source_locator: location,
        source_fingerprint: `${host}:v1`,
        turns: [
          {
            external_id: "turn-1",
            turn_index: 0,
            prompt: "Example question",
            title: null,
            started_at: null,
            ended_at: null,
            parts: [
              {
                role: "assistant",
                kind: "text",
                text: "Example answer",
                language: null,
                command: null,
                cwd: null,
                status: null,
                exit_code: null,
                // 结构化卡片：kind 使用「<适配器前缀>.<卡片名>」，answer 轮次骨架不得写进 manifest 的 card_kinds[]。
                content_card: {
                  schema_version: 1,
                  kind: `${host}.answer`,
                  semantic_role: "answer",
                  renderer: "markdown",
                },
                // 显式最终回答声明：即使其后还有工具/命令/结果，Rust 拆分仍把它锁定为 response。
                metadata_json: { is_final_answer: true },
              },
            ],
          },
          {
            // 系统触发轮：仅 prompt_kind = "system" 时附带 prompt_tag；普通人类轮与子代理委派轮保持缺省。
            external_id: "turn-2",
            turn_index: 1,
            prompt: "Example system notification",
            prompt_kind: "system",
            prompt_tag: "task-notification",
            title: null,
            started_at: null,
            ended_at: null,
            parts: [
              {
                role: "assistant",
                kind: "text",
                text: "System notification acknowledged",
                language: null,
                command: null,
                cwd: null,
                status: null,
                exit_code: null,
                content_card: {
                  schema_version: 1,
                  kind: `${host}.answer`,
                  semantic_role: "answer",
                  renderer: "markdown",
                },
                metadata_json: { is_final_answer: true },
              },
            ],
          },
        ],
      },
    },
  });
  write({ type: "complete", item: { session_count: 1, turn_count: 2 } });
} else if (method === "export_markdown") {
  write({
    type: "item",
    item: {
      kind: "markdown_export",
      content: "# Example session\n\n## 1. Example question\n\nExample answer\n",
      relative_path: request.params?.default_relative_path ?? "example/Example-session.md",
    },
  });
  write({ type: "complete", item: { export_count: 1 } });
} else {
  write({ type: "complete", item: {} });
}
"##;

const PYTHON_ADAPTER_STARTER: &str = r##"#!/usr/bin/env python3
import json
import sys

request = json.loads(sys.stdin.read() or "{}")
method = request.get("method")

def write(item):
    sys.stdout.write(json.dumps(item, separators=(",", ":")) + "\n")

if method == "export_markdown":
    write({
        "type": "item",
        "item": {
            "kind": "markdown_export",
            "content": "# Example session\n\n## 1. Example question\n\nExample answer\n",
            "relative_path": request.get("params", {}).get("default_relative_path", "example/Example-session.md"),
        },
    })
    write({"type": "complete", "item": {"export_count": 1}})
elif method == "read_session":
    write({
        "type": "item",
        "item": {
            "kind": "session",
            "session": {
                "external_id": request.get("params", {}).get("session_id") or "example-session",
                "title": "Example session",
                "project_path": None,
                "started_at": None,
                "updated_at": None,
                "source_locator": None,
                "source_fingerprint": None,
                "turns": [],
            },
        },
    })
    write({"type": "complete", "item": {"session_count": 1, "turn_count": 0}})
else:
    write({"type": "complete", "item": {}})
"##;

const BASH_ADAPTER_STARTER: &str = r##"#!/usr/bin/env bash
set -euo pipefail

request="$(cat)"
case "$request" in
  *'"method":"export_markdown"'*)
    printf '%s\n' '{"type":"item","item":{"kind":"markdown_export","content":"# Example session\n\n## 1. Example question\n\nExample answer\n","relative_path":"example/Example-session.md"}}'
    printf '%s\n' '{"type":"complete","item":{"export_count":1}}'
    ;;
  *'"method":"read_session"'*)
    printf '%s\n' '{"type":"item","item":{"kind":"session","session":{"external_id":"example-session","title":"Example session","project_path":null,"started_at":null,"updated_at":null,"source_locator":null,"source_fingerprint":null,"turns":[]}}}'
    printf '%s\n' '{"type":"complete","item":{"session_count":1,"turn_count":0}}'
    ;;
  *)
    printf '%s\n' '{"type":"complete","item":{}}'
    ;;
esac
"##;

const EXECUTABLE_ADAPTER_STARTER: &str = BASH_ADAPTER_STARTER;
