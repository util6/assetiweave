# ADR-0030: Rust 内嵌 JS 执行器与四层可插拔会话适配器架构

- **状态**: Accepted（2026-12-27 随 Spec #541 / T01–T10 全部落地并收口）
- **日期**: 2026-12-27
- **修订关系**:
  - 演进并部分取代 [ADR-0007](./0007-decoupled-adapter-and-card-contract.md) 中的外部 Node `stdio-ndjson-v1` 子进程执行模型、多语言外部脚本支持与「每包复制公共策略副本」实现；**完整保留**其外部插件化解析、声明式卡片契约与受控渲染器注册表（禁止插件注入自定义前端 UI）的核心原则。
  - 延续 [ADR-0008](./0008-adapter-stage-noise-cleansing-and-truncation.md)（适配器前置降噪与单 Part 四层安全阀），将其载体收口为本机唯一共享的 JS 公共清洗包 `cleaning`。
  - 延续 [ADR-0017](./0017-unified-background-task-pipeline-and-dual-track-elimination.md)（长耗时同步与扫描必须后台流水线化，不得阻塞 UI 与核心读写）。
  - 延续 [ADR-0024](./0024-t3-control-plane-and-multi-db-architecture.md)（T3 Code 属于 ADE 控制面，会话归属原生 Agent）。
  - 延续 [ADR-0025](./0025-declarative-plugin-enablement-and-cross-process-state-sync.md)（`plugin_enablements` 单一开关真相源与同事务 `state_revisions`）、[ADR-0027](./0027-single-machine-cockpit-de-tenantization.md)（单机本地 Cockpit 无租户）、[ADR-0029](./0029-pure-kernel-vertical-slices-and-asset-service.md)（`conversations` 业务切片边界与 `asset_service` 组合根）。

---

## 1. 背景与动机（Context & Success Criteria）

基于 `builtin-assets/adapters/` 的静态取证与 Git 演化分析，现行外部 Node 适配器体系已出现严重的结构膨胀与迭代阻塞：

1. **分发副本混入源码树导致规模失真**：`builtin-assets/adapters/` 共 **412 个文件、91,231 行（3.26 MB）**，其中 **206 个文件、57,324 行（62.8%）** 是 `scripts/conversation-adapter-packages.mjs` 中 `generatedCopies` 机械拷贝进 9 个适配器目录的 `common/` 副本；唯一源码仅 206 个文件、33,907 行。最近 60 次涉及 `builtin-assets/adapters/` 的提交中，触及 `common/` 的 19 次提交平均改动 **37.4 个文件**，其中 **24.8 个文件（66%）** 为副本与清单版本号扇出。
2. **跨宿主重复与职责边界缠绕**：
   - 5 个适配器各自拷贝维护一套 `src/hosts/t3code/`（31 个文件、5,710 行，实质行跨适配器重复率 **49.1%**）；
   - 6 个适配器重复维护 `src/lib/`（1,568 行，重复率 **64.7%**）与 `content-cards.mjs` 等通用清洗调用（`domain/` 重复率 **34.4%**），且 `web-adapter-runtime.mjs` 另外维护了一份 `executionTextValue` 与 `normalizeTerminalText`；
   - 通用清洗与宿主专属逻辑相互穿插。例如在 `codex/src/domain/content-cards.mjs` 中，Codex 专属的 `convergePlanChecklistParts` 硬插在 `mergeInterruptedTurns` 与 `normalizeSessionPayload` 之间，而 `applyTextBudgets` 在 Codex 位于 `codex-host.mjs`、在 Claude Code 却位于 `content-cards.mjs`。
3. **500 行机械告警线诱发碎片化与多点清单漂移**：独立 JS 文件中无一超过 500 行，但有 19 个文件卡在 407–493 行，同时长出 35 个 50 行以内的微碎片（含 13 个纯透传/薄工厂文件）。多点手工文件清单已经出现真实同步漂移：`common/payload-policy.mjs` 已导入 `./payload-policy/text-budget.mjs`，但 Rust `backend/conversations/src/adapters/runner/official_runtime.rs` 手工维护的 12 项 `PAYLOAD_POLICY_SUBMODULES` 漏嵌了该文件。
4. **外部运行环境与测试耦合负担**：插件运行依赖用户本机安装 Node >= 20 与系统 `sqlite3` CLI 兜底，每次同步承受约 100–130 ms Node 冷启动及跨进程管道开销；`scripts/` 下多个适配器测试文件直接导入 `src/domain/`、`src/raw/` 等内部私有路径。

### 两条架构成功标准

新架构是否成功，只由以下两个真实场景验收：

1. **场景 1（AI 新增外部 Agent 适配）**：用户在普通本机（无主仓库、无 `pnpm` / `esbuild` 构建工具）对 AI 提出按插件开发规则新增一个 Agent 适配；AI 读规则、编写纯可读源码驱动、运行本地自检绿灯并经 `aiwc` 注册后即可直接运行。
2. **场景 2（AI 给已有 Agent 新增过去没有的输出形式）**：已有 Agent（如 Codex）随版本新增展示形式（如 `plan` 卡片）；AI 直接修改本机可读插件目录源码与清单卡片声明，经本地自检与 `aiwc` 升级即可生效，不改动前端代码或共享清洗层。

---

## 2. 核心决策（Decisions）

### 决策 1：按变化速率划清 Rust 与 JS 边界，一步到位采用 Rust 内嵌 JS 引擎（纯 JS 生态）

按「什么原因会逼你修改它」划分 Rust 与 JS 的职责，不做 Node 过渡期：

- **Rust 承担底层系统能力（永不随外部 Agent 存储格式变化）+ JS 执行器**：
  - 只读 SQLite 驱动（直连工作区已有 `rusqlite`，内置锁重试与原生二进制返回，彻底退役 `sqlite3` CLI 兜底与 JS 侧 `bindSqlForCli`）；
  - 文件系统稳定读、大文件流式 JSONL 读取、大 JSON 单会话按需抽读、`zstd` 解压；
  - 通用 Protobuf wire-format 字段拆包（只负责「字段号 -> 原始值」，具体字段号语义映射留在 JS）；
  - 进度与警告直报（直连 `TaskContext`）、SHA-256 哈希计算与便携路径归一化（`~` 锚点及内部执行路径过滤）。
- **JS 承担产品统一清洗规则 + ADE 外壳 + 各 Agent 解析规则**：全部保留为清晰可读的 JS 源码，保证随业务演进与外部工具格式变更可免客户端发版快速热更新。
- **一步到位引擎切换**：直接引入 Rust 进程内嵌轻量 JS 引擎（选型指向 QuickJS-NG / `rquickjs`，具体以落地前跨平台与依赖门禁核验为准），在内存中向 JS 注入受控的 `host` 能力对象：
  - `host.sqlite`
  - `host.fs`
  - `host.proto`
  - `host.progress` / `host.warn`
  - `host.hash` / `host.path`
  JS 沙箱内不提供 `node:fs`、`child_process`、`process.env`，把原先依赖静态正则的防逃逸检查升级为能力白名单沙箱。
- **纯 JS 生态**：明确仅支持 JS 插件，退役外部 Node 子进程执行链路、`stdio-ndjson-v1` 协议、运行环境探针（`runtime_probe` / `runtime_requirements`）以及 Python / Bash / 可执行文件等非 JS 外部脚手架。

### 决策 2：JS 侧四层正交架构与单向依赖边界

JS 侧收口为四个平级职责层，取消所有包内公共副本与压缩打包，确保用户本机插件目录永远零构建、直接可读可改：

```text
[运行期数据流（全在 Rust 进程内闭环，零 Node 进程）]
  外部日志/DB
    -- host.{sqlite,fs,proto,...} -->  wrappers（可选认领 + 委托）+ drivers（提取 RawSession）
    -- driver.beforeClean?        -->  cleaning/pipeline.mjs（唯一 8 步纯清洗）
    -- driver.afterClean?         -->  Rust 卡片契约校验 -> SQLite 入库与检索索引
```

1. **`host`（Rust 原生注入）**：只提供决策 1 的底层能力，零业务逻辑。
2. **`cleaning`（唯一公共清洗包）**：
   - 全电脑仅保留最新 **1 份**活跃版本（客户端内置兜底版保证离线/首装可用，支持市场免发版独立热更新），严禁再向每个插件包复制副本；
   - 通过 `RawSession` 主版本契约（`raw_session_schema: 1`）保持向后兼容，只增不破，确保清洗规则升级不破坏已安装的老插件；`cleaning` 整体内容指纹直接纳入同步水位哈希，规则更新即驱动存量会话增量重洗；
   - 内部收口为显式有序纯步骤管线（`pipeline.mjs` + 8 个独立纯 Pass：跨轮续接合并、空轮裁剪、终端文本与卡片字段规范化、执行分类与 Diff 拆分、环境探查与连续思考折叠、Skill 引用抽取、四层安全阀文本预算裁剪、子代理父轮次索引同步），以及声明式协议帧引擎（`protocol-frames`）与命令解析器（`shell-projector`）；
   - **铁律**：`cleaning` 是纯数据变换层，不接触 `host` I/O，不写单宿主特例分支，不依赖硬编码工具名猜语义。
3. **`wrappers`（独立 ADE 外壳扩展，如 `t3code`、`aionui`、`web`）**：
   - 作为与 `driver` 平级的一等扩展形态（`kind: "wrapper"`），在清单声明适配的目标原生 Agent 列表（如 `wraps: ["codex", "claude-code", "antigravity", "opencode", "codebuddy"]`）；
   - 运行时统一编排「Wrapper 读外壳 DB 并输出已认领原生 ID 集合 -> 原生 Driver 按集合去重 -> Wrapper 通过标准接口委托目标原生 Driver 解析原始轮次 -> 送入 `cleaning`」；
   - **归属红线**：ADE 外壳绝不作为独立 Agent 频道出现在用户界面或数据库中；会话归属永远严格留在底层原生 Agent 名下（T3 Code 中的 Codex 对话归 `codex`，Claude 对话归 `claude-code`）。
4. **`drivers`（各外部 Agent 纯源码驱动）**：
   - 每个插件目录只含本宿主可读源码与清单（不含公共副本、不压缩打包）；
   - 仅负责两件事：① 发现并把外部专有存储翻译为标准 `RawSession`；② 通过标准钩子 `beforeClean(session)` / `afterClean(session)` 与卡片自描述字段在自身目录内闭环单宿主专属输出收敛（如 Codex 的 `plan-convergence`）；
   - 展示形态继续遵守 ADR-0007 受控渲染器池，仅通过清单声明新 `card_kinds`（命名空间 ID、中英文标签、受控 `icon_hint`、`default_renderer` / `allowed_renderers`），严禁注入前端 React/HTML 代码；
   - **单向依赖铁律**：`drivers/` 与 `wrappers/` 只能调用 `host`，禁止直接导入 `cleaning/` 内部模块，禁止跨 `driver` 互相引用。

### 决策 3：复用既有信任晋升模型 + 统一引擎的 AI 自检闭环

- **信任与防覆盖**：完全复用既有 `aiwc conversation adapter upgrade` 机制（磁盘编辑默认不生效，必须经过两阶段预检、版本指纹门禁、临时区冒烟、不可变快照与 `trusted_hash` 晋升激活），不发明平行覆盖标记状态。
- **面向 AI 的一等交付物**：同步提供精简插件开发规则 Skill、`aiwc conversation adapter scaffold`（最小驱动/外壳脚手架）与 `aiwc conversation adapter test`（基于本地真实样本跑完提取 + `cleaning` + 卡片契约校验，输出机器可读结构化报错与定位提示）。
- **单一引擎测试口径**：仓库全部适配器回归测试、AI 本地自检命令与桌面端运行统一走同一个 Rust 内嵌 JS 引擎，严禁在 Node 侧另写模拟 `host` 的第二套运行时，避免「测试在 Node 全绿、运行在内嵌引擎失败」的漂移。

### 决策 4：同步清理 Adapter 域内历史 `v1` / `v2` 命名债务

- 本次重构同步收敛 Adapter 与目录模块内的历史版本后缀命名：
  - `backend/conversations/src/adapters/conversation_adapter_catalog_v2*.rs` 规范为 `adapter_catalog*.rs`；
  - `builtin-assets/adapters/opencode/src/raw/session-turns-v2.mjs` 规范为语义名 `session-turns-sqlite.mjs`；
  - 移除已退役的 `legacy_catalog` 与 `stdio-ndjson-v1` 命名。
- **硬禁令**：严禁重命名任何已发布的 SQL 迁移文件（`backend/asset_core/migrations/*_v2_*.sql`；SQLx 依赖文件名校验已执行迁移历史）。与 Adapter 无关的前端或其他模块命名整理拆为独立任务处理。

---

## 3. 备选方案与否决理由（Considered Options）

1. **保持 0 Rust 改动 + `esbuild` 单文件打包压缩入库**：原型实测可将 9 个适配器压缩至 30 个文件、708 行构建产物（全仓行数降幅约 70%）且 `codex:read_session` 冷启动快 8%–10%（中位数 133.3 ms 降至 119.8–122.7 ms），但已安装目录变成单行压缩产物，直接违背场景 2（AI 在本机直接阅读并修改 Codex 源码）与零构建工具前提，且无法消除 Node 与 `sqlite3` CLI 依赖。否决。
2. **将第二块 `cleaning` 整体迁入 Rust**：会把命令折叠、四层截断预算、Skill 引用抽取、续轮规则等高频产品清洗逻辑绑定到客户端发版周期，违背第二块规则留在 JS 快速演进的定位。否决。
3. **先保留 Node 过渡期，或由 Node 经双向 JSON-RPC 调用 Rust SQLite**：双向管道需要反复序列化查询结果与 Antigravity 二进制 Protobuf BLOB，复杂度高且延迟劣于进程内调用；保留 Node 过渡期会带来双套运行时维护与二次迁移成本。否决。
4. **将 T3 Code 做成独立的 "T3 Code Agent" Adapter**：违背 ADR-0024 与产品归属模型，会把不同原生 Agent 的会话混进不存在的假频道。否决。
5. **允许不同插件各自锁定多版本 `cleaning` 并存**：重现多副本膨胀与排查复杂化。改为本机单活跃版本加 `RawSession` 向后兼容契约。否决。

---

## 4. 架构红线与防漂移守卫（Invariants & Guards）

用结构性守卫替代逼出碎片的 500 行机械告警线：

1. **单向依赖守卫**：`cleaning` 零 `host` I/O 调用；`drivers` 零 `cleaning` 内部模块引用、零跨 `driver` 引用；全仓适配器代码零直接 `node:fs` / `sqlite3` 调用。
2. **唯一真相源守卫**：彻底消灭 `generatedCopies` 的 206 份副本与 `official_runtime.rs` 手工枚举 `PAYLOAD_POLICY_SUBMODULES` 清单，改为单一 `cleaning` 源目录与整体内容指纹校验。
3. **深模块守卫**：以职责边界、禁止无意义纯透传薄壳、禁止跨驱动重复顶层工具函数（如重复 `executionTextValue`、`emitProgress`）作为质量门禁，取代单纯按 500 行告警拆文件。
4. **ADE 归属与渲染器安全红线**：`wrapper` 不可创建独立 Agent 归属；插件不可声明前端代码或绕过受控渲染器注册表。

---

## 5. 后果、风险与落地前置门禁（Consequences & Pre-Implementation Gates）

### 预期收益

- **代码规模与可读性**：消除全部 57,324 行机械副本与跨宿主重复实现，JS 侧从 412 个文件 / 91,231 行收敛至约 1.6–2.0 万行纯可读源码（估计值，含 `cleaning`、`wrappers` 与 9 个 `drivers`）。
- **零外部运行时依赖**：桌面端与 CLI 不再要求用户安装 Node >= 20 或系统 `sqlite3` CLI；跨进程管道开销与冷启动显著收敛。
- **能力沙箱化**：插件权限由 Rust 注入的 `host` 白名单收口，消除动态代码加载逃逸面。
- **AI 迭代闭环**：场景 1 与场景 2 均可在用户本机零仓库、零构建工具下闭环完成。

### 破坏性变更与迁移成本

- 退役 `stdio-ndjson-v1` 与旧版副本包格式属于协议大版本切换；旧版历史或第三方插件包无法在新引擎中直接运行，需通过市场升级或 `aiwc conversation adapter upgrade` 更新，并由 `min_core_version` 与契约版本给出显式阻断提示。
- 现有 `scripts/` 下 22 套适配器回归测试需迁移到统一 Rust 内嵌 JS 引擎测试体系。

### 实施前必须先通过的前置核验门禁

后续 Spec 的首个验证切片必须先完成以下三项核验，全部通过后再展开全量迁移：

1. **依赖与许可审计**：确认 `rquickjs`（QuickJS-NG）与工作区 `zstd` 依赖通过 `cargo deny check advisories bans`（`deny.toml`）与 `pnpm workspace-hack:check`（`cargo-hakari`）。
2. **三端编译验证**：在 macOS、Linux 与 Windows（含 QuickJS C 工具链的 MSVC / MinGW 构建环境）验证全工作区编译通过。
3. **大日志内存与并发压测**：使用百兆级 JSONL 会话日志验证流式按行读取在 QuickJS 内存限额内不 OOM、不持有全局锁阻塞 UI 与核心读写（符合 ADR-0017）。

---

## 6. 后续 Spec 待细化契约清单（Follow-up Spec Scope）

本 ADR 只固化边界与方向，以下接口细节由后续 Spec 精确定义：

- `host` 注入对象的精确 JS / Rust 签名、参数校验与错误映射语义；
- `RawSession` JSON Schema（`raw_session_schema: 1`）与卡片自描述字段规范；
- `Wrapper <-> Driver` 的认领去重与委托解析协议细节；
- `cleaning/pipeline.mjs` 8 个 Pass 的输入输出结构与上下文契约；
- `aiwc conversation adapter scaffold` / `test` 的 CLI 参数、退出码与结构化诊断 JSON 格式；
- **后续 Spec 实施与收口证据（Spec #541 / T01–T10）**：
  - **执行引擎与目录收口**：已切换为 Rust 内嵌 `rquickjs`（QuickJS-NG）零 Node 执行器；`builtin-assets/adapters/` 收口为 `cleaning/`、`wrappers/`（`t3code`、`aionui`、`web`）、`drivers/`（9 个原生宿主驱动）三目录四层架构（含 Rust 原生注入 `host`）。
  - **规模与去冗余实测**：JS 源码由改造前 **113,161 行**（含 `common/` 机械副本与多宿主重复实现）收敛至 **24,143 非空 JS 行 / 25,975 原始行**；T09 退役外部 Node 执行器、206 份副本、`official_runtime.rs` 手工嵌入与旧 Node 测试（共 **530 个文件、-124,301 行**）。
  - **AI 零构建闭环**：已交付 `aiwc conversation adapter scaffold` / `test` / `upgrade` 与对应内置 Skill 规则；仓库回归测试与本地自检统一走同一个内嵌 JS 引擎。
  - **命名清理与迁移红线**：已清理 Adapter 域 `conversation_adapter_catalog_v2*.rs` -> `adapter_catalog*.rs`、`CatalogV2*` 与 `legacy_catalog.rs` -> `local_catalog.rs`；`backend/asset_core/migrations/` 零改动。
  - **结构性防漂移守卫**：`scripts/check-plugin-architecture-guards.mjs` 与 `scripts/conversation-adapter-packages.mjs` 已上线四层单向依赖、禁止 `node:*`/`child_process`/`sqlite3`/`createRequire`/`process.env`、唯一真相源（零 `generatedCopies` 与跨目录重复大文件）、1,000 行硬上限（取消 500 行告警）、禁非入口纯透传薄壳、跨驱动重复顶层 helper 只减不增棘轮（当前记录 T03–T07 历史孤立包 baseline 84 项，待后续按需下沉 `host`）、以及 ADE 归属与渲染器安全红线。
