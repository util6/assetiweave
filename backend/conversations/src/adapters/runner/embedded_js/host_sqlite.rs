use super::host_fs::validate_allowed_path;
use super::value_bridge::{js_err, SandboxHostState};
use rquickjs::{
    function::{Func, Opt},
    Array, Ctx, Function, Object, Result as JsResult, TypedArray, Value as JsValue,
};
use rusqlite::{
    types::{Value as SqlValue, ValueRef},
    Connection, OpenFlags,
};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const SQLITE_BUSY_TIMEOUT_MS: u64 = 5_000;
const SQLITE_GC_INTERVAL_ROWS: usize = 4_096;
const SQLITE_GC_INTERVAL_BYTES: usize = 4 * 1024 * 1024;
const ALLOWED_READ_PRAGMAS: [&str; 12] = [
    "table_info",
    "table_xinfo",
    "index_list",
    "index_info",
    "index_xinfo",
    "schema_version",
    "user_version",
    "database_list",
    "foreign_key_list",
    "page_count",
    "page_size",
    "table_list",
];

fn strip_leading_sql_comments(sql: &str) -> &str {
    let mut s = sql;
    loop {
        s = s.trim_start();
        if let Some(rest) = s.strip_prefix("--") {
            s = rest.find('\n').map_or("", |idx| &rest[idx + 1..]);
            continue;
        }
        if let Some(rest) = s.strip_prefix("/*") {
            s = rest.find("*/").map_or("", |idx| &rest[idx + 2..]);
            continue;
        }
        return s;
    }
}

pub(super) fn validate_readonly_sql(sql: &str) -> Result<(), String> {
    let body = strip_leading_sql_comments(sql).trim();
    if body.is_empty() {
        return Err("SQL statement must not be empty".to_string());
    }
    let normalized = body.trim_end_matches(';').trim();
    // Reject multiple statements by checking for unquoted semicolons.
    let mut in_single = false;
    let mut in_double = false;
    let mut chars = normalized.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\'' if !in_double => {
                if in_single && chars.peek() == Some(&'\'') {
                    chars.next();
                } else {
                    in_single = !in_single;
                }
            }
            '"' if !in_single => {
                if in_double && chars.peek() == Some(&'"') {
                    chars.next();
                } else {
                    in_double = !in_double;
                }
            }
            ';' if !in_single && !in_double => {
                return Err("multiple SQL statements are not allowed".to_string());
            }
            _ => {}
        }
    }

    let first_word = normalized
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .next()
        .unwrap_or("")
        .to_ascii_uppercase();

    match first_word.as_str() {
        "SELECT" | "WITH" | "EXPLAIN" => Ok(()),
        "PRAGMA" => {
            let rest = normalized["PRAGMA".len()..].trim_start();
            let pragma_name = rest
                .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            if rest.contains('=') {
                return Err(format!("mutating PRAGMA is not allowed: {pragma_name}"));
            }
            if ALLOWED_READ_PRAGMAS.contains(&pragma_name.as_str()) {
                Ok(())
            } else {
                Err(format!("PRAGMA is not allowlisted: {pragma_name}"))
            }
        }
        other => Err(format!(
            "only read-only SQL statements are allowed (got {other})"
        )),
    }
}

fn js_param_to_sql<'js>(ctx: &Ctx<'js>, value: JsValue<'js>) -> JsResult<SqlValue> {
    if value.is_undefined() || value.is_null() {
        return Ok(SqlValue::Null);
    }
    if let Some(b) = value.as_bool() {
        return Ok(SqlValue::Integer(if b { 1 } else { 0 }));
    }
    if let Some(i) = value.as_int() {
        return Ok(SqlValue::Integer(i as i64));
    }
    if let Some(f) = value.as_float() {
        return Ok(SqlValue::Real(f));
    }
    if let Some(s) = value.as_string() {
        return Ok(SqlValue::Text(s.to_string()?));
    }
    if let Some(obj) = value.as_object() {
        if obj.is_typed_array::<u8>() {
            let ta = TypedArray::<u8>::from_object(obj.clone())?;
            // SAFETY: no JS executes while copying out of the backing buffer.
            let bytes = unsafe { ta.as_bytes() }.unwrap_or(&[]).to_vec();
            return Ok(SqlValue::Blob(bytes));
        }
    }
    Err(js_err(ctx, "unsupported SQL parameter type"))
}

fn sql_ref_to_js<'js>(ctx: &Ctx<'js>, value: ValueRef<'_>) -> JsResult<JsValue<'js>> {
    match value {
        ValueRef::Null => Ok(JsValue::new_null(ctx.clone())),
        ValueRef::Integer(i) => {
            if let Ok(i32_val) = i32::try_from(i) {
                Ok(JsValue::new_int(ctx.clone(), i32_val))
            } else {
                Ok(JsValue::new_float(ctx.clone(), i as f64))
            }
        }
        ValueRef::Real(f) => Ok(JsValue::new_float(ctx.clone(), f)),
        ValueRef::Text(bytes) => {
            let text = std::str::from_utf8(bytes)
                .map_err(|err| js_err(ctx, format!("invalid UTF-8 text column: {err}")))?;
            Ok(rquickjs::String::from_str(ctx.clone(), text)?.into_value())
        }
        ValueRef::Blob(bytes) => Ok(TypedArray::<u8>::new_copy(ctx.clone(), bytes)?.into_value()),
    }
}

struct PooledConn {
    pool: Arc<Mutex<HashMap<PathBuf, Vec<Connection>>>>,
    path: PathBuf,
    conn: Option<Connection>,
}

impl PooledConn {
    fn acquire(
        pool: &Arc<Mutex<HashMap<PathBuf, Vec<Connection>>>>,
        resolved: &Path,
    ) -> Result<Self, String> {
        let existing = pool
            .lock()
            .map_err(|_| "sqlite connection cache lock poisoned".to_string())?
            .get_mut(resolved)
            .and_then(Vec::pop);
        let conn = match existing {
            Some(c) => c,
            None => {
                let c = Connection::open_with_flags(
                    resolved,
                    OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
                )
                .map_err(|err| format!("failed to open sqlite db: {err}"))?;
                c.busy_timeout(Duration::from_millis(SQLITE_BUSY_TIMEOUT_MS))
                    .map_err(|err| format!("failed to set busy_timeout: {err}"))?;
                c
            }
        };
        Ok(Self {
            pool: pool.clone(),
            path: resolved.to_path_buf(),
            conn: Some(conn),
        })
    }

    fn conn(&self) -> &Connection {
        self.conn.as_ref().expect("connection present until drop")
    }
}

impl Drop for PooledConn {
    fn drop(&mut self) {
        if let Some(conn) = self.conn.take() {
            if let Ok(mut guard) = self.pool.lock() {
                let slot = guard.entry(self.path.clone()).or_default();
                if slot.len() < 4 {
                    slot.push(conn);
                }
            }
        }
    }
}

fn value_ref_approx_bytes(value: ValueRef<'_>) -> usize {
    match value {
        ValueRef::Text(b) | ValueRef::Blob(b) => b.len(),
        _ => 16,
    }
}

pub(super) fn build_host_sqlite<'js>(
    ctx: &Ctx<'js>,
    state: &SandboxHostState,
) -> JsResult<Object<'js>> {
    let sqlite = Object::new(ctx.clone())?;

    let roots = state.allowed_roots.clone();
    let conns = state.sqlite_conns.clone();
    sqlite.set(
        "query",
        Func::from(
            move |ctx: Ctx<'js>,
                  db_path: String,
                  sql: String,
                  params: Opt<Array<'js>>|
                  -> JsResult<Array<'js>> {
                validate_readonly_sql(&sql).map_err(|err| js_err(&ctx, err))?;
                let resolved = validate_allowed_path(&db_path, &roots, true)
                    .map_err(|err| js_err(&ctx, err))?;

                let mut sql_params = Vec::new();
                if let Some(arr) = params.0 {
                    for item in arr.iter::<JsValue<'js>>() {
                        sql_params.push(js_param_to_sql(&ctx, item?)?);
                    }
                }

                let pooled = PooledConn::acquire(&conns, &resolved).map_err(|e| js_err(&ctx, e))?;
                let mut stmt = pooled.conn().prepare_cached(&sql).map_err(|err| {
                    js_err(&ctx, format!("failed to prepare sqlite query: {err}"))
                })?;
                let col_names: Vec<String> = stmt
                    .column_names()
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect();

                let mut rows = stmt
                    .query(rusqlite::params_from_iter(sql_params.iter()))
                    .map_err(|err| js_err(&ctx, format!("sqlite query failed: {err}")))?;

                let out = Array::new(ctx.clone())?;
                let mut row_idx = 0usize;
                while let Some(row) = rows
                    .next()
                    .map_err(|err| js_err(&ctx, format!("sqlite row error: {err}")))?
                {
                    let obj = Object::new(ctx.clone())?;
                    for (col_idx, name) in col_names.iter().enumerate() {
                        let val_ref = row
                            .get_ref(col_idx)
                            .map_err(|err| js_err(&ctx, format!("sqlite column error: {err}")))?;
                        obj.set(name.as_str(), sql_ref_to_js(&ctx, val_ref)?)?;
                    }
                    out.set(row_idx, obj)?;
                    row_idx += 1;
                }
                Ok(out)
            },
        ),
    )?;

    let roots = state.allowed_roots.clone();
    let conns = state.sqlite_conns.clone();
    let state_clone = state.clone();
    sqlite.set(
        "forEachRow",
        Func::from(
            move |ctx: Ctx<'js>,
                  db_path: String,
                  sql: String,
                  params_or_cb: JsValue<'js>,
                  cb_opt: Opt<Function<'js>>|
                  -> JsResult<f64> {
                validate_readonly_sql(&sql).map_err(|err| js_err(&ctx, err))?;
                let resolved = validate_allowed_path(&db_path, &roots, true)
                    .map_err(|err| js_err(&ctx, err))?;

                let (sql_params, callback) = if let Some(cb) = cb_opt.0 {
                    let mut out = Vec::new();
                    if let Some(arr) = params_or_cb.as_array() {
                        for item in arr.iter::<JsValue<'js>>() {
                            out.push(js_param_to_sql(&ctx, item?)?);
                        }
                    } else if !params_or_cb.is_null() && !params_or_cb.is_undefined() {
                        return Err(js_err(&ctx, "forEachRow params must be an array"));
                    }
                    (out, cb)
                } else if let Some(cb) = params_or_cb.as_function().cloned() {
                    (Vec::new(), cb)
                } else {
                    return Err(js_err(&ctx, "forEachRow requires a callback function"));
                };

                let pooled = PooledConn::acquire(&conns, &resolved).map_err(|e| js_err(&ctx, e))?;
                let mut stmt = pooled.conn().prepare_cached(&sql).map_err(|err| {
                    js_err(&ctx, format!("failed to prepare sqlite query: {err}"))
                })?;
                let col_names: Vec<String> = stmt
                    .column_names()
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect();

                let mut rows = stmt
                    .query(rusqlite::params_from_iter(sql_params.iter()))
                    .map_err(|err| js_err(&ctx, format!("sqlite query failed: {err}")))?;

                let mut row_idx = 0usize;
                let mut rows_since_gc = 0usize;
                let mut bytes_since_gc = 0usize;
                while let Some(row) = rows
                    .next()
                    .map_err(|err| js_err(&ctx, format!("sqlite row error: {err}")))?
                {
                    if let Some(reason) = state_clone.interrupt_reason() {
                        return Err(js_err(&ctx, reason));
                    }
                    let obj = Object::new(ctx.clone())?;
                    for (col_idx, name) in col_names.iter().enumerate() {
                        let val_ref = row
                            .get_ref(col_idx)
                            .map_err(|err| js_err(&ctx, format!("sqlite column error: {err}")))?;
                        bytes_since_gc =
                            bytes_since_gc.saturating_add(value_ref_approx_bytes(val_ref));
                        obj.set(name.as_str(), sql_ref_to_js(&ctx, val_ref)?)?;
                    }
                    let ret: JsValue<'js> = callback.call((obj, row_idx as f64))?;
                    row_idx += 1;
                    rows_since_gc += 1;
                    if ret.as_bool() == Some(false) {
                        break;
                    }
                    if bytes_since_gc >= SQLITE_GC_INTERVAL_BYTES
                        || rows_since_gc >= SQLITE_GC_INTERVAL_ROWS
                    {
                        ctx.run_gc();
                        bytes_since_gc = 0;
                        rows_since_gc = 0;
                    }
                }
                Ok(row_idx as f64)
            },
        ),
    )?;
    Ok(sqlite)
}
