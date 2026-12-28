# ADR-0031: 统一内部 AI 过程编排底座（ai_orchestration）与能力运行时架构

- **状态**: Accepted（2026-12-28，Spec #552 Wave 1–4 全部落地：#553–#564）
- **日期**: 2026-12-28
- **修订关系**:
  - 延续并演进 [ADR-0029](./0029-pure-kernel-vertical-slices-and-asset-service.md)（纯内核 `asset_core`、纵切多 Crate DAG 与 `asset_service` 组合根；在全部纯资产切片之上新增独立上层纵切编排 Crate `backend/ai_orchestration`）。
  - 延续 [ADR-0024](./0024-t3-control-plane-and-multi-db-architecture.md)（`assetiweave.db` 与 `control_plane.sqlite` 双库物理隔离、严格零跨库外键；明确放弃原草案中的重型 `agent_orchestrator` 及会话正文事件溯源双写；ACP Provider 市场与 AI 算力多账号维持归属 `backend/agent_providers` + `control_plane.sqlite`）。
  - 延续并演进 [ADR-0015](./0015-memory-hybrid-authority-and-generation-skill.md) 与 [ADR-0018](./0018-markdown-first-branch-memory-architecture.md)（完整保留 `.state/` 主题树、水位、Markdown 投影渲染与纯读写原语；推倒重写老 AI 自动提炼代码与旧 Recall MCP 执行路径，将 `assetiweave-memory-generation` Skill 演进为双模薄外皮）。
  - 延续 [ADR-0017](./0017-unified-background-task-pipeline-and-dual-track-elimination.md)（将卡片翻译异步执行收口至统一 `TaskPipeline` + `task-updated`，清零全仓最后一个私有事件轨道 `ai-execution://task-updated`）。
  - 延续并在 Wave 3 扩展 [ADR-0025](./0025-declarative-plugin-enablement-and-cross-process-state-sync.md)（Wave 1–2 不动既有 5 个 `StateDomain`；Wave 3 引入主库编排表时扩展第 6 域 `StateDomain::Orchestration`，统一走 `state-invalidated` 聚合事件通道）。
  - 延续 [ADR-0004](./0004-engine-stdio-protocol-and-appservice-authority.md)（`AppService` 唯一业务收口）、[ADR-0009](./0009-auroraqua-ui-frontend-architecture.md)（前端设计系统）与 [ADR-0027](./0027-single-machine-cockpit-de-tenantization.md)（单机本地 Cockpit 零租户）。

---

## 1. 背景、产品定位与痛点取证（Context）

### 1.1 产品定位与双一等通道长期平权

- **产品定位**：AssetIWeave 是 AI 时代的跨工具个人 AI 资产组织中枢（Conversation / Memory / Skill / Prompt / 账号凭证），**不是**复制 Orca 或 T3 Code 的重型 SWE 多 Agent 编程 IDE。本架构明确不做 Git Worktree/PR 中心控制面、多终端舰队派单、由 LLM Coordinator 主控流程或会话正文 Event Sourcing 双写。
- **双一等通道长期平权**：绝大多数用户以官方订阅（BYOS）而非按量 API 使用 AI；相比存在封号风险的 Sub2API 类反代工具，直连官方 **ACP 协议**合规、零封号风险且直接复用用户已付费额度。因此，**ACP 是 AssetIWeave 的长期一等主力通道，绝非临时过渡期**；它与 **Direct HTTP 原生 API**（以及未来独立规划的内置小型 Agent）长期平起平坐、共享同一套内部编排底座。
- **工具面硬红线**：本底座**不走 MCP 路径**，以软件自身的 **`aiwc` CLI 作为唯一工具面**，确保软件内部编排、外部 Agent / Skill 与用户终端共用同一套命令契约。

### 1.2 已核实的源码现场痛点

1. **卡片翻译与提示词优化双轨分裂且脆弱**：
   - 前端 `frontend/src/services/cardTranslation.ts`、`frontend/src/services/promptOptimization.ts` 与 `frontend/src/store/settings/settingsSchema.ts` 直接明文拼接模板，后端仅收扁平 `prompt: String` 并返回裸文本，缺乏服务端契约、分段占位符保护与结果完整性校验；
   - 同步轨走 `backend/conversations/src/translation/workflow.rs`，异步轨却走 `backend/asset_service/src/delegates/ai_translation.rs` → `desktop` 侧独立 `BackgroundTaskRegistry`（`desktop/src/adapters/tauri/commands/conversations/translations.rs`）→ 遗留私有事件轨道 `ai-execution://task-updated`（全仓唯一棘轮残留，`scripts/private-task-events-baseline.json`）→ 前端独立 `AiExecutionTaskProvider`；
   - `frontend/src/components/conversations/useConversationContentController.ts` 在组件 `useEffect` 内于任务完成后二次调用 `update_conversation_part_translation` 落盘，译文在用户中途切页卸载组件时易丢失，且 CLI 无法复用“翻译并落盘”；
   - `backend/conversations/src/translation/types.rs` 与 `workflow.rs` 仍残留未实现的 `google / apple` 幽灵枚举。
2. **能力总线结构化接缝未向上打通，且存在 400 兼容性暗雷**：
   - `backend/agent_contracts/src/inference.rs` 以及 `backend/agent_engine/src/drivers/direct_http/{openai_chat.rs,openai_responses.rs}` 已完整支持 `system_instruction`、`messages`、`tools` 与 `response_format`（`Text | JsonObject | JsonSchema`），但在 `backend/agent_providers/src/execution_bridge_inference.rs` 被硬编码丢弃（仅传递单条 `user_text`，其余置 `None`）；
   - `backend/agent_engine/src/drivers/direct_http/driver.rs` 对所有 Direct HTTP 实例静态声明一致能力，而大量第三方 OpenAI-compatible 网关收到 `response_format: json_schema (strict: true)` 会直接返回 HTTP 400，部分推理模型亦拒绝 `temperature` 参数。
3. **Memory 内部自动提炼割裂且存在结构性缺陷**：
   - `backend/memory/src/workflows/session_branch_workflow.rs` 的 `qa_map` 仅装载 L1 `outline` 摘要，模型发起 `inspect` 后拿到的是同一份摘要（伪下钻）；
   - `backend/memory/src/workflows/reasoning_loop.rs` 在二次 `inspect` 熔断时会捏造 `topic_id = "general"` 的假节点写入项目树并推进水位；
   - 绑定失效时直接 `return Ok(report)` 静默跳过全部会话，流水线表面成功而实际零产出；且逐会话孤立提炼无法对批次整体统筹。
4. **深度回忆（Recall）绑死旧 MCP，后续资产级能力缺统一落脚点**：
   - `backend/memory/src/recall/memory_recall_executor.rs` 强绑定 `AgentRecallToolScope`（旧宿主 MCP 路径）与手写单阶段执行器；
   - 后续 `session.title`、`context.handoff`、基于已落库 Skill 调用留痕的话题自动归组（F2）以及批量资产整理均缺少统一的编排框架落脚点。

---

## 2. 核心架构决策（Decisions）

### 决策 1：Crate 单向 DAG 拓扑、模块归属与资产切片纯化

在 [ADR-0029](./0029-pure-kernel-vertical-slices-and-asset-service.md) 单向 DAG 上，于全部业务切片之上、`asset_service` 组合根之下新建独立纵切编排 Crate **`backend/ai_orchestration`**（避开 ADR-0024 已放弃的旧名 `agent_orchestrator`，与 `asset_service::ai_orchestration` 命名空间对齐）：

```text
agent_contracts      (纯零依赖契约: InferenceInput, 同会话无痕多轮, 结构化 ApprovalRequested, 能力增量)
       │
       ▼
  asset_core         (纯 8 目录内核: KernelRuntime, AgentExecutionPort, resolve_binding, TaskRuntime, CliPolicyScope)
       │
       ▼
{skills, conversations, conversation_search, accounts, memory, web_bridge}   ← 100% 零 AI 逻辑的纯资产数据切片
       │
       ▼
backend/ai_orchestration   (★ 新建独立上层纵切 Crate: 编排底座 + 全部内部 AI 业务)
  ├─ engine/               三要素执行引擎、能力注册表、校验与同会话自修、PermissionPolicy/ApprovalHandler 接口
  ├─ runs/                 Wave 3 主库 5 表状态机与仓储（独占 table-ownership.json 归属）
  ├─ cli_policy/           aiwc 命令白名单与令牌策略实现
  ├─ capabilities/         translation / prompt_optimization / memory_cognition / memory_recall /
  │                        session_title / context_handoff / topic_grouping
  └─ service.rs / runtime.rs / params.rs / types.rs
       │
       ▼
 asset_service       (唯一组合根: 装配 AiOrchestrationService，暴露 AppService::ai_orchestration())
       │
  ┌────┴────┐
  ▼         ▼
desktop    cli (aiwc)      (共享通用控制面 + 高频强类型业务入口)
```

- **内部结构合规**：严格遵循 ADR-0029 能力域纵切，**严禁**重建 `domain/`、`store/`、`infra/`、`service/` 四层横切目录。
- **跨模块与 `aiwc` 零环联动**：
  - **对内**：`ai_orchestration` 通过构造函数直接接收 `Arc<KernelRuntime>` 与各纯资产切片 Service（由 `asset_service` 组合根装配），强类型直调纯读写原语完成 `prepare` 取数、`verify` 校验与单事务 `commit` 落盘，消除多余反向 Port 胶水。
  - **对外（`aiwc` CLI）**：`cli` 处于 DAG 最顶层，`ai_orchestration` 不反向依赖 `cli`。在 `backend/asset_core/src/contracts/` 放置轻量共享契约 `CliPolicyScope`（命令动作分类、白名单规则、环境变量令牌格式）；`aiwc` 进程入口统一校验令牌；进程内代理模式下直接把同一套命令白名单路由到已注入资产切片 Service，并返回与 `aiwc --format json` 同构的 JSON 信封。
- **明确维持不动的既有模块归属**：
  - **ACP Provider 市场与 AI 算力多账号**：继续留在 M 侧（`backend/agent_providers` + `control_plane.sqlite`，前端「AI 接入」），本专项仅做执行桥协议增强，不搬动归属。
  - **网页记录采集账号**：继续留在 `backend/accounts` + 主库 `assetiweave.db`（其历史残留 `AccountDomain::Acp` / `backend/accounts/src/acp_projection.rs` 属于独立清理债，不卷入本专项）。
- **未来独立内置小型 Agent 规划**：规划为 **M 侧独立纯引擎 Crate**（零主库依赖、消费任意支持 `StatelessInference` 的 Direct HTTP 驱动、实现统一 `ProviderAdapter` 契约，与 ACP 长期平权），**绝不**塞进 `backend/ai_orchestration`。

### 决策 2：通用过程编排模型——「刚性边界 + 弹性内核」与「三要素」能力契约

编排框架**不用代码微操模型的思考步骤**，而是收紧两端刚性边界、将中间思考自由度按需还给模型。每个注册进 `ai_orchestration` 的内部能力统一按「**三要素**」声明：

1. **`Tools`**：精确的 `aiwc` 命令白名单（纯变换类为空 `[]`；探索类如 Memory 列出 `conversation outline`、`conversation card get`、`memory state get` 等）+ 预留权限接口。
2. **`Flow`**：确定性 Rust 前后置外壳（`prepare` 选批/排序/水位短路/占位符冻结、`commit` 单事务落盘与可选 `Run/Gate` 账本）+ 版本化思考指南（只界定目标与边界，不束缚强模型推理）。
3. **`Contract`**：强类型 Input/Output Schema + 确定性业务验收器（同时校验 JSON Schema 与业务真相不变量，如分段 ID 对齐、占位符零丢失、本批会话零遗漏、引用 ID 真实存在）+ **同会话精准报错自修**（仅针对格式/不变量违例回喂具体诊断，有界次数；仍失败则诚实返回错误，严禁伪造兜底数据或跨实例静默回退）。

按负载特征自然分为三档，避免拿重型状态机硬套单次微变换：

| 执行形态 | 典型能力 | 是否落 Run 表 | 运行外壳 |
| --- | --- | --- | --- |
| **Single-Shot Transform**（无工具单次变换） | `translation.card`、`prompt.optimization`、`session.title`、`context.handoff` | 否 | 耗时 >1s 走 ADR-0017 轻量内存态 `TaskPipeline`（`user_visible: false`），严守 no-tool lock |
| **Bounded Agentic / 批量微编排** | `memory.cognition`、`conversation.topic_grouping`（F2）、未来批量资产整理 | 是（主库 5 表） | 外壳复用 ADR-0017 `TaskPipeline`，支持分批、断点续跑、失败不推水位、可选人工审批门 |
| **Interactive Session**（多轮交互会话） | `memory.recall` | Wave 4 重写确定 | 以 `aiwc` CLI 工具面与统一验收契约在底座内重写，彻底切离旧 MCP |

### 决策 3：执行总线升级、一等 ACP 增强与保守能力真值协商

1. **共享结构化推理载荷（零重复建模）**：
   - 在 `backend/agent_contracts/src/inference.rs` 抽离纯输入载荷 `InferenceInput`（含 `system_instruction`、`messages`、`tools`、`response_format`、`max_output_tokens`、`temperature`），`InferenceRequest` 直接组合复用；
   - `AgentExecutionRequest`（`backend/agent_contracts/src/execution_port.rs`）演进承接结构化载荷，`AgentExecutionResponse` 补齐 `stop_reason` 与 `structured_output_mode`；
   - **自修熔断红线**：严禁对 `UsageLimit`、`AuthRequired`、`Cancelled`、`Timeout`、`ToolCallDenied` 以及 `InferenceStopReason::Length`（输出截断）触发 repair-once。
2. **同会话无痕多轮 ACP（Scoped Ephemeral Multi-Turn）**：
   - 补齐介于 `OneShot`（单轮即毁）与 `Persistent`（长期常驻）之间的任务级会话模式：在单次任务或单批次内复用同一个活着的临时 ACP 会话完成 1~N 轮（命中上下文与 Prompt Cache，消除重复冷启动子进程）；
   - 任务结束（无论成功、失败或取消）立刻执行既有 `teardown_session`（`session/delete` + 出生证明隐藏防污染 + 清理临时空工作区）。
3. **探索类能力的双通道诚实协商（ACP 一等适配）**：
   - **一等主通道（受控 ACP 原生 `aiwc` 沙箱）**：实查 `codex` / `claude` / `generic_acp` 三类驱动上游均已拿到原始结构化命令输入，升级 `ProviderEvent::ApprovalRequested` 透传结构化命令/工具参数，并在受控任务启动时注入同版本 `aiwc` 路径与 `CliPolicyScope` 令牌；
   - **通用兜底通道（同会话无痕多轮 + Host 进程内代理 `aiwc`）**：面向不支持结构化命令审批的 ACP 驱动以及现阶段尚无内置小 Agent 的 Direct HTTP 端点，保持零 Shell 安全运行，通过结构化请求点单由 Rust 在进程内路由只读 `aiwc` 并喂回下一轮。
4. **保守能力真值与槽位映射**：
   - `ProviderCapabilities` 新增 `supports_native_system_instruction` 与 `supports_native_structured_output`（ACP 均为 `false`；Direct HTTP 系统指令为 `true`，原生 `json_schema` **在未通过探测或模型验证证实前默认保守为 `false`**，走强边界文本 JSON 约束 + 确定性验收自修，避免第三方兼容网关报 HTTP 400）；
   - `ModelDescriptor` 新增轻量可选三态收窄字段（`Option<bool>`：`structured_json_schema`、`temperature`，`None` 表示未观测并走保守策略）；`InferenceInput.temperature` 默认留 `None`；
   - **槽位映射保持克制**：`CapabilityId` 多对一映射默认 `AiBusinessSlot`（未来按需最多增加 1 个聚合槽位如 `asset.organization`），并在设置中预留可选 `capabilityOverrides: Map<CapabilityId, AiBusinessBinding>` 供高级用户按需单独覆写；全链路严守无跨实例静默回退红线。

### 决策 4：权限务实策略与扩展接口预留

依据 ACP 协议实查事实（`backend/agent_engine/src/drivers/{codex,claude,antigravity,generic_acp}`）：宿主在会话建立时下发 `PermissionMode`，且 Agent 需权限时经 `session/request_permission` 回调宿主（同时受账号/企业策略上限约束）。

- **现阶段务实策略**：直接遵守所使用 ACP 账号本身配置的权限模式（不做复杂的“实例 ∩ 能力”权限叠加裁剪与前台弹窗体系）；无工具纯文本变换能力（如卡片翻译、提示词优化）继续保持无工具调用。
- **扩展接口预留**：在 `ai_orchestration::engine` 强制定义清晰的 `PermissionPolicy` 与 `ApprovalHandler` 扩展 Trait/Seam，使未来权限产品形态定型后，无需改动能力契约与编排骨架即可无痛接入三态策略（`AutoAllow / AskUser / AutoDeny`）、前台运行时请权与后台无人值守 `awaiting_gate`。

### 决策 5：主库微编排持久化模型与 ADR-0025 跨进程刷新

- **必须落主库 `assetiweave.db`（非 `control_plane.sqlite`）**：
  1. 语义归属：微编排记录属于本地资产加工流水，不属于外部 Provider 算力资源；
  2. 单事务原子性：审批门确认、任务状态更新、资产写盘、水位推进与 `bump_state_revision_sqlx` 必须在同一 `BEGIN IMMEDIATE` 事务内完成；
  3. 依赖洁净：天然接入 ADR-0025 跨进程同步，且 `asset_service` 生产无需依赖 `agent_providers`；
  4. 对外部 Provider 实例仅存逻辑引用 `provider_instance_id: Option<String>`，严格遵守 [ADR-0024](./0024-t3-control-plane-and-multi-db-architecture.md) 零跨库外键。
- **Wave 3 中性 5 表**（通过 `backend/asset_core/migrations/` 建表，写归属登记至 `ai_orchestration`）：
  - `capability_runs`（一次编排运行及状态/摘要）
  - `capability_run_tasks`（批次/子任务状态与断点游标）
  - `capability_run_attempts`（每次模型派发审计：实例、模型、结构化模式、耗时、用量、修复次数与失败原因）
  - `capability_run_gates`（人工审批门提案与幂等应用状态）
  - `capability_automations`（触发规则、运行历史与零 AI 成本确定性 `precheck`）
- **ADR-0025 跨进程刷新**：
  - Wave 1–2 不新增 `StateDomain`（卡片翻译落盘直接 bump 既有 `StateDomain::Conversations`）；
  - Wave 3 引入上述 5 表时，正式扩展第 6 域 `StateDomain::Orchestration`，与编排写事务同事务自增修订，桌面端经唯一 `state-invalidated` 通道实时刷新（并同步补充 ADR-0025 修订说明）。

### 决策 6：标杆能力迁移契约、统一操作面与老代码硬清除纪律

**硬清除纪律**：每个能力在新底座验收通过后，**同阶段直接删除**对应旧实现与旧事件轨道，绝不长期保持新旧双轨并存。

1. **卡片翻译 & 提示词优化（Wave 1–2 首发标杆）**：
   - **保留**：仅保留 `conversations` 切片中的 `*_translations` `(session_id, content_hash)` 内容寻址存储表与纯读写原语。
   - **契约与模板分层**：服务端持有版本化不可变系统模板（输出 Schema 与占位符保护规则永不可被用户覆盖）；用户设置演进为 `customInstructions: Option<String>` 并在隔离段注入。`backend/asset_core/src/runtime/app_settings_canonical.rs` 规范化时，命中历史默认模板自动归零为 `None`（跟随服务端最新版），用户真正手改的内容无损迁入 `customInstructions`；前端删除全部默认模板常量与拼接函数。
   - **确定性分段与占位符保护**：冻结整块不可译区（围栏/缩进代码块），将行内代码、URL、文件路径与模板变量替换为占位符，按段切片 → 结构化 Dispatch → 校验段 ID 1:1 对齐及占位符零丢失/零伪造 → 有界自修 → 回填并由服务端直接原子落盘 `*_translations`（支持可选纯预览模式供 Prompt 页复用）。
   - **任务轨道收口**：异步翻译收口为 ADR-0017 `TaskPipeline`（`user_visible: false`）。
   - **同阶段删除**：`backend/conversations/src/translation/workflow.rs`、`backend/asset_service/src/delegates/ai_translation.rs`、私有事件 `ai-execution://task-updated`（`scripts/private-task-events-baseline.json` 棘轮归零）、`frontend/src/app/backgroundTasks/AiExecutionTaskProvider.tsx`、`desktop` 侧重复的 `BackgroundTaskRegistry` AI 分支、未实现的 `google / apple` 枚举与前端模板拼接逻辑。
2. **Memory 认知提炼（Wave 3）**：
   - **保留**：仅保留 [ADR-0018](./0018-markdown-first-branch-memory-architecture.md) 定义的 `.state/projects/<slug>.json`、水位、Markdown 渲染与纯读写原语。
   - **重写**：从零按「三要素」实现——确定性旧→新分批与水位短路（绑定失效立刻将 Run 标为 `Failed(ai_binding_needs_repair)`，根治静默跳过）→ 真三档渐进取证（L1 `outline` → 按需下钻 L2 `process` / L3 `detail` / `card get`）→ 确定性验收自修（无遗漏会话、引用/轮次真实存在、杜绝造假节点）→ 单轨原子落盘 `.state/` + 渲染 Markdown + 推水位（失败任务不推水位，支持断点续跑）。
   - **同阶段删除**：`backend/memory/src/workflows/{reasoning_loop,session_branch_workflow,memory_pipeline,memory_workflow_recent_project,memory_workflow_global,session_coordinator}.rs`。
   - **Skill 双模薄外皮**：`builtin-assets/skills/assetiweave-memory-generation/SKILL.md` 默认优先引导调用 `aiwc memory generate --format json`（直跑同一底座）；同时保留用户显式要求当前外部 Agent 亲自提炼的手动纯读写路径，其提交格式通过 `aiwc ai capability schema memory.cognition` 动态导出，消除规则双写漂移。
3. **深度回忆 Recall（Wave 4）**：
   - **彻底切离旧 MCP**：不兼容 `AgentRecallToolScope` MCP 路径；在新底座以 `aiwc` CLI 工具面与统一验收契约从零重写。
   - **同阶段删除**：`backend/memory/src/recall/memory_recall_executor.rs` 与旧 `AgentRecallToolScope` MCP 胶水。
4. **统一对外操作面**：
   - 桌面 UI、`aiwc` CLI、Skill 与后台 Automation 全部调用 `AppService::ai_orchestration()`：同时暴露通用控制面（`list_capabilities`、`get_capability_schema`、`list_runs`、`get_run`、`cancel_run`、`decide_gate`、`respond_approval`）与强类型高频业务入口；
   - `aiwc` 保留 `aiwc ai run <slot>` 向后兼容，新增统一子命令族 `aiwc ai capability <list|schema|run>`、`aiwc ai runs <list|show|cancel>`、`aiwc ai gate <list|approve|reject>`，以及语义快捷命令 `aiwc memory generate`（变更 CLI 契约时按仓库红线同步更新 `package.json` 流程与内置 Skill）。

---

## 3. 备选方案与否决理由（Considered Options）

1. **引入重型 SWE 多 Agent 编排或会话正文 Event Sourcing 双写**：与个人 AI 资产中枢定位严重错位，引入高昂投影与运维复杂度。否决。
2. **走宿主 MCP 作为内部能力取证工具面**：与“以 `aiwc` CLI 为唯一工具面”原则冲突，造成外部 Skill（CLI）与内部执行（MCP）双套工具契约漂移。否决。
3. **将编排底座塞入 `asset_core` 或置于业务切片之下**：前者违反 ADR-0029 纯内核 8 目录红线；后者导致资产切片仍混杂 AI Prompt 与跨资产编排逻辑，难以处理同时横跨对话、Skill 留痕与 Memory 的能力。否决。
4. **软件后台直接拉起全权限 ACP 裸跑 `SKILL.md`**：无法插入确定性验收与提案审批门，依赖 `/tmp`、`PATH` 与外部进程锁（跨平台脆），历史对话含间接 Prompt 注入风险，且无法承接翻译等非 Agent 能力。否决。
5. **将微编排 5 表放进 `control_plane.sqlite`**：混淆算力控制面与本地资产加工流水，破坏 Gate/Task 与资产落盘及 `state_revisions` 的单事务原子性。否决。
6. **将 ACP 视为临时过渡期、只围绕未来内置 HTTP Agent 做架构**：违背官方订阅（BYOS）长期为主力合规通道的产品现实。否决。

---

## 4. 分期演进路线（Wave 1–4）

| 阶段 | 核心交付 | 老代码清理 | 验收要点 |
| --- | --- | --- | --- |
| **Wave 1 · 底座立柱** | `agent_contracts` 共享 `InferenceInput`、保守能力增量、同会话无痕多轮与结构化 `ApprovalRequested`；`asset_core::contracts::CliPolicyScope`；`agent_providers` 透传结构化字段；新建 `backend/ai_orchestration`（三要素引擎、注册表、验收自修、权限接口 Seam）与 `asset_service` 装配及全部门禁登记 | 无（纯 Expand 搭建新底座） | 单测覆盖能力协商、截断拒修复、同会话无痕多轮回收、DAG 与导出策略门禁全绿 |
| **Wave 2 · 首发标杆清零** | 迁入 `translation.card`、`prompt.optimization`（含分段/占位符保护、服务端直接落盘、模板分层与 `customInstructions` 无损迁移）；异步翻译收口 ADR-0017 `TaskPipeline`；沉淀 `session.title` / `context.handoff`；上线 `aiwc ai capability <list|schema|run>` | 删除 `conversations/src/translation/workflow.rs`、`delegates/ai_translation.rs`、`ai-execution://task-updated`（基线归零）、`AiExecutionTaskProvider`、`google/apple` 枚举与前端模板拼接 | Direct HTTP 与 ACP 均跑通分段翻译与提示词优化，切页不丢译文，私有事件棘轮清零 |
| **Wave 3 · 微编排与 Memory 闭环** | 落主库 5 张编排表与 `runs/` 状态机；扩展 `StateDomain::Orchestration`（同步修订 ADR-0025）；落齐探索类双通道（ACP 原生受控 `aiwc` + 进程内代理兜底）；从零重写 Memory 认知提炼并落地 `aiwc memory generate`、`aiwc ai runs/gate`；瘦身 `assetiweave-memory-generation/SKILL.md` | 删除 `memory/src/workflows/{reasoning_loop,session_branch_workflow,memory_pipeline,memory_workflow_recent_project,memory_workflow_global,session_coordinator}.rs` | 真三档取证、无假节点、绑定失效显式失败、断点续跑与跨进程刷新端到端验收 |
| **Wave 4 · Recall 重写与自动化扩展** | 基于 `aiwc` CLI 重写深度回忆 Recall；启用 `capability_automations`（含零 AI 成本 `precheck`）；接入基于 Skill 调用留痕的话题自动归组（F2） | 删除 `memory/src/recall/memory_recall_executor.rs` 与 `AgentRecallToolScope` MCP 胶水 | 全仓零 Recall MCP 残留，定时与归组端到端闭环 |

**明确不在本 ADR 范围内（避免越界吞并）**：话题 B2（号池 CRUD 与 429 故障转移路由）、话题 E（替换单聊/群聊旧 Mock 工作区）、Direct HTTP Anthropic Messages 协议扩展、未来独立内置小型 Agent Crate、以及 `backend/accounts` 历史 `AccountDomain::Acp` 清理与 Spec 06 跨平台账号主体。

---

## 5. 架构红线与防漂移门禁清单（Invariants & Guards）

1. **Wave 1 新增 `backend/ai_orchestration` 必须同步登记 7 处工作区配置与守卫**：
   - 根 `Cargo.toml`（workspace members 与共享依赖）；
   - `workspace-hack`（`cargo hakari generate && cargo hakari manage-deps --yes`，严禁手改生成区块）；
   - `scripts/workspace-dep-policy.json`（锁定 DAG 方向与禁用直接依赖）；
   - `scripts/check-crate-export-policy.mjs`（默认私有、精选 `pub use`、禁四层横切目录）；
   - `scripts/table-ownership.json`（Wave 3 登记 5 张编排表归属）；
   - `scripts/change-impact.mjs`（映射变更域与测试联动）；
   - `deny.toml`（依赖许可与 wrapper/ban 规则）。
2. **既有仓库红线全量适用**：
   - `scripts/private-task-events-baseline.json` 在 Wave 2 收口时将 `ai-execution://task-updated` 棘轮清零；
   - SQLite 写事务强制 `BEGIN IMMEDIATE`；裸 `*_tx` 原语仅收 `&mut sqlx::SqliteConnection` 且禁内置 `bump_state_revision_sqlx`；
   - 单业务文件规模 ≤1000 行（500 行关注线）；Rust 单元测试分离至同级镜像 `*_tests.rs`；集成测试仅下沉至白名单聚合入口；
   - 涉及 `backend/cli/` 变更时同步检查并更新 `package.json` 验证脚本与 `builtin-assets/skills/` 对应内置 Skill；
   - 严守单机零租户（ADR-0027）、无跨实例静默回退（#404）与前端设计系统（ADR-0009）。
