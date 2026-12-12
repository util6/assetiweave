# 仓库目录与架构边界

> 最后核对：2026-08-23

本文描述 AssetIWeave **当前代码实际采用的目录结构和职责边界**。它用于回答两个问题：

1. 新文件应该放在哪里？
2. 看到相似实现时，哪个是正式架构，哪个是兼容、生成或历史内容？

代码、测试、构建配置和 CLI `--help` 是当前实现的最终事实来源。GitHub Issue 及其 Agent Brief 是待办工作的执行契约；文档只保存用户需要的说明、已提炼的知识与必要的决策理由，不能形成与实现竞争的总册。

## 1. 运行时总览

```text
React frontend
  -> frontend/src/services
  -> Tauri commands
  -> src-tauri/src/adapters/tauri
  -> src-tauri/src/backend/application/AppService
  -> backend capabilities / scanner / planner / executor / conversations / store
  -> SQLx-managed SQLite and local filesystem

Go CLI
  -> Rust JSON-RPC engine
  -> command registry
  -> src-tauri/src/adapters/engine
  -> src-tauri/src/backend/application/AppService
  -> the same business and storage layers
```

核心约束：

- 前端和 Go CLI 都不能直接写 SQLite，也不能各自实现挂载规则。
- App 自有数据库 schema 只能通过 `src-tauri/migrations/` 中的 SQLx migration 演进。
- `AppService` 位于 `src-tauri/src/backend/application/`，是桌面命令与 Engine 共用的应用服务入口。
- 文件扫描、挂载判断、计划和执行规则以 Rust 实现为准。
- Go CLI 负责命令体验、插件、策略接入和自更新，不复制 Rust 业务逻辑。
- `agent-docs/generated/surface-matrix.md` 与 `src-tauri/src/adapters/engine/surface_mapping.rs` 是由 `pnpm gen:surface-matrix` 生成的接口覆盖物，不应手工编辑。
- `frontend/src/mock/` 只用于浏览器预览和后端不可用时的兜底，不是另一套数据源。

## 2. 仓库根目录

| 路径 | 状态 | 职责 | 不应放入 |
| --- | --- | --- | --- |
| `frontend/` | 正式 | React、TypeScript、Vite 前端 | SQLite、文件系统写入、挂载算法 |
| `src-tauri/` | 正式 | 完整 Rust 后端，包括 Tauri 壳、Engine、共享模型、存储和本地系统能力 | 前端展示状态、Go CLI 命令文案 |
| `cli/` | 正式 | Go CLI、Engine 客户端、命令树、插件、策略、自更新 | 直接写数据库或自行创建挂载链接 |
| `scripts/` | 正式辅助 | 构建、安装、契约生成和发布审计脚本 | 长期业务逻辑 |
| `assets/` | 正式源码资产 | 应用图标、品牌视觉等跨前端/打包流程复用的静态资源 | 用户运行时资产、构建产物 |
| `builtin-assets/` | 正式源码资产 | 官方 Conversation Adapter、内置 Skill、Catalog v1/v2 元数据和适配器测试；所有产品内置资产的唯一源码锚点 | 用户运行时副本、构建产物、手工维护的交付副本 |
| `docs/` | 正式文档 | 面向用户的指南与经提炼的长期知识 | Agent 工作材料、生成参考、任务计划 |
| `agent-docs/` | Agent 工作材料 | 治理规则、ADR、Feature Plan、调研、归档和生成参考 | 用户指南、与代码竞争的全局现状描述 |
| `CONTEXT.md` | 领域词汇表 | 已解决的项目特有术语 | 实现细节、规格、任务清单 |
| `.specstory/` | 本地历史，已忽略 | 本地工具生成的会话记录 | 项目源码或需要维护的正式文档 |
| `dist/` | 生成，已忽略 | Vite 构建产物 | 手工编辑内容 |
| `target/`、`src-tauri/target/` | 生成，已忽略 | Rust 和本地 CLI 构建产物 | 源文件 |
| `node_modules/`、`frontend/node_modules/` | 生成，已忽略 | 包管理器依赖 | 项目代码 |

`Cargo.toml`、`package.json`、`pnpm-workspace.yaml` 是仓库级构建入口。不要在子目录重新建立一套重复的 workspace 或版本来源。

`builtin-assets/` 的目录边界如下：

- `builtin-assets/adapters/`：官方 Adapter 与发布包的唯一源码；Tauri/Engine 编译时直接嵌入所需文件。
- `builtin-assets/skills/`：随产品发布的只读系统 Skill 源码；Rust 启动时将其安装到 `~/.assetiweave/skills/.system`。
- `builtin-assets/index.json`、`history/`、`catalog.json`：Adapter Catalog v2 与 legacy 兼容元数据。
- `builtin-assets/agent-market/`：固定版本 Agent Catalog、distribution 元数据和 release evidence；发布检查通过后才可更新 bundled catalog。
- `builtin-assets/adapters/`：官方 Conversation Adapter 与发布包的唯一源码（本地对话适配器由 Rust 编排并经 Node 子进程执行；网页站点仅保留 `conversation-adapter.json` 与 `adapter.js` 离线投影器，在线拉取已由浏览器伴侣扩展承担）。
- `~/.assetiweave/conversation-adapters/`：用户运行时工作区和不可变版本目录，不属于仓库源码。

`assets/` 的目录边界如下：

- `assets/app-icons/icons.ts`：第三方 APP 图标的唯一源码文件；按 APP 分组直接保存 SVG markup 和 legacy 映射。
- `assets/assetiweave/`：AssetIWeave 自身的统一图标资源目录；`source/` 保存设计源图，`app-icon-display.png` 用于正常展示，`app-icon-minimized.png` 用于最小化状态，`icon.png`、`32x32.png`、`128x128.png`、`128x128@2x.png`、`icon.icns` 和 `icon.ico` 为 Tauri 打包产物。不与第三方 APP 的 SVG markup 混写到 `icons.ts`。
- 图标名称、启用状态、强调色和用户自定义 SVG 仍属于全局设置/数据库，不复制到这个源码文件中。

## 3. 前端目录

### 3.1 顶层职责

| 路径 | 职责 | 放置判断 |
| --- | --- | --- |
| `frontend/src/app/` | App 入口、全局 Provider、应用级能力 | 只放全局装配，不放页面业务 |
| `frontend/src/layouts/` | 长期存在的应用布局壳 | 侧栏、导航、页面外框 |
| `frontend/src/router/` | 内部导航模型、routeKey 和页面解析 | 当前不是 URL Router，不要另建 React Router 路由树 |
| `frontend/src/pages/` | 页面级编排 | 组合 hooks、领域组件和工具栏，不沉淀通用控件 |
| `frontend/src/components/` | 可复用 UI 与领域组件 | 按下面的组件层级放置 |
| `frontend/src/hooks/` | 页面/领域控制器与 React 状态编排 | 跨多个组件的操作流程 |
| `frontend/src/services/` | Tauri command 调用和边界适配 | 所有前端到 Rust 的调用入口 |
| `frontend/src/schemas/` | 运行时响应校验 | 校验跨进程数据，不承载 UI 状态 |
| `frontend/src/types/` | 前端共享 TypeScript 类型 | 不重复定义组件内部私有类型 |
| `frontend/src/store/` | 全局 Provider 状态 | 主题、设置等跨页面状态 |
| `frontend/src/theme/` | 主题 schema、token 和组件 recipe | 颜色、阴影、边框等视觉规则 |
| `frontend/src/styles/` | Tailwind 层和少量全局样式 | 不为单个组件建立全局选择器 |
| `frontend/src/i18n/` | 文案、导航翻译和本地化 Provider | 所有可见固定文案 |
| `frontend/src/manuals/` | routeKey 对应的应用内使用手册 | 不把手册内容塞进 `pages/` |
| `frontend/src/mock/` | 浏览器预览兜底数据 | 不参与 Tauri 正式运行时的数据写入 |
| `frontend/src/config/` | 静态资源配置和前端适配器 | 不放动态用户设置；原始 APP 图标维护在 `assets/app-icons/icons.ts` |
| `frontend/src/utils/` | 无 React 状态的纯工具函数 | 不调用 Tauri、不维护全局状态 |
| `frontend/src/lib/` | 第三方或底层通用适配 | 不作为无法分类代码的收容目录 |

### 3.2 组件层级

`frontend/src/components/` 采用以下层级：

| 路径 | 层级 |
| --- | --- |
| `components/ui/` | 最底层通用控件，例如 Button、Input、Switch |
| `components/foundation/` | AssetIWeave 设计系统基础件，例如 Panel、DialogFrame、EmptyState |
| `components/common/` | 跨领域复合组件，例如确认框、数据工具栏 |
| `components/assets/`、`groups/`、`sources/` 等 | 领域组件，只服务对应业务概念 |

新增弹窗必须使用 `components/foundation/DialogFrame.tsx`。不要在领域目录重新实现 overlay、header、close button、滚动 body、全局 scroll lock 或固定 footer。层级使用 `layer`，overlay、container、panel 分别使用 `overlayClassName`、`containerClassName`、`className`，不要从 overlay class 反推其他层的语义。

组件落点顺序：

1. 只在一个页面使用：先放对应领域目录。
2. 被多个领域复用：提升到 `common/`。
3. 定义视觉或交互基础规范：放 `foundation/`。
4. 纯输入控件：放 `ui/`。

不要为了“以后可能复用”提前建立新的 primitives 层。

## 4. Rust 后端目录

### 4.1 单一后端包

仓库只维护一个 Rust package：`src-tauri/`。桌面程序和 stdio Engine 都通过
`assetiweave_lib` 复用同一套后端代码，不再拆分独立 core crate。

`src-tauri/src/backend/models/` 是普通的后端共享模型模块，不代表 DDD 分层：

- `assets.rs`：Source、Asset、Profile、Mount、Deployment 等共享数据结构。
- `conversation.rs`：Conversation 标准化模型和纯辅助函数。
- `mod.rs`：仅负责模块导出。

模型、存储、服务和接口都留在 `src-tauri/src/` 内，按职责分模块即可。不要为了形式上的
“领域纯净”再建立 `domain`、`application`、`infrastructure` 或新的 workspace crate。

### 4.2 `src-tauri/src` 模块边界

| 路径 | 职责 |
| --- | --- |
| `main.rs` | 桌面二进制入口，不放业务逻辑 |
| `bin/assetiweave-engine.rs` | Engine 二进制入口，不放业务逻辑 |
| `lib.rs` | Tauri 插件、状态、关闭前同步/备份和 command handler 装配 |
| `adapters/tauri/` | Tauri command handler、command 函数和后台任务注册表 |
| `adapters/engine/` | stdio JSON protocol、command registry/runtime、风险策略和 transport |
| `adapters/app_state.rs` | Tauri 共享状态和后台任务/退出控制 |
| `adapters/platform.rs`、`adapters/cli_tools.rs` | 平台集成和本地 CLI 工具辅助 |
| `backend/application/` | `AppService` 和按领域拆分的应用工作流入口 |
| `backend/capabilities/` | catalog、sources、profiles、groups、mounts、fs utils 等可复用能力 |
| `backend/runtime/` | `AppRuntime`、`AppError`、`TaskRuntime` 和运行时生命周期投影 |
| `backend/extension_kernel/` | Agent/Conversation 共用的身份、兼容性、Host probe、进程调用、快照与生命周期原语；领域只提供 kind/inspect seam |
| `backend/agent_market/` | Agent Catalog、缓存、安装/更新/卸载 workflow、运行时 registry 和 ACP/native manifest |
| `backend/target_catalog/` | Target Provider 描述目录；defaults、detection、planner 和 mount 通过 provider descriptor 工作 |
| `backend/models/` | 后端共享数据模型和无副作用辅助函数 |
| `backend/dto/` | 跨 Tauri/Engine 暴露的 DTO |
| `backend/scanner/` | Source 遍历、分类、描述、Git/source metadata 和 hash |
| `backend/planner/` | 根据 `asset_mounts`、profile 和目标状态生成可解释部署计划 |
| `backend/targeting.rs` | 目标路径计算和真实挂载状态判断 |
| `backend/executor/` | 执行计划、文件系统安全边界和部署状态写入 |
| `backend/host_paths.rs` / `app_paths.rs` | 可移植路径锚点、宿主解析、展示路径和 App 默认目录 |
| `backend/host_filesystem.rs` | 平台路径比较、目录边界、软链接和遍历行为适配 |
| `backend/store/` | SQLx database 初始化、migration、SQL 常量、codec 和各领域 repository |
| `backend/asset_core/src/infrastructure/conversations/` | Conversation adapter、官方/外部来源读取、离线快照投影与标准化 |
| `backend/asset_core/src/application/web_bridge/` | 127.0.0.1 本地网页伴侣桥接（配对鉴权、长轮询调度、多账号增量入库） |
| `backend/defaults.rs` | 内置 Source、Profile、导航等默认值 |
| `backend/path_utils.rs` | 通过 host path 层提供路径展开/展示，并承载 Git 路径和 hash 等共享工具 |
| `backend/app_settings.rs`、`data_backup.rs`、`logs.rs`、`operation_log.rs` | 设置、备份、日志和操作记录 |

### 4.3 当前过渡热点

以下文件是正式入口，但已经是集中度较高的过渡热点：

- `src-tauri/src/backend/application/*.rs`
- `src-tauri/src/adapters/tauri/commands.rs`
- `src-tauri/src/backend/dto/types.rs`
- `frontend/src/types/index.ts`
- `frontend/src/manuals/registry.ts`

它们不是 legacy，也不能另建 `service_v2.rs`、`commands_new.rs` 或第二套 `types/` 来绕开。新增代码应遵循：

- `backend/application` 只保留跨 repository/领域模块的工作流编排；
- `adapters/tauri` 只保留接口适配、状态读取和后台任务编排；
- `adapters/engine` 只保留协议、风险策略、schema 和 handler 注册；
- 纯扫描、计划、执行、解析逻辑进入对应领域模块；
- SQL 进入 `backend/store/` 对应 repository；
- 领域增长到难以浏览时，拆分现有模块并通过 `mod.rs` re-export；
- 拆分必须同步迁移调用方和测试，不保留永久双轨入口。

## 5. Go CLI 目录

| 路径 | 职责 |
| --- | --- |
| `cli/cmd/` | Cobra 命令、参数和用户交互 |
| `cli/errs/` | CLI 稳定错误分类 |
| `cli/extension/platform/` | 对外插件构建接口 |
| `cli/internal/client/` | Rust Engine 进程与协议客户端 |
| `cli/internal/schema/` | Engine 契约读取和生成的命令元数据 |
| `cli/internal/cmd*`、`hook/`、`protocol/` | 命令元数据、策略、hook 和协议辅助 |
| `cli/internal/platform/` | CLI 插件运行时和本地平台能力 |
| `cli/internal/update/`、`selfupdate/` | 更新检查与二进制替换 |
| `extensions/web-companion/` | 浏览器伴侣 MV3 扩展（零 AI DOM 注入，多账号无感增量同步至 `LocalWebBridge`） |
| `cli/` | 历史 Go Cobra 客户端代码（只读归档，不参与日常编译与发布） |

必须交给 Rust Engine 的内容：

- Source、Asset、Group、Profile 和 Mount 持久化；
- 扫描和资产身份判断；
- 挂载状态、计划和执行；
- 对 SQLite Catalog 的任何写入。

## 6. 生成文件与契约

`cli/internal/schema/contract.json` 是生成后提交的契约快照：

```text
desktop/src/adapters/engine/registry/          # CommandSpec 注册表（唯一真相源）
  -> pnpm engine:build && pnpm cli:contract
  -> scripts/generate-cli-contract.js 调用 assetiweave-engine 的 system.contract
  -> cli/internal/schema/contract.json
```

规则：

- 契约的真相源是 Rust 侧 `CommandSpec` 注册表（方法名、`canonical_method`、`risk`、`exposure`、CLI verb 与参数 schema）。Rust `aiwc` 通过 In-Process CLI `AppService` 直接消费同一门面，并不读该 JSON；快照的职责是「生成后提交、可 diff 审计」。
- `cli/` 下的 Go 客户端已归档脱钩（不参与日常编译与 CI），`contract.json` 保留在原路径以维持 ADR-0004 的既有引用。
- 修改 Engine command、参数 DTO、风险、exposure 或 CLI verb 后必须运行 `pnpm cli:contract` 并一并提交差异。
- 不手工修改 `contract.json` 来“修复”CLI。
- 注册表 ↔ Tauri 命令 ↔ CLI 表面的映射由 `pnpm check:surface-matrix` 校验（产物为 `agent-docs/generated/surface-matrix.md`）。
- 生成文件必须能由单一命令重建。
- `dist/`、`target/` 和 `node_modules/` 不提交，也不作为代码审查依据。

## 7. 文档体系与事实来源

文档按读者与稳定性分层：

| 类型 | 位置 | 唯一职责 |
| --- | --- | --- |
| 已实现行为 | 代码、测试、构建配置、CLI `--help` | 当前事实来源 |
| 待办工作 | GitHub Issue 与 Agent Brief | 工作契约 |
| 领域语言 | `CONTEXT.md` | 项目特有术语的简明词汇表 |
| 架构决策 | `agent-docs/adr/` | 难逆转、非显而易见且有真实取舍的决定 |
| 用户文档与长期知识 | `docs/` | 用户指南与从工作中提炼的稳定知识 |
| 工作材料 | `agent-docs/feature-plans/`、`work/`、`archive/` | 方案、调研、执行轨迹和必要追溯 |
| 生成参考 | `agent-docs/generated/` | 由单一命令重建的参考产物 |

规则：

1. 新文档按需创建；同一含义只能有一个权威位置。
2. Feature Plan、调研和审计不构成当前架构或产品状态；完成后只提炼仍有价值的知识或 ADR，其余归档或删除。
3. ADR 编号按“决策日期 → 记录日期 → Git 证据”排序。每份 ADR 都标明决策日期、记录日期和对应提交。
4. `docs/` 不保存全局需求、设计或任务总册；这类状态分别由 Issue、实现和 Git 历史表达。
5. 文档引用失效时，更新引用或删除过时材料，不保留空壳兼容路径。

## 8. 新文件落点决策

新增文件前按顺序判断：

1. **是否是用户界面？**
   - 页面编排放 `pages/`；
   - 领域 UI 放 `components/<domain>/`；
   - 全局布局放 `layouts/`；
   - 公共视觉基础件放 `components/foundation/`。
2. **是否调用 Tauri？**
   - 前端调用统一放 `services/`；
   - 不允许页面或 utils 直接新增 `invoke(...)`。
3. **是否是 Rust 业务规则？**
   - 纯共享模型/算法放 `backend/models/` 或对应领域模块；
   - 应用工作流放 `backend/application/`；
   - App 自有 SQLite 读写放 `backend/store/`，schema 变化放 `src-tauri/migrations/`；
   - 文件扫描/计划/执行放 `backend/scanner/`、`backend/planner/`、`backend/executor/`。
4. **是否是 CLI 特有体验？**
   - 放 `cli/`；
   - 若会改变业务数据，最终必须调用 Engine。
5. **是否是说明或设计？**
   - 用户说明与稳定知识放 `docs/`；
   - Agent 方案、审计、ADR 与生成参考放 `agent-docs/`；
   - 领域词汇只放根目录 `CONTEXT.md`；
   - 不提交工具会话历史。

如果一个文件无法按以上规则落点，先检查它是否混合了多个职责，而不是创建 `misc/`、`shared2/`、`legacy/` 或 `new/`。

## 9. 防止历史包袱的迁移规则

### 禁止的做法

- 新增 `FooV2`、`NewFoo`、`LegacyFoo` 后无限期并存。
- 在页面、CLI 或 mock 中复制 Rust 业务规则。
- 为一个领域建立第二套 service、types、schema 或 dialog 基础组件。
- 仅增加新入口，不迁移旧调用方。
- 把生成目录或本地历史加入 Git。

### 正确迁移方式

1. 明确旧入口、目标入口和所有调用方。
2. 先给目标行为补测试。
3. 迁移调用方。
4. 删除旧实现、旧导出和旧样式。
5. 搜索残留引用。
6. 运行对应验证。

确实需要兼容层时，必须满足：

- 名称明确表达 compatibility/adapter，而不是模糊的 `old`；
- 只有一个方向：旧入口委托给新入口；
- 不包含独立业务状态；
- 文档或 issue 中写明删除条件。

## 10. 变更检查表

提交结构性改动前检查：

- [ ] 没有新增第二套业务事实来源。
- [ ] 前端没有绕过 `services/` 调用后端。
- [ ] CLI 没有绕过 Engine 写数据或挂载文件。
- [ ] SQL 位于 `store/`，纯领域逻辑位于对应领域模块。
- [ ] 新弹窗和视觉基础件复用全局 foundation。
- [ ] 新类型没有与 core、Rust DTO 或现有前端类型重复。
- [ ] 旧入口、旧样式和旧测试已随迁移删除。
- [ ] 生成契约已更新。
- [ ] 没有把已实现行为、待办契约、领域术语、ADR 与工作材料写成重复的事实来源。
- [ ] 已运行受影响范围的类型检查、测试和构建。

## 11. 当前审计结论

截至 2026-07-02，仓库中没有发现被 Git 跟踪的 `old/`、`legacy/`、`v2/` 或完整重复前后端源码树。当前风险主要不是“遗留目录太多”，而是少数应用入口、DTO 和前端类型仍容易再次变成职责汇聚点：

1. `adapters/tauri/commands.rs` 与 `backend/application/*.rs` 需要继续保持接口适配和业务编排分离。新能力不能把非 Controller 逻辑堆入 command。
2. `AGENTS.md`、`CONTEXT.md` 与相关 ADR 已指向当前 `adapters` + `backend` 结构；后续代码移动必须同步更新受影响的知识或决策文档。
3. Rust core、Tauri DTO 和 TypeScript 类型之间存在跨进程必要映射。新增字段应从 Rust 模型/DTO、command contract、前端 schema 到 TypeScript 使用方成链更新，不能只复制一个新接口。
4. `frontend/src/mock/` 与真实 Tauri service 并存是预览机制，不是双后端。正式运行时错误不能通过新增 mock 分支掩盖。
5. `.specstory/`、`.DS_Store`、`dist/`、`target/` 和 `node_modules/` 均属于本地历史或生成内容，已经通过 `.gitignore` 隔离，不构成正式架构。

后续架构治理应优先拆解职责热点和修正文档漂移，而不是新建平行目录。
