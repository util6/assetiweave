//! Prompt 卡片剪贴板复制模块
//!
//! 负责将带有文本及图片附件的 Prompt 卡片写回系统剪贴板（如 macOS `pbcopy` / AppleScript 等）。

use asset_core::contracts::{AppError, AppResult};
use serde::Deserialize;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime},
};
use uuid::Uuid;

/// 允许单次复制的最大图片附件数
const PROMPT_CLIPBOARD_ATTACHMENT_LIMIT: usize = 6;
/// 单张图片附件最大允许字节数 (16MB)
const PROMPT_CLIPBOARD_MAX_IMAGE_BYTES: usize = 16 * 1024 * 1024;
/// 缓存图片/临时文件的留存时间 (24小时)
const PROMPT_CLIPBOARD_CACHE_TTL: Duration = Duration::from_secs(60 * 60 * 24);

/// 复制 Prompt 卡片至剪贴板的请求参数
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PromptClipboardParams {
    /// 包含的 Prompt 文本内容
    pub(crate) text: String,
    /// 绑定的图片附件列表
    #[serde(default)]
    pub(crate) attachments: Vec<PromptClipboardImageAttachment>,
}

/// Prompt 图片附件描述
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PromptClipboardImageAttachment {
    /// 图片文件名
    pub(crate) name: String,
    /// 图片 MIME 类型 (如 image/png, image/jpeg)
    #[serde(default)]
    pub(crate) mime_type: String,
    /// Base64 Data URL 编码的数据
    pub(crate) data_url: String,
}

/// 将指定的 Prompt 文本及图片附件一并写入系统剪贴板
pub(crate) fn copy_prompt_card_to_clipboard(params: PromptClipboardParams) -> AppResult<()> {
    if params.attachments.len() > PROMPT_CLIPBOARD_ATTACHMENT_LIMIT {
        return Err(AppError::Validation(format!(
            "too many prompt image attachments: maximum is {PROMPT_CLIPBOARD_ATTACHMENT_LIMIT}"
        )));
    }

    let cache_root = prompt_clipboard_cache_root();
    prune_prompt_clipboard_cache(&cache_root);
    let cache_dir = cache_root.join(Uuid::new_v4().to_string());
    fs::create_dir_all(&cache_dir).map_err(AppError::external)?;

    let text_path = cache_dir.join("prompt.txt");
    fs::write(&text_path, params.text.as_bytes()).map_err(AppError::external)?;

    let mut image_paths = Vec::new();
    for (index, attachment) in params.attachments.iter().enumerate() {
        let image = decode_prompt_clipboard_image(attachment)?;
        let file_name = prompt_clipboard_image_file_name(index, &attachment.name, &image.mime_type);
        let image_path = cache_dir.join(file_name);
        fs::write(&image_path, image.bytes).map_err(AppError::external)?;
        image_paths.push(image_path);
    }

    write_prompt_clipboard(&text_path, &image_paths)
}

#[derive(Debug)]
struct DecodedPromptClipboardImage {
    mime_type: String,
    bytes: Vec<u8>,
}

fn decode_prompt_clipboard_image(
    attachment: &PromptClipboardImageAttachment,
) -> AppResult<DecodedPromptClipboardImage> {
    let (metadata, payload) = attachment
        .data_url
        .split_once(',')
        .ok_or_else(|| "image attachment data URL is malformed".to_string())
        .map_err(AppError::external)?;
    let metadata = metadata
        .strip_prefix("data:")
        .ok_or_else(|| "image attachment data URL must start with data:".to_string())
        .map_err(AppError::external)?;
    let mut metadata_parts = metadata.split(';');
    let data_url_mime_type = metadata_parts.next().unwrap_or_default();
    let base64_encoded = metadata_parts.any(|part| part.eq_ignore_ascii_case("base64"));
    if !base64_encoded {
        return Err(AppError::Validation(
            "image attachment data URL must be base64 encoded".to_string(),
        ));
    }

    let mime_type = if data_url_mime_type.trim().is_empty() {
        attachment.mime_type.trim()
    } else {
        data_url_mime_type.trim()
    };
    if !mime_type.starts_with("image/") {
        return Err(AppError::Validation(
            "clipboard attachment must be an image".to_string(),
        ));
    }

    let bytes = decode_standard_base64(payload).map_err(AppError::external)?;
    if bytes.len() > PROMPT_CLIPBOARD_MAX_IMAGE_BYTES {
        return Err(AppError::Validation(format!(
            "image attachment is too large: maximum is {} MiB",
            PROMPT_CLIPBOARD_MAX_IMAGE_BYTES / 1024 / 1024
        )));
    }

    Ok(DecodedPromptClipboardImage {
        mime_type: mime_type.to_string(),
        bytes,
    })
}

fn decode_standard_base64(input: &str) -> Result<Vec<u8>, &'static str> {
    if input.is_empty() {
        return Ok(Vec::new());
    }
    let bytes = input.as_bytes();
    if !bytes.len().is_multiple_of(4) {
        return Err("invalid base64 length");
    }

    fn decode_value(b: u8) -> Result<u8, &'static str> {
        match b {
            b'A'..=b'Z' => Ok(b - b'A'),
            b'a'..=b'z' => Ok(b - b'a' + 26),
            b'0'..=b'9' => Ok(b - b'0' + 52),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err("invalid base64 character"),
        }
    }

    let padding = match bytes[bytes.len() - 2..] {
        [b'=', b'='] => 2,
        [_, b'='] => 1,
        _ => 0,
    };
    let mut output = Vec::with_capacity((bytes.len() / 4) * 3 - padding);
    let last_chunk = bytes.len() / 4 - 1;
    for (chunk_idx, chunk) in bytes.chunks_exact(4).enumerate() {
        let is_last = chunk_idx == last_chunk;
        let a = decode_value(chunk[0])?;
        let b = decode_value(chunk[1])?;
        if is_last && chunk[2] == b'=' {
            if chunk[3] != b'=' {
                return Err("invalid base64 padding");
            }
            if (b & 0x0f) != 0 {
                return Err("non-zero trailing base64 bits");
            }
            output.push((a << 2) | (b >> 4));
        } else if is_last && chunk[3] == b'=' {
            let c = decode_value(chunk[2])?;
            if (c & 0x03) != 0 {
                return Err("non-zero trailing base64 bits");
            }
            output.push((a << 2) | (b >> 4));
            output.push((b << 4) | (c >> 2));
        } else {
            let c = decode_value(chunk[2])?;
            let d = decode_value(chunk[3])?;
            output.push((a << 2) | (b >> 4));
            output.push((b << 4) | (c >> 2));
            output.push((c << 6) | d);
        }
    }
    Ok(output)
}

fn prompt_clipboard_image_file_name(index: usize, name: &str, mime_type: &str) -> String {
    let extension = image_extension_for_mime_type(mime_type).unwrap_or("png");
    let stem = Path::new(name)
        .file_stem()
        .and_then(|value| value.to_str())
        .map(safe_file_stem)
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "image".to_string());
    format!("{:02}-{}.{}", index + 1, stem, extension)
}

fn image_extension_for_mime_type(mime_type: &str) -> Option<&'static str> {
    match mime_type.to_ascii_lowercase().as_str() {
        "image/jpeg" | "image/jpg" => Some("jpg"),
        "image/png" => Some("png"),
        "image/gif" => Some("gif"),
        "image/webp" => Some("webp"),
        "image/tiff" => Some("tiff"),
        "image/heic" => Some("heic"),
        _ => None,
    }
}

fn safe_file_stem(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '-' | '_') {
                character
            } else {
                '-'
            }
        })
        .collect::<String>()
        .trim_matches('-')
        .to_string()
}

fn prompt_clipboard_cache_root() -> PathBuf {
    dirs::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("AssetIWeave")
        .join("prompt-clipboard")
}

fn prune_prompt_clipboard_cache(cache_root: &Path) {
    let Ok(entries) = fs::read_dir(cache_root) else {
        return;
    };
    let now = SystemTime::now();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        let Ok(modified_at) = metadata.modified() else {
            continue;
        };
        if now
            .duration_since(modified_at)
            .is_ok_and(|age| age > PROMPT_CLIPBOARD_CACHE_TTL)
        {
            if metadata.is_dir() {
                let _ = fs::remove_dir_all(path);
            } else {
                let _ = fs::remove_file(path);
            }
        }
    }
}

#[cfg(target_os = "macos")]
// Explicit host/env/process entrypoint boundary (ADR-0029 T05).
#[allow(clippy::disallowed_methods)]
fn write_prompt_clipboard(text_path: &Path, image_paths: &[PathBuf]) -> AppResult<()> {
    let mut command = Command::new("/usr/bin/osascript");
    command
        .arg("-l")
        .arg("JavaScript")
        .arg("-e")
        .arg(MACOS_PROMPT_CLIPBOARD_SCRIPT)
        .arg("--")
        .arg(text_path);
    for image_path in image_paths {
        command.arg(image_path);
    }

    let output = command.output().map_err(AppError::external)?;
    if output.status.success() {
        return Ok(());
    }

    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if stderr.is_empty() {
        Err(AppError::Process(
            "failed to write macOS pasteboard".to_string(),
        ))
    } else {
        Err(AppError::Process(stderr))
    }
}

#[cfg(not(target_os = "macos"))]
fn write_prompt_clipboard(_text_path: &Path, _image_paths: &[PathBuf]) -> AppResult<()> {
    Err(AppError::External(
        "native prompt image clipboard copy is currently only available on macOS".to_string(),
    ))
}

#[cfg(target_os = "macos")]
const MACOS_PROMPT_CLIPBOARD_SCRIPT: &str = r#"
function run(argv) {
  ObjC.import("AppKit");
  ObjC.import("Foundation");

  const pasteboard = $.NSPasteboard.generalPasteboard;
  const items = $.NSMutableArray.array;
  const textPath = argv[0];
  const textData = $.NSData.dataWithContentsOfFile($(textPath));
  const textString = $.NSString.alloc.initWithDataEncoding(textData, $.NSUTF8StringEncoding);
  const hasText = textString && textString.length > 0;
  const hasFiles = argv.length > 1;

  if (hasText) {
    const textItem = $.NSPasteboardItem.alloc.init;
    textItem.setStringForType(textString, $.NSPasteboardTypeString);
    textItem.setStringForType(htmlForText(textString), $("public.html"));
    items.addObject(textItem);
  }

  for (let index = 1; index < argv.length; index += 1) {
    const path = argv[index];
    const url = $.NSURL.fileURLWithPath($(path));
    const fileItem = $.NSPasteboardItem.alloc.init;
    fileItem.setStringForType(url.absoluteString, $.NSPasteboardTypeFileURL);
    fileItem.setStringForType(url.absoluteString, $("public.file-url"));
    const imageData = $.NSData.dataWithContentsOfURL(url);
    const imageType = imagePasteboardType(path);
    if (imageData && imageType) {
      fileItem.setDataForType(imageData, $(imageType));
    }
    items.addObject(fileItem);
  }

  if (!hasText && !hasFiles) {
    return "empty";
  }

  pasteboard.clearContents;
  if (items.count === 0) {
    return "empty";
  }
  return pasteboard.writeObjects(items) ? "ok" : "failed";
}

function imagePasteboardType(path) {
  const lower = path.toLowerCase();
  if (lower.endsWith(".png")) return "public.png";
  if (lower.endsWith(".jpg") || lower.endsWith(".jpeg")) return "public.jpeg";
  if (lower.endsWith(".gif")) return "com.compuserve.gif";
  if (lower.endsWith(".webp")) return "org.webmproject.webp";
  if (lower.endsWith(".tif") || lower.endsWith(".tiff")) return "public.tiff";
  if (lower.endsWith(".heic")) return "public.heic";
  return null;
}

function htmlForText(value) {
  const text = ObjC.unwrap(value);
  return [
    "<!doctype html><html><body><pre>",
    String(text)
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;"),
    "</pre></body></html>",
  ].join("");
}
"#;

#[cfg(test)]
#[path = "prompt_clipboard_tests.rs"]
mod tests;
