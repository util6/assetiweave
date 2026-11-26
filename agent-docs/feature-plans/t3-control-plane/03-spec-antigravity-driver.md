## Problem Statement

Antigravity 是用户日常主力使用的核心编码智能体之一，虽然它基于 ACP 协议通信，但若仅用通用 ACP 驱动接入，会缺失决定多账号实用性的关键能力：

1. **多账号并发隔离缺失**：不同 Google 账号若共享系统默认的 Antigravity 运行目录，会产生凭据互覆盖、登录态互相踢出及本地对话数据库冲突，无法实现“一机多开、随时切号”。
2. **托管运行与独立登录链路复杂**：Antigravity 的独立 CLI 运行时管理、浏览器 OAuth 回调登录（含远程设备粘贴授权码登录）、环境变量注入与禁用/登出生命周期均有专属约定，通用 ACP 驱动严禁写入此类供应商特判。
3. **重连回放与额度可见性痛点**：恢复既有会话时若不采用 `resume` 策略会导致工具调用被重复回放；且用户迫切需要看到每个 Google 账号实例的剩余配额与限流重置倒计时，以便在限流前或限流后精准切号。

## Solution

在 `agent_engine` 内独立模块中实现 **Antigravity 一等 ACP Flavor 驱动（`AntigravityDriver`）**，1:1 复刻 T3 Code 的 Antigravity 接入逻辑并吸收 Cockpit Tools 的 Rust 身份读写经验：

- **SHA-256 独立多账号目录隔离**：严格参照 T3 Code 规则，按 `instance_id` 计算确定性哈希隔离目录，注入独立配置根目录与文件存储强制标记，并以标准隔离启动参数拉起 Antigravity ACP 进程，实现多账号并发运行零互扰。
- **完整账号认证与生命周期**：支持本机浏览器 OAuth 登录与远端粘贴授权码登录、账号状态校验、被动健康检查、安全禁用（停会话保留登录）与安全登出（停会话并清除已保存登录，且拦截来自 Agent 或定时任务的伪造 `/logout` 指令）。
- **原生体验对齐**：会话恢复固定采用 `resume` 模式避免重复回放工具调用；支持只读观察 Antigravity 批量子代理活动（Subagent Batches）；统一将配额耗尽分类为结构化 `UsageLimit` 并集成 Antigravity 用量与限额读取器，为上层多账号额度条与后续自动移交池提供精准数据。

## User Stories

1. 作为拥有多个 Google 账号的开发者，我希望在 AssetIWeave 中为每个 Google 账号添加独立的 Antigravity 实例，且它们同时运行时完全隔离、互不踢号，以便突破单账号额度瓶颈。
2. 作为希望本机终端/IDE 环境保持干净的用户，我希望 AssetIWeave 托管的 Antigravity 实例拥有独立的运行时与登录态，不会破坏我终端里原有的 `agy` 登录配置。
3. 作为在手机或远程设备上添加账号的用户，我希望 Antigravity 登录流程支持在浏览器完成授权后复制授权码或完整回调地址粘贴回输入栏完成绑定，以便跨设备也能顺利登录新账号。
4. 作为日常频繁恢复历史会话的用户，我希望重连或重启后恢复 Antigravity 会话时使用原生 `resume` 机制而非重放历史工具调用，以便对话流畅且绝不意外重跑旧命令。
5. 作为想临时停用某个账号或更换账号的用户，我希望“禁用”仅停止该实例会话但保留登录态，而“登出”会安全停止该实例全部会话并抹除已存凭据，同时绝不删除历史对话与工程文件。
6. 作为重视安全边界的用户，我希望只有我亲自发起的登出操作才能生效，任何由模型回复或后台自动任务发出的 `/logout` 指令都被明确拒绝，以便防止 Prompt 注入恶意破坏账号登录态。
7. 作为使用 Antigravity 并行子代理的用户，我希望在会话中能够只读查看各个子代理批次的角色、提示词与最新进展，以便掌握多代理后台执行状态。
8. 作为关注模型额度的重度用户，我希望每个 Antigravity 账号实例都能准确读取并展示当前的配额余量与重置倒计时，并在触发限流时上报带重置时间的结构化 `UsageLimit` 错误，以便及时切换备用账号。
9. 作为在多账号之间切换模型的用户，我希望引擎能够准确获取该 Antigravity 账号当前有权访问的模型列表，并在账号切换或登录完成后自动刷新可用模型，以便不会选到无权限模型。
10. 作为未来可能切换原生路径亲和策略的用户，我希望 Antigravity 驱动在目录解析处尊重 `StorageLayout` 枚举（前期默认且完整实现 `T3Isolated`），以便将来平滑扩展原生目录模式而无需重写驱动内核。

## Implementation Decisions

### 1. 驱动归属与边界
- 归属于 `agent_engine` 的独立 `antigravity` 驱动子模块，遵循 `agent_contracts` 定义的统一 `ProviderAdapter`、驱动描述与 `UsageReader` 契约，保持 **100% 零数据库依赖**。
- 与 S02 的通用 ACP 运行时仅通过 `agent_contracts` 与薄 ACP 定制配置衔接，不在通用 ACP 核心中散落任何 `if driver == "antigravity"` 分支。

### 2. 实例目录隔离与进程启动逻辑（1:1 对齐 T3 Code）
- 默认执行 `StorageLayout::T3Isolated` 布局：依据 `instance_id` 的 SHA-256 哈希在受控控制面目录下分配专属隔离目录，确保不同 Google 账号的对话数据库、元数据、凭据与缓存彻底隔离。
- 拉起 Antigravity ACP 进程时：
  - 剥离宿主机无关凭据与旧环境变量；
  - 注入指向该实例隔离目录的 `GEMINI_HOME` 以及强制文件存储环境变量（避免 macOS Keychain 弹窗与多实例抢锁）；
  - 传入明确的隔离目录与应用数据子目录启动参数；
  - 显式声明会话恢复模式为 `resume`，避免恢复会话时重放历史工具调用。

### 3. 认证、安全与生命周期管理
- 支持托管运行时路径解析与共享运行时复用（多个 Google 账号实例共享同一份下载的 Antigravity 运行时二进制，删除运行时前校验无活跃实例占用）。
- 支持 OAuth 登录启动（生成授权 URL 与本地回调/手工粘贴授权码回填）、凭据文件安全读写（由上游控制面凭据根目录托管，权限受限，零 Keychain 弹窗）。
- 严格区分 `Disable` 与 `SignOut` 语义；实现命令来源校验，拦截非人工发起的 `/logout` 控制指令。

### 4. 子代理观察、模型清单与限额读取
- 解析 Antigravity 特有的子代理批次事件，投影为标准 `ProviderEvent` 中的只读子代理批次更新，并严格防止子代理完成事件误关父轮次。
- 实现 Antigravity 专属的 `UsageReader` 与 `UsageLimit` 错误分类器（识别配额耗尽、速率限制与重置时间戳），对接 Cockpit Tools 已验证的 Antigravity 身份与额度字段语义。
- 健康检查严格遵守被动原则：未显式刷新时不拉起完整会话或触发登录弹窗。

## Testing Decisions

- **什么构成好测试**：验证 Antigravity 驱动的外部行为——包括不同 `instance_id` 产出的隔离目录与启动参数/环境变量的完全独立性、宿主机凭据剥离、`resume` 恢复语义、非人工 `/logout` 拦截、录制帧流下的多轮对话/子代理批次/限流错误解析，以及用量读取器的结构化输出。
- **测试接缝（Testing Seams）**：
  - **协议 Replay Fixture 接缝**：在最外层子进程 I/O 边界注入录制的 Antigravity ACP 帧流（覆盖首轮对话、工具审批、子代理批次上报、`resume` 恢复、配额限流错误），验证完整事件投影；
  - **隔离目录与凭据文件接缝**：在临时目录沙箱下验证多账号实例目录生成、OAuth 状态解析、禁用/登出文件清理与用量数据解析，绝不触碰宿主机真实 Google 登录态或发起真实外网请求。
- **待测模块**：`agent_engine` 下的 Antigravity 驱动模块（隔离目录解析、认证状态机、ACP Flavor 适配、子代理批次映射与用量读取器）。
- **仓库先例（Prior Art）**：对齐 T3 Code 的 Antigravity Provider / Auth / UsageLimits 测试套与本仓库 `*_tests.rs` 分离测试规范。

## Out of Scope

- 不在本 Spec 中实现底层通用 ACP JSON-RPC 传输引擎（由 S02 提供）。
- 不在本 Spec 中实现 SQLite 持久化、UI 界面或 Cockpit 账号库批量导入流程（归属 S05 与 S06）。
- 不在本 Spec 中实现 Antigravity `/goal` 内部状态查询与暂停控制（遵循 T3 Code 当前边界，仅支持普通停止中断）。

## Further Notes

- 本 Spec 属于 **Wave 1（4 路并行线之一）**，仅依赖 S01（`agent_contracts`），与 S02、S04、S05 独占不同子目录，**非常适合高性价比模型（如 Flash）照着本地参考源码 1:1 复刻**。
- 参考蓝图重点对齐 T3 Code 的 Antigravity 驱动/认证/用量模块，以及本地 Cockpit Tools 的 Antigravity 身份适配模块。
