use super::*;

const MULTI_PRIMITIVE_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><title>ignored</title><rect x="1" y="1" width="10" height="10" fill="#ff0000"/><circle cx="12" cy="12" r="5" fill="black"/><line x1="0" y1="0" x2="24" y2="24" stroke="#123456" stroke-width="2" stroke-linecap="round"/><polygon points="1,2 3,4 5,6" fill="none" stroke="blue"/><g opacity="0.5"><polyline points="0,0 1,1"/></g><ellipse cx="5" cy="5" rx="2" ry="3"/></svg>"##;

#[test]
fn keeps_every_whitelisted_primitive_and_normalizes_paint_to_current_color() {
    let sanitized = sanitize_svg(MULTI_PRIMITIVE_SVG).expect("sanitize multi primitive svg");

    for tag in [
        "rect", "circle", "line", "polygon", "polyline", "ellipse", "g",
    ] {
        assert!(
            sanitized.contains(&format!("<{tag}")),
            "missing primitive <{tag}> in {sanitized}"
        );
    }
    assert!(
        !sanitized.contains("#ff0000")
            && !sanitized.contains("black")
            && !sanitized.contains("blue"),
        "hard-coded paint must be normalized: {sanitized}"
    );
    assert!(sanitized.contains(r#"fill="currentColor""#), "{sanitized}");
    assert!(
        sanitized.contains(r#"stroke="currentColor""#),
        "{sanitized}"
    );
    assert!(
        sanitized.contains(r#"fill="none""#),
        "explicit none must survive: {sanitized}"
    );
    assert!(
        !sanitized.contains("<title"),
        "descriptive tags are dropped"
    );
}

#[test]
fn strips_root_hardcoded_size_and_keeps_float_view_box() {
    let sanitized = sanitize_svg(MULTI_PRIMITIVE_SVG).expect("sanitize");
    assert!(
        sanitized.starts_with(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">"#),
        "root must lose its hard-coded size: {sanitized}"
    );
    assert!(
        sanitized.contains(r#"<rect x="1" y="1" width="10" height="10""#),
        "inner geometry keeps its own size: {sanitized}"
    );

    let float = sanitize_svg(
        r#"<svg viewBox="0 0 23.5 23.5" xmlns="http://www.w3.org/2000/svg"><path d="M0 0h1v1z"/></svg>"#,
    )
    .expect("float viewBox must be accepted");
    assert!(float.contains(r#"viewBox="0 0 23.5 23.5""#), "{float}");
}

#[test]
fn accepts_a_real_single_color_path_icon() {
    let sanitized = sanitize_svg(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><path fill-rule="evenodd" clip-rule="evenodd" d="M4.709 15.955l4.72-2.647.08-.23z"/></svg>"##,
    )
    .expect("path icon must be accepted");

    assert_eq!(
        sanitized,
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><path fill-rule="evenodd" clip-rule="evenodd" d="M4.709 15.955l4.72-2.647.08-.23z"/></svg>"##
    );
}

#[test]
fn comments_cdata_and_entities_do_not_break_reconstruction() {
    let sanitized = sanitize_svg(
        r#"<?xml version="1.0"?><!-- lead --><svg viewBox="0 0 16 16"><!-- inner --><g><path d="M0 0h1z"/><![CDATA[raw]]></g></svg>"#,
    )
    .expect("comments and cdata are ignored");
    assert!(sanitized.contains("<g><path"), "{sanitized}");
    assert!(!sanitized.contains("raw"), "{sanitized}");
}

#[test]
fn rejects_dangerous_tags_events_and_external_references() {
    let cases = [
        (
            r#"<svg viewBox="0 0 16 16"><script>alert(1)</script></svg>"#,
            "script",
        ),
        (
            r#"<svg viewBox="0 0 16 16"><foreignObject><div/></foreignObject></svg>"#,
            "foreignObject",
        ),
        (
            r#"<svg viewBox="0 0 16 16"><image href="https://evil.example/x.png"/></svg>"#,
            "image",
        ),
        (
            r#"<svg viewBox="0 0 16 16"><style>.a{fill:red}</style></svg>"#,
            "style",
        ),
        (
            r#"<svg viewBox="0 0 16 16"><text x="0" y="0">hi</text></svg>"#,
            "text",
        ),
        (
            r#"<svg viewBox="0 0 16 16"><path d="M0 0h1z" onclick="alert(1)"/></svg>"#,
            "event",
        ),
        (
            r#"<svg viewBox="0 0 16 16"><path d="M0 0h1z" xlink:href="https://evil.example/x"/></svg>"#,
            "href",
        ),
        (
            r#"<svg viewBox="0 0 16 16"><path d="M0 0h1z" fill="url(#grad)"/></svg>"#,
            "url",
        ),
        (
            r#"<svg viewBox="0 0 16 16"><path d="M0 0h1z" transform="rotate(45) url(#x)"/></svg>"#,
            "transform",
        ),
    ];
    for (source, needle) in cases {
        let error = sanitize_svg(source).expect_err("dangerous payload must be rejected");
        assert!(
            error
                .to_string()
                .to_lowercase()
                .contains(&needle.to_lowercase()),
            "expected `{needle}` in error, got `{error}` for {source}"
        );
    }
}

#[test]
fn keeps_restricted_geometric_transforms() {
    let sanitized = sanitize_svg(
        r#"<svg viewBox="0 0 16 16"><g transform="translate(1 2) rotate(45) scale(0.5)"><path d="M0 0h1z"/></g></svg>"#,
    )
    .expect("geometric transform must be accepted");
    assert!(
        sanitized.contains(r#"transform="translate(1 2) rotate(45) scale(0.5)""#),
        "{sanitized}"
    );
}

#[test]
fn rejects_oversized_payloads() {
    let filler = "M0 0h1v1z".repeat(8_000);
    let source = format!(r#"<svg viewBox="0 0 16 16"><path d="{filler}"/></svg>"#);
    assert!(source.len() > MAX_SVG_BYTES);
    let error = sanitize_svg(&source).expect_err("oversized payload must be rejected");
    assert!(error.to_string().contains("32"), "{error}");
}

#[test]
fn rejects_malformed_documents() {
    for source in [
        r#"<svg viewBox="0 0 16 16"><path d="M0 0h1z"></svg>"#,
        r#"<svg viewBox="0 0 16 16"><g></svg>"#,
        r#"<path d="M0 0h1z"/>"#,
        r#"<svg viewBox="0 0 16 16""#,
        r#"not xml at all"#,
        r#"<svg viewBox="0 0 0 16"><path d="M0 0h1z"/></svg>"#,
        r#"<svg><path d="M0 0h1z"/></svg>"#,
    ] {
        assert!(
            sanitize_svg(source).is_err(),
            "malformed document must be rejected: {source}"
        );
    }
}

#[test]
fn content_hash_is_stable_and_content_sensitive() {
    let a = svg_content_hash("<svg/>");
    let b = svg_content_hash("<svg/>");
    let c = svg_content_hash("<svg />");
    assert_eq!(a, b);
    assert_ne!(a, c);
    assert_eq!(a.len(), 64);
}
