use super::host_util::expand_home_only;
use super::value_bridge::{js_err, js_value_to_bytes, SandboxHostState};
use crate::adapters::runner::io_utils::hash_bytes;
use rquickjs::{
    function::{Func, Opt},
    Array, Ctx, Function, Object, Result as JsResult, TypedArray, Value as JsValue,
};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read};
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

const GC_INTERVAL_ITEMS: usize = 2_048;
const STREAM_GC_INTERVAL_LINES: usize = 8_192;
const STREAM_GC_INTERVAL_BYTES: usize = 4 * 1024 * 1024;
const MAX_ZSTD_OUTPUT_BYTES: usize = 64 * 1024 * 1024;
const MAX_READ_BYTES: u64 = 64 * 1024 * 1024;
const ZSTD_MAGIC: [u8; 4] = [0x28, 0xB5, 0x2F, 0xFD];

fn open_jsonl_reader(resolved: &Path) -> Result<Box<dyn BufRead>, String> {
    let file = File::open(resolved)
        .map_err(|err| format!("failed to open {}: {err}", resolved.display()))?;
    let mut buffered = BufReader::with_capacity(64 * 1024, file);
    let has_zst_ext = resolved
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("zst"));
    let has_zst_magic = buffered
        .fill_buf()
        .map(|buf| buf.len() >= 4 && buf[..4] == ZSTD_MAGIC)
        .unwrap_or(false);
    if has_zst_ext || has_zst_magic {
        let decoder = zstd::stream::Decoder::new(buffered)
            .map_err(|err| format!("failed to initialize zstd decoder: {err}"))?;
        Ok(Box::new(BufReader::with_capacity(64 * 1024, decoder)))
    } else {
        Ok(Box::new(buffered))
    }
}

pub(super) fn validate_allowed_path(
    raw: &str,
    allowed_roots: &[PathBuf],
    must_exist: bool,
) -> Result<PathBuf, String> {
    if raw.contains('\0') {
        return Err("path contains NUL byte".to_string());
    }
    if allowed_roots.is_empty() {
        return Err("path access denied: no allowed roots configured".to_string());
    }
    let expanded = expand_home_only(raw);
    let candidate = PathBuf::from(&expanded);
    if !candidate.is_absolute() {
        return Err(format!("path must be absolute: {raw}"));
    }

    let resolved = if candidate.exists() {
        fs::canonicalize(&candidate)
            .map_err(|err| format!("failed to resolve path {}: {err}", candidate.display()))?
    } else if must_exist {
        return Err(format!("path does not exist: {}", candidate.display()));
    } else {
        resolve_nonexistent_path(&candidate)?
    };

    if allowed_roots.iter().any(|root| resolved.starts_with(root)) {
        Ok(resolved)
    } else {
        Err(format!("path escapes allowed roots: {raw}"))
    }
}

fn resolve_nonexistent_path(candidate: &Path) -> Result<PathBuf, String> {
    let mut missing_parts = Vec::new();
    let mut ancestor = candidate;
    while !ancestor.exists() {
        let name = ancestor
            .file_name()
            .ok_or_else(|| format!("cannot resolve path ancestor: {}", candidate.display()))?;
        if name == ".." {
            return Err("parent traversal is not allowed in path".to_string());
        }
        missing_parts.push(name.to_os_string());
        ancestor = ancestor
            .parent()
            .ok_or_else(|| format!("cannot resolve path parent: {}", candidate.display()))?;
    }
    let mut canonical = fs::canonicalize(ancestor)
        .map_err(|err| format!("failed to resolve ancestor {}: {err}", ancestor.display()))?;
    for part in missing_parts.into_iter().rev() {
        for component in Path::new(&part).components() {
            if matches!(component, Component::ParentDir) {
                return Err("parent traversal is not allowed in path".to_string());
            }
        }
        canonical.push(part);
    }
    Ok(canonical)
}

fn mtime_ms(metadata: &fs::Metadata) -> Option<f64> {
    metadata
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs_f64() * 1000.0)
}

fn decode_zstd_bounded<R: Read>(reader: R, max_bytes: usize) -> Result<Vec<u8>, String> {
    let mut decoder = zstd::stream::Decoder::new(reader)
        .map_err(|err| format!("failed to initialize zstd decoder: {err}"))?;
    let mut out = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    loop {
        let read = decoder
            .read(&mut chunk)
            .map_err(|err| format!("failed to decompress zstd data: {err}"))?;
        if read == 0 {
            break;
        }
        if out.len().saturating_add(read) > max_bytes {
            return Err(format!(
                "zstd decompressed payload exceeds limit ({max_bytes} bytes)"
            ));
        }
        out.extend_from_slice(&chunk[..read]);
    }
    Ok(out)
}

fn read_byte<R: BufRead>(reader: &mut R) -> Result<Option<u8>, String> {
    let chunk = reader
        .fill_buf()
        .map_err(|err| format!("failed reading JSON input: {err}"))?;
    if chunk.is_empty() {
        return Ok(None);
    }
    let b = chunk[0];
    reader.consume(1);
    Ok(Some(b))
}

fn read_json_string_literal<R: BufRead>(reader: &mut R) -> Result<String, String> {
    let mut raw = Vec::with_capacity(32);
    raw.push(b'"');
    let mut escaped = false;
    loop {
        let Some(b) = read_byte(reader)? else {
            return Err("unterminated JSON string".to_string());
        };
        raw.push(b);
        if escaped {
            escaped = false;
        } else if b == b'\\' {
            escaped = true;
        } else if b == b'"' {
            break;
        }
    }
    String::from_utf8(raw).map_err(|err| format!("invalid UTF-8 in JSON string: {err}"))
}

fn skip_balanced_json<R: BufRead>(reader: &mut R, opener: u8) -> Result<(), String> {
    let mut stack = vec![opener];
    let mut in_string = false;
    let mut escaped = false;
    while !stack.is_empty() {
        let Some(b) = read_byte(reader)? else {
            return Err("unterminated JSON value".to_string());
        };
        if in_string {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_string = false;
            }
            continue;
        }
        match b {
            b'"' => in_string = true,
            b'{' | b'[' => stack.push(b),
            b'}' | b']' => {
                stack.pop();
            }
            _ => {}
        }
    }
    Ok(())
}

/// Advance reader to the opening `[` of a root-level object property `target_key`.
/// Nested properties with the same name are strictly skipped.
fn seek_root_object_array<R: BufRead>(reader: &mut R, target_key: &str) -> Result<bool, String> {
    let mut b = loop {
        match read_byte(reader)? {
            Some(c) if c.is_ascii_whitespace() => continue,
            other => break other,
        }
    };
    if b != Some(b'{') {
        return Err(format!(
            "expected top-level JSON object when seeking array key {target_key:?}"
        ));
    }
    loop {
        b = loop {
            match read_byte(reader)? {
                Some(c) if c.is_ascii_whitespace() || c == b',' => continue,
                other => break other,
            }
        };
        match b {
            None | Some(b'}') => return Ok(false),
            Some(b'"') => {}
            Some(_) => return Err("expected JSON object property key".to_string()),
        }
        let key_lit = read_json_string_literal(reader)?;
        let key: String = serde_json::from_str(&key_lit)
            .map_err(|err| format!("invalid JSON object key {key_lit}: {err}"))?;

        let colon = loop {
            match read_byte(reader)? {
                Some(c) if c.is_ascii_whitespace() => continue,
                other => break other,
            }
        };
        if colon != Some(b':') {
            return Err("expected ':' after JSON object key".to_string());
        }

        let val_start = loop {
            match read_byte(reader)? {
                Some(c) if c.is_ascii_whitespace() => continue,
                other => break other,
            }
        };
        let Some(first) = val_start else {
            return Err("unexpected EOF reading JSON object value".to_string());
        };
        if key == target_key {
            if first != b'[' {
                return Err(format!(
                    "expected array value for root JSON key {target_key:?}"
                ));
            }
            return Ok(true);
        }
        match first {
            b'{' | b'[' => skip_balanced_json(reader, first)?,
            b'"' => {
                let _ = read_json_string_literal(reader)?;
            }
            _ => {
                while let Some(c) = read_byte(reader)? {
                    if c == b',' || c == b'}' || c.is_ascii_whitespace() {
                        if c == b'}' {
                            return Ok(false);
                        }
                        break;
                    }
                }
            }
        }
    }
}

fn read_next_json_array_item<R: BufRead>(
    reader: &mut R,
    started: &mut bool,
    done: &mut bool,
) -> Result<Option<String>, String> {
    if !*started {
        loop {
            let chunk = reader
                .fill_buf()
                .map_err(|err| format!("failed reading JSON array: {err}"))?;
            if chunk.is_empty() {
                *done = true;
                return Ok(None);
            }
            let mut found = false;
            let mut consume = chunk.len();
            for (i, &b) in chunk.iter().enumerate() {
                if b.is_ascii_whitespace() {
                    continue;
                }
                if b == b'[' {
                    *started = true;
                    consume = i + 1;
                    found = true;
                    break;
                }
                return Err("expected top-level JSON array starting with '['".to_string());
            }
            reader.consume(consume);
            if found {
                break;
            }
        }
    }

    if *done {
        return Ok(None);
    }

    // Skip whitespace and optional comma between items.
    loop {
        let chunk = reader
            .fill_buf()
            .map_err(|err| format!("failed reading JSON array: {err}"))?;
        if chunk.is_empty() {
            return Err("unterminated JSON array".to_string());
        }
        let mut consume = chunk.len();
        let mut ready = false;
        for (i, &b) in chunk.iter().enumerate() {
            if b.is_ascii_whitespace() || b == b',' {
                continue;
            }
            if b == b']' {
                *done = true;
                reader.consume(i + 1);
                return Ok(None);
            }
            consume = i;
            ready = true;
            break;
        }
        reader.consume(consume);
        if ready {
            break;
        }
    }

    // Capture a single JSON value by tracking string escapes and nesting depth.
    let mut item = Vec::new();
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;

    loop {
        let chunk = reader
            .fill_buf()
            .map_err(|err| format!("failed reading JSON array item: {err}"))?;
        if chunk.is_empty() {
            return Err("unterminated JSON array item".to_string());
        }
        let mut consumed = chunk.len();
        let mut finished = false;
        for (i, &b) in chunk.iter().enumerate() {
            if in_string {
                item.push(b);
                if escaped {
                    escaped = false;
                } else if b == b'\\' {
                    escaped = true;
                } else if b == b'"' {
                    in_string = false;
                }
                continue;
            }
            match b {
                b'"' => {
                    in_string = true;
                    item.push(b);
                }
                b'{' | b'[' => {
                    depth += 1;
                    item.push(b);
                }
                b'}' | b']' => {
                    if depth == 0 && b == b']' {
                        *done = true;
                        consumed = i + 1;
                        finished = true;
                        break;
                    }
                    depth = depth.saturating_sub(1);
                    item.push(b);
                    if depth == 0 {
                        consumed = i + 1;
                        finished = true;
                        break;
                    }
                }
                b',' if depth == 0 => {
                    consumed = i + 1;
                    finished = true;
                    break;
                }
                c if depth == 0 && c.is_ascii_whitespace() && !item.is_empty() => {
                    consumed = i + 1;
                    finished = true;
                    break;
                }
                _ => {
                    item.push(b);
                }
            }
        }
        reader.consume(consumed);
        if finished {
            break;
        }
        if item.len() as u64 > MAX_READ_BYTES {
            return Err("JSON array item exceeds maximum allowed size".to_string());
        }
    }

    let text = String::from_utf8(item)
        .map_err(|err| format!("JSON array item is not valid UTF-8: {err}"))?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        Ok(None)
    } else {
        Ok(Some(trimmed.to_string()))
    }
}

fn read_line_bounded<R: BufRead>(
    reader: &mut R,
    buf: &mut Vec<u8>,
    max_bytes: u64,
) -> Result<usize, String> {
    buf.clear();
    let mut total = 0usize;
    loop {
        let available = reader
            .fill_buf()
            .map_err(|err| format!("failed reading JSONL line: {err}"))?;
        if available.is_empty() {
            return Ok(total);
        }
        let (done, used) = match available.iter().position(|&b| b == b'\n') {
            Some(pos) => (true, pos + 1),
            None => (false, available.len()),
        };
        if (total as u64).saturating_add(used as u64) > max_bytes {
            return Err(format!("JSONL line exceeds limit ({max_bytes} bytes)"));
        }
        buf.extend_from_slice(&available[..used]);
        reader.consume(used);
        total += used;
        if done {
            return Ok(total);
        }
    }
}

pub(super) fn build_host_fs<'js>(
    ctx: &Ctx<'js>,
    state: &SandboxHostState,
) -> JsResult<Object<'js>> {
    let fs_obj = Object::new(ctx.clone())?;

    let roots = state.allowed_roots.clone();
    fs_obj.set(
        "exists",
        Func::from(move |ctx: Ctx<'js>, raw: String| -> JsResult<bool> {
            let resolved =
                validate_allowed_path(&raw, &roots, false).map_err(|err| js_err(&ctx, err))?;
            Ok(resolved.exists())
        }),
    )?;

    let roots = state.allowed_roots.clone();
    fs_obj.set(
        "stat",
        Func::from(
            move |ctx: Ctx<'js>, raw: String| -> JsResult<JsValue<'js>> {
                let resolved =
                    validate_allowed_path(&raw, &roots, false).map_err(|err| js_err(&ctx, err))?;
                if !resolved.exists() {
                    return Ok(JsValue::new_null(ctx.clone()));
                }
                let meta = fs::metadata(&resolved).map_err(|err| js_err(&ctx, err.to_string()))?;
                let obj = Object::new(ctx.clone())?;
                obj.set("exists", true)?;
                obj.set("isFile", meta.is_file())?;
                obj.set("isDir", meta.is_dir())?;
                obj.set("size", meta.len() as f64)?;
                obj.set("mtimeMs", mtime_ms(&meta))?;
                Ok(obj.into_value())
            },
        ),
    )?;

    let roots = state.allowed_roots.clone();
    fs_obj.set(
        "listDir",
        Func::from(move |ctx: Ctx<'js>, raw: String| -> JsResult<Array<'js>> {
            let resolved =
                validate_allowed_path(&raw, &roots, true).map_err(|err| js_err(&ctx, err))?;
            let entries = fs::read_dir(&resolved).map_err(|err| js_err(&ctx, err.to_string()))?;
            let mut items = Vec::new();
            for entry in entries {
                let entry = entry.map_err(|err| js_err(&ctx, err.to_string()))?;
                let meta = entry.metadata().ok();
                items.push((
                    entry.file_name().to_string_lossy().to_string(),
                    entry.path().to_string_lossy().to_string(),
                    meta.as_ref().is_some_and(|m| m.is_file()),
                    meta.as_ref().is_some_and(|m| m.is_dir()),
                    meta.as_ref().map(|m| m.len()).unwrap_or(0),
                    meta.as_ref().and_then(mtime_ms),
                ));
            }
            items.sort_by(|a, b| a.0.cmp(&b.0));
            let arr = Array::new(ctx.clone())?;
            for (idx, (name, path, is_file, is_dir, size, mtime)) in items.into_iter().enumerate() {
                let obj = Object::new(ctx.clone())?;
                obj.set("name", name)?;
                obj.set("path", path)?;
                obj.set("isFile", is_file)?;
                obj.set("isDir", is_dir)?;
                obj.set("size", size as f64)?;
                obj.set("mtimeMs", mtime)?;
                arr.set(idx, obj)?;
            }
            Ok(arr)
        }),
    )?;

    let roots = state.allowed_roots.clone();
    fs_obj.set(
        "readText",
        Func::from(move |ctx: Ctx<'js>, raw: String| -> JsResult<String> {
            let resolved =
                validate_allowed_path(&raw, &roots, true).map_err(|err| js_err(&ctx, err))?;
            let meta = fs::metadata(&resolved).map_err(|err| js_err(&ctx, err.to_string()))?;
            if meta.len() > MAX_READ_BYTES {
                return Err(js_err(
                    &ctx,
                    format!("file exceeds readText limit ({MAX_READ_BYTES} bytes)"),
                ));
            }
            fs::read_to_string(&resolved).map_err(|err| js_err(&ctx, err.to_string()))
        }),
    )?;

    let roots = state.allowed_roots.clone();
    fs_obj.set(
        "readBytes",
        Func::from(
            move |ctx: Ctx<'js>, raw: String| -> JsResult<TypedArray<'js, u8>> {
                let resolved =
                    validate_allowed_path(&raw, &roots, true).map_err(|err| js_err(&ctx, err))?;
                let meta = fs::metadata(&resolved).map_err(|err| js_err(&ctx, err.to_string()))?;
                if meta.len() > MAX_READ_BYTES {
                    return Err(js_err(
                        &ctx,
                        format!("file exceeds readBytes limit ({MAX_READ_BYTES} bytes)"),
                    ));
                }
                let bytes = fs::read(&resolved).map_err(|err| js_err(&ctx, err.to_string()))?;
                TypedArray::<u8>::new_copy(ctx.clone(), bytes)
            },
        ),
    )?;

    let roots = state.allowed_roots.clone();
    fs_obj.set(
        "readStable",
        Func::from(
            move |ctx: Ctx<'js>, raw: String, max_attempts: Opt<u32>| -> JsResult<Object<'js>> {
                let resolved =
                    validate_allowed_path(&raw, &roots, true).map_err(|err| js_err(&ctx, err))?;
                let attempts = max_attempts.0.unwrap_or(3).clamp(1, 10);
                for _ in 0..attempts {
                    let before =
                        fs::metadata(&resolved).map_err(|err| js_err(&ctx, err.to_string()))?;
                    if before.len() > MAX_READ_BYTES {
                        return Err(js_err(
                            &ctx,
                            format!("file exceeds readStable limit ({MAX_READ_BYTES} bytes)"),
                        ));
                    }
                    let bytes = fs::read(&resolved).map_err(|err| js_err(&ctx, err.to_string()))?;
                    let after =
                        fs::metadata(&resolved).map_err(|err| js_err(&ctx, err.to_string()))?;
                    if before.len() == after.len()
                        && before.modified().ok() == after.modified().ok()
                    {
                        let text = String::from_utf8(bytes)
                            .map_err(|err| js_err(&ctx, err.to_string()))?;
                        let obj = Object::new(ctx.clone())?;
                        obj.set("sha256", hash_bytes(text.as_bytes()))?;
                        obj.set("size", after.len() as f64)?;
                        obj.set("mtimeMs", mtime_ms(&after))?;
                        obj.set("text", text)?;
                        return Ok(obj);
                    }
                }
                Err(js_err(
                    &ctx,
                    format!("file changed while reading: {}", resolved.display()),
                ))
            },
        ),
    )?;

    let roots = state.allowed_roots.clone();
    let state_clone = state.clone();
    fs_obj.set(
        "forEachJsonlLine",
        Func::from(
            move |ctx: Ctx<'js>, raw: String, callback: Function<'js>| -> JsResult<f64> {
                let resolved =
                    validate_allowed_path(&raw, &roots, true).map_err(|err| js_err(&ctx, err))?;
                let mut reader = open_jsonl_reader(&resolved).map_err(|err| js_err(&ctx, err))?;
                let mut line_buf = Vec::new();
                let mut count = 0usize;
                let mut line_num = 0usize;
                let mut lines_since_gc = 0usize;
                let mut bytes_since_gc = 0usize;
                loop {
                    if let Some(reason) = state_clone.interrupt_reason() {
                        return Err(js_err(&ctx, reason));
                    }
                    let read = read_line_bounded(&mut reader, &mut line_buf, MAX_READ_BYTES)
                        .map_err(|err| js_err(&ctx, err))?;
                    if read == 0 {
                        break;
                    }
                    line_num += 1;
                    let line = std::str::from_utf8(&line_buf).map_err(|err| {
                        js_err(&ctx, format!("invalid UTF-8 on line {line_num}: {err}"))
                    })?;
                    let trimmed = line.trim_end_matches(&['\r', '\n'][..]);
                    if trimmed.is_empty() {
                        continue;
                    }
                    let ret: JsValue<'js> = callback.call((trimmed, line_num as f64))?;
                    count += 1;
                    lines_since_gc += 1;
                    bytes_since_gc = bytes_since_gc.saturating_add(trimmed.len());
                    if ret.as_bool() == Some(false) {
                        break;
                    }
                    if bytes_since_gc >= STREAM_GC_INTERVAL_BYTES
                        || lines_since_gc >= STREAM_GC_INTERVAL_LINES
                    {
                        ctx.run_gc();
                        bytes_since_gc = 0;
                        lines_since_gc = 0;
                    }
                }
                Ok(count as f64)
            },
        ),
    )?;

    let roots = state.allowed_roots.clone();
    let state_clone = state.clone();
    fs_obj.set(
        "streamJsonArrayItems",
        Func::from(
            move |ctx: Ctx<'js>,
                  raw: String,
                  callback: Function<'js>,
                  array_key: Opt<String>|
                  -> JsResult<f64> {
                let resolved =
                    validate_allowed_path(&raw, &roots, true).map_err(|err| js_err(&ctx, err))?;
                let file = File::open(&resolved).map_err(|err| js_err(&ctx, err.to_string()))?;
                let mut reader = BufReader::with_capacity(64 * 1024, file);
                let mut started = false;
                let mut done = false;
                if let Some(key) = array_key.0.as_deref() {
                    if !seek_root_object_array(&mut reader, key).map_err(|err| js_err(&ctx, err))? {
                        return Ok(0.0);
                    }
                    started = true;
                }
                let mut count = 0usize;
                while let Some(item_json) =
                    read_next_json_array_item(&mut reader, &mut started, &mut done)
                        .map_err(|err| js_err(&ctx, err))?
                {
                    if let Some(reason) = state_clone.interrupt_reason() {
                        return Err(js_err(&ctx, reason));
                    }
                    let parsed = ctx.json_parse(item_json.as_str())?;
                    let ret: JsValue<'js> = callback.call((parsed, count as f64))?;
                    count += 1;
                    if ret.as_bool() == Some(false) {
                        break;
                    }
                    if count.is_multiple_of(GC_INTERVAL_ITEMS) {
                        ctx.run_gc();
                    }
                }
                Ok(count as f64)
            },
        ),
    )?;

    let roots = state.allowed_roots.clone();
    fs_obj.set(
        "decompressZstd",
        Func::from(
            move |ctx: Ctx<'js>, input: JsValue<'js>| -> JsResult<TypedArray<'js, u8>> {
                let bytes = if let Some(s) = input.as_string() {
                    let raw = s.to_string()?;
                    let resolved = validate_allowed_path(&raw, &roots, true)
                        .map_err(|err| js_err(&ctx, err))?;
                    let file =
                        File::open(&resolved).map_err(|err| js_err(&ctx, err.to_string()))?;
                    decode_zstd_bounded(file, MAX_ZSTD_OUTPUT_BYTES)
                        .map_err(|err| js_err(&ctx, err))?
                } else {
                    let compressed = js_value_to_bytes(&ctx, input)?;
                    decode_zstd_bounded(compressed.as_slice(), MAX_ZSTD_OUTPUT_BYTES)
                        .map_err(|err| js_err(&ctx, err))?
                };
                TypedArray::<u8>::new_copy(ctx.clone(), bytes)
            },
        ),
    )?;

    Ok(fs_obj)
}
