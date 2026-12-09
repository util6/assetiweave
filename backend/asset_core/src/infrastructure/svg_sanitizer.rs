//! Whitelist SVG sanitizer / rebuilder — the single gate every SVG must pass
//! before it is persisted into `brand_icon_catalog` or `brand_icon_overrides`.
//!
//! The sanitizer never trusts the input document: it parses the payload with a
//! streaming XML reader, keeps only whitelisted geometric primitives and
//! attributes, forces every non-`none` paint to `currentColor`, strips the
//! hard-coded root size and re-serializes a pristine canonical SVG string. Any
//! dangerous or malformed document is rejected outright instead of being
//! repaired, so the caller can surface a readable validation error.

use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};
use sha2::{Digest, Sha256};

/// Upper bound for a single SVG payload (32 KB).
pub const MAX_SVG_BYTES: usize = 32 * 1024;

const SVG_NAMESPACE: &str = "http://www.w3.org/2000/svg";

/// Geometric primitives that survive sanitization.
const ALLOWED_TAGS: &[&str] = &[
    "svg", "g", "path", "circle", "rect", "line", "polygon", "polyline", "ellipse",
];

/// Tags that must abort the whole document (scripting / embedding / raster /
/// styling / text surfaces). Everything else that is not whitelisted is
/// dropped together with its subtree.
const REJECTED_TAGS: &[&str] = &[
    "script",
    "foreignobject",
    "image",
    "style",
    "text",
    "tspan",
    "use",
    "a",
    "animate",
    "animatemotion",
    "animatetransform",
    "set",
    "filter",
    "mask",
    "pattern",
    "marker",
    "switch",
    "iframe",
    "embed",
    "object",
    "video",
    "audio",
    "handler",
    "listener",
    "discard",
];

/// Attributes accepted on every whitelisted element.
const ALLOWED_ATTRIBUTES: &[&str] = &[
    "d",
    "cx",
    "cy",
    "r",
    "rx",
    "ry",
    "x",
    "y",
    "x1",
    "y1",
    "x2",
    "y2",
    "width",
    "height",
    "points",
    "fill",
    "stroke",
    "fill-rule",
    "clip-rule",
    "stroke-width",
    "stroke-linecap",
    "stroke-linejoin",
    "opacity",
    "transform",
];

/// Substrings that can never appear in a surviving attribute value.
const BANNED_VALUE_FRAGMENTS: &[&str] = &[
    "url(",
    "javascript:",
    "data:",
    "expression(",
    "&#",
    "<",
    ">",
];

const ALLOWED_TRANSFORMS: &[&str] = &["translate", "scale", "rotate", "skewx", "skewy", "matrix"];

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SvgSanitizeError {
    #[error("SVG payload is empty")]
    Empty,
    #[error("SVG payload exceeds the {MAX_SVG_BYTES} bytes limit ({0} bytes)")]
    TooLarge(usize),
    #[error("SVG payload is not well-formed XML: {0}")]
    Malformed(String),
    #[error("SVG root element must be <svg>, found <{0}>")]
    RootNotSvg(String),
    #[error("SVG document must contain exactly one root element")]
    MultipleRoots,
    #[error("SVG element <{0}> is not allowed")]
    RejectedTag(String),
    #[error("SVG attribute `{0}` is not allowed")]
    RejectedAttribute(String),
    #[error("SVG event handler attribute `{0}` is not allowed")]
    RejectedEventAttribute(String),
    #[error("SVG attribute `{0}` has an unsafe value: {1}")]
    UnsafeValue(String, String),
    #[error("SVG attribute `{0}` is not a restricted geometric transform")]
    InvalidTransform(String),
    #[error("SVG root element must declare a valid positive viewBox")]
    InvalidViewBox,
}

struct OpenElement {
    name: String,
    emitted: bool,
}

#[derive(Default)]
struct Rebuilder {
    out: String,
    stack: Vec<OpenElement>,
    root_seen: bool,
    root_closed: bool,
    root_view_box: Option<String>,
}

impl Rebuilder {
    fn push(&mut self, element: &BytesStart<'_>, is_empty: bool) -> Result<(), SvgSanitizeError> {
        let name = local_tag_name(element.name().as_ref())?;
        if self.root_closed {
            return Err(SvgSanitizeError::MultipleRoots);
        }
        let is_root = self.stack.is_empty();
        if is_root {
            if self.root_seen {
                return Err(SvgSanitizeError::MultipleRoots);
            }
            if name != "svg" {
                return Err(SvgSanitizeError::RootNotSvg(name));
            }
            self.root_seen = true;
        }
        let attributes = sanitize_attributes(element, is_root)?;
        if is_root {
            self.root_view_box = attributes
                .iter()
                .find(|(key, _)| key == "viewBox")
                .map(|(_, value)| value.clone());
        }
        let emitted = ALLOWED_TAGS.contains(&name.as_str());
        if emitted {
            self.out.push('<');
            self.out.push_str(&name);
            for (key, value) in &attributes {
                self.out.push(' ');
                self.out.push_str(key);
                self.out.push_str("=\"");
                push_escaped(&mut self.out, value);
                self.out.push('"');
            }
            if is_empty {
                self.out.push_str("/>");
            } else {
                self.out.push('>');
            }
        }
        if !is_empty {
            self.stack.push(OpenElement { name, emitted });
        } else if is_root {
            self.root_closed = true;
        }
        Ok(())
    }

    fn pop(&mut self, element: &quick_xml::events::BytesEnd<'_>) -> Result<(), SvgSanitizeError> {
        let name = local_tag_name(element.name().as_ref())?;
        let open = self
            .stack
            .pop()
            .ok_or_else(|| SvgSanitizeError::Malformed(format!("unexpected </{name}>")))?;
        if open.name != name {
            return Err(SvgSanitizeError::Malformed(format!(
                "expected </{}> but found </{name}>",
                open.name
            )));
        }
        if open.emitted {
            self.out.push_str("</");
            self.out.push_str(&name);
            self.out.push('>');
        }
        if self.stack.is_empty() {
            self.root_closed = true;
        }
        Ok(())
    }

    fn finish(self) -> Result<String, SvgSanitizeError> {
        if let Some(open) = self.stack.last() {
            return Err(SvgSanitizeError::Malformed(format!(
                "unclosed element <{}>",
                open.name
            )));
        }
        if !self.root_seen {
            return Err(SvgSanitizeError::Malformed(
                "document has no root element".to_string(),
            ));
        }
        let view_box = self.root_view_box.ok_or(SvgSanitizeError::InvalidViewBox)?;
        validate_view_box(&view_box)?;
        Ok(self.out)
    }
}

/// Sanitize `raw` into a canonical single-color SVG string.
///
/// Returns a readable [`SvgSanitizeError`] for every rejected payload; callers
/// map it onto `AppError::Validation` and never persist the input.
pub fn sanitize_svg(raw: &str) -> Result<String, SvgSanitizeError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(SvgSanitizeError::Empty);
    }
    if trimmed.len() > MAX_SVG_BYTES {
        return Err(SvgSanitizeError::TooLarge(trimmed.len()));
    }

    let mut reader = Reader::from_str(trimmed);
    reader.config_mut().check_end_names = true;

    let mut builder = Rebuilder::default();
    loop {
        let event = reader
            .read_event()
            .map_err(|error| SvgSanitizeError::Malformed(error.to_string()))?;
        match event {
            Event::Eof => break,
            Event::Start(element) => builder.push(&element, false)?,
            Event::Empty(element) => builder.push(&element, true)?,
            Event::End(element) => builder.pop(&element)?,
            Event::Text(_)
            | Event::CData(_)
            | Event::Comment(_)
            | Event::Decl(_)
            | Event::PI(_)
            | Event::DocType(_)
            | Event::GeneralRef(_) => {}
        }
    }
    builder.finish()
}

/// Stable content fingerprint used for change detection and ETag diffing.
pub fn svg_content_hash(svg: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(svg.as_bytes());
    format!("{:x}", hasher.finalize())
}

fn local_tag_name(raw: &[u8]) -> Result<String, SvgSanitizeError> {
    let text =
        std::str::from_utf8(raw).map_err(|error| SvgSanitizeError::Malformed(error.to_string()))?;
    let local = text.rsplit(':').next().unwrap_or(text);
    if local.is_empty() {
        return Err(SvgSanitizeError::Malformed("empty tag name".to_string()));
    }
    let lowered = local.to_lowercase();
    if REJECTED_TAGS.contains(&lowered.as_str()) {
        return Err(SvgSanitizeError::RejectedTag(local.to_string()));
    }
    Ok(lowered)
}

fn sanitize_attributes(
    element: &BytesStart<'_>,
    is_root: bool,
) -> Result<Vec<(String, String)>, SvgSanitizeError> {
    let mut kept: Vec<(String, String)> = Vec::new();
    let mut seen_view_box = false;
    let mut seen_namespace = false;
    for attribute in element.attributes() {
        let attribute =
            attribute.map_err(|error| SvgSanitizeError::Malformed(error.to_string()))?;
        let raw_key = std::str::from_utf8(attribute.key.as_ref())
            .map_err(|error| SvgSanitizeError::Malformed(error.to_string()))?;
        let key = raw_key.rsplit(':').next().unwrap_or(raw_key).to_string();
        let lowered = key.to_lowercase();
        if lowered.starts_with("on") {
            return Err(SvgSanitizeError::RejectedEventAttribute(
                raw_key.to_string(),
            ));
        }
        if lowered == "href" || lowered == "src" {
            return Err(SvgSanitizeError::RejectedAttribute(raw_key.to_string()));
        }
        if lowered == "xmlns" {
            if is_root && !seen_namespace {
                seen_namespace = true;
                kept.push(("xmlns".to_string(), SVG_NAMESPACE.to_string()));
            }
            continue;
        }
        if lowered == "viewbox" {
            if !is_root || seen_view_box {
                continue;
            }
            let value = attribute
                .normalized_value(XmlVersion::Implicit1_0)
                .map_err(|error| SvgSanitizeError::Malformed(error.to_string()))?
                .trim()
                .to_string();
            seen_view_box = true;
            kept.push(("viewBox".to_string(), value));
            continue;
        }
        if !ALLOWED_ATTRIBUTES.contains(&lowered.as_str()) {
            continue;
        }
        if is_root && (lowered == "width" || lowered == "height") {
            // Root hard-coded size is always stripped.
            continue;
        }
        let value = attribute
            .normalized_value(XmlVersion::Implicit1_0)
            .map_err(|error| SvgSanitizeError::Malformed(error.to_string()))?
            .trim()
            .to_string();
        let lower_value = value.to_lowercase();
        if BANNED_VALUE_FRAGMENTS
            .iter()
            .any(|fragment| lower_value.contains(fragment))
        {
            return Err(SvgSanitizeError::UnsafeValue(
                raw_key.to_string(),
                value.clone(),
            ));
        }
        let normalized = match lowered.as_str() {
            "fill" | "stroke" => normalize_paint(&value),
            "transform" => {
                if !is_restricted_transform(&value) {
                    return Err(SvgSanitizeError::InvalidTransform(value));
                }
                value
            }
            _ => value,
        };
        kept.retain(|(existing, _)| existing != &key);
        kept.push((key, normalized));
    }
    if is_root && !seen_namespace {
        kept.insert(0, ("xmlns".to_string(), SVG_NAMESPACE.to_string()));
    }
    if is_root && !seen_view_box {
        return Err(SvgSanitizeError::InvalidViewBox);
    }
    Ok(kept)
}

fn normalize_paint(value: &str) -> String {
    if value.eq_ignore_ascii_case("none") {
        "none".to_string()
    } else {
        "currentColor".to_string()
    }
}

fn is_restricted_transform(value: &str) -> bool {
    let mut rest = value.trim();
    if rest.is_empty() {
        return false;
    }
    while !rest.is_empty() {
        let Some(open) = rest.find('(') else {
            return false;
        };
        let name = rest[..open].trim().to_lowercase();
        if !ALLOWED_TRANSFORMS.contains(&name.as_str()) {
            return false;
        }
        let Some(close) = rest[open..].find(')') else {
            return false;
        };
        let args = &rest[open + 1..open + close];
        if args.is_empty()
            || !args.chars().all(|ch| {
                ch.is_ascii_digit() || matches!(ch, '.' | ',' | ' ' | '-' | '+' | 'e' | 'E')
            })
        {
            return false;
        }
        rest = rest[open + close + 1..]
            .trim_start_matches([',', ' ', '\t'])
            .trim();
    }
    true
}

fn validate_view_box(value: &str) -> Result<(), SvgSanitizeError> {
    let parts: Vec<&str> = value
        .split([' ', ','])
        .filter(|part| !part.is_empty())
        .collect();
    if parts.len() != 4 {
        return Err(SvgSanitizeError::InvalidViewBox);
    }
    let numbers = parts
        .iter()
        .map(|part| {
            part.parse::<f64>()
                .map_err(|_| SvgSanitizeError::InvalidViewBox)
        })
        .collect::<Result<Vec<f64>, _>>()?;
    if !numbers.iter().all(|number| number.is_finite()) {
        return Err(SvgSanitizeError::InvalidViewBox);
    }
    if numbers[2] <= 0.0 || numbers[3] <= 0.0 {
        return Err(SvgSanitizeError::InvalidViewBox);
    }
    Ok(())
}

fn push_escaped(out: &mut String, value: &str) {
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
}

#[cfg(test)]
#[path = "svg_sanitizer_tests.rs"]
mod tests;
