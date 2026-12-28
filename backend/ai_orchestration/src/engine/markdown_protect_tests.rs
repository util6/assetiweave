use super::*;

#[test]
fn freezes_fenced_and_indented_code_blocks_and_roundtrips_verbatim() {
    let input = concat!(
        "请优化这段描述，保留 `cargo test` 和 {{user_name}}。\n\n",
        "```rust\n",
        "fn main() {\n",
        "    println!(\"https://example.com/{id}\");\n",
        "}\n",
        "```\n\n",
        "    indented code: /etc/hosts and ${HOME}\n\n",
        "访问 https://example.com/docs/a?b=1（详见 /usr/local/bin/aiwc）。\n",
        "Windows 路径 C:\\Users\\dev\\app.exe，相对路径 backend/src/lib.rs。"
    );

    let protected = protect_markdown(input);
    let segments = protected.translatable_segments();
    assert_eq!(segments.len(), 2, "expected two prose segments");
    assert!(segments[0].id == "s0");
    assert!(segments[1].id == "s1");

    // Inline spans replaced with placeholders.
    let ph_values: Vec<&str> = protected
        .placeholders
        .values()
        .map(String::as_str)
        .collect();
    for expected in [
        "`cargo test`",
        "{{user_name}}",
        "https://example.com/docs/a?b=1",
        "/usr/local/bin/aiwc",
        "C:\\Users\\dev\\app.exe",
        "backend/src/lib.rs",
    ] {
        assert!(
            ph_values.contains(&expected),
            "missing placeholder for {expected}; got {ph_values:?}"
        );
    }

    // Fenced and indented code blocks stayed untouched as Frozen chunks.
    assert!(protected.chunks.iter().any(|c| matches!(
        c,
        MarkdownChunk::Frozen(s) if s.contains("println!(\"https://example.com/{id}\");")
    )));
    assert!(protected.chunks.iter().any(|c| matches!(
        c,
        MarkdownChunk::Frozen(s) if s.contains("indented code: /etc/hosts and ${HOME}")
    )));

    // Exact restore.
    let returned: Vec<ReturnedSegment> = segments
        .iter()
        .map(|s| ReturnedSegment {
            id: s.id.clone(),
            text: s.text.clone(),
        })
        .collect();
    let restored = verify_and_restore(&protected, &returned).expect("valid restore");
    assert_eq!(restored, input);
    assert_eq!(protected.restore_verbatim(), input);
}

#[test]
fn handles_tilde_fences_and_longer_nested_backtick_fences() {
    let input = concat!(
        "Intro\n\n",
        "````markdown\n",
        "```js\nconst x = 1;\n```\n",
        "````\n\n",
        "~~~\n{{untouched}}\n~~~\n\n",
        "Outro"
    );
    let protected = protect_markdown(input);
    let segs = protected.translatable_segments();
    assert_eq!(segs.len(), 2);
    assert_eq!(segs[0].text.trim(), "Intro");
    assert_eq!(segs[1].text.trim(), "Outro");
    assert!(protected.placeholders.is_empty());
    assert_eq!(protected.restore_verbatim(), input);
}

#[test]
fn verifies_missing_extra_duplicate_segment_ids_and_placeholders() {
    let protected = protect_markdown("Run `a` with {name} and ${VAR}.");
    let seg = &protected.translatable_segments()[0];
    let p0 = "__AIW_PH_0__";
    let p1 = "__AIW_PH_1__";

    // Missing segment id.
    let err = verify_and_restore(&protected, &[]).expect_err("missing segment");
    assert!(err.iter().any(|d| d.contains("missing segment id 's0'")));

    // Extra segment id.
    let err = verify_and_restore(
        &protected,
        &[
            ReturnedSegment {
                id: "s0".to_string(),
                text: seg.text.clone(),
            },
            ReturnedSegment {
                id: "s99".to_string(),
                text: "extra".to_string(),
            },
        ],
    )
    .expect_err("extra segment");
    assert!(err.iter().any(|d| d.contains("extra segment id 's99'")));

    // Duplicate segment id.
    let err = verify_and_restore(
        &protected,
        &[
            ReturnedSegment {
                id: "s0".to_string(),
                text: seg.text.clone(),
            },
            ReturnedSegment {
                id: "s0".to_string(),
                text: seg.text.clone(),
            },
        ],
    )
    .expect_err("duplicate segment");
    assert!(err.iter().any(|d| d.contains("duplicate segment id 's0'")));

    // Dropped placeholder.
    let err = verify_and_restore(
        &protected,
        &[ReturnedSegment {
            id: "s0".to_string(),
            text: seg.text.replace(p0, ""),
        }],
    )
    .expect_err("dropped placeholder");
    assert!(err.iter().any(|d| d.contains("dropped placeholder")));

    // Duplicated placeholder.
    let err = verify_and_restore(
        &protected,
        &[ReturnedSegment {
            id: "s0".to_string(),
            text: format!("{} {p1}", seg.text),
        }],
    )
    .expect_err("duplicated placeholder");
    assert!(err.iter().any(|d| d.contains("duplicated placeholder")));

    // Fabricated placeholder.
    let err = verify_and_restore(
        &protected,
        &[ReturnedSegment {
            id: "s0".to_string(),
            text: format!("{} __AIW_PH_999__", seg.text),
        }],
    )
    .expect_err("fabricated placeholder");
    assert!(err.iter().any(|d| d.contains("fabricated placeholder")));
}

#[test]
fn detects_code_only_input_as_all_frozen_and_handles_literal_placeholder_text() {
    let code_only = "```sh\necho ok\n```\n";
    let protected = protect_markdown(code_only);
    assert!(protected.is_all_frozen());
    assert_eq!(protected.restore_verbatim(), code_only);

    let literal = "Keep literal __AIW_PH_0__ and https://example.com/a).";
    let protected_lit = protect_markdown(literal);
    assert_eq!(protected_lit.placeholders.len(), 2);
    assert_eq!(protected_lit.restore_verbatim(), literal);
}

#[test]
fn strips_chinese_and_ascii_trailing_punctuation_from_urls_and_paths() {
    let input = "参考 https://a.dev/b。还有 (https://c.dev/d) 和 src/lib/app.ts！";
    let protected = protect_markdown(input);
    let vals: Vec<&str> = protected
        .placeholders
        .values()
        .map(String::as_str)
        .collect();
    assert!(vals.contains(&"https://a.dev/b"), "{vals:?}");
    assert!(vals.contains(&"https://c.dev/d"), "{vals:?}");
    assert!(vals.contains(&"src/lib/app.ts"), "{vals:?}");
    assert_eq!(protected.restore_verbatim(), input);
}
