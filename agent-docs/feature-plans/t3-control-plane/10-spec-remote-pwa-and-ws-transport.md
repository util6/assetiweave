## Problem Statement

完成 S08（桌面聊天工作台）与 S09（`remote-control` `axum` HTTP/WS 服务端）后，后端已经支持远程连接，但前端仍只内置了面向桌面壳的 `TauriTransport`，尚未打通手机浏览器 / PWA 与远程控制面之间的“最后一公里”：

1. **缺少与 `TauriTransport` 完全对称的 `WebSocketTransport`**：无法让同一套 React 聊天工作台与 `client-runtime` 状态引擎在手机浏览器、平板或远端桌面浏览器中直接连接本机或远程主机。
2. **缺少移动端友好的配对入口与远程操作体验**：在手机小屏上查看电脑端任务进度、处理权限审批、并在发现某账号额度用尽时一键切换账号实例续跑，需要针对触屏优化的响应式布局、连接管理与配对流程。
3. **跨端协同需要安全与状态透明**：用户需要清楚知道当前连的是哪台电脑环境、连接是否在线、是否正在断线重连补帧，且在扫码配对后自动从浏览器地址栏抹除 URL fragment 中的一次性密钥。

## Solution

在不重写任何核心状态引擎与业务组件的前提下，基于 S06/S08 预留的薄 `Transport` 抽象落地 **`WebSocketTransport` 与远端/移动端 PWA 接入层**：

- **实现 `WebSocketTransport`（完全对齐 `TauriTransport` 契约）**：在 `frontend/src/services/controlPlane/` 实现 WebSocket RPC 与有序事件订阅传输器，支持自动环境 ID 核验、心跳检测、指数退避重连与基于 `lastSequence` 的自动增量补帧；运行时自动识别当前处于 Tauri 桌面壳还是纯浏览器/PWA 环境并无缝切换对应 `Transport`。
- **落地配对连接与桌面端“远程访问”管理面板**：
  - 桌面端设置页新增「远程访问（Remote Access）」分区（遵循 AssetIWeave UI 规范）：控制 `remote-control` 启停、展示局域网/Tailscale 可达地址、生成带安全 fragment 的一次性配对二维码/链接、查看并一键吊销已配对设备；
  - 远端/手机 Web 端支持扫码直达配对（自动消费 fragment 密钥换取设备令牌并立即清理浏览器历史记录）、多主机环境切换列表与离线/重连状态指示条。
- **移动端响应式 PWA 体验闭环**：为前端补齐标准 Web App Manifest（支持 iOS/Android“添加到主屏幕”全屏 PWA 体验）及手机小屏响应式适配（底部/抽屉导航切换线程列表、会话流、Diff 审查与快捷审批；突出“限流提醒 → 手机端一键切换备用账号实例并续跑”的核心闭环）；在远端连接模式下优雅隐藏或降级纯本地文件对话框等桌面专属按钮。

## User Stories

1. 作为离开电脑工位的开发者，我希望用手机浏览器扫描 AssetIWeave 桌面设置页生成的配对二维码，就能直接打开控制面工作台查看电脑上正在运行的全部 Agent 线程进度，无需手动抄写 IP 和密钥。
2. 作为习惯像原生 App 一样使用手机客户端的用户，我希望把远端页面添加到手机主屏幕以 PWA 全屏模式运行，记住我的已配对电脑列表并在下次打开时自动重连恢复最新状态。
3. 作为在手机上看到电脑端 Agent 请求执行敏感命令的用户，我希望在手机屏幕清晰看到工具名称、参数与风险说明，单手点击“允许”或“拒绝”即可实时送达电脑端继续执行。
4. 作为在手机上发现某个 Antigravity / Codex / Claude 账号因额度用尽而中断任务的用户，我希望直接在手机端看到限流提示与各备用账号的剩余额度，一键切换到另一个有额度的账号实例并继续原任务，彻底解决外出期间长任务卡死的痛点。
5. 作为在地铁或弱网环境下查看进度的用户，我希望手机切后台或短时断网恢复后，页面自动无感重连并按 `sequence` 补齐期间错过的消息与审批，而不是白屏或要求我手动刷新整页。
6. 作为拥有多台开发机（如公司 Mac 与家里 Mac mini）的开发者，我希望在远端 Web/PWA 中保存多个已配对环境并随时切换查看，且不同环境的线程与账号状态严格隔离、绝不混串。
7. 作为注重安全的开发者，我希望扫码配对完成后浏览器地址栏立刻抹除 URL fragment 中的一次性密钥，且在桌面端吊销某台手机设备后，该手机端立刻收到失效提示并清除本地会话。
8. 作为在纯浏览器模式下使用工作台的用户，我希望桌面专属能力（如调用本地 Finder 弹窗选目录）在远端模式下自动替换为文本输入/远端目录选择或清晰隐藏，绝不会点击后抛出 `window.__TAURI__ undefined` 报错。
9. 作为希望在移动端同样保持高审美的用户，我希望移动端响应式界面继续遵循 AssetIWeave UI 的温润玻璃拟态与圆角胶囊规范，操作触控区充足、信息密度合理。
10. 作为前端代码维护者，我希望桌面端与手机/远端 Web 共享同一套 `client-runtime` 投影状态、命令发送与核心聊天组件，绝不维护两套分叉的前端工程。

## Implementation Decisions

### 1. 薄 `Transport` 自动路由与 `WebSocketTransport` 实现
- 扩展 `frontend/src/services/controlPlane/`：保持 S06/S08 定义的 `ControlPlaneTransport` 接口零破坏，新增 `WebSocketTransport` 实现：
  - 连接前请求远端环境元信息并校验预期 `environmentId`，防止路由漂移误发凭据；
  - 严格执行协议安全检查（已通过 HTTPS 配对的环境禁止降级至 `http://` / `ws://`）；
  - 维护请求-响应关联表、超时处理、心跳保活与指数退避重连，重连成功后自动携带 `lastSequence` 拉取增量事件或触发安全快照对齐。
- 提供统一环境探测入口：Tauri 宿主下默认启用 `TauriTransport`，纯 Web/PWA 环境下自动启用 `WebSocketTransport` 与多环境连接目录（存储于浏览器本地存储，不存任何后端 Provider 凭据）。

### 2. 配对流与桌面「远程访问」设置页
- 桌面端在设置页新增「远程访问」板块（遵循 ADR-0009、使用 `DialogFrame` 与 `PillTabs`）：封装 `remote-control` 开关、监听地址/Tailscale 状态显示、配对二维码与链接生成（支持选定权限档位）以及已配对设备列表与吊销确认。
- 远端 Web 端入口解析配对 URL 中的 target 与 fragment secret，完成一次性换票后立即调用 `history.replaceState` 抹除 fragment，杜绝密钥滞留浏览器历史。

### 3. 移动端 PWA 与响应式适配（单代码库共享）
- 为构建产物补齐 PWA 清单、图标配置与移动端视口安全区（safe-area）适配，使 `remote-control`（或静态托管）可直接提供远端 Web/PWA 前端访问。
- 对 `agent-workspace` 主布局做断点响应式适配：桌面宽屏保持三栏高密度布局，移动窄屏切换为可滑出/底部标签切换的线程列表、实时对话流、审批卡片与快捷切号面板；所有 Tauri 原生桌面能力调用均经由平台能力探测优雅降级。

## Testing Decisions

- **什么构成好测试**：只验证 `WebSocketTransport` 的外部通信契约与远端/移动端核心用户闭环——包括配对 fragment 解析与地址栏擦除、环境 ID 核验与 HTTPS 降级阻断、WS 命令收发、断线重连与 `lastSequence` 增量补帧、被吊销会话的强制登出处理、纯浏览器环境零 Tauri API 依赖渲染，以及窄屏视口下的远程审批与远程切号续跑交互。
- **测试接缝（Testing Seams）**：
  - **前端 `WebSocketTransport` 协议测试接缝（Vitest）**：通过可控测试 WebSocket 服务器/模拟套接字驱动真实 `WebSocketTransport` + `client-runtime` 投影引擎，覆盖握手、断线追帧、设备吊销与安全降级拒绝；
  - **端到端联动验证接缝**：结合 S09 的 `remote-control` 本地随机端口服务验证真实前端构建产物在非 Tauri 浏览器上下文中零报错加载与交互；同步通过 `pnpm typecheck && pnpm test && pnpm build` 与 `pnpm knip`。
- **待测模块**：`frontend` 的 `WebSocketTransport`、配对与多环境管理模块、桌面「远程访问」设置页与 `agent-workspace` 移动端响应式适配层。
- **仓库先例（Prior Art）**：延续 S08 的 `Transport` 测试范式与本仓库 Vitest 前端组件测试基线。

## Out of Scope

- 不在本 Spec 中开发独立的 iOS Swift / Android Kotlin / React Native 原生移动 App（优先通过单代码库 React PWA 零维护成本打通全部手机远程能力，后续如确需原生系统推送再单独演进）。
- 不在本 Spec 中实现自动限流移交池与多账号 Team 成员槽位（归属 S11）。

## Further Notes

- 本 Spec 属于 **Wave 4（与 S11 完全并行，零文件交集！）**，依赖 S08 与 S09 完成。
- 完成后，你在 `da3e532f` 中构想的“电脑多开跑 Agent + 手机随时看进度、审批并远程切号续跑”核心痛点即实现 100% 端到端闭环。
