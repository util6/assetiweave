---
name: assetiweave-memory
description: 通过 AssetIWeave 的纯读写 Memory CLI 与会话逐级取证体系（三档 --layer 分层探索、轮次摘要透视、读时纯粹时间段切片与单卡精准下钻）查询近期工作、历史会话、项目悬空分支并管理节点状态。
---

# AssetIWeave Memory

所有操作均通过 AssetIWeave 原生 CLI（`aiwc`）纯读写契约完成。Agent 不直接读写底层 SQLite，也不绕过 CLI 直接修改 `.state/` 内部文件。

## 0. AI 调用最高铁律 (Mandatory JSON Output Rule)

- **所有命令强制携带 `--format json`**：
  AI 调用任何 `aiwc` CLI 命令时，**必须显式附加 `--format json` 参数**，统一解析标准 JSON 信封 `{"ok": true, "data": ...}`（错误时为 `{"ok": false, "error": ...}`）。严禁在不带 `--format json` 的默认终端表格（Table）模式下调用。
- **乐观执行与零试探原则**：
  默认假设运行时正常，直接按本文档契约调用业务命令；**严禁在启动时执行 `doctor` 或 `--help` 试探命令**。
- **执行 `conversation` 命令前必须先增量同步（Sync-Before-Read）**：
  在单次任务中，首次执行任何 `aiwc conversation ...` 命令（`list`、`search`、`outline`、`card get`）前，**必须先执行一次 `aiwc conversation sync --incremental --format json`**，确保本地 SQLite 会话库与索引已纳入最新对话与新增轮次。同一轮任务内同步一次即可，后续连续 `outline`/`card get` 下钻无需重复同步；如仅需排查本地编程会话可附加 `--kind session`；常规场景严禁擅自使用 `--full` / `--force`；若遇 SQLite 瞬时锁占用按第 5 节间隔 3~5 秒重试。

---

## 1. 逐级取证事实求证协议 (Progressive Evidence & Fact Verification Protocol)

### 双入口取证流 (Dual-Entry Verification Flow)
> **前置同步铁律**：只要本次任务会调用任何 `aiwc conversation` 命令（无论走入口 A 还是入口 B），在首次调用前**必须先执行一次** `aiwc conversation sync --incremental --format json`（同一轮任务内同步一次即可）。

用户的使用场景分为两种入口，**两者必须最终无缝汇入三档逐级取证链路**：

1. **入口 A：精确短 ID 入口 (Direct Short-ID Entry)**
   - 当用户 Prompt、问题输入或记忆锚点中已提供 8 位十六进制短 ID（例如 `dff13ef0`）或完整 Session/Turn/Card ID 时（支持一次传入 1 个或多个 ID）：
   - **完成前置增量同步后，直接调用**骨架还原命令（推荐 L1 骨架档）：
     ```bash
     aiwc conversation sync --incremental --format json
     aiwc conversation outline <id1> [<id2> ...] --layer outline --format json
     ```

2. **入口 B：自然语言模糊回忆与近期工作入口 (Natural Language Recall Entry · 用户核心场景)**
   - 当用户用自然语言提问回忆历史事实、近期研发进展、待探索悬空分支或排查经过时：
   - **第 1 步：前置增量同步并定位候选会话或记忆分支**：
     若本次流程需要检索或读取 `conversation` 记录，**先执行一次增量同步**再执行 `search` / `list`（纯调用 `aiwc memory recent get` / `aiwc memory project get` 读取已沉淀的记忆缓存视图时可不前置 `sync`，但一旦衔接任何 `conversation` 命令必须先完成一次增量同步）：
     ```bash
     # 首次执行 conversation 命令前必须先增量同步（同轮任务内一次即可）
     aiwc conversation sync --incremental --format json

     # 按关键词跨会话检索命中卡片
     aiwc conversation search --query "<关键词>" --limit 10 --format json

     # 或查看近期窗口内的活跃会话列表（含 project_slug 与水位）
     aiwc conversation list --window 48h --format json

     # 或读取近期工作（读时时间段纯粹切片，支持 --window, --since, --until, --all）
     aiwc memory recent get --window 48h --format json
     aiwc memory project get --current-project --format json
     ```
   - **第 2 步：提取 Session 短 ID 并立刻衔接取证**：
     一旦从搜索命中结果、会话列表或记忆锚点（`[<short-id>#T<turn>]`）中定位到候选会话，**必须当场提取其 8 位短 ID，立即无缝触发 L1 骨架还原**（若有多个候选短 ID，可一次批量传入）：
     ```bash
     aiwc conversation outline <short-id-1> [<short-id-2> ...] --layer outline --format json
     ```
   - **严禁二手摘要交差 (No Second-hand Summary)**：
     对于任何涉及技术方案、Bug 修复细节、关键配置或历史讨论的提问，**严禁仅凭记忆文件中的单行结论草草回复**！必须在第 1 轮对话内下钻到会话骨架或过程卡片完成核实，将原始验证细节连同 **Session 短 ID 与轮次时间** 一同交付给用户。

---

### 命令拓扑 (Agent-Facing Command Map)

| 目的 | 命令（均须携带 `--format json`） | 说明 |
| --- | --- | --- |
| **前置增量同步** | `aiwc conversation sync --incremental [--kind session\|web] --format json` | **执行任何 `conversation` 查询/取证命令前的必跑前置步骤**（同轮任务同步一次即可，常规严禁使用 `--full` / `--force`） |
| **大纲骨架（支持批量）** | `aiwc conversation outline <id1> [<id2> ...] [--layer <outline\|process\|detail>] --format json` | 基于三档探索协议自适应返回大纲骨架（多 ID 时返回 `level: "batch"`），含轮次真实开始时间 `started_at` |
| **单卡正文** | `aiwc conversation card get <card_id> [--raw] --format json` | O(1) 直读单张卡片正文；加 `--raw` 直接输出纯文本到 stdout |
| **定位会话** | `aiwc conversation list [--window 48h] [--unprocessed] [--current-project] [--query <q>] [--parent <session-id>] --format json` | 返回会话列表及 `project_slug`、`watermark`、`unprocessed_turns`；`--unprocessed` 天然按时间正序回溯未处理会话 |
| **跨会话检索** | `aiwc conversation search --query "<q>" [--limit 20] --format json` | 按关键词检索命中的会话卡片与摘要片段；命中子代理会话内部时附带父会话面包屑 |
| **近期工作视图（读）** | `aiwc memory recent get [--window <w> \| --since <s> \| --until <u> \| --all] --format json` | 读时纯粹时间段机械切片，读取动态过滤后的近期闭环任务与常驻悬空叶子 |
| **项目记忆视图（读）** | `aiwc memory project get [<project_path> \| --current-project] --format json` | 读取目标项目的 `projects/<slug>.md` 全量记忆视图 |
| **结构化状态树（读）** | `aiwc memory state get [--project <path_or_slug> \| --current-project] --format json` | 读取 `.state/projects/<slug>.json` 强类型多叉树 |
| **节点状态修正（写）** | `aiwc memory status <node_id> <completed\|dismissed\|unexplored> [--project <slug>] --format json` | 严格二态：将指定节点标为已完成（`completed`）、待探索（`unexplored`）或废案（`dismissed`），自动重绘 Markdown |
| **演进提交（写）** | `aiwc memory commit --file <json_path> --format json` | 批量或单条提交主题树演进节点与水位（详见 `assetiweave-memory-generation` Skill） |

---

### 输出形态：列式 Matrix JSON (Columnar Matrix)

所有骨架统一为 `{"columns": [...], "rows": [[...]]}`：列名只声明一次，行是**定长元组数组**。必须严格按 **columns 的列序**取值。

#### 1. 三档探索协议（`--layer` 参数体系）
通过 `--layer <LAYER>` 获得最精确、体积可控的信息阶梯：
- **`--layer outline`（L1 骨架档，主力首选，5 列）**：
  `turns.columns = ["index", "turn_id", "prompt", "answer", "started_at"]`
  返回问答摘要与真实轮次时间戳，不带任何过程卡片噪音，防爆上下文。
- **`--layer process`（L2 精炼过程档，6 列）**：
  `turns.columns = ["index", "turn_id", "prompt", "activities", "cards", "started_at"]`
  `activities` 精炼收录关键开发行为：`file_change`（改动文件路径）、`plan`（执行计划）、`command`（运行命令及退出状态）、`subagent`（子代理委派）。**已全面过滤掉只读读文件/搜索等 `ambient` 噪音及 `result` 大文本**。
- **`--layer detail`（L3 细节探查档，6 列）**：
  `turns.columns = ["index", "turn_id", "prompt", "activities", "cards", "started_at"]`
  完整包含 `ambient`（只读环境探查/搜索）与 `result` 卡片及详细内容。用于深入排查特定文件上下文。

> **兼容开关说明**：传统详细度开关（`--prompts`、`--full`）与 `--layer` 互斥，在新代码与日常取证中**推荐统一使用 `--layer` 体系**。

列语义说明：
- `index`：**1-based** 轮次序号。
- `turn_id`：8 位轮次短 ID。
- `prompt`：轮次起始触发输入（中性概念，不绑定 User）。
- `activities`：该轮关键活动的精炼摘要（如 `["src/db.rs", "cargo check", "Subagent(auth -> 4a7c2b)"]`）。
- `cards`：该轮卡片总数量（整数）。
- `started_at`：该交互轮次真实的开始时间戳（RFC3339）。

#### 2. 批量模式（`level: "batch"`）
当向 `aiwc conversation outline` 传入 2 个及以上 ID 时，`data` 返回：
```json
{
  "level": "batch",
  "items": [
    { "level": "session", "session_id": "dff13ef0", ... },
    { "level": "session", "session_id": "21c6034c", ... }
  ],
  "truncated": false
}
```

#### 3. 单卡精确直读（`conversation card get`）
顶层字段：`card_id`、`session_id`、`turn_id`、`kind`、`command_label`、`status`、`chars`、`content`。配合 `--raw` 可直接获取纯文本。

---

### 三档逐级取证梯级 (3-Tier Progressive Evidence Protocol)

1. **Tier 1 · 会话全景骨架**：
   `aiwc conversation outline <session-id> --layer outline --format json`
   扫描 `prompt` 与 `answer` 摘要及 `started_at` 时间戳。多数事实追溯与方案回顾在此即可定论。
2. **Tier 2 · 精炼过程核实**：
   若仅凭问答无法确认改了哪些文件或运行了哪些命令，升级调用：
   `aiwc conversation outline <session-id> --layer process --format json`
   查看 `activities` 中的精炼操作轨迹（文件变动、命令、子代理委派）。
3. **Tier 3 · 深入下钻与环境探查**：
   仅在需要查看完整卡片正文、只读读文件/搜索记录（`ambient`）或排查深层原因时调用：
   ```bash
   aiwc conversation outline <session-id> --layer detail --format json
   aiwc conversation card get <card-id> --format json
   ```
   查完即止，严禁无节制拉取海量正文。

---

## 2. 严格防逃逸与检索熔断规约 (Anti-Crawling & Circuit Breaker)

- **翻页深度熔断 (Pagination Hard Limit)**：
  调用 `aiwc conversation search` 时，**严禁无节制深度翻页**！`--offset` 参数**严禁超过 50**（最多查看 2 页）。
- **逃逸熔断 (Search Escape Circuit Breaker)**：
  若在 2 页（`offset <= 50`）内仍未找到目标记录，必须**立即熔断停止检索**，向用户如实反馈并引导提供更具体的关键词、时间范围或 8 位短 ID。

---

## 3. 记忆节点状态管理（严格二态与清理契约）

记忆系统采用严格二态（已完成 / 待办）与墓碑机制：
- `unexplored`（- [ ] 待探索悬空叶子）：代表未完成待办或悬空分支，在 Markdown 与 GUI 中常驻展示；
- `completed`（- [x] 已完成闭环）：代表已彻底完成的任务，直接打勾；
- `dismissed`（🗑️ 已废弃/误报墓碑）：在 `.state/` JSON 中保留墓碑防止后续重扫复活，但在 Markdown 与 GUI 主视图中自动隐藏。
- 🚨 **`continued` 已彻底废弃**：严禁将节点状态更新为 `continued`。

当用户指示某个悬空叶子“其实已经解决”或“是个废案不再考虑”时，直接调用：
```bash
# 标记为已完成闭环（打勾）
aiwc memory status <node_id> completed --format json

# 标记为废案/忽略（立即从 Markdown 悬空列表中隐藏）
aiwc memory status <node_id> dismissed --format json

# 标记为待探索悬空
aiwc memory status <node_id> unexplored --format json
```

---

## 4. 读时时间段切片查询说明 (Read-Time Slicing Reference)

`aiwc memory recent get` 是读时纯粹时间段机械切片，不修改磁盘持久化文件，支持以下参数：
```bash
# 1. 快捷窗口过滤
aiwc memory recent get --window 24h --format json
aiwc memory recent get --window 7d --format json

# 2. 自定义起止时间段过滤
aiwc memory recent get --since 2026-11-01 --until 2026-11-20 --format json

# 3. 读取全量历史时间段（不过滤时间）
aiwc memory recent get --all --format json
```
- **互斥规则**：`--all` 与 `--window`/`--since`/`--until` 互斥；`--window` 与 `--since`/`--until` 互斥。

---

## 5. 开发模式与瞬时锁重试指引

- **开发模式环境变量**：
  在 `assetiweave` 源码工作区内开发联调时，设置 `export ASSETIWEAVE_ENV=development` 以锁定 `./target/debug/` 编译产物。
- **SQLite 瞬时占用重试**：
  若遇到 `error returned from database: (code: 5) database is locked`，说明桌面版正在写库，属瞬时占用；直接间隔 3~5 秒重试同一命令即可，不要放弃取证。
