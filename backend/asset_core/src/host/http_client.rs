use crate::contracts::InfraError;
use crate::contracts::InfraResult;
use std::sync::Mutex;
use std::time::{Duration, Instant};

static HTTP_CLIENT: Mutex<Option<reqwest::blocking::Client>> = Mutex::new(None);
static PROXIED_HTTP_CLIENT: Mutex<Option<reqwest::blocking::Client>> = Mutex::new(None);

pub fn shared_http_client() -> InfraResult<reqwest::blocking::Client> {
    cached_http_client(&HTTP_CLIENT, true)
}

pub fn shared_proxied_http_client() -> InfraResult<reqwest::blocking::Client> {
    cached_http_client(&PROXIED_HTTP_CLIENT, false)
}

fn cached_http_client(
    slot: &Mutex<Option<reqwest::blocking::Client>>,
    bypass_proxy: bool,
) -> InfraResult<reqwest::blocking::Client> {
    let mut guard = slot
        .lock()
        .map_err(|_| InfraError::external("failed to acquire shared http client lock"))?;
    if let Some(client) = guard.as_ref() {
        return Ok(client.clone());
    }
    let client = build_http_client_with_proxy(bypass_proxy)?;
    *guard = Some(client.clone());
    Ok(client)
}

#[cfg(test)]
fn build_http_client() -> InfraResult<reqwest::blocking::Client> {
    build_http_client_with_proxy(true)
}

fn build_http_client_with_proxy(bypass_proxy: bool) -> InfraResult<reqwest::blocking::Client> {
    let mut builder = reqwest::blocking::Client::builder();
    if bypass_proxy {
        builder = builder.no_proxy();
    }
    builder
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(10))
        .timeout(None)
        .user_agent(concat!("AssetIWeave/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(InfraError::external)
}

pub fn get_with_redirects(
    client: &reqwest::blocking::Client,
    url: &str,
    headers: reqwest::header::HeaderMap,
    timeout: Duration,
) -> InfraResult<reqwest::blocking::Response> {
    let deadline = Instant::now() + timeout;
    let mut current_url = url::Url::parse(url).map_err(InfraError::external)?;
    let mut current_headers = headers;
    let mut redirects = 0;
    const MAX_REDIRECTS: usize = 5;

    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(InfraError::Timeout("HTTP request timed out".to_string()));
        }

        let response = client
            .get(current_url.as_str())
            .headers(current_headers.clone())
            .timeout(remaining)
            .send()
            .map_err(InfraError::external)?;

        let status = response.status();
        if status == reqwest::StatusCode::NOT_MODIFIED {
            return Ok(response);
        }

        match status {
            reqwest::StatusCode::MOVED_PERMANENTLY
            | reqwest::StatusCode::FOUND
            | reqwest::StatusCode::SEE_OTHER
            | reqwest::StatusCode::TEMPORARY_REDIRECT
            | reqwest::StatusCode::PERMANENT_REDIRECT => {
                redirects += 1;
                if redirects > MAX_REDIRECTS {
                    return Err(InfraError::external("too many redirects (exceeded 5)"));
                }
                let location = response
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .ok_or_else(|| {
                        InfraError::external("redirect response missing Location header")
                    })?
                    .to_str()
                    .map_err(InfraError::external)?;
                current_url = current_url.join(location).map_err(InfraError::external)?;
                current_headers.remove(reqwest::header::AUTHORIZATION);
            }
            _ => return Ok(response),
        }
    }
}

pub const DEFAULT_MAX_TEXT_RESPONSE_BYTES: u64 = 10 * 1024 * 1024;

pub fn read_response_text_with_limit(
    mut response: reqwest::blocking::Response,
    max_bytes: u64,
) -> InfraResult<String> {
    use std::io::Read;
    if let Some(content_length) = response.content_length() {
        if content_length > max_bytes {
            return Err(InfraError::External(format!(
                "HTTP response body size ({content_length} bytes) exceeds maximum limit of {max_bytes} bytes"
            )));
        }
    }
    let mut buffer = Vec::new();
    let mut reader = (&mut response).take(max_bytes + 1);
    reader
        .read_to_end(&mut buffer)
        .map_err(InfraError::external)?;
    if buffer.len() > max_bytes as usize {
        return Err(InfraError::External(format!(
            "HTTP response body exceeded maximum limit of {max_bytes} bytes"
        )));
    }
    String::from_utf8(buffer)
        .map_err(|error| InfraError::External(format!("HTTP response was not valid text: {error}")))
}

pub struct DownloadSpec<'a> {
    pub url: &'a str,
    pub path: &'a std::path::Path,
    pub max_bytes: u64,
    pub expected_size: Option<u64>,
    pub timeout: Duration,
}

pub fn download_to_file(
    client: &reqwest::blocking::Client,
    spec: DownloadSpec<'_>,
    cancelled: &dyn Fn() -> bool,
) -> InfraResult<u64> {
    download_to_file_with_progress(client, spec, cancelled, &|_, _| {})
}

pub fn download_to_file_with_progress(
    client: &reqwest::blocking::Client,
    spec: DownloadSpec<'_>,
    cancelled: &dyn Fn() -> bool,
    progress: &dyn Fn(u64, Option<u64>),
) -> InfraResult<u64> {
    if let Some(expected) = spec.expected_size {
        if expected > spec.max_bytes {
            return Err(InfraError::Validation("artifact_size_invalid".into()));
        }
    }

    let download_closure = || -> InfraResult<u64> {
        let response = get_with_redirects(
            client,
            spec.url,
            reqwest::header::HeaderMap::new(),
            spec.timeout,
        )?;
        let status = response.status();
        if status == reqwest::StatusCode::NOT_FOUND || status == reqwest::StatusCode::GONE {
            return Err(InfraError::NotFound(format!(
                "upstream artifact not found (HTTP {status}): {}",
                spec.url
            )));
        }
        let total_size = response.content_length().or(spec.expected_size);
        let mut response = response.error_for_status().map_err(|err| {
            if err.is_timeout() || err.is_connect() {
                InfraError::Timeout(format!("network error connecting to {}: {err}", spec.url))
            } else if let Some(code) = err.status() {
                if code == reqwest::StatusCode::NOT_FOUND || code == reqwest::StatusCode::GONE {
                    InfraError::NotFound(format!(
                        "upstream artifact not found (HTTP {code}): {}",
                        spec.url
                    ))
                } else {
                    InfraError::External(format!("HTTP error {code}: {err}"))
                }
            } else {
                InfraError::External(format!("network request error: {err}"))
            }
        })?;

        crate::runtime::config::ensure_test_filesystem_mutation_isolated(
            spec.path,
            "download_to_file",
        )?;
        let mut file =
            std::fs::File::create(spec.path).map_err(|e| InfraError::Storage(e.to_string()))?;
        let mut count = 0u64;
        let mut buffer = [0u8; 8192];
        progress(0, total_size);
        loop {
            if cancelled() {
                return Err(InfraError::Cancelled("download cancelled".into()));
            }
            let read = std::io::Read::read(&mut response, &mut buffer).map_err(|err| {
                InfraError::External(format!("network read error during download: {err}"))
            })?;
            if cancelled() {
                return Err(InfraError::Cancelled("download cancelled".into()));
            }
            if read == 0 {
                break;
            }
            count += read as u64;
            if count > spec.max_bytes {
                return Err(InfraError::Validation("artifact_size_invalid".into()));
            }
            std::io::Write::write_all(&mut file, &buffer[..read])
                .map_err(|e| InfraError::Storage(e.to_string()))?;
            progress(count, total_size);
        }

        if let Some(expected) = spec.expected_size {
            if count != expected {
                return Err(InfraError::Validation("artifact_size_invalid".into()));
            }
        }
        std::io::Write::flush(&mut file).map_err(|e| InfraError::Storage(e.to_string()))?;
        Ok(count)
    };

    let result = download_closure();
    if result.is_err() {
        let _ = std::fs::remove_file(spec.path);
    }
    result
}

#[cfg(test)]
#[path = "http_client_tests.rs"]
mod tests;
