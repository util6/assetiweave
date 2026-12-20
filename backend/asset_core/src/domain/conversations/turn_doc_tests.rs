use super::*;
use crate::backend::domain::conversations::id::translation_content_hash;
use crate::backend::domain::conversations::triad::TurnProcessItem;

#[test]
fn blob_codec_uses_raw_below_threshold_and_zstd_when_smaller() {
    let small = b"hello world";
    let (codec, encoded) = encode_blob_payload(small).expect("encode small");
    assert_eq!(codec, TURN_BLOB_CODEC_RAW);
    assert_eq!(encoded, small);
    assert_eq!(decode_blob_payload(codec, &encoded).unwrap(), small);

    let large = "repeated payload line for compression check\n".repeat(40);
    let (codec_l, encoded_l) = encode_blob_payload(large.as_bytes()).expect("encode large");
    assert_eq!(codec_l, TURN_BLOB_CODEC_ZSTD);
    assert!(encoded_l.len() < large.len());
    assert_eq!(
        decode_blob_payload(codec_l, &encoded_l).unwrap(),
        large.as_bytes()
    );
}

#[test]
fn qa_and_doc_roundtrip_and_tolerate_unknown_fields() {
    let (qa_codec, qa_blob) = encode_turn_qa("中文提问", Some("完整回答")).expect("encode qa");
    let qa = decode_turn_qa(qa_codec, &qa_blob).expect("decode qa");
    assert_eq!(qa.p, "中文提问");
    assert_eq!(qa.r.as_deref(), Some("完整回答"));

    let future_json = br#"{"process":{"cwd":"~/demo","items":[],"future_field":true},"parts":[{"part_index":1,"kind":"future.card","content":"hi","future_attr":123}],"extra":"ok"}"#;
    let doc = decode_turn_doc(TURN_BLOB_CODEC_RAW, future_json).expect("forward-compatible decode");
    assert_eq!(doc.parts.len(), 1);
    assert_eq!(doc.parts[0].kind, "future.card");
    assert_eq!(doc.parts[0].content.as_deref(), Some("hi"));
}

#[test]
fn extract_and_strip_translations_collects_hashes_and_clears_process() {
    let mut process = TurnProcess {
        response_translated_text: Some("回答译文".to_string()),
        items: vec![TurnProcessItem {
            seq: 1,
            kind: "codex.command".to_string(),
            label: Some("ls".to_string()),
            content: Some("ls -la".to_string()),
            signal: None,
            cwd: None,
            exit_code: None,
            summary: None,
            status: None,
            translated_text: Some("命令译文".to_string()),
        }],
        ..Default::default()
    };
    let parts = vec![TriadPart {
        part_index: 2,
        kind: "codex.reasoning".to_string(),
        content: Some("Thinking step".to_string()),
        attrs_json: None,
        translated_text: Some("思考译文".to_string()),
    }];

    let extracted =
        extract_and_strip_translations(Some(&mut process), Some("Final answer"), &parts);
    assert_eq!(extracted.len(), 3);
    assert!(process.response_translated_text.is_none());
    assert!(process.items[0].translated_text.is_none());
    assert!(extracted.contains(&(
        translation_content_hash("Final answer"),
        "回答译文".to_string()
    )));
    assert!(extracted.contains(&(translation_content_hash("ls -la"), "命令译文".to_string())));
    assert!(extracted.contains(&(
        translation_content_hash("Thinking step"),
        "思考译文".to_string()
    )));
}

#[test]
fn compute_turn_metrics_matches_outline_detail_chars_and_flags() {
    let process = TurnProcess {
        response_seq: Some(5),
        items: vec![TurnProcessItem {
            seq: 1,
            kind: "codex.command".to_string(),
            label: None,
            content: Some("cargo test".to_string()),
            signal: None,
            cwd: None,
            exit_code: None,
            summary: None,
            status: None,
            translated_text: None,
        }],
        ..Default::default()
    };
    let parts = vec![
        StoredTurnPart {
            part_index: 2,
            kind: "codex.file-change".to_string(),
            content: Some("diff body".to_string()),
            attrs_json: None,
        },
        StoredTurnPart {
            part_index: 3,
            kind: "subagent".to_string(),
            content: Some("agent".to_string()),
            attrs_json: Some(r#"{"semantic_role":"subagent"}"#.to_string()),
        },
    ];
    let metrics = compute_turn_metrics("hello", Some("world!"), Some(&process), &parts);
    assert_eq!(metrics.qa_chars, 11);
    assert_eq!(
        metrics.detail_chars,
        "cargo test".len() as i64 + "diff body".len() as i64 + "agent".len() as i64
    );
    assert_eq!(metrics.cards_count, 4);
    assert_eq!(metrics.answer_part_idx, Some(5));
    assert_ne!(metrics.activity_flags & TURN_ACTIVITY_COMMAND, 0);
    assert_ne!(metrics.activity_flags & TURN_ACTIVITY_FILE_CHANGE, 0);
    assert_ne!(metrics.activity_flags & TURN_ACTIVITY_SUBAGENT, 0);
    assert_eq!(metrics.activity_flags & TURN_ACTIVITY_TOOL, 0);
}
