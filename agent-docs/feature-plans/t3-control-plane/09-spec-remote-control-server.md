## Problem Statement

完成 S07 与 S08 后，AssetIWeave 在桌面本机已经拥有完整的 T3 风格多账号控制面，但仍无法实现用户在蓝图中最核心的跨设备场景——“在电脑前发起长任务，离开工位后用手机或另一台设备的浏览器随时查看进度、审批工具调用、发现额度耗尽直接远程切号续跑”：

1. **缺少与桌面完全同构的无头网络传输壳**：目前只有桌面进程内的 Tauri IPC 通道，手机端或远端浏览器无法连接控制面。
2. **远程接入存在极高的安全风险**：控制面拥有本地文件系统、Git 与多个高权限编码 Agent 的执行权，若缺少严格的环境身份校验、一次性安全配对、设备令牌管理、HTTPS 防降级拦截与权限天花板约束，将带来严重安全隐患。
3. **缺少纯无头后台服务器模式**：用户有时希望在常开的 Mac mini 或远程开发机上仅以轻量后台进程运行控制面供手机/笔记本连接，而不必启动完整桌面 GUI 窗口。

## Solution

新建独立 Crate **`remote-control`**（全仓**唯一**引入 `axum` HTTP + WebSocket 的模块），1:1 复刻 T3 Code 的远程环境架构（`04_environment-auth.md` 与 `05_remote.md`），并在桌面端与原生 CLI 中按需挂载：

- **独占 `axum` HTTP + WebSocket 无头控制面**：仅在 `remote-control` 中引入 `axum` 与 `tower`，将 `agent_providers` 与 `agent_orchestrator` 的全部命令、快照查询与带 `sequence` 的有序事件流暴露为标准认证 HTTP + WebSocket 接口，**核心业务零重复**。
- **建立 `control_plane.sqlite` Migration M003（身份与配对鉴权表）**：持久化跨重启不变的本机 `environment_identity`、一次性限时配对链接（`auth_pairing_links`，配对密钥通过 URL fragment 传递防服务端日志泄露）、以及已配对设备与会话令牌哈希（`auth_sessions` / `auth_connect_devices`），支持随时在桌面端查看和一键吊销任意远程设备。
- **落实 T3 Code 核心安全红线**：路由仅作为不可信提示（连接前必先校验目标环境 ID，绝不将不可达远端静默回退到 `localhost`，严禁 HTTPS 配对的令牌降级至明文 HTTP）；支持局域网直连、Tailscale 地址自动发现与可插拔远程中继端点配置；默认关闭监听（零暴露），仅在用户显式启用远程控制时启动服务。
- **解锁原生 CLI 无头服务模式（`aiwc serve`）**：在 `backend/cli` 中新增 `serve` 子命令，直接以 In-Process 方式拉起 `agent_providers` + `agent_orchestrator` + `remote-control`，无需 Tauri 桌面窗口即可在任意常开主机上提供完整远程控制面。

## User Stories

1. 作为希望离开电脑后仍能掌控 Agent 进度的开发者，我希望在 AssetIWeave 桌面设置中一键开启“远程控制”，生成包含局域网或 Tailscale 地址的一次性配对链接/二维码，以便手机扫码即可安全接入。
2. 作为高度重视本地代码安全的开发者，我希望远程控制默认完全关闭、不监听任何网络端口；开启后所有 HTTP 与 WebSocket 请求都必须携带有效已配对设备令牌，未授权访问一律拒绝。
3. 作为需要管理多个已连接设备的用户，我希望能够查看当前所有已配对手机/浏览器设备的名称、最后活跃时间与接入方式，并可随时一键吊销某个丢失或不再使用的设备令牌。
4. 作为在外出和办公室之间切换网络的用户，我希望连接中断后重连时，客户端凭借 `lastSequence` 自动向 `remote-control` 拉取断线期间错过的增量事件帧，确保手机端进度与桌面端 100% 一致不漏消息。
5. 作为使用 HTTPS 或 Tailscale 访问的用户，我希望系统严格禁止将通过安全通道配对的令牌降级发送到明文 HTTP 地址，且在远端不可达时绝不静默回退到客户端自己的 `localhost`，以便杜绝凭证泄露与误操作。
6. 作为在安全通道里担心密钥泄露的用户，我希望生成托管配对链接时将配对密钥放在 URL fragment 而非查询参数中，以便中间代理或服务器访问日志永远记录不到配对密钥。
7. 作为在家里常开 Mac mini 或远程 Linux 主机上跑任务的开发者，我希望在终端运行 `aiwc serve` 就能以无头守护模式启动完整的多账号控制面与远程 WS 服务，无需打开图形桌面应用。
8. 作为希望严格控制客户端权限的用户，我希望远程配对时支持设置访问权限档位（例如只读观察 vs 可审批/发消息 vs 完整管理 Provider），以便按场景最小化授权。
9. 作为希望桌面端与移动端零功能差异的用户，我希望远程 WS 协议与本地 Tauri IPC 传输完全相同的 `agent_contracts` 命令与事件契约，以便手机端同样支持查看多账号额度、处理权限审批、打断任务与切换账号实例。
10. 作为负责全仓架构整洁的维护者，我希望整个 Rust Workspace 中只有 `remote-control` 这一个 Crate 引入 `axum` 和 WebSocket 依赖，其他五个 Crate 保持 100% 纯净无 Web 框架污染。

## Implementation Decisions

### 1. 严格依赖隔离（`axum` 仅限 `remote-control`）
- `backend/remote-control` 为全仓唯一引入 `axum`、`tower-http` 等 HTTP/WebSocket 服务依赖的 Crate；仅作为薄网络适配层直接委托调用 `ProviderService` 与 `OrchestratorService`，绝不在路由层重复任何业务状态机逻辑。
- `agent_contracts`、`agent_engine`、`agent_providers`、`agent_orchestrator` 与 `asset_core` 严禁依赖 `remote-control` 或任何 HTTP/WS 服务器框架。

### 2. `control_plane.sqlite` Migration M003（对标 T3 `020_AuthAccessManagement`）
- 由 `remote-control` 拥有 Migration M003，新增四张表：
  - `environment_identity`：原子初始化并持久化唯一稳定的本机 `environment_id` 与显示名（并发初始化安全，不随临时目录清理丢失）。
  - `auth_pairing_links`：一次性/限时配对记录（令牌哈希、权限上限、过期时间、消费标记）。
  - `auth_sessions`：已签发设备会话令牌哈希、权限作用域、安全通道标记（是否 HTTPS 配对）、过期与吊销状态。
  - `auth_connect_devices`：已连接设备元数据（设备名、平台、信任路由集、最后活跃时间）。

### 3. HTTP + WebSocket 协议与安全机制（对标 T3 `04_environment-auth.md` / `05_remote.md`）
- **握手与认证**：WebSocket 连接建立前执行令牌校验与能力协商（协议版本与支持能力声明，确保老客户端与新服务端平滑兼容）；Socket 认证通过不等于放行全部管理接口，按会话权限作用域逐方法鉴权（例如限制只读会话不得修改 Provider 凭据或触发 `/logout`）。
- **帧语义**：支持标准 RPC Command 请求/响应（透传 `CommandId` 幂等语义）、按 `thread_id` 或全局订阅带 `sequence` 序号的 `OrderedEventEnvelope` 流、心跳保活与基于 `since_sequence` 的断线补帧接口。
- **路由与安全边界**：配对 URL 采用 `target` 在 query、pairing secret 在 fragment 的安全格式；内置 Tailscale 本地状态只读探测以辅助生成直达地址；默认只绑定显式配置的监听地址，远程功能关闭时不占用端口。

### 4. 宿主集成（`desktop` 与 `backend/cli`）
- 桌面端在后台 Tokio Runtime 按配置开关启停 `remote-control` 服务，并在设置页提供简单的开关、配对链接生成与设备吊销 Tauri 命令；
- `backend/cli` 新增 `aiwc serve` 子命令，直接组合 `agent_providers` + `agent_orchestrator` + `remote-control` 运行无头控制面，支持 `--host`、`--port`、环境变量配置与优雅信号退出（`SIGINT`/`SIGTERM`）。

## Testing Decisions

- **什么构成好测试**：测试真实 HTTP 与 WebSocket 黑盒行为——包括未授权拒绝、一次性配对码换取设备令牌及二次重放拦截、权限作用域越权拒绝、HTTPS 降级拦截、环境 ID 跨重启稳定性、WS 发送 Command 触发真实状态变更并收到有序事件推送、模拟断线后按 `since_sequence` 精确补齐缺失帧、设备吊销后活跃 WS 立即断开、以及 `aiwc serve` 优雅启动与退出。
- **测试接缝（Testing Seams）**：
  - **最高层真实 `axum` 随机端口 HTTP + WebSocket 集成接缝**：绑定 `127.0.0.1:0` 拉起真实 `remote-control` 服务器，对接临时文件 `control_plane.sqlite`（运行 M001～M003）与最高层内存 `ProviderAdapter` 替身，用真实 HTTP/WS 客户端跑完整黑盒协议测试；
  - **CLI 冒烟接缝**：通过 `backend/cli` 测试验证 `aiwc serve` 启动探活与信号优雅停止。
- **待测模块**：`remote-control` 的 M003 迁移、鉴权与配对服务、HTTP/WS 协议路由与补帧流、以及 `backend/cli` `serve` 命令。
- **仓库先例（Prior Art）**：对标 T3 Code 的 `http.test.ts` / `ws.test.ts` / `AuthSessions` 协议集成测试范式与本仓库 `*_tests.rs` 规范。

## Out of Scope

- 不在本 Spec 中实现前端 `WebSocketTransport` 与手机端 Web/PWA UI（归属 S10）。
- 不在本 Spec 中实现公网云端中继服务器部署（仅保留可配置的外部中继端点接口，优先覆盖局域网与 Tailscale 直连）。
- 不在本 Spec 中实现桌面内嵌浏览器 SOCKS5 Loopback 预览隧道或 Peer-to-Peer 跨主机 MCP 代理（后续按需独立演进）。

## Further Notes

- 本 Spec 属于 **Wave 3（与 S08 完全并行，零文件交集！）**，依赖 S05 与 S07 完成。
- 非常适合对照 T3 Code 的 `http.ts` / `ws.ts` / `auth/` 由高性价比模型（如 Flash）独立实施并验证。
