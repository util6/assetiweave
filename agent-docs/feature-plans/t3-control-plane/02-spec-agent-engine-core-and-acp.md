## Problem Statement

AssetIWeave 现有的 `agent_engine` 虽然已具备基础 ACP 协议封装与子进程托管，但它是围绕“短任务一次性调用（翻译、Memory 提炼）”演进出来的，尚无法支撑类似 T3 Code 的长期交互式多账号 Agent 运行时，主要存在四类能力缺口：

1. **缺乏按 `ProviderInstance` 隔离的统一驱动抽象**：现有执行器按单一 `agent_id` 路由且环境变量隔离较薄，无法保证同一驱动下多个并发账号实例互不污染、且自动剥离宿主机残留的无关环境变量凭据。
2. **通用 ACP 运行时交互能力不足**：缺少流式文本增量合并、客户端终端托管、交互式权限审批与问卷表单回传、MCP-over-ACP 桥接、启动阶段真实信号上报、早停门控以及原始协议 NDJSON 诊断日志。
3. **缺少严格的跨协议稳定性防线**：未统一处理延迟广告配置、`"Default"` 哨兵值重置、Turn 结束后仍存活的后台子代理上报、进程异常退出时的全量终态结算（Terminal Settlement）以及符号链接工作区规范化等真实生产陷阱。
4. **缺少面向任意第三方 ACP 的严格通用适配**：缺少对标 T3 Code 的严格通用 ACP 驱动（含 ACP Registry 与本地自定义 ACP 命令支持），容易在共享 ACP 通道中混入脆弱的供应商特判代码。

## Solution

在保持 `agent_engine` **100% 零数据库依赖**红线的前提下，参照 T3 Code 的 `provider-core`、`provider-acp` 与 `provider-acp-registry` 分层设计，重构并补全 `agent_engine` 的核心驱动基础设施与严格通用 ACP 运行时：

- **建立统一 `provider-core` 引擎底座**：实现基于 `ProviderInstanceId` 路由的 `ProviderAdapter` 公共运行框架、零泄漏环境变量沙箱构造器、被动健康探测辅助、统一流式文本增量合并器、终态结算守卫与通用错误/限流分类器。
- **实现严格通用 ACP 运行时（`provider-acp`）**：基于官方 Rust ACP 协议栈升级长驻会话管理器，支持流式输出、原生权限审批与取消、客户端终端托管、交互问卷表单、MCP-over-ACP 桥接、原始协议 NDJSON 诊断日志与早停安全门控；严禁在共享 ACP 适配器内写任何非一等供应商特判，能力差异全部通过声明式 `ProviderCapabilities` 优雅降级。
- **提供 `GenericAcpDriver`（含 ACP Registry 与自定义本地 ACP 命令）**：可开箱即用对接 OpenCode、Kiro、Muse 等任意符合 ACP 规范的第三方智能体，并为一等 ACP Flavor（S03 的 Antigravity 驱动）提供可复用的底层运行时钩子。
- **建立真实协议 Replay Fixture 测试体系**：参照 T3 Code 测试范式，在最外层子进程 I/O 接缝注入真实协议录制的帧流，实现确定性、零外部网络依赖的完整协议集成测试。

## User Stories

1. 作为使用各类开源或第三方 ACP 智能体（如 OpenCode 等）的开发者，我希望在 AssetIWeave 中通过标准 ACP 协议直接连接本地或 ACP Registry 中的任意兼容智能体，以便无需等待官方逐个适配即可立刻使用。
2. 作为同时运行多个账号实例的重度用户，我希望引擎在拉起任何子进程时自动剥离宿主机环境中未被当前实例显式声明的敏感凭据变量，以便不同账号绝不会发生隐式串号或误扣他人额度。
3. 作为在长对话中观察 AI 工作的用户，我希望引擎仅根据底层协议的真实信号上报启动阶段（如初始化、连接、等待首字节）并及时清除，而不是用假定时器欺骗界面，以便我能准确判断卡顿发生在哪一步。
4. 作为看重安全与可控性的用户，我希望 ACP 智能体发出的工具执行权限请求与交互式问题选项原样透传给我审批，且每个请求都支持拒绝与取消，绝不由引擎暗中伪造自动放行。
5. 作为在执行中途需要紧急叫停的用户，我希望在刚发送消息、底层尚未注册完轮次时点击停止不会导致会话卡死或孤儿进程残留，以便随时安全中断任务。
6. 作为使用符号链接工作目录（如 macOS `/tmp` 或软链接工程）的开发者，我希望引擎在启动会话与校验工作目录时统一规范化真实路径，以便不会因为路径字符串不一致导致底层 Agent 报错。
7. 作为偶遇底层子进程崩溃或意外断连的用户，我希望引擎在任何终态路径（正常完成、主动停止、协议报错、进程退出）下都能自动结算所有尚未闭合的工具调用、审批请求与子代理状态，以便界面永远不会出现永久转圈的僵尸卡片。
8. 作为排查协议兼容性问题的开发者，我希望引擎按线程自动记录原始 ACP 协议收发日志（自动脱敏敏感凭据），以便快速定位上游 Agent 的协议偏差。
9. 作为调用多模型切换的用户，我希望当模型选择为哨兵值 `"Default"` 时引擎不将其当作字面模型名发送给底层 Agent，而是正确重置为默认配置，且对未在当前会话广告的配置选项优雅跳过而不崩溃。
10. 作为后续开发 Antigravity 一等驱动（S03）的开发者，我希望通用 ACP 运行时将环境构造、启动参数定制、登录检测与恢复策略（如优先 `resume` 避免回放重复工具调用）暴露为清晰的扩展钩子，以便 S03 零重复造轮子。

## Implementation Decisions

### 1. `agent_engine` 零数据库红线与内部模块化边界
- 继续严守 `agent_engine` **100% 零 SQLite / SQLx / Tauri 依赖**；一切持久化状态均由上游控制面传入或通过 `agent_contracts` 事件向外发射。
- 按职责垂直拆分为四个内部子域，所有业务源文件严格控制在 500 行关注线内（硬上限 1,000 行）：
  - **核心公共层（`core`）**：统一 `ProviderAdapter` 支撑工具、流式文本增量合并器（降低高频小块事件抖动）、终态结算状态机、延迟配置选项合并器、`"Default"` 哨兵清洗与符号链接 `cwd` 规范化。
  - **沙箱隔离层（`sandbox`）**：基于 `StorageLayout`（前期默认实现 `T3Isolated`）构建隔离环境变量与目录，强制执行“环境凭据白名单/剥离策略”（剔除宿主机泄露的 API Key、无关配置文件路径与历史代理冲突变量），支持 `PromptPacker` 单方法接口注入（默认实现 `T3CompatPacker`）。
  - **严格通用 ACP 层（`acp`）**：长驻 `AcpSessionRuntime`（基于现有官方 Rust `agent-client-protocol` 与 `process-wrap` 升级）、客户端终端托管、交互式权限与问卷桥接、MCP-over-ACP 桥接、早停门控（等待底层 turn-started 信号后再安全下发取消）、会话外存活的后台子代理事件路由、以及按线程落盘的原始 NDJSON 协议日志记录器。
  - **通用 ACP 驱动（`drivers::generic_acp`）**：实现 `GenericAcpDriver`，严守 ACP 规范，不写任何特定供应商分支，仅通过 `ProviderCapabilities` 声明真实支持的能力，支持 ACP Registry 条目与用户自定义本地 ACP 命令。

### 2. 对标 T3 Code 的核心稳定性铁律
- **应用 ID 为主、Provider ID 为引**：严禁在全局范围内无作用域匹配原生会话 ID；严禁让子代理轮次结束误关父轮次。
- **被动健康检查**：默认状态探测仅验证可执行文件解析与基础配置合法性，绝不偷偷拉起会触发外部 MCP、Hook 或登录弹窗的完整会话；重度连通性验证仅在显式刷新或显式测试时触发。
- **工作存活越界治理**：当底层后台任务或子代理在主 Turn 结算后继续上报事件时，按子代理标识独立路由，并向宿主报告活跃后台工作数，防止空闲回收器误杀仍在干活的子进程。
- **兼容过渡**：保留现有 `agent_engine` 中仍被 `asset_core` 消费方过渡使用的旧导出接口（直至 S06 整包拔除），避免破坏 Wave 1 期间的既有编译与回归测试。

## Testing Decisions

- **什么构成好测试**：只测试 `ProviderAdapter` 与 `AcpSessionRuntime` 的外部可观察协议行为——即给定输入命令与录制协议帧流，断言输出的标准 `ProviderEvent` 序列、权限审批应答帧、环境变量隔离结果、早停安全性、终态结算完整度及限流错误分类；不测试内部私有辅助函数。
- **测试接缝（Testing Seams）**：
  - **最高层协议 Replay Fixture 接缝**：在子进程 stdin/stdout 传输最外层边界接入可控内存/管道 Replay 驱动，回放录制的真实 ACP JSON-RPC 帧流（涵盖多轮流式输出、工具权限审批拒绝/通过、早停取消、后台子代理越界上报、进程崩溃终态结算、延迟配置广告、限流报错）；
  - **沙箱环境变量与临时目录接缝**：使用临时目录与显式注入的模拟宿主环境映射，验证宿主机凭据被彻底剥离、隔离目录正确创建且符号链接工作目录被规范化，绝不触碰宿主机真实目录或外部网络。
- **待测模块**：`agent_engine` 的 `core`、`sandbox`、`acp` 运行时与 `GenericAcpDriver`。
- **仓库先例（Prior Art）**：参考 T3 Code 的录制 NDJSON Replay 集成测试范式，以及本仓库 `agent_engine` 现有的独立 `*_tests.rs` 单元测试组织。

## Out of Scope

- 不在本 Spec 中实现 Antigravity 专属登录、SHA-256 实例目录和用量读取逻辑（归属 S03）。
- 不在本 Spec 中实现 Codex 原生 App Server 与 Claude Code 原生 CLI 驱动（归属 S04）。
- 不在本 Spec 中读写任何 SQLite 数据库或实现 Cockpit 账号导入（归属 S05）。
- 不在本 Spec 中删除 `asset_core` 中的旧版 `Agent 市场` 代码（归属 S06）。

## Further Notes

- 本 Spec 属于 **Wave 1（4 路并行线之一）**，仅依赖 S01（`agent_contracts`），与 S03、S04、S05 独占不同子目录，可独立并行开发与验收。
- 参考蓝图重点对齐 T3 Code 的 `packages/provider-core`、`packages/provider-acp` 与 `packages/provider-acp-registry`。
