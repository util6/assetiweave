## Problem Statement

Codex 与 Claude Code 是开发者除 Antigravity 之外最高频使用的两大主力编码智能体。如果强行把它们塞进通用 ACP 通道，不仅拿不到最完整的原生交互能力，也无法实现真正可用的多账号切换体验：

1. **Codex 原生协议与多账号原地切号痛点**：Codex 的完整交互能力（实时追问、会话恢复、精确 Token 用量、模型切换、原生活动流）依赖其原生 App Server 协议；且要在**同一条进行中的会话里直接切换另一个 ChatGPT 账号**，必须采用“共享 `CODEX_HOME` + 独立 Shadow Home 仅隔离 `auth.json`”的精密目录布局，普通硬切目录会导致上下文彻底断裂。
2. **Claude Code 原生协议与多配置目录多开痛点**：Claude Code 的完整工具审批、计划卡片、后台任务流与模型路由依赖原生 CLI/SDK 协议；多账号并发以及接 OpenRouter / 本地兼容端点需要独立的 `CLAUDE_CONFIG_DIR` 与实例级环境变量注入，并在同目录实例间安全切换。
3. **跨账号限额与模型发现不统一**：Codex 与 Claude 的配额重置窗口、周限额与单会话池化贡献计算规则各不相同，缺少统一的 `UsageReader` 与 `UsageLimit` 分类，上层无法在同一张额度条里对比两个生态的余量。

## Solution

在 `agent_engine` 中以独立驱动子模块形式，1:1 复刻 T3 Code 的 **Codex 一等原生驱动（`CodexDriver`）** 与 **Claude Code 一等原生驱动（`ClaudeDriver`）**，并全部统一输出 `agent_contracts` 标准事件流与能力声明：

- **Codex 一等原生驱动**：
  - 复刻 Codex 原生 App Server 协议交互（JSON-RPC 长驻会话、流式输出、实时问答交互、工具展示规范化、会话回滚校验、精确轮次用量解析）；
  - 完整实现 **Shadow Home 多账号布局**：同一共享 `CODEX_HOME` 下挂载多个独立 Shadow Home（各持独立 `auth.json`），支持在**同一条现有会话中直接原地切换账号实例**，同时检测 Shadow Home 误复制冲突并给出清晰修复提示；亦支持完全独立的 `CODEX_HOME` 实现彻底会话隔离。
  - 实现 Codex 账号登录态检测、启动参数管理、模型目录与周/会话限额读取器。
- **Claude Code 一等原生驱动**：
  - 复刻 Claude Code 原生进程协议与流式事件解析（支持工具权限审批、Proposed Plan 计划卡片、后台任务输出追踪、精确轮次用量与上下文窗口估算）；
  - 支持按 `ProviderInstance` 独立配置 `CLAUDE_CONFIG_DIR`、自定义二进制路径、启动参数与环境变量覆盖（原生兼容直连订阅账号、OpenRouter 及本地 API 路由）；
  - 实现 Claude 能力被动探测、模型路由清单与限额/重置额度读取器。

## User Stories

1. 作为拥有工作号与个人号两个 ChatGPT/Codex 订阅的开发者，我希望在 AssetIWeave 中配置共享同一 `CODEX_HOME` 的多个 Codex 账号实例（通过独立 Shadow Home 隔离凭据），以便在现有会话中途直接切换账号继续对话，而不丢失当前线程上下文。
2. 作为希望彻底隔离工作与个人历史记录的 Codex 用户，我也希望能够配置完全独立的 `CODEX_HOME`（不设 Shadow Home），以便不同账号的会话与配置完全互不可见。
3. 作为不小心把整个旧 `~/.codex` 目录拷进 Shadow Home 的用户，我希望引擎能主动检测出 Shadow Home 冲突并给出明确错误提示，而不是静默使用错误账号或损坏登录文件。
4. 作为在 Codex 执行过程中被反问澄清问题的用户，我希望 Codex 发起的问题面板支持即时回答并无缝送达当前活跃轮次（或自动续接下一轮），且未回答的问题在断线重连后依然保留。
5. 作为拥有多个 Claude 订阅账号或同时使用 Anthropic 直连与 OpenRouter 端点的用户，我希望为每个 Claude 实例独立配置 `CLAUDE_CONFIG_DIR` 与环境变量，以便多账号与多端点并存且绝不互相覆盖配置。
6. 作为使用 Claude 计划模式的用户，我希望只有当当前实例真正能产出规范的 Proposed Plan 卡片时界面才展示计划模式能力，绝不暴露空壳模式。
7. 作为想在同一界面统一管理多平台额度的用户，我希望 Codex 与 Claude 实例都能通过统一 `UsageReader` 上报各自的分时段/周配额余量与重置倒计时，并在额度用尽时发射标准 `UsageLimit` 错误。
8. 作为使用本机已安装 CLI 的开发者，我希望 Codex 与 Claude 驱动默认可直接发现并接管本机 PATH 或显式指定的二进制文件，且被动健康检查绝不擅自启动完整会话触发外部 Hook 或登录弹窗。
9. 作为执行代码回滚的用户，我希望当底层 Codex/Claude 会话不支持对话回滚时，驱动诚实上报对应能力状态并在触碰工作区文件前拒绝回滚，以便避免代码与对话上下文撕裂。
10. 作为后续开发上层编排器（S07）的开发者，我希望 Codex 与 Claude 驱动的所有输出事件、权限审批选项 ID 与错误类型 100% 遵守 `agent_contracts` 统一契约，上层编排逻辑无需任何 `if codex` / `if claude` 特判。

## Implementation Decisions

### 1. Codex 一等原生驱动（`drivers::codex`）
- **协议与会话层**：实现 Codex App Server 进程托管与 JSON-RPC 协议客户端，支持初始化、模型选择、多轮对话、实时流式文本与工具事件归一化、运行中问题（User Question）路由、会话恢复与对话回滚能力探测。
- **Shadow Home 布局引擎**：1:1 对齐 T3 Code 的 `CodexHomeLayout` 逻辑——在共享 `CODEX_HOME` 场景下，仅将共享会话与非敏感配置投射到 Shadow 目录、严格隔离各实例独立的 `auth.json`；显式校验文件型凭据存储前置条件，并检测非法整目录复制导致的 Shadow 冲突。
- **兼容切号判定**：对外暴露明确的“账号实例兼容切换判定”逻辑——同一 `CODEX_HOME` 下的兼容实例支持线程内无缝原地切号；独立 `CODEX_HOME` 实例则交由上层编排器通过 Portable Handoff 接力。
- **用量与限额**：实现 Codex 轮次 Token 用量解析与多窗口限额（会话/周限额、重置时间、无周额度时池化贡献归零规则）读取器，并统一分类限流错误为 `UsageLimit`。

### 2. Claude Code 一等原生驱动（`drivers::claude`）
- **协议与会话层**：实现 Claude Code 原生流式进程适配器，解析文本/思考增量、工具调用与原生权限审批、Proposed Plan 卡片、后台任务输出追踪（Task Output Tail）以及精确轮次 Token 用量。
- **多实例配置隔离**：按 `ProviderInstance` 注入独立 `CLAUDE_CONFIG_DIR`、自定义 `LaunchArgs` 与环境变量覆写，剥离宿主机泄露的无关 Anthropic/代理密钥，同时原生支持直连订阅与 OpenRouter/本地路由预设。
- **被动探测与模型目录**：实现被动能力探测与基于静态清单+实例路由的模型目录解析，严禁后台探测启动 MCP 或 Hook；仅在底层真实支持时开启 Plan 模式与回滚能力标记。
- **用量与限额**：实现 Claude 限额窗口与重置额度读取器，将限流错误统一映射为结构化 `UsageLimit`。

### 3. 架构约束
- 两个驱动全部位于 `agent_engine` 独立子模块，**100% 零数据库依赖**，严格遵守单文件 500 行关注线（硬上限 1,000 行）与独立 `*_tests.rs` 测试文件规范。

## Testing Decisions

- **什么构成好测试**：只断言外部可观察契约行为——包括 Codex Shadow Home 目录布局构建与冲突拦截、兼容原地切号判定、录制帧流驱动下的多轮对话/实时问答/Proposed Plan/工具审批/轮次用量/限流分类，以及 Claude 多 `CLAUDE_CONFIG_DIR` 环境变量完全隔离。
- **测试接缝（Testing Seams）**：
  - **最高层协议 Replay Fixture 接缝**：复用 S01 契约，在子进程 I/O 最外层注入录制的 Codex App Server NDJSON 与 Claude Code 流式 NDJSON 帧（涵盖正常多轮、问题交互、计划卡片、子代理嵌套审批、进程崩溃终态结算、限流错误）；
  - **临时目录沙箱接缝**：在临时文件系统内验证 Codex 共享 `CODEX_HOME` + Shadow Home 软链接/投影与冲突检测、Claude 独立 `CLAUDE_CONFIG_DIR` 与宿主机凭据剥离，绝不触碰真实 `~/.codex` / `~/.claude`。
- **待测模块**：`agent_engine` 的 `drivers::codex` 与 `drivers::claude` 全量模块（协议适配、Home 布局、模型目录、用量与限额读取）。
- **仓库先例（Prior Art）**：直接对标 T3 Code 的 `CodexAdapterV2` / `CodexHomeLayout` / `ClaudeAdapterV2` / `ClaudeHome` / `*UsageLimits` 录制测试套件与本仓库 `*_tests.rs` 规范。

## Out of Scope

- 不在本 Spec 中实现通用 ACP 运行时或 Antigravity 驱动（归属 S02 与 S03）。
- 不在本 Spec 中实现事件溯源编排器、跨实例上下文接力（Portable Handoff）或 SQLite 持久化（归属 S05 与 S07）。
- 不在本 Spec 中实现 Cursor、Pi、Grok、Kiro、Muse、Fx 等次优先级驱动（架构稳固后可按同一驱动模板增量追加）。

## Further Notes

- 本 Spec 属于 **Wave 1（4 路并行线之一）**，仅依赖 S01（`agent_contracts`），与 S02、S03、S05 独占不同目录，**非常适合高性价比模型（如 Flash）对照本地 T3 Code 源码 1:1 复刻**。
- 参考蓝图重点对齐 T3 Code 的 Codex 与 Claude Driver / Adapter / HomeLayout / UsageLimits 模块。
