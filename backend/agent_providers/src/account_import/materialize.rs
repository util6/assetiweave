//! Conversion of a decoded external credential into the target engine's **native** credential
//! file inside the instance's `AuthOverlay` directory.
//!
//! The overlay directories themselves are owned by each engine driver (`codex/home.rs`,
//! `claude/home.rs`, `codebuddy/home.rs`, `antigravity/{storage,overlay}.rs`); this module only
//! writes the *private* entries those drivers declare private. That is deliberate: the
//! projection (single-layer symlinks back to the native home) stays in one place, and an
//! import can never invent a second directory scheme.
//!
//! Every write honours the same contract as the control-plane credential store: the directory
//! is `0700`, the file is `0600`, and the publish is a same-directory temp file plus an atomic
//! rename.

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use agent_contracts::DriverKind;
use chrono::Utc;
use serde_json::{json, Map, Value};

use crate::error::ProviderServiceError;

#[cfg(unix)]
const DIRECTORY_MODE: u32 = 0o700;
#[cfg(unix)]
const FILE_MODE: u32 = 0o600;

/// Writes the engine-native credential files for one imported account.
///
/// Returns the paths written. An empty vector is legitimate for exactly one shape: an API-key
/// Claude account, which authenticates through the instance's environment overlay and has no
/// native credential file (see [`super::claude_api_key`]).
pub(crate) fn materialize_native_credential(
    driver: &DriverKind,
    overlay_dir: &Path,
    secret: &Value,
    region: Option<&str>,
) -> Result<Vec<PathBuf>, ProviderServiceError> {
    ensure_materializable(driver, secret, region)?;
    let mut written = Vec::new();
    match driver {
        DriverKind::Codex => {
            written.push(write_private_file(
                &overlay_dir.join("auth.json"),
                &to_bytes(&codex_auth_json(secret))?,
            )?);
        }
        DriverKind::Claude => {
            // An API-key account deliberately writes nothing: its credential is the instance's
            // `0600` env blob, and a `.credentials.json` would claim an OAuth grant it lacks.
            if let Some(credential) = claude_oauth_credentials_json(secret) {
                written.push(write_private_file(
                    &overlay_dir.join(".credentials.json"),
                    &to_bytes(&credential)?,
                )?);
            }
        }
        DriverKind::Antigravity => {
            let acp_dir = overlay_dir.join("antigravity-acp");
            let settings = json!({ "auth": { "type": "oauth-personal" } });
            if let Some(client) = antigravity_oauth_client(secret) {
                written.push(write_private_file(
                    &acp_dir.join("acp_token.json"),
                    &to_bytes(&client)?,
                )?);
            } else if let Some(token) = antigravity_cli_token(secret) {
                let bytes = to_bytes(&token)?;
                written.push(write_private_file(
                    &acp_dir.join("antigravity-oauth-token"),
                    &bytes,
                )?);
                written.push(write_private_file(
                    &overlay_dir.join("jetski-standalone-oauth-token"),
                    &bytes,
                )?);
            }
            if let Some(oauth_creds) = antigravity_oauth_creds(secret) {
                written.push(write_private_file(
                    &overlay_dir.join("oauth_creds.json"),
                    &to_bytes(&oauth_creds)?,
                )?);
            }
            written.push(write_private_file(
                &acp_dir.join("settings.json"),
                &to_bytes(&settings)?,
            )?);
        }
        DriverKind::CodeBuddy => {
            written.push(write_private_file(
                &overlay_dir.join("auth.json"),
                &to_bytes(&codebuddy_auth_json(secret, region))?,
            )?);
        }
        other => return Err(unsupported(other, "no native credential format")),
    }
    Ok(written)
}

/// Refuses a credential this build cannot turn into something `driver` can authenticate with.
///
/// Pure: nothing is written. The importer calls it **before** an instance row is created, so an
/// account whose upstream holds no usable secret is reported as a failure instead of leaving a
/// half-imported instance behind.
pub(crate) fn ensure_materializable(
    driver: &DriverKind,
    secret: &Value,
    region: Option<&str>,
) -> Result<(), ProviderServiceError> {
    match driver {
        DriverKind::Codex => {
            if has_codex_material(&codex_auth_json(secret)) {
                Ok(())
            } else {
                Err(unsupported(driver, "no Codex token or API key"))
            }
        }
        DriverKind::Claude => {
            if claude_oauth_credentials_json(secret).is_some()
                || super::claude_api_key::api_key(secret).is_some()
            {
                Ok(())
            } else {
                Err(unsupported(driver, "no Claude OAuth token or API key"))
            }
        }
        DriverKind::Antigravity => {
            if antigravity_oauth_client(secret).is_some() || antigravity_cli_token(secret).is_some()
            {
                Ok(())
            } else {
                Err(unsupported(driver, "no Antigravity OAuth material"))
            }
        }
        DriverKind::CodeBuddy => {
            let auth = codebuddy_auth_json(secret, region);
            if auth.get("access_token").is_some() || auth.get("api_key").is_some() {
                Ok(())
            } else {
                Err(unsupported(driver, "no CodeBuddy token"))
            }
        }
        other => Err(unsupported(other, "no native credential format")),
    }
}

/// True when the rendered Codex `auth.json` actually carries a credential.
fn has_codex_material(auth: &Value) -> bool {
    auth.get("tokens").is_some() || matches!(auth.get("OPENAI_API_KEY"), Some(Value::String(_)))
}

fn unsupported(driver: &DriverKind, reason: &str) -> ProviderServiceError {
    ProviderServiceError::invalid(format!(
        "cannot materialize a native credential for driver '{}': {reason}",
        driver.as_str()
    ))
}

fn to_bytes(value: &Value) -> Result<Vec<u8>, ProviderServiceError> {
    serde_json::to_vec_pretty(value)
        .map_err(|error| ProviderServiceError::invalid(format!("credential encode: {error}")))
}

/// First non-empty string among `names`.
fn pick<'a>(secret: &'a Value, names: &[&str]) -> Option<&'a str> {
    names
        .iter()
        .find_map(|name| secret.get(*name).and_then(Value::as_str))
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

/// Expiry normalized to **milliseconds since the epoch**, the unit Claude Code's
/// `.credentials.json` uses.
fn expires_at_millis(secret: &Value) -> Option<i64> {
    for name in ["expires_at", "expiresAt", "expiry", "expires_at_ms"] {
        if let Some(number) = secret.get(name).and_then(Value::as_i64) {
            return Some(if number < 1_000_000_000_000 {
                number * 1000
            } else {
                number
            });
        }
        if let Some(text) = secret.get(name).and_then(Value::as_str) {
            if let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(text.trim()) {
                return Some(parsed.timestamp_millis());
            }
        }
    }
    secret
        .get("expires_in")
        .and_then(Value::as_i64)
        .map(|seconds| Utc::now().timestamp_millis() + seconds * 1000)
}

fn codex_auth_json(secret: &Value) -> Value {
    let access = pick(secret, &["access_token", "accessToken"]);
    let mut root = Map::new();
    root.insert(
        "OPENAI_API_KEY".to_string(),
        pick(secret, &["api_key", "apiKey", "OPENAI_API_KEY"])
            .map(|key| Value::String(key.to_string()))
            .unwrap_or(Value::Null),
    );
    if let Some(access) = access {
        let mut tokens = Map::new();
        tokens.insert(
            "access_token".to_string(),
            Value::String(access.to_string()),
        );
        for (field, names) in [
            ("id_token", &["id_token", "idToken"][..]),
            ("refresh_token", &["refresh_token", "refreshToken"][..]),
            (
                "account_id",
                &["account_id", "accountId", "chatgpt_account_id"][..],
            ),
        ] {
            if let Some(value) = pick(secret, names) {
                tokens.insert(field.to_string(), Value::String(value.to_string()));
            }
        }
        root.insert("tokens".to_string(), Value::Object(tokens));
        root.insert(
            "last_refresh".to_string(),
            Value::String(Utc::now().to_rfc3339()),
        );
    }
    Value::Object(root)
}

/// The `.credentials.json` an Anthropic **OAuth** account needs, or `None` when the secret
/// carries no access token at all.
fn claude_oauth_credentials_json(secret: &Value) -> Option<Value> {
    let access = pick(secret, &["access_token", "accessToken"])?;
    let mut oauth = Map::new();
    oauth.insert("accessToken".to_string(), Value::String(access.to_string()));
    if let Some(refresh) = pick(secret, &["refresh_token", "refreshToken"]) {
        oauth.insert(
            "refreshToken".to_string(),
            Value::String(refresh.to_string()),
        );
    }
    oauth.insert(
        "expiresAt".to_string(),
        Value::from(expires_at_millis(secret).unwrap_or_else(|| Utc::now().timestamp_millis())),
    );
    oauth.insert(
        "scopes".to_string(),
        Value::Array(vec![
            Value::String("user:inference".to_string()),
            Value::String("user:profile".to_string()),
        ]),
    );
    if let Some(plan) = pick(secret, &["subscription_type", "subscriptionType", "plan"]) {
        oauth.insert(
            "subscriptionType".to_string(),
            Value::String(plan.to_string()),
        );
    }
    let mut root = Map::new();
    root.insert("claudeAiOauth".to_string(), Value::Object(oauth));
    Some(Value::Object(root))
}

/// The ACP OAuth client shape `AntigravityOAuthClient` deserializes.
fn antigravity_oauth_client(secret: &Value) -> Option<Value> {
    let client_id = pick(secret, &["client_id", "clientId"])?;
    let client_secret = pick(secret, &["client_secret", "clientSecret"])?;
    let refresh_token = pick(secret, &["refresh_token", "refreshToken"])?;
    let mut client = Map::new();
    client.insert(
        "client_id".to_string(),
        Value::String(client_id.to_string()),
    );
    client.insert(
        "client_secret".to_string(),
        Value::String(client_secret.to_string()),
    );
    client.insert(
        "refresh_token".to_string(),
        Value::String(refresh_token.to_string()),
    );
    if let Some(project) = pick(secret, &["project_id", "projectId"]) {
        client.insert("project_id".to_string(), Value::String(project.to_string()));
    }
    Some(Value::Object(client))
}

/// Internal auth-method value expected inside `agy` CLI's Go token files
/// (`antigravity-oauth-token` / `jetski-standalone-oauth-token`).
///
/// ACP `settings.json` and `initialize.authMethods` use `"oauth-personal"`, whereas the CLI's
/// Go token store (`browser.go` / `keyring.go`) rejects `"oauth-personal"` and only recognizes
/// `"consumer"` for personal Google OAuth.
const ANTIGRAVITY_CLI_TOKEN_AUTH_METHOD: &str = "consumer";

/// The file-based fallback `AntigravityCliTokenFile` and `jetski-standalone-oauth-token` read.
fn antigravity_cli_token(secret: &Value) -> Option<Value> {
    let access = pick(secret, &["access_token", "accessToken"])?;
    let mut token = Map::new();
    token.insert(
        "access_token".to_string(),
        Value::String(access.to_string()),
    );
    token.insert(
        "token_type".to_string(),
        Value::String(
            pick(secret, &["token_type", "tokenType"])
                .unwrap_or("Bearer")
                .to_string(),
        ),
    );
    if let Some(refresh) = pick(secret, &["refresh_token", "refreshToken"]) {
        token.insert(
            "refresh_token".to_string(),
            Value::String(refresh.to_string()),
        );
    }
    let expiry = expires_at_millis(secret)
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map(|value| Value::String(value.to_rfc3339()));
    if let Some(expiry) = expiry {
        token.insert("expiry".to_string(), expiry);
    }
    let mut root = Map::new();
    root.insert("token".to_string(), Value::Object(token));
    root.insert(
        "auth_method".to_string(),
        Value::String(ANTIGRAVITY_CLI_TOKEN_AUTH_METHOD.to_string()),
    );
    if let Some(id_token) = pick(secret, &["id_token", "idToken"]) {
        root.insert("id_token".to_string(), Value::String(id_token.to_string()));
    }
    if let Some(email) = pick(
        secret,
        &["id_token_email", "email", "account_email", "accountEmail"],
    ) {
        root.insert(
            "id_token_email".to_string(),
            Value::String(email.to_string()),
        );
    }
    Some(Value::Object(root))
}

/// The `oauth_creds.json` shape used directly under `GEMINI_HOME`.
fn antigravity_oauth_creds(secret: &Value) -> Option<Value> {
    let access = pick(secret, &["access_token", "accessToken"])?;
    let mut root = Map::new();
    root.insert(
        "access_token".to_string(),
        Value::String(access.to_string()),
    );
    root.insert(
        "token_type".to_string(),
        Value::String(
            pick(secret, &["token_type", "tokenType"])
                .unwrap_or("Bearer")
                .to_string(),
        ),
    );
    if let Some(refresh) = pick(secret, &["refresh_token", "refreshToken"]) {
        root.insert(
            "refresh_token".to_string(),
            Value::String(refresh.to_string()),
        );
    }
    if let Some(millis) = expires_at_millis(secret) {
        root.insert("expiry_date".to_string(), Value::from(millis));
    }
    if let Some(id_token) = pick(secret, &["id_token", "idToken"]) {
        root.insert("id_token".to_string(), Value::String(id_token.to_string()));
    }
    Some(Value::Object(root))
}

fn codebuddy_auth_json(secret: &Value, region: Option<&str>) -> Value {
    let mut root = Map::new();
    for (field, names) in [
        ("access_token", &["access_token", "accessToken"][..]),
        ("refresh_token", &["refresh_token", "refreshToken"][..]),
        ("api_key", &["api_key", "apiKey"][..]),
        (
            "plan",
            &["plan", "plan_type", "planType", "subscription"][..],
        ),
    ] {
        if let Some(value) = pick(secret, names) {
            root.insert(field.to_string(), Value::String(value.to_string()));
        }
    }
    if let Some(millis) = expires_at_millis(secret) {
        root.insert("expires_at".to_string(), Value::from(millis / 1000));
    }
    if let Some(region) = region {
        root.insert("region".to_string(), Value::String(region.to_string()));
    }
    Value::Object(root)
}

/// Atomically writes `bytes` to `path` at `0600`, creating parents at `0700`.
pub(crate) fn write_private_file(
    path: &Path,
    bytes: &[u8],
) -> Result<PathBuf, ProviderServiceError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| io_error(parent, error))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            fs::set_permissions(parent, fs::Permissions::from_mode(DIRECTORY_MODE))
                .map_err(|error| io_error(parent, error))?;
        }
    }
    let stem = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "credential".to_string());
    let temp = path.with_file_name(format!("{stem}.{}.tmp", uuid::Uuid::new_v4()));
    {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(FILE_MODE);
        }
        let mut file = options
            .open(&temp)
            .map_err(|error| io_error(&temp, error))?;
        file.write_all(bytes)
            .map_err(|error| io_error(&temp, error))?;
        file.sync_all().map_err(|error| io_error(&temp, error))?;
    }
    if let Err(error) = fs::rename(&temp, path) {
        let _ = fs::remove_file(&temp);
        return Err(io_error(path, error));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(path, fs::Permissions::from_mode(FILE_MODE))
            .map_err(|error| io_error(path, error))?;
    }
    Ok(path.to_path_buf())
}

fn io_error(path: &Path, error: std::io::Error) -> ProviderServiceError {
    ProviderServiceError::invalid(format!("credential write {}: {error}", path.display()))
}

#[cfg(test)]
#[path = "materialize_tests.rs"]
mod tests;
