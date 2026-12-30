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

#[cfg(test)]
#[path = "http_client_tests.rs"]
mod tests;
