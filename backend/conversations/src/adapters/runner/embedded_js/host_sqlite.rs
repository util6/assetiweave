use super::host_fs::validate_allowed_path;
use super::value_bridge::{js_err, SandboxHostState};
use rquickjs::{
    function::{Func, Opt},
    Array, Ctx, Object, Result as JsResult, TypedArray, Value as JsValue,
};
use rusqlite::{
    types::{Value as SqlValue, ValueRef},
    Connection, OpenFlags,
};
use std::time::Duration;

const SQLITE_BUSY_TIMEOUT_MS: u64 = 5_000;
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

pub(super) fn build_host_sqlite<'js>(
    ctx: &Ctx<'js>,
    state: &SandboxHostState,
) -> JsResult<Object<'js>> {
    let sqlite = Object::new(ctx.clone())?;
    let roots = state.allowed_roots.clone();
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

                let conn = Connection::open_with_flags(
                    &resolved,
                    OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
                )
                .map_err(|err| js_err(&ctx, format!("failed to open sqlite db: {err}")))?;
                conn.busy_timeout(Duration::from_millis(SQLITE_BUSY_TIMEOUT_MS))
                    .map_err(|err| js_err(&ctx, format!("failed to set busy_timeout: {err}")))?;

                let mut stmt = conn.prepare(&sql).map_err(|err| {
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
    Ok(sqlite)
}
