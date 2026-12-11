//! 双模式输出契约的纯内存单测：全部通过 `Vec<u8>` writer 断言，不启动进程。

use super::*;
use crate::args::OutputFormat;
use crate::error::CliError;
use serde_json::json;
use std::io;

struct Dummy {
    payload: serde_json::Value,
}

impl Renderable for Dummy {
    fn render_human(&self, w: &mut dyn io::Write, ctx: &OutputContext) -> io::Result<()> {
        writeln!(w, "human color={}", ctx.color)
    }

    fn to_json_data(&self) -> serde_json::Value {
        self.payload.clone()
    }
}

/// 携带同级 `meta` 的样例：模拟 `conversation list` 的新鲜度元数据。
struct DummyWithMeta {
    payload: serde_json::Value,
    meta: serde_json::Value,
}

impl Renderable for DummyWithMeta {
    fn render_human(&self, w: &mut dyn io::Write, ctx: &OutputContext) -> io::Result<()> {
        writeln!(w, "human color={}", ctx.color)
    }

    fn to_json_data(&self) -> serde_json::Value {
        self.payload.clone()
    }

    fn to_json_meta(&self) -> Option<serde_json::Value> {
        Some(self.meta.clone())
    }
}

fn sync_meta() -> serde_json::Value {
    json!({
        "last_sync_at": "2026-12-11T01:20:03Z",
        "sync": { "status": "ok", "warning": serde_json::Value::Null }
    })
}

fn renderer(format: OutputFormat, color: bool) -> OutputRenderer {
    OutputRenderer::new(OutputContext::new(format, color, color))
}

fn emit_to_string(out: CommandOutput, renderer: &OutputRenderer) -> String {
    let mut buf: Vec<u8> = Vec::new();
    renderer
        .emit_to(out, &mut buf)
        .expect("emit into memory writer");
    String::from_utf8(buf).expect("utf8 output")
}

#[test]
fn json_mode_wraps_structured_payload_in_ok_envelope() {
    let renderer = renderer(OutputFormat::Json, false);
    let text = emit_to_string(
        CommandOutput::structured(Dummy {
            payload: json!({"answer": 42}),
        }),
        &renderer,
    );

    let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(parsed["ok"], json!(true));
    assert_eq!(parsed["data"]["answer"], json!(42));
    assert!(text.ends_with('\n'), "json envelope ends with newline");
}

#[test]
fn json_envelope_without_meta_keeps_two_keys_and_frozen_bytes() {
    let renderer = renderer(OutputFormat::Json, false);
    let text = emit_to_string(
        CommandOutput::structured(Dummy {
            payload: json!({"answer": 42}),
        }),
        &renderer,
    );

    let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();
    let envelope = parsed.as_object().expect("envelope is a json object");
    assert_eq!(
        envelope.len(),
        2,
        "items that omit meta keep the original two-key envelope"
    );
    assert!(envelope.contains_key("ok"));
    assert!(envelope.contains_key("data"));
    assert!(
        parsed.get("meta").is_none(),
        "absent meta must not be synthesized as null"
    );
    // 冻结改造前的输出字节：不提供 meta 的命令必须零协议漂移。
    assert_eq!(
        text, "{\n  \"ok\": true,\n  \"data\": {\n    \"answer\": 42\n  }\n}\n",
        "json envelope bytes are frozen for meta-less items"
    );
}

#[test]
fn json_envelope_appends_meta_alongside_data() {
    let renderer = renderer(OutputFormat::Json, false);
    let text = emit_to_string(
        CommandOutput::structured(DummyWithMeta {
            payload: json!([{"session_id": "abc"}]),
            meta: sync_meta(),
        }),
        &renderer,
    );

    let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();
    let envelope = parsed.as_object().expect("envelope is a json object");
    assert_eq!(envelope.len(), 3, "meta is a sibling third key");
    assert_eq!(
        parsed["data"],
        json!([{"session_id": "abc"}]),
        "meta never mutates the data payload"
    );
    assert_eq!(
        parsed["meta"]["last_sync_at"],
        json!("2026-12-11T01:20:03Z")
    );
    assert_eq!(parsed["meta"]["sync"]["status"], json!("ok"));
    assert!(parsed["meta"]["sync"]["warning"].is_null());
    assert!(
        parsed["meta"].is_object() && parsed["data"].is_array(),
        "meta and data stay at the same level"
    );
    assert!(text.ends_with('\n'), "json envelope ends with newline");
    assert_eq!(
        text,
        concat!(
            "{\n",
            "  \"ok\": true,\n",
            "  \"data\": [\n",
            "    {\n",
            "      \"session_id\": \"abc\"\n",
            "    }\n",
            "  ],\n",
            "  \"meta\": {\n",
            "    \"last_sync_at\": \"2026-12-11T01:20:03Z\",\n",
            "    \"sync\": {\n",
            "      \"status\": \"ok\",\n",
            "      \"warning\": null\n",
            "    }\n",
            "  }\n",
            "}\n",
        ),
        "meta is appended last, after ok and data"
    );
}

#[test]
fn table_mode_ignores_meta_in_human_view() {
    let renderer = renderer(OutputFormat::Table, false);
    let text = emit_to_string(
        CommandOutput::structured(DummyWithMeta {
            payload: json!([{"session_id": "abc"}]),
            meta: sync_meta(),
        }),
        &renderer,
    );

    assert_eq!(
        text, "human color=false\n",
        "meta must not leak into tables"
    );
}

#[test]
fn json_error_envelope_never_carries_meta() {
    let renderer = renderer(OutputFormat::Json, false);
    let err = CliError::new("SYNC_FAILED", "sync blew up");

    let mut out: Vec<u8> = Vec::new();
    let mut eout: Vec<u8> = Vec::new();
    renderer
        .emit_error_to(&err, &mut out, &mut eout)
        .expect("emit error");

    let parsed: serde_json::Value = serde_json::from_str(&String::from_utf8(out).unwrap()).unwrap();
    let envelope = parsed.as_object().expect("error envelope is a json object");
    assert_eq!(envelope.len(), 2, "error envelope keeps ok/error only");
    assert!(parsed.get("meta").is_none());
}

#[test]
fn table_mode_delegates_to_render_human() {
    let renderer = renderer(OutputFormat::Table, false);
    let text = emit_to_string(
        CommandOutput::structured(Dummy {
            payload: json!({"answer": 42}),
        }),
        &renderer,
    );

    assert_eq!(text, "human color=false\n");
}

#[test]
fn table_mode_render_human_sees_color_flag() {
    let renderer = renderer(OutputFormat::Table, true);
    let text = emit_to_string(
        CommandOutput::structured(Dummy {
            payload: json!(null),
        }),
        &renderer,
    );

    assert_eq!(text, "human color=true\n");
}

#[test]
fn raw_output_is_written_verbatim_in_both_modes() {
    for format in [OutputFormat::Table, OutputFormat::Json] {
        let renderer = renderer(format, false);
        let text = emit_to_string(CommandOutput::raw("plain text"), &renderer);
        assert_eq!(text, "plain text", "raw stays verbatim for {format:?}");
    }
}

#[test]
fn empty_output_writes_nothing() {
    for format in [OutputFormat::Table, OutputFormat::Json] {
        let renderer = renderer(format, false);
        assert_eq!(emit_to_string(CommandOutput::empty(), &renderer), "");
    }
}

#[test]
fn json_error_envelope_goes_to_stdout_only() {
    let renderer = renderer(OutputFormat::Json, false);
    let err = CliError::new_with_hint(
        "CARD_NOT_FOUND",
        "card missing",
        "run 'aiwc conversation list'",
    );

    let mut out: Vec<u8> = Vec::new();
    let mut eout: Vec<u8> = Vec::new();
    renderer
        .emit_error_to(&err, &mut out, &mut eout)
        .expect("emit error");

    let text = String::from_utf8(out).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(parsed["ok"], json!(false));
    assert_eq!(parsed["error"]["code"], json!("CARD_NOT_FOUND"));
    assert_eq!(parsed["error"]["message"], json!("card missing"));
    assert_eq!(
        parsed["error"]["hint"],
        json!("run 'aiwc conversation list'")
    );
    assert!(parsed["error"].get("details").is_none());
    assert_eq!(String::from_utf8(eout).unwrap(), "");
}

#[test]
fn table_error_renders_details_and_hint_to_stderr() {
    let renderer = renderer(OutputFormat::Table, false);
    let err = CliError::new(
        "VERSION_BUMP_REQUIRED",
        "content changed without version bump",
    )
    .with_details(json!({"modified": ["common/run.js"]}))
    .with_hint("bump 'version' in both manifests");

    let mut out: Vec<u8> = Vec::new();
    let mut eout: Vec<u8> = Vec::new();
    renderer
        .emit_error_to(&err, &mut out, &mut eout)
        .expect("emit error");

    assert_eq!(
        String::from_utf8(out).unwrap(),
        "",
        "table errors never touch stdout"
    );
    let stderr = String::from_utf8(eout).unwrap();
    assert!(stderr.starts_with("Error: content changed without version bump\n"));
    assert!(stderr.contains("Details:\n"));
    assert!(stderr.contains("  \"modified\": ["));
    assert!(stderr.contains("Hint: run 'bump 'version' in both manifests'"));
}

#[test]
fn table_error_keeps_executable_hint_verbatim() {
    let renderer = renderer(OutputFormat::Table, false);
    let err = CliError::new_with_hint(
        "SKILL_NOT_FOUND",
        "missing skill",
        "run 'aiwc skill builtin list'",
    );

    let mut out: Vec<u8> = Vec::new();
    let mut eout: Vec<u8> = Vec::new();
    renderer
        .emit_error_to(&err, &mut out, &mut eout)
        .expect("emit error");

    let stderr = String::from_utf8(eout).unwrap();
    assert_eq!(
        stderr,
        "Error: missing skill\nHint: run 'aiwc skill builtin list'\n"
    );
}

#[test]
fn table_error_without_details_or_hint_stays_minimal() {
    let renderer = renderer(OutputFormat::Table, false);
    let err = CliError::new("COMMAND_FAILED", "boom");

    let mut out: Vec<u8> = Vec::new();
    let mut eout: Vec<u8> = Vec::new();
    renderer
        .emit_error_to(&err, &mut out, &mut eout)
        .expect("emit error");

    assert_eq!(String::from_utf8(eout).unwrap(), "Error: boom\n");
}

#[test]
fn color_resolution_follows_tty_and_no_color() {
    assert!(!OutputContext::resolve_color(false, None));
    assert!(OutputContext::resolve_color(true, None));
    assert!(!OutputContext::resolve_color(true, Some("1")));
    assert!(!OutputContext::resolve_color(true, Some("")));
    assert!(!OutputContext::resolve_color(false, Some("1")));
}

#[test]
fn renderer_exposes_format_and_context() {
    let renderer = renderer(OutputFormat::Json, false);
    assert_eq!(renderer.format(), OutputFormat::Json);
    assert!(renderer.is_json());
    assert_eq!(renderer.context().format, OutputFormat::Json);
    assert!(!renderer.is_color());
}
