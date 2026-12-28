use crate::adapters::runner::external_reader::ExternalAdapterProgressListener;
use rquickjs::{Array, Ctx, Exception, Object, Result as JsResult, TypedArray, Value as JsValue};
use serde_json::{Map, Number, Value as JsonValue};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
pub(super) struct SandboxHostState {
    pub(super) allowed_roots: Arc<Vec<PathBuf>>,
    pub(super) warnings: Arc<Mutex<Vec<String>>>,
    pub(super) progress: Option<ExternalAdapterProgressListener>,
    pub(super) deadline: Arc<Mutex<Instant>>,
    pub(super) cancellation: Option<CancellationToken>,
    pub(super) sqlite_conns: Arc<Mutex<HashMap<PathBuf, Vec<rusqlite::Connection>>>>,
}

impl SandboxHostState {
    pub(super) fn new(
        allowed_roots: Arc<Vec<PathBuf>>,
        warnings: Arc<Mutex<Vec<String>>>,
        progress: Option<ExternalAdapterProgressListener>,
        deadline: Arc<Mutex<Instant>>,
        cancellation: Option<CancellationToken>,
    ) -> Self {
        Self {
            allowed_roots,
            warnings,
            progress,
            deadline,
            cancellation,
            sqlite_conns: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub(super) fn reset_deadline(&self, timeout: std::time::Duration) {
        if let Ok(mut guard) = self.deadline.lock() {
            *guard = Instant::now() + timeout;
        }
    }

    pub(super) fn is_timed_out(&self) -> bool {
        self.deadline
            .lock()
            .map(|d| Instant::now() >= *d)
            .unwrap_or(true)
    }

    pub(super) fn should_interrupt(&self) -> bool {
        if self.is_timed_out() {
            return true;
        }
        self.cancellation
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled)
    }

    pub(super) fn interrupt_reason(&self) -> Option<&'static str> {
        if self
            .cancellation
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled)
        {
            return Some("embedded JS adapter execution cancelled");
        }
        if self.is_timed_out() {
            return Some("embedded JS adapter execution timed out");
        }
        None
    }
}

pub(super) fn js_err<'js>(ctx: &Ctx<'js>, message: impl AsRef<str>) -> rquickjs::Error {
    Exception::throw_message(ctx, message.as_ref())
}

pub(super) fn js_exception_message<'js>(ctx: &Ctx<'js>, err: rquickjs::Error) -> String {
    match err {
        rquickjs::Error::Exception => {
            let caught = ctx.catch();
            if caught.is_exception() {
                return "uncaught JS exception".to_string();
            }
            if let Some(obj) = caught.as_object() {
                let message: Option<String> = obj.get("message").ok();
                let stack: Option<String> = obj.get("stack").ok();
                match (message, stack) {
                    (Some(msg), Some(st)) if !st.trim().is_empty() && st.trim() != msg.trim() => {
                        format!("{msg}\n{st}")
                    }
                    (Some(msg), _) => msg,
                    _ => format!("{caught:?}"),
                }
            } else if let Some(s) = caught.as_string() {
                s.to_string().unwrap_or_else(|_| "JS error".to_string())
            } else {
                format!("{caught:?}")
            }
        }
        other => other.to_string(),
    }
}

pub(super) fn json_to_js<'js>(ctx: &Ctx<'js>, value: &JsonValue) -> JsResult<JsValue<'js>> {
    match value {
        JsonValue::Null => Ok(JsValue::new_null(ctx.clone())),
        JsonValue::Bool(b) => Ok(JsValue::new_bool(ctx.clone(), *b)),
        JsonValue::Number(num) => {
            if let Some(i) = num.as_i64() {
                if let Ok(i32_val) = i32::try_from(i) {
                    return Ok(JsValue::new_int(ctx.clone(), i32_val));
                }
                return Ok(JsValue::new_float(ctx.clone(), i as f64));
            }
            if let Some(u) = num.as_u64() {
                return Ok(JsValue::new_float(ctx.clone(), u as f64));
            }
            Ok(JsValue::new_float(ctx.clone(), num.as_f64().unwrap_or(0.0)))
        }
        JsonValue::String(s) => Ok(rquickjs::String::from_str(ctx.clone(), s)?.into_value()),
        JsonValue::Array(items) => {
            let arr = Array::new(ctx.clone())?;
            for (idx, item) in items.iter().enumerate() {
                arr.set(idx, json_to_js(ctx, item)?)?;
            }
            Ok(arr.into_value())
        }
        JsonValue::Object(map) => {
            let obj = Object::new(ctx.clone())?;
            for (key, item) in map {
                obj.set(key.as_str(), json_to_js(ctx, item)?)?;
            }
            Ok(obj.into_value())
        }
    }
}

pub(super) fn js_to_json<'js>(ctx: &Ctx<'js>, value: JsValue<'js>) -> JsResult<JsonValue> {
    if value.is_undefined() || value.is_null() {
        return Ok(JsonValue::Null);
    }
    if let Some(b) = value.as_bool() {
        return Ok(JsonValue::Bool(b));
    }
    if let Some(i) = value.as_int() {
        return Ok(JsonValue::Number(Number::from(i)));
    }
    if let Some(f) = value.as_float() {
        if f.is_finite() && f.fract() == 0.0 && f >= (i64::MIN as f64) && f < (i64::MAX as f64) {
            return Ok(JsonValue::Number(Number::from(f as i64)));
        }
        if let Some(n) = Number::from_f64(f) {
            return Ok(JsonValue::Number(n));
        }
        return Ok(JsonValue::Null);
    }
    if let Some(s) = value.as_string() {
        return Ok(JsonValue::String(s.to_string()?));
    }
    if let Some(obj) = value.as_object() {
        if obj.is_typed_array::<u8>() {
            let ta = TypedArray::<u8>::from_object(obj.clone())?;
            // SAFETY: no JS runs while copying bytes out of the typed array.
            let bytes = unsafe { ta.as_bytes() }.unwrap_or(&[]).to_vec();
            return Ok(JsonValue::Array(
                bytes
                    .into_iter()
                    .map(|b| JsonValue::Number(Number::from(b)))
                    .collect(),
            ));
        }
        if obj.is_array() {
            let arr = obj
                .as_array()
                .cloned()
                .ok_or_else(|| js_err(ctx, "expected JS array while converting to JSON"))?;
            let mut out = Vec::with_capacity(arr.len());
            for item in arr.iter::<JsValue<'js>>() {
                out.push(js_to_json(ctx, item?)?);
            }
            return Ok(JsonValue::Array(out));
        }
        let mut map = Map::new();
        for entry in obj.props::<String, JsValue<'js>>() {
            let (k, v) = entry?;
            if v.is_undefined() || v.is_function() || v.is_symbol() {
                continue;
            }
            map.insert(k, js_to_json(ctx, v)?);
        }
        return Ok(JsonValue::Object(map));
    }
    Ok(JsonValue::Null)
}

pub(super) fn js_value_to_bytes<'js>(ctx: &Ctx<'js>, value: JsValue<'js>) -> JsResult<Vec<u8>> {
    if let Some(obj) = value.as_object() {
        if obj.is_typed_array::<u8>() {
            let ta = TypedArray::<u8>::from_object(obj.clone())?;
            // SAFETY: no JS executes while copying out of the backing buffer.
            let bytes = unsafe { ta.as_bytes() }
                .ok_or_else(|| js_err(ctx, "Uint8Array backing buffer is detached"))?;
            return Ok(bytes.to_vec());
        }
    }
    Err(js_err(ctx, "expected Uint8Array"))
}
