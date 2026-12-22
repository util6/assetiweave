//! `LocalWebBridge` HTTP 服务（#410）。
//!
//! 红线：
//!   * 只绑定 `127.0.0.1`，绝不 `0.0.0.0`；
//!   * 只在常驻桌面宿主（`RuntimeRole::ResidentHost`）由 bootstrap 启动，
//!     短命 `Cli` 进程与启动自检不抢占端口；
//!   * 端口被占用时**不崩溃**，只在桥接状态快照里记录端口冲突诊断；
//!   * 所有路由 100% 经 `WebBridgeService` 编排。

use super::pairing::BridgeAuthError;
use super::protocol::{
    envelope_err, envelope_ok, HelloRequest, HelloResponse, IngestRequest, PairRequest,
    PollRequest, TaskResultRequest, BRIDGE_PROTOCOL_VERSION, BRIDGE_SERVER_VERSION,
};
use super::service::WebBridgeService;
use crate::backend::infrastructure::runtime::KernelRuntime;
use crate::backend::infrastructure::web_bridge::BridgeListenerStatus;
use crate::backend::store::WebCompanionPairing;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::Router;
use serde_json::Value;
use std::sync::Arc;

/// 默认回环端口。
pub const DEFAULT_BRIDGE_PORT: u16 = 47329;
/// 绑定地址常量：只允许回环。
const LOOPBACK: &str = "127.0.0.1";

/// 从应用设置解析桥接端口；未配置时回落到默认端口。
pub fn configured_bridge_port(kernel: &KernelRuntime) -> u16 {
    let settings = kernel.app_settings_value();
    let candidate = settings
        .get("web_bridge")
        .and_then(|value| value.get("port"))
        .or_else(|| {
            settings
                .get("webBridge")
                .and_then(|value| value.get("port"))
        });
    candidate
        .and_then(Value::as_u64)
        .and_then(|value| u16::try_from(value).ok())
        .filter(|value| *value != 0)
        .unwrap_or(DEFAULT_BRIDGE_PORT)
}

/// 按应用设置启动桥接服务。
pub async fn start_local_web_bridge(service: Arc<WebBridgeService>) {
    service.web_bridge.state().set_resident_active(true);
    let port = configured_bridge_port(&service.kernel);
    start_local_web_bridge_on_port(service, port).await;
}

/// 在显式端口上启动桥接服务；端口冲突只记录诊断，不崩溃。
pub async fn start_local_web_bridge_on_port(service: Arc<WebBridgeService>, port: u16) {
    let state = service.web_bridge.state();
    if let Some(previous) = state.replace_listener_shutdown(None) {
        let _ = previous.send(());
        tokio::task::yield_now().await;
    }
    match tokio::net::TcpListener::bind((LOOPBACK, port)).await {
        Ok(listener) => {
            let bound_port = listener
                .local_addr()
                .map(|addr| addr.port())
                .unwrap_or(port);
            let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel();
            state.replace_listener_shutdown(Some(shutdown_tx));
            state.set_listener_status(BridgeListenerStatus {
                running: true,
                port: bound_port,
                diagnostic: None,
            });
            let router = build_router(Arc::clone(&service));
            tokio::spawn(async move {
                let server = axum::serve(listener, router).with_graceful_shutdown(async move {
                    let _ = shutdown_rx.await;
                });
                if let Err(error) = server.await {
                    tracing::warn!(
                        action = "web_bridge.listener.stopped",
                        error = %error,
                        "local web bridge listener stopped"
                    );
                }
            });
        }
        Err(error) => {
            state.set_listener_status(BridgeListenerStatus {
                running: false,
                port,
                diagnostic: Some(format!(
                    "local web bridge could not bind {LOOPBACK}:{port}: {error}"
                )),
            });
            tracing::warn!(
                action = "web_bridge.listener.port_conflict",
                port,
                error = %error,
                "local web bridge port is unavailable; the desktop host keeps running"
            );
        }
    }
}

impl WebBridgeService {
    /// 修改本地网页桥接端口：持久化设置并立即在常驻宿主热重绑监听端口（#412）。
    pub async fn set_local_web_bridge_port(
        &self,
        port: u16,
    ) -> crate::backend::application::AppResult<super::pairing::WebBridgeStatusView> {
        if port < 1024 {
            return Err(crate::backend::application::AppError::Validation(
                "local web bridge port must be between 1024 and 65535".to_string(),
            ));
        }
        let home = self.kernel.config().home_dir.clone();
        let mut file =
            crate::backend::application::system::settings_persistence::get_app_settings_with_home_sqlx(
                self.kernel.pool(),
                Some(&home),
            )
            .await?;
        let root = file.settings.as_object_mut().ok_or_else(|| {
            crate::backend::application::AppError::Validation(
                "settings document must be a JSON object".to_string(),
            )
        })?;
        root.remove("web_bridge");
        let entry = root
            .entry("webBridge".to_string())
            .or_insert_with(|| serde_json::json!({}));
        if !entry.is_object() {
            *entry = serde_json::json!({});
        }
        if let Some(obj) = entry.as_object_mut() {
            obj.insert("port".to_string(), serde_json::json!(port));
        }
        let saved = crate::backend::application::system::settings_persistence::save_app_settings_with_revision_and_home_sqlx(
            self.kernel.pool(),
            file.settings,
            Some(&home),
        )
        .await?;
        self.kernel.update_app_settings_value(saved.settings);

        if self.web_bridge.state().is_resident_active()
            || self.web_bridge.state().listener_status().port != 0
        {
            start_local_web_bridge_on_port(Arc::new(self.clone()), port).await;
        }
        self.local_web_bridge_status().await
    }
}

/// 构造 `/v1/*` 路由表。
pub fn build_router(service: Arc<WebBridgeService>) -> Router {
    Router::new()
        .route("/v1/hello", post(handle_hello))
        .route("/v1/pair", post(handle_pair))
        .route("/v1/ext/poll", post(handle_poll))
        .route("/v1/ext/ingest", post(handle_ingest))
        .route("/v1/ext/tasks/{task_id}/result", post(handle_task_result))
        .with_state(service)
}

fn json_response(status: StatusCode, value: Value) -> Response {
    (
        status,
        [(header::CONTENT_TYPE, "application/json")],
        value.to_string(),
    )
        .into_response()
}

fn error_response(status: StatusCode, code: &str, message: impl Into<String>) -> Response {
    json_response(status, envelope_err(code, message))
}

fn parse_body<T: serde::de::DeserializeOwned>(body: &Bytes) -> Result<T, Box<Response>> {
    serde_json::from_slice::<T>(body).map_err(|error| {
        Box::new(error_response(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            format!("request body is not valid JSON: {error}"),
        ))
    })
}

fn bearer_token(headers: &HeaderMap) -> Option<String> {
    headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn origin_header(headers: &HeaderMap) -> Option<String> {
    headers
        .get(header::ORIGIN)?
        .to_str()
        .ok()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn auth_error_response(error: BridgeAuthError) -> Response {
    let status = match error {
        BridgeAuthError::Unauthorized(_) => StatusCode::UNAUTHORIZED,
        BridgeAuthError::Forbidden(_) => StatusCode::FORBIDDEN,
    };
    error_response(status, error.code(), error.message())
}

fn app_error_response(error: crate::backend::application::AppError) -> Response {
    use crate::backend::application::AppError;
    let (status, code) = match &error {
        AppError::Validation(_) => (StatusCode::BAD_REQUEST, "validation_failed"),
        AppError::NotFound(_) => (StatusCode::NOT_FOUND, "not_found"),
        AppError::Conflict(_) => (StatusCode::CONFLICT, "conflict"),
        _ => (StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    };
    error_response(status, code, error.to_string())
}

async fn authenticate_request(
    service: &WebBridgeService,
    headers: &HeaderMap,
) -> Result<WebCompanionPairing, Box<Response>> {
    service
        .authenticate_web_companion(
            bearer_token(headers).as_deref(),
            origin_header(headers).as_deref(),
        )
        .await
        .map_err(|error| Box::new(auth_error_response(error)))
}

async fn handle_hello(
    State(service): State<Arc<WebBridgeService>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let request: HelloRequest = match parse_body(&body) {
        Ok(value) => value,
        Err(response) => return *response,
    };
    if request.client != "web-companion" {
        return error_response(
            StatusCode::BAD_REQUEST,
            "unsupported_client",
            "client must be `web-companion`",
        );
    }
    if request.protocol_version != BRIDGE_PROTOCOL_VERSION {
        return error_response(
            StatusCode::BAD_REQUEST,
            "unsupported_protocol_version",
            format!("protocol_version must be {BRIDGE_PROTOCOL_VERSION}"),
        );
    }
    let paired = authenticate_request(&service, &headers).await.is_ok();
    json_response(
        StatusCode::OK,
        envelope_ok(HelloResponse {
            server_id: service.local_web_bridge_server_id(),
            server_version: BRIDGE_SERVER_VERSION.to_string(),
            protocol_version: BRIDGE_PROTOCOL_VERSION,
            paired,
        }),
    )
}

async fn handle_pair(
    State(service): State<Arc<WebBridgeService>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let request: PairRequest = match parse_body(&body) {
        Ok(value) => value,
        Err(response) => return *response,
    };
    let Some(origin) = origin_header(&headers) else {
        return error_response(StatusCode::FORBIDDEN, "forbidden", "missing origin header");
    };
    match service.pair_web_companion(&request, &origin).await {
        Ok(response) => json_response(StatusCode::OK, envelope_ok(response)),
        Err(error) => auth_error_response(error),
    }
}

async fn handle_poll(
    State(service): State<Arc<WebBridgeService>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let request: PollRequest = match parse_body(&body) {
        Ok(value) => value,
        Err(response) => return *response,
    };
    if let Err(response) = authenticate_request(&service, &headers).await {
        return *response;
    }
    match service.poll_web_companion(&request).await {
        Ok(Some(response)) => json_response(StatusCode::OK, envelope_ok(response)),
        Ok(None) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => app_error_response(error),
    }
}

async fn handle_ingest(
    State(service): State<Arc<WebBridgeService>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let request: IngestRequest = match parse_body(&body) {
        Ok(value) => value,
        Err(response) => return *response,
    };
    if let Err(response) = authenticate_request(&service, &headers).await {
        return *response;
    }
    match service.ingest_web_companion_sessions(&request).await {
        Ok(response) => json_response(StatusCode::OK, envelope_ok(response)),
        Err(error) => app_error_response(error),
    }
}

async fn handle_task_result(
    State(service): State<Arc<WebBridgeService>>,
    Path(task_id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let request: TaskResultRequest = match parse_body(&body) {
        Ok(value) => value,
        Err(response) => return *response,
    };
    if let Err(response) = authenticate_request(&service, &headers).await {
        return *response;
    }
    match service.settle_web_companion_task(&task_id, request) {
        Ok(response) => json_response(StatusCode::OK, envelope_ok(response)),
        Err(error) => app_error_response(error),
    }
}
