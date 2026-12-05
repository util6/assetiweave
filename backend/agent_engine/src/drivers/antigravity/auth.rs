//! Antigravity sign-in state machine, sign-out safety, and lifecycle semantics.
//!
//! The same controller is shared by every client of one instance. A sign-in started by one
//! client is visible to the others only as a busy hint, and a `/logout` prompt is honored only
//! when a human initiated it.

use std::{
    path::PathBuf,
    sync::{Mutex, MutexGuard},
};

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

use agent_contracts::ProviderError;
use url::Url;

use super::{
    auth_url::{
        login_response, parse_authorization_url, validate_callback_url,
        AntigravityAuthorizationUrl, AntigravityRedirectKind,
    },
    profile::{remove_saved_sign_in, AntigravityProfile},
};

/// Maximum lifetime of one sign-in flow.
pub const ANTIGRAVITY_AUTH_FLOW_TTL: Duration = Duration::minutes(5);

const SIGN_IN_MESSAGE: &str = "Sign in with Google to use Antigravity.";

/// Observable sign-in phase.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AntigravityAuthPhase {
    Idle,
    Starting,
    Waiting,
    Verifying,
    Succeeded,
    Failed,
    Cancelled,
}

impl AntigravityAuthPhase {
    /// Returns true while the flow is doing work that another client must not duplicate.
    pub const fn is_busy(self) -> bool {
        matches!(self, Self::Starting | Self::Waiting | Self::Verifying)
    }
}

/// Snapshot of an instance's current sign-in state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AntigravityAuthState {
    pub phase: AntigravityAuthPhase,
    pub flow_id: Option<String>,
    pub authorization_url: Option<String>,
    pub expires_at: Option<DateTime<Utc>>,
    pub message: Option<String>,
    pub code_login: bool,
}

impl AntigravityAuthState {
    /// Returns the idle state.
    pub fn idle() -> Self {
        Self {
            phase: AntigravityAuthPhase::Idle,
            flow_id: None,
            authorization_url: None,
            expires_at: None,
            message: None,
            code_login: false,
        }
    }

    /// Returns true once Google sign-in completed.
    pub fn is_succeeded(&self) -> bool {
        self.phase == AntigravityAuthPhase::Succeeded
    }
}

#[derive(Debug)]
struct AuthFlow {
    id: String,
    owner: String,
    expires_at: DateTime<Utc>,
    pending: Option<AntigravityAuthorizationUrl>,
    callback_sent: bool,
    code_login: bool,
    state: AntigravityAuthState,
}

#[derive(Debug, Default)]
struct AuthInner {
    active: Option<AuthFlow>,
    last: Option<AntigravityAuthState>,
}

fn setup_error(message: impl Into<String>) -> ProviderError {
    ProviderError::Other {
        message: message.into(),
        retryable: false,
    }
}

fn lock(inner: &Mutex<AuthInner>) -> MutexGuard<'_, AuthInner> {
    inner
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Concurrent-safe sign-in controller for one Antigravity instance.
#[derive(Debug, Default)]
pub struct AntigravityAuthController {
    inner: Mutex<AuthInner>,
}

impl AntigravityAuthController {
    /// Creates an idle controller.
    pub fn new() -> Self {
        Self::default()
    }

    fn snapshot_of(flow: &AuthFlow) -> AntigravityAuthState {
        flow.state.clone()
    }

    fn current_locked(inner: &AuthInner, owner: &str) -> AntigravityAuthState {
        match &inner.active {
            Some(flow) if flow.owner == owner => Self::snapshot_of(flow),
            Some(flow) => {
                let mut state = Self::snapshot_of(flow);
                state.flow_id = None;
                state.authorization_url = None;
                state.expires_at = None;
                if state.phase.is_busy() {
                    state.message = Some("Sign-in is in progress in another client.".to_string());
                }
                state
            }
            None => inner
                .last
                .clone()
                .unwrap_or_else(AntigravityAuthState::idle),
        }
    }

    /// Returns the latest state visible to `owner_session_id`.
    pub fn state_for(&self, owner_session_id: &str) -> AntigravityAuthState {
        let inner = lock(&self.inner);
        Self::current_locked(&inner, owner_session_id)
    }

    /// Starts a sign-in flow, or returns the flow already running for this owner.
    pub fn start(
        &self,
        owner_session_id: &str,
        now: DateTime<Utc>,
        uses_browser: bool,
    ) -> Result<AntigravityAuthState, ProviderError> {
        let mut inner = lock(&self.inner);
        if let Some(active) = inner.active.as_ref() {
            if active.owner == owner_session_id {
                return Ok(Self::snapshot_of(active));
            }
            return Err(setup_error("Antigravity setup is already in progress."));
        }
        let flow_id = uuid::Uuid::new_v4().to_string();
        let expires_at = now + ANTIGRAVITY_AUTH_FLOW_TTL;
        let state = AntigravityAuthState {
            phase: AntigravityAuthPhase::Starting,
            flow_id: Some(flow_id.clone()),
            authorization_url: None,
            expires_at: Some(expires_at),
            message: Some(if uses_browser {
                "Starting Google sign-in.".to_string()
            } else {
                "Checking credentials.".to_string()
            }),
            code_login: false,
        };
        inner.active = Some(AuthFlow {
            id: flow_id,
            owner: owner_session_id.to_string(),
            expires_at,
            pending: None,
            callback_sent: false,
            code_login: false,
            state: state.clone(),
        });
        Ok(state)
    }

    /// Records the Google authorization URL reported by the login process.
    pub fn accept_authorization_url(
        &self,
        authorization_url: &str,
        kind: AntigravityRedirectKind,
    ) -> Result<AntigravityAuthState, ProviderError> {
        let authorization = parse_authorization_url(authorization_url, kind)?;
        let mut inner = lock(&self.inner);
        let flow = inner
            .active
            .as_mut()
            .ok_or_else(|| setup_error("No Antigravity sign-in is active."))?;
        if let Some(pending) = flow.pending.as_ref() {
            if pending.authorization_url == authorization.authorization_url {
                return Ok(Self::snapshot_of(flow));
            }
            return Err(ProviderError::Protocol {
                operation: "antigravity-auth".to_string(),
                message: "Antigravity started more than one Google sign-in request.".to_string(),
                retryable: false,
            });
        }
        flow.code_login = kind == AntigravityRedirectKind::Code;
        flow.pending = Some(authorization.clone());
        flow.state.phase = AntigravityAuthPhase::Waiting;
        flow.state.authorization_url = Some(authorization.authorization_url);
        flow.state.code_login = flow.code_login;
        flow.state.message = Some(match kind {
            AntigravityRedirectKind::Loopback => {
                "Open the Google sign-in link. If you are remote, paste the redirect URL here."
                    .to_string()
            }
            AntigravityRedirectKind::Code => {
                "Open the Google sign-in link, then paste the code from the Antigravity page here."
                    .to_string()
            }
        });
        Ok(Self::snapshot_of(flow))
    }

    fn require_flow<'a>(
        inner: &'a mut AuthInner,
        owner_session_id: &str,
        flow_id: &str,
        now: DateTime<Utc>,
    ) -> Result<&'a mut AuthFlow, ProviderError> {
        let flow = inner
            .active
            .as_mut()
            .filter(|flow| flow.id == flow_id && flow.owner == owner_session_id)
            .ok_or_else(|| setup_error("This sign-in is no longer active in this client."))?;
        if now >= flow.expires_at {
            flow.state.phase = AntigravityAuthPhase::Failed;
            flow.state.authorization_url = None;
            flow.state.expires_at = None;
            flow.state.message = Some("Google sign-in expired. Start sign-in again.".to_string());
            return Err(setup_error("Google sign-in expired. Start sign-in again."));
        }
        Ok(flow)
    }

    /// Validates a pasted redirect URL and marks the flow as verifying.
    ///
    /// Returns the URL that must be forwarded to the runtime's loopback listener.
    pub fn complete_callback(
        &self,
        owner_session_id: &str,
        flow_id: &str,
        callback_url: &str,
        now: DateTime<Utc>,
    ) -> Result<Url, ProviderError> {
        let mut inner = lock(&self.inner);
        let flow = Self::require_flow(&mut inner, owner_session_id, flow_id, now)?;
        if flow.callback_sent {
            return Err(setup_error(
                "The sign-in response was already sent. Wait for Google to finish.",
            ));
        }
        let pending = flow.pending.clone().ok_or_else(|| {
            setup_error("Wait for the Google sign-in link before you send a redirect URL.")
        })?;
        let callback = validate_callback_url(&pending, callback_url)?;
        flow.callback_sent = true;
        flow.state.phase = AntigravityAuthPhase::Verifying;
        flow.state.authorization_url = None;
        flow.state.message = Some("Waiting for Google to finish sign-in.".to_string());
        Ok(callback)
    }

    /// Validates a pasted authorization code and marks the flow as verifying.
    pub fn respond_code(
        &self,
        owner_session_id: &str,
        flow_id: &str,
        response: &str,
        now: DateTime<Utc>,
    ) -> Result<String, ProviderError> {
        let mut inner = lock(&self.inner);
        let flow = Self::require_flow(&mut inner, owner_session_id, flow_id, now)?;
        if flow.callback_sent {
            return Err(setup_error(
                "The sign-in response was already sent. Wait for Google to finish.",
            ));
        }
        let pending = flow.pending.clone().ok_or_else(|| {
            setup_error("Wait for the Google sign-in link before you send a code.")
        })?;
        if !flow.code_login {
            return Err(setup_error(
                "Paste the complete redirect URL from the Google sign-in page.",
            ));
        }
        let value = login_response(&pending, response).ok_or_else(|| {
            setup_error("Paste the code from the Antigravity page, or that page's full URL.")
        })?;
        flow.callback_sent = true;
        flow.state.phase = AntigravityAuthPhase::Verifying;
        flow.state.authorization_url = None;
        flow.state.message = Some("Waiting for Google to finish sign-in.".to_string());
        Ok(value)
    }

    /// Marks the flow as succeeded after the runtime stored the sign-in.
    pub fn finish_success(&self) -> AntigravityAuthState {
        let mut inner = lock(&self.inner);
        let Some(flow) = inner.active.take() else {
            return inner
                .last
                .clone()
                .unwrap_or_else(AntigravityAuthState::idle);
        };
        let state = AntigravityAuthState {
            phase: AntigravityAuthPhase::Succeeded,
            flow_id: Some(flow.id),
            authorization_url: None,
            expires_at: None,
            message: Some("Signed in with Google.".to_string()),
            code_login: flow.code_login,
        };
        inner.last = Some(state.clone());
        state
    }

    /// Marks the active flow as failed.
    pub fn finish_failure(&self, message: impl Into<String>) -> AntigravityAuthState {
        let mut inner = lock(&self.inner);
        let Some(flow) = inner.active.take() else {
            return inner
                .last
                .clone()
                .unwrap_or_else(AntigravityAuthState::idle);
        };
        let state = AntigravityAuthState {
            phase: AntigravityAuthPhase::Failed,
            flow_id: Some(flow.id),
            authorization_url: None,
            expires_at: None,
            message: Some(message.into()),
            code_login: flow.code_login,
        };
        inner.last = Some(state.clone());
        state
    }

    /// Cancels an active flow.
    pub fn cancel(
        &self,
        owner_session_id: &str,
        flow_id: &str,
        now: DateTime<Utc>,
    ) -> Result<AntigravityAuthState, ProviderError> {
        let mut inner = lock(&self.inner);
        Self::require_flow(&mut inner, owner_session_id, flow_id, now)?;
        let flow = inner.active.take().expect("required flow exists");
        let state = AntigravityAuthState {
            phase: AntigravityAuthPhase::Cancelled,
            flow_id: Some(flow.id),
            authorization_url: None,
            expires_at: None,
            message: Some("Google sign-in was cancelled.".to_string()),
            code_login: flow.code_login,
        };
        inner.last = Some(state.clone());
        Ok(state)
    }

    /// Clears account metadata after a sign-out or auth-required signal.
    pub fn clear_account_metadata(&self) -> AntigravityAuthState {
        let mut inner = lock(&self.inner);
        inner.active = None;
        let state = AntigravityAuthState {
            phase: AntigravityAuthPhase::Idle,
            message: Some(SIGN_IN_MESSAGE.to_string()),
            ..AntigravityAuthState::idle()
        };
        inner.last = Some(state.clone());
        state
    }

    /// Clears a stale failed/cancelled state when a session elsewhere signed in.
    pub fn on_signed_in_elsewhere(&self) {
        let mut inner = lock(&self.inner);
        if inner.active.is_none()
            && inner.last.as_ref().is_some_and(|state| {
                matches!(
                    state.phase,
                    AntigravityAuthPhase::Failed | AntigravityAuthPhase::Cancelled
                )
            })
        {
            inner.last = None;
        }
    }
}

/// Who initiated a control command.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AntigravityCommandOrigin {
    /// A control submitted directly by the signed-in user.
    Human,
    /// A model response or turn content.
    Agent,
    /// A background scheduler or automatic task.
    BackgroundTask,
}

/// Returns true when `text` is Antigravity's native `/logout` prompt.
pub fn is_native_logout_prompt(text: &str, has_attachments: bool) -> bool {
    !has_attachments && text.trim() == "/logout"
}

/// Rejects a sign-out command unless a human initiated it.
///
/// Prompt injection or automated background work can produce `/logout` text; honoring it would
/// let untrusted content destroy a saved Google sign-in.
pub fn authorize_sign_out(origin: AntigravityCommandOrigin) -> Result<(), ProviderError> {
    if origin == AntigravityCommandOrigin::Human {
        Ok(())
    } else {
        Err(ProviderError::Validation {
            message: "Only a user-initiated action may sign out of Antigravity.".to_string(),
        })
    }
}

/// Guards a native prompt against non-human `/logout` injection.
pub fn guard_native_prompt(
    origin: AntigravityCommandOrigin,
    text: &str,
    has_attachments: bool,
) -> Result<(), ProviderError> {
    if is_native_logout_prompt(text, has_attachments) {
        authorize_sign_out(origin)
    } else {
        Ok(())
    }
}

/// Outcome of disabling or signing out an instance.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AntigravityLifecycleOutcome {
    pub stopped_sessions: usize,
    pub removed_sign_in_files: Vec<PathBuf>,
    pub credentials_retained: bool,
}

/// Stops every session of the instance while preserving its saved sign-in.
pub fn disable_instance(stop_sessions: impl FnOnce() -> usize) -> AntigravityLifecycleOutcome {
    AntigravityLifecycleOutcome {
        stopped_sessions: stop_sessions(),
        removed_sign_in_files: Vec::new(),
        credentials_retained: true,
    }
}

/// Stops every session and deletes only the saved sign-in files.
///
/// Conversation databases, translations, and project files remain untouched.
pub fn sign_out_instance(
    profile: &AntigravityProfile,
    stop_sessions: impl FnOnce() -> usize,
) -> Result<AntigravityLifecycleOutcome, ProviderError> {
    let stopped_sessions = stop_sessions();
    let removed_sign_in_files = remove_saved_sign_in(profile)?;
    Ok(AntigravityLifecycleOutcome {
        stopped_sessions,
        removed_sign_in_files,
        credentials_retained: false,
    })
}

#[cfg(test)]
#[path = "auth_tests.rs"]
mod tests;
