//! First-party Antigravity ACP flavor driver.
//!
//! Owns per-instance SHA-256 isolation, profile and credential lifecycle, managed runtime leases,
//! OAuth sign-in, subagent observation, quota classification, and the live session adapter. The
//! module is database-free and depends only on `agent_contracts` plus a thin ACP transport seam.

pub mod acp_flavor;
pub mod auth;
pub mod auth_url;
pub mod config;
pub mod driver;
pub mod ephemeral_sandbox;
pub mod installation;
pub mod live;
pub mod overlay;
pub mod platform;
pub mod profile;
pub mod projection;
pub mod session;
pub mod spawn;
pub mod storage;
pub mod subagent;
pub mod usage;
pub mod usage_limit;

pub use self::{
    acp_flavor::{
        capabilities_for_version, client_info, models_from_session, runtime_modes,
        ANTIGRAVITY_DEFAULT_MODEL, OPEN_MODEL_ACCESS_RELEASE, PROMPT_STEERING_RELEASE,
    },
    auth::{
        authorize_sign_out, guard_native_prompt, is_native_logout_prompt, sign_out_instance,
        AntigravityAuthController, AntigravityAuthPhase, AntigravityAuthState,
        AntigravityCommandOrigin, AntigravityLifecycleOutcome,
    },
    auth_url::{AntigravityAuthorizationUrl, AntigravityRedirectKind},
    config::{AntigravityAuthConfig, AntigravityAuthMethod},
    driver::{AntigravityDriver, AntigravityTransportFactory},
    ephemeral_sandbox::{DisposableAntigravitySandbox, SandboxedAntigravitySession},
    installation::{AntigravityExecutable, AntigravityInstallation, AntigravityRuntimeLease},
    live::AgyAcpTransportFactory,
    overlay::{materialize_antigravity_overlay, AntigravityOverlayError},
    platform::AntigravityPlatform,
    profile::{has_saved_sign_in, prepare_profile, AntigravityProfile},
    projection::AntigravityTurnProjector,
    session::{
        prompt_blocks, AntigravityNativeSession, AntigravitySession, AntigravitySessionOptions,
        AntigravityTransport, AntigravityUpdateSink,
    },
    spawn::{
        build_launch_plan, AntigravityLaunchPlan, AntigravityResumeMode, ANTIGRAVITY_APP_DATA_DIR,
        ANTIGRAVITY_RESUME_MODE,
    },
    storage::{
        instance_storage_key, native_gemini_home, resolve_instance_directories,
        AntigravityInstanceDirectories,
    },
    subagent::{
        subagent_batch, subagent_identifier, subagent_launches, AntigravityChildLaunch,
        AntigravitySubagentBatch, MAX_SWARM_ADD_LAUNCHES,
    },
    usage::{AntigravityUsageReader, AntigravityUsageTransport},
    usage_limit::{classify_failure, reset_timestamp},
};
