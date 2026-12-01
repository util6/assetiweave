//! 过渡适配层 `LegacyJsonOutput` 单测：保证存量命令的输出逐字节不变。

use super::*;
use crate::args::OutputFormat;
use crate::render::core::{CommandOutput, OutputContext, OutputRenderer};
use serde_json::json;

fn emit_text(format: OutputFormat, value: serde_json::Value) -> String {
    emit_with_mode(format, LegacyJsonOutput::new(value))
}

fn emit_with_mode(format: OutputFormat, output: LegacyJsonOutput) -> String {
    let renderer = OutputRenderer::new(OutputContext::new(format, false, false));
    let mut buf: Vec<u8> = Vec::new();
    renderer
        .emit_to(CommandOutput::structured(output), &mut buf)
        .expect("emit");
    String::from_utf8(buf).expect("utf8")
}

#[test]
fn json_mode_wraps_legacy_value_in_ok_envelope() {
    let text = emit_text(OutputFormat::Json, json!({"settings": {"theme": "dark"}}));
    let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();

    assert_eq!(parsed["ok"], json!(true));
    assert_eq!(parsed["data"]["settings"]["theme"], json!("dark"));
    assert_eq!(
        text,
        format!(
            "{}\n",
            serde_json::to_string_pretty(&json!({
                "ok": true,
                "data": {"settings": {"theme": "dark"}}
            }))
            .unwrap()
        ),
        "legacy json mode keeps pretty-printed envelope bytes"
    );
}

#[test]
fn table_mode_prints_pretty_json_without_envelope() {
    let text = emit_text(OutputFormat::Table, json!({"settings": {"theme": "dark"}}));

    assert_eq!(
        text,
        format!(
            "{}\n",
            serde_json::to_string_pretty(&json!({"settings": {"theme": "dark"}})).unwrap()
        )
    );
    assert!(!text.contains("\"ok\""));
}

#[test]
fn always_enveloped_mode_envelopes_in_both_formats() {
    let value = json!({"settings": {"theme": "dark"}});
    let expected = format!(
        "{}\n",
        serde_json::to_string_pretty(&json!({
            "ok": true,
            "data": {"settings": {"theme": "dark"}}
        }))
        .unwrap()
    );
    // 旧 `render_ok_json` / `render_json_value`：table 与 json 都打带信封的 pretty JSON。
    for format in [OutputFormat::Table, OutputFormat::Json] {
        let text = emit_with_mode(
            format,
            LegacyJsonOutput::with_mode(value.clone(), LegacyMode::AlwaysEnveloped),
        );
        assert_eq!(text, expected, "mode=AlwaysEnveloped format={format:?}");
    }
}

#[test]
fn legacy_output_exposes_raw_value() {
    let output = LegacyJsonOutput::new(json!({"a": 1}));
    assert_eq!(output.value()["a"], json!(1));
    assert_eq!(output.to_json_data()["a"], json!(1));
}
