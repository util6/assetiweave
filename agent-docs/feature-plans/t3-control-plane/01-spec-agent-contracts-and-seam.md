## Problem Statement

AssetIWeave 计划以 T3 Code 的多 Provider 多账号控制面架构为参考蓝图，用 Tauri 2 + Rust + React 在本仓库内重构并完整落地可执行智能体控制面，涵盖多账号实例隔离、事件溯源编排、跨实例上下文接力、远程控制以及后续的限流自动移交与多账号团队协作。

然而当前仓库存在三个必须先锁定的底层结构阻力，否则无法支撑后续多会话、多模型的大规模并行开发：

1. **核心资产层与执行运行时边界粘连**：`asset_core` 既承载 AssetIWeave 特色的两大核心主线（资源管理与会话沉淀），又夹杂了旧版单实例 `Agent 市场`（Agent Market）、ACP 探针与执行绑定表，导致任何控制面重构都会牵连卡片翻译、记忆（Memory）提炼与回忆 Agent（Recall Agent）等存量业务。
2. **缺少零依赖的跨 Crate 共享契约底座**：在拆分为五个单向无环控制面 Crate（`agent_contracts`、`agent_engine`、`agent_providers`、`agent_orchestrator`、`remote-control`）之前，若没有先行冻结统一的数据类型、能力声明、命令/事件信封、错误分类与窄消费接口，后续并行推进的多个开发会话将频繁发生契约漂移与合并冲突。
3. **架构演进边界尚未在 ADR 中正式定界**：既有 ADR-0011 与 ADR-0019 确立了基于单实例 `Agent 市场` 与主库统一扩展表的旧模型；全面切换为 T3 风格的多账号实例控制面与独立控制面数据库后，必须在架构决策记录中明确说明替代范围、与 ADR-0019 对话适配器市场的自洽分工，以及与主库网页账号体系的隔离红线。

## Solution

建立整个 T3 控制面复刻工程的 **Wave 0 唯一地基**：

- **新建零 I/O、零数据库的纯契约 Crate（`agent_contracts`）**：统一定义全控制面共享的领域标识、Provider 驱动枚举、能力声明、多账号实例配置视图、结构化限流错误（含重置时间）、命令与有序事件信封、面向 `asset_core` 消费方的极窄能力契约（Capability Contract），以及三处极简平衡扩展点（目录布局枚举、提示词打包单方法接口、事件投影单方法接口）。
- **锁定 `asset_core` 消费方窄边界（只加闸门、不拔旧代码）**：将卡片翻译、Memory 提炼/召回与提示词优化对执行引擎的调用收敛至 `agent_contracts` 窄消费接口，保持旧版 `Agent 市场` 与存量回归测试 100% 绿灯过渡，确保后续 Wave 1 的四个并行开发线对 `asset_core` 零触碰。
- **落盘架构决策记录 ADR-0024**：正式确立控制面五 Crate 单向无环依赖拓扑、独立控制面数据库多库方案、对 ADR-0011 的替代与对 ADR-0019 的分工自洽声明，以及三处轻量扩展点的防过度设计准则。

## User Stories

1. 作为同时使用多个账号与多个模型并行推进开发的仓库维护者，我希望在进入大规模并行编码前先冻结唯一的纯契约 Crate，以便后续四个并行开发会话基于同一套 Rust 类型独立编译并通过测试，不产生契约漂移。
2. 作为 AssetIWeave 的日常用户，我希望在控制面重构的过渡期内，现有的卡片翻译、近期工作（Recent Work）记忆提炼、回忆 Agent（Recall Agent）与提示词优化功能继续稳定可用，以便日常工作流完全不受中断。
3. 作为负责维护资源管理线与会话沉淀线的开发者，我希望 `asset_core` 仅通过一个极窄的能力契约依赖外部执行能力，彻底不依赖任何具体控制面实现 Crate，以便两大核心主线保持纯净独立。
4. 作为负责后续多账号 Provider 驱动开发的执行 Agent，我希望契约中明确区分“驱动种类（Driver Kind）”与“账号实例标识（Provider Instance ID）”，以便从第一天起所有会话、模型清单、凭据与状态都按实例路由，杜绝多账号串号。
5. 作为关注额度耗尽痛点的用户，我希望契约层从一开始就把配额/限流错误统一建模为带重置时间的结构化 `UsageLimit` 错误类型，而不是模糊的通用错误字符串，以便后续准确展示限流倒计时并支撑自动移交池。
6. 作为需要跨桌面与手机远程操控的用户，我希望契约层统一定义带全局递增序号的有序事件流信封与幂等命令标识，以便本地桌面 IPC 与后续远程 WebSocket 共享同一套状态同步语义。
7. 作为兼顾“1:1 复刻 T3 Code”与“未来原生路径亲和”的架构师，我希望契约层仅预留极简的三处扩展点（目录布局枚举、提示词打包单方法接口、事件投影单方法接口）而不过度抽象，以便前期直线复刻 T3 零负担、后期演进零返工。
8. 作为查阅仓库架构演进历史的维护者，我希望新增的 ADR-0024 清晰说明新控制面如何替代旧版单实例 Agent 市场、如何与 ADR-0019 对话适配器三表保持自洽，以及为何将控制面持久化独立分库，以便后续所有贡献者与 Agent 有据可依。
9. 作为执行后续 Wave 1 任务的轻量模型（如 Flash）Agent，我希望每个公共契约类型都具备完备的序列化标注、校验语义与清晰的文档注释，以便无需猜测字段含义即可直接实现下游驱动与服务。
10. 作为负责 CI 质量门禁的维护者，我希望新建的 `agent_contracts` Crate 完全不引入数据库、网络框架或重型运行时依赖，且严格遵守工作区 Clippy 零告警、单文件规模限制与独立测试文件规范，以便保持仓库编译速度与工程整洁度。

## Implementation Decisions

### 1. 五 Crate 单向无环拓扑与 `agent_contracts` 纯洁性红线
- 确立控制面五 Crate 依赖拓扑：`agent_contracts` 为最底层叶子节点；`agent_engine` 依赖 `agent_contracts`；`agent_providers` 依赖 `agent_engine` 与 `agent_contracts`；`agent_orchestrator` 依赖 `agent_providers`、`agent_engine` 与 `agent_contracts`；`remote-control` 依赖 `agent_orchestrator`、`agent_providers` 与 `agent_contracts`。
- `asset_core` 仅依赖 `agent_contracts`（严禁依赖 `agent_providers`、`agent_orchestrator` 或 `remote-control`），消费方执行实现由宿主（桌面壳与原生 CLI）在启动装配时注入。
- `agent_contracts` 仅允许依赖轻量纯数据类型库（序列化、JSON Schema、时间、错误派生、异步 Trait 标注），**严禁引入 SQLx、Tokio 运行时、HTTP/WebSocket 框架、Tauri 或文件系统 I/O**。

### 2. 核心契约域划分
- **身份与目录契约**：定义强类型 `ProviderInstanceId`、`DriverKind`（首批涵盖 `Antigravity`、`Codex`、`Claude`、`GenericAcp`，预留开放扩展标识）、`ThreadId`、`TurnId`、`CommandId`、`EnvironmentId`、`StorageLayout` 枚举（`T3Isolated` 与 `NativePrimary`，默认 `T3Isolated`）。
- **Provider 能力与运行契约**：定义声明式 `ProviderCapabilities`（明确标记是否支持流式增量、工具审批、交互问卷、原生会话恢复、对话回滚、工作树隔离、原生子代理观察、用量查询等，禁止上层凭驱动名称硬编码判断）、`PermissionMode`（仅暴露 Provider 原生可强制执行的模式）、`ProviderInstanceConfig`、`ProviderStatusSnapshot`、`ModelDescriptor`、`UsageLimitWindow` 及统一 `ProviderError`（含结构化 `UsageLimit { resets_at, message }` 变体）。
- **统一事件流与协议交互契约**：定义标准 `ProviderEvent`（启动阶段信号、文本/思考增量、工具调用生命周期、文件变更、权限请求与审批应答、交互问卷、子代理批次更新、轮次用量 `TurnUsage`、终态结算）、以及 `ProviderAdapter` 最高层异步接口。
- **编排与传输信封契约**：定义命令幂等信封 `CommandEnvelope`、带全局单调序号的有序事件信封 `OrderedEventEnvelope`、以及供前后端与本地/远程传输共用的请求/订阅抽象语义。
- **消费方窄能力契约**：定义 `AgentExecutionPort`（供 `asset_core` 的卡片翻译、Memory 提炼/召回、提示词优化调用的单一窄异步接口，支持按 `provider_instance_id` 或兼容旧 `agent_id` 回退路由），保持 `asset_core` 业务调用方零感知底层细节。
- **三处极简平衡扩展点（严防过度设计）**：
  - `StorageLayout` 枚举（默认 `T3Isolated`，预留 `NativePrimary`）；
  - `PromptPacker` 单方法接口（输入干净的用户原话 `raw_user_input`、交互模式与可选接力上下文，输出发送给 Provider 的报文；前期仅提供 T3 兼容默认实现）；
  - `EventProjector` 单方法接口（接收已落盘的编排事件并更新对应读模型；前期仅注册单一 T3 UI 投影器，后续零侵入追加 AssetIWeave 会话归档投影器）。

### 3. `asset_core` 过渡期桥接（只加不删）
- 本 Spec **不删除** `asset_core` 中任何旧版 `Agent 市场`、ACP 探针或旧数据库表，也不修改主库 `assetiweave.db` 表结构。
- 在 `asset_core` 现有执行入口层为现有执行器补充 `AgentExecutionPort` 适配实现，并将翻译、Memory 与提示词优化的调用点对齐至该窄接口（同时保持旧配置值向后兼容），确保在 S06 正式切换与清理旧模块前全仓始终可编译、可运行、全测试通过。

### 4. ADR-0024 正式落盘
- 新增架构决策记录 ADR-0024，明确记录以下四项不可变共识：
  1. **五 Crate 控制面拓扑**与 `asset_core` 零耦合边界；
  2. **多库物理隔离**：控制面独占独立 SQLite 数据库（与主库零跨库外键，消除流式事件高频写入与主库同步的锁竞争）；
  3. **与旧 ADR 的演进关系**：正式宣告旧版单实例 `Agent 市场`（ADR-0011 及 ADR-0019 中 `capability_kind = 'agent'` 部分）由 T3 风格多实例控制面取代；同时明确 ADR-0019 的扩展内核三表完整保留服务于对话适配器市场及通用扩展包分发，主库统一账号表专职服务网页同步账号，互不侵扰；
  4. **策略平衡准则**：优先 1:1 复刻 T3 Code 验证边界，仅保留三处极简轻量扩展点。

## Testing Decisions

- **什么构成好测试**：仅验证外部契约语义——包括 JSON 序列化/反序列化往返稳定性、JSON Schema 导出一致性、枚举默认值与校验规则、`UsageLimit` 错误分类语义、`AgentExecutionPort` 消费方端到端调用兼容性，以及工作区依赖边界（确认 `agent_contracts` 无禁用重依赖）。严禁断言私有辅助细节。
- **测试接缝（Testing Seams）**：
  - **纯契约单元测试接缝**：在 `agent_contracts` 独立测试文件中直接测试所有 DTO、校验逻辑、序列化兼容与 `StorageLayout`/`PromptPacker`/`EventProjector` 契约边界；
  - **复用最高层消费方回归接缝**：通过向 `asset_core` 注入测试用 `AgentExecutionPort` 实现，运行既有卡片翻译、Memory 与系统回归测试，验证消费方行为 100% 零退化；
  - **全仓编译与门禁接缝**：运行工作区 Clippy 零告警检查、全量 Rust 测试与 Cargo 依赖审计。
- **待测模块**：`agent_contracts` 全量契约模块、`asset_core` 执行端口适配与既有消费方回归测试集。
- **仓库先例（Prior Art）**：延续本仓库独立 `*_tests.rs` 测试文件组织规范、工作区 `cargo nextest` 并行测试基线及既有 `asset_core` 消费方集成测试套。

## Out of Scope

- 不在本 Spec 中实现任何真实 Provider 协议驱动（归属 S02、S03、S04）。
- 不在本 Spec 中创建控制面 SQLite 数据库或任何迁移脚本（归属 S05、S07）。
- 不在本 Spec 中删除旧版 `Agent 市场`、`agent_execution_bindings` 表、桌面旧命令或前端设置页（统一归属 S06）。
- 不在本 Spec 中引入 `axum` 或任何 HTTP/WebSocket 远程代码（归属 S09）。

## Further Notes

- 本 Spec 为 **Wave 0 唯一前置阻塞项**；合入主干后立即解锁 Wave 1 全部四条完全不互斥的并行开发线（S02、S03、S04、S05）。
- 所有涉及路径存储的契约字段一律遵循仓库既有的 ADR-0020 便携路径锚点（Portable Path Anchor）语义。
- 本 Spec 在语义上整合收口历史记忆悬空节点 `6fce0294#T2.1` 与 `b7f06340#T1.1` 的顶层契约基础。
