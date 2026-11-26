## Problem Statement

完成 Wave 1（S02～S05）后，全新的 T3 风格多账号 Provider 引擎与 `agent_providers` 持久化底座已经就绪，但桌面宿主、原生 CLI、前端设置界面以及 `asset_core` 仍停留在旧版单实例 `Agent 市场` 架构上：

1. **旧版 B 类代码仍滞留在 `asset_core` 与桌面壳中**：`asset_core` 内仍残留旧 `Agent 市场`、ACP 主动探针、单实例安装仓储与 `agent_execution_bindings` 表；桌面壳中还遗留超长历史债 `agent_market` 命令模块与违规私有事件轨道。
2. **主库与存量边界亟待安全收口**：必须清理主库中不再使用的旧 Agent 执行数据，同时**严禁误伤**共用 `app_extensions` 三表的对话适配器市场以及专职服务网页会话同步的 `accounts` / `web_sync_account_configs` 表。
3. **用户尚无可视化的多账号 Providers 管理入口**：前端设置页仍是旧的单实例 Agent 市场视图，用户无法在界面上配置共享运行时、管理多个 Antigravity / Codex / Claude / Generic ACP 账号实例、查看多账号额度条或一键导入 Cockpit 账号。
4. **消费方尚未正式切上新底座**：卡片翻译、Memory 提炼/召回与提示词优化仍在使用旧执行器，尚未享受到新多账号实例路由能力。

## Solution

完成 **Phase 1 端到端闭环切换与旧 B 类整包清退**：

- **桌面宿主与原生 CLI 装配新底座**：在桌面全局 `AppState` 与原生 CLI（`aiwc`）中装配 `agent_providers`（注册 S02～S04 四大真实驱动），将 `AssetCoreExecutionBridge` 注入 `asset_core` 的 `AppRuntime`，正式接管卡片翻译、Memory 与提示词优化；新增 `providers` 薄 Tauri 命令层与对应 `aiwc provider` 基础命令，所有长耗时操作（托管安装、全量刷新、批量导入）统一接入 ADR-0017 任务中心（Task Center）。
- **整包拔除旧版 `Agent 市场`（B 类）并执行主库安全瘦身**：
  - 彻底删除 `asset_core` 中旧 `Agent 市场` 运行时、应用编排、单实例仓储、`acp_projection` 及桌面旧 `agent_market` 命令与私有事件；
  - 在主库 `assetiweave.db` 新增一条 14 位安全瘦身迁移：`DROP TABLE IF EXISTS agent_execution_bindings`，并仅清理 `app_extensions` 与 `app_extension_catalog_releases` 中 `capability_kind = 'agent'` 的旧记录；**完好保留 `app_extensions` 三表结构继续服务对话适配器市场，完好保留 `accounts` / `web_sync_account_configs` 继续服务网页同步账号**。
- **上线 AssetIWeave UI 风格的「Settings → Providers」页面**：严格遵循 ADR-0009 与前端设计系统（三层组件架构、温润玻璃拟态与圆角标尺、`PillTabs`、`DialogFrame`），在 `frontend/src/services/controlPlane/` 收口调用并构建共享运行时管理、多账号实例卡片列表、Codex Shadow Home / Claude 配置目录向导、Antigravity 浏览器与粘贴授权码登录弹窗、Cockpit 一键预览导入弹窗、多账号额度聚合条，以及为翻译/Memory 选择具体 `provider_instance_id` 的下拉选择器。

## User Stories

1. 作为 AssetIWeave 桌面用户，我希望打开「设置 → Providers」就能看到 Antigravity、Codex、Claude Code 与 Generic ACP 四大驱动分区，并一眼看清每个驱动的共享运行时状态与已配置的多个账号实例，以便集中管理全部执行账号。
2. 作为多账号 Antigravity 用户，我希望在 Providers 页面中点击“新增实例”并完成浏览器授权（或粘贴授权码）添加第二个 Google 账号，且两个账号各自独立显示登录邮箱、可用模型与配额余量。
3. 作为 Codex 多账号用户，我希望在新增第二个 Codex 实例时能通过清晰向导配置共享 `CODEX_HOME` 与独立 Shadow Home，界面明确提示是否兼容同线程切号并在路径冲突时即时报错。
4. 作为 Claude Code 用户，我希望既能添加本机直连订阅实例，也能通过独立 `CLAUDE_CONFIG_DIR` 与自定义环境变量添加 OpenRouter 或本地路由实例，且互不干扰。
5. 作为使用其他 ACP 兼容工具（如 OpenCode）的开发者，我希望能在 Generic ACP 分区添加自定义本地 ACP 命令或从 ACP Registry 选择条目创建实例，并测试连通性与查看可用模型。
6. 作为老 Cockpit Tools 用户，我希望在 Providers 页面点击“从 Cockpit 导入”，先在弹窗中预览可导入、将跳过与冲突的账号列表，勾选确认后一键批量生成对应 `ProviderInstance`。
7. 作为关注后台任务体验的用户，我希望安装共享运行时、刷新全部实例状态或批量导入账号等耗时操作统一出现在右上角任务中心（Task Center）展示多阶段进度，不再卡死界面，也彻底消除旧的私有事件弹窗重复推送问题。
8. 作为使用卡片翻译、Memory 提炼与提示词优化的用户，我希望在相关功能设置中可以直接选择使用哪一个具体的账号实例来执行任务，且我原本保存的旧配置在升级后自动平滑映射到就绪实例、零报错可用。
9. 作为同时使用对话适配器市场与网页会话同步功能的用户，我希望此次升级彻底清理旧版 Agent 市场后，我所有的对话适配器（Antigravity / Codex / Claude / 网页适配器）与网页同步账号数据 100% 完好无损、不受丝毫影响。
10. 作为习惯命令行的开发者，我希望通过原生 `aiwc provider list` / `aiwc provider status` 命令在终端毫秒级查看所有已配置账号实例的状态、模型与限额摘要。

## Implementation Decisions

### 1. 桌面宿主、CLI 与 ADR-0017 任务中心集成
- 桌面 `AppState` 并列持有 `AppRuntime`（资产面）与控制面运行时（`ProviderService`）；启动装配时把 `AssetCoreExecutionBridge` 注入 `AppRuntime`，完成依赖倒置闭环。
- 桌面新增薄 `providers` Tauri 命令域，严格遵循“只做参数转换与委托、不写业务逻辑”的红线，并同步纳入命令基线清单。
- 所有 >1s 的 Provider 管理操作（托管安装/卸载、显式全量刷新、批量 Cockpit 导入）必须通过统一任务中心（Task Center）声明至少 2 个编译期常量阶段（`PipelineDescriptor` + RAII 阶段守卫），统一发射 `task-updated` 信封，前端通过 `TaskCenterProvider` 与 `taskInvalidationRegistry` 聚合刷新。
- 原生 CLI（`backend/cli`）以 In-Process 方式直连 `ProviderService`，暴露基础 `provider` 只读与刷新子命令（默认支持 `--format json`）。

### 2. 旧 B 类代码清退与主库安全瘦身迁移
- **整包物理移除**：
  - 删除 `asset_core` 下旧版 `Agent 市场` 基础设施、旧 `application/agents` 编排与旧 `agent_installations` / `execution_binding` 仓储及 `acp_projection`；
  - 删除桌面旧 `agent_market` 长文件及所有禁用私有事件轨道（`agent-market://*-task-updated`）；
  - 删除前端旧 Agent 市场服务、Mock 服务残留与旧设置页组件（通过 `pnpm knip` 保证零死代码残留）。
- **主库 14 位安全瘦身迁移**：
  - `DROP TABLE IF EXISTS agent_execution_bindings;`
  - 仅删除 `app_extensions` 与 `app_extension_catalog_releases` 中 `capability_kind = 'agent'` 的旧记录（由外键级联同步清理对应 `app_extension_versions`）。
  - **强护栏**：严禁修改或删除 `app_extensions*` 三表结构（继续服务 `conversation.adapter` 对话适配器市场）；严禁修改或删除 `accounts` 与 `web_sync_account_configs` 表（继续服务网页同步账号）。

### 3. 前端薄 `Transport` 抽象起步与 AssetIWeave UI 规范
- 在 `frontend/src/services/controlPlane/` 建立统一控制面服务门面与薄 `Transport` 接口（本 Spec 先落地 `TauriTransport`，禁止页面与组件直调 `invoke`），为后续 S08 聊天工作台与 S10 `WebSocketTransport` 打好统一调用入口。
- 前端「Settings → Providers」严格遵守 ADR-0009 与 AssetIWeave UI 视觉红线：仅使用 Foundation → Common → Domain 三层组件，圆角标尺严禁 `rounded-sm`/`rounded-md`，分段切换统一使用 `PillTabs`，弹窗统一使用 `DialogFrame` 且底栏保持标准 `h-10` 饱满高度。
- 同步更新 `CONTEXT.md` 与 `AGENTS.md` 中的相关模块说明，保持单一事实源。

## Testing Decisions

- **什么构成好测试**：测试整套切换后的外部可观察行为——主库瘦身迁移后对话适配器与网页账号数据 100% 保留、旧 Agent 市场行与 `agent_execution_bindings` 已清零、`asset_core` 既有翻译/Memory/对话适配器全量测试绿灯、前端 Providers 页面通过 `Transport` 接缝覆盖实例 CRUD/导入预览/额度渲染交互，以及全仓无死代码与 Clippy 零告警。
- **测试接缝（Testing Seams）**：
  - **复用主库迁移与回归接缝**：构造同时包含 `conversation.adapter`、`agent`、`web` 账号与 `agent_execution_bindings` 的存量主库快照，运行新迁移后断言对话适配器与网页账号零损失、旧 Agent 记录清空；随后跑全量 `asset_core` 回归测试（通过注入测试 `AgentExecutionPort`）；
  - **桌面命令与任务中心接缝**：验证 `providers` Tauri 命令委托、命令基线一致性以及长任务通过统一 `task-updated` 流水线完结；
  - **前端薄 `Transport` 与工程门禁接缝**：Vitest 针对 `Transport` 接缝测试 Providers UI 流程；执行 `pnpm rust:clippy && pnpm rust:test`、`pnpm typecheck && pnpm test && pnpm build`、`pnpm knip`、`pnpm cli:test`。
- **待测模块**：主库瘦身迁移、`desktop` 新 Providers 命令层、`backend/cli` `provider` 子命令、`frontend` Providers 服务与设置页面，以及 `asset_core` 全量回归。
- **仓库先例（Prior Art）**：延续本仓库既有 SQLx 迁移回归测试、`baseline_commands` 守卫测试、ADR-0017 后台流水线测试与前端 Vitest 组件测试先例。

## Out of Scope

- 不在本 Spec 中实现交互式长会话聊天工作台与事件溯源编排器（归属 S07 与 S08）。
- 不在本 Spec 中实现 `remote-control` 远程 HTTP/WS 服务（归属 S09）。
- 不在本 Spec 中改动网页同步账号（`#269`～`#271`）的任何界面或后端行为。

## Further Notes

- 本 Spec 属于 **Wave 2（与 S07 完全并行，零文件交集！）**，依赖 S02、S03、S04、S05 全部完成。
- 完成后即宣告 **Phase 1 全面验收达成**：`asset_core` 彻底纯净，AssetIWeave 拥有生产级 T3 风格多账号 Providers 底座。
