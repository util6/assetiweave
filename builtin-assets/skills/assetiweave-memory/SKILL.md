---
name: assetiweave-memory
description: 通过 AssetIWeave 的纯读写 Memory CLI 与会话逐级取证体系（三档 --layer 分层探索、轮次摘要透视、读时纯粹时间段切片与单卡精准下钻）查询近期工作、历史会话、项目悬空分支并管理节点状态。
---

# AssetIWeave Memory

所有操作均通过 AssetIWeave 原生 CLI（`aiwc`）纯读写契约完成。Agent 不直接读写底层 SQLite，也不绕过 CLI 直接修改 `.state/` 内部文件。

> **参数以 CLI 自省为准，本 Skill 只讲工作流**：CLI 语法随版本演进，本文件刻意**不再手抄参数表**。需要核对某条命令的可见参数、JSON 扩展参数、默认值与冲突关系时，跑一次域级自省即可（零副作用、一次输出全部子树）：
>
> ```bash
> aiwc conversation --help-all      # 对话域全景（含别名、参数分级、Output 契约）
> aiwc memory --help-all            # 记忆域全景
> aiwc memory recent get --help-all # 只收敛到单条命令的子树
> ```
>
> `--help-all` 默认输出 Markdown；加 `--format json` 得到结构化命令树。它与 `--help` 的分工是：**`--help` 只给当前命令的显式参数，`--help-all` 给整棵子树的递归语法与隐藏参数**。

## 0. AI 调用最高铁律 (Mandatory JSON Output Rule)

- **所有命令强制携带 `--format json`**：
  AI 调用任何 `aiwc` CLI 命令时，**必须显式附加 `--format json` 参数**，统一解析标准 JSON 信封 `{"ok": true, "data": ...}`（错误时为 `{"ok": false, "error": ...}`）。严禁在不带 `--format json` 的默认终端表格（Table）模式下调用。
- **人模式极简 = JSON 扩展参数必须显式开门**：
  部分低频精密参数（如 `conversation list` 的 `--unprocessed`、`--parent`、`--adapter`、`--current-project`）在人模式下被隐藏，它们只在带 `--format json` 时可用；漏加会得到 `JSON_MODE_REQUIRED` 错误与可直接照抄的修复提示。看到该错误时补 `--format json`，不要去掉参数。注意 `--no-sync` **不属**这一层：它是人类可见参数，两种模式都可直接使用。
- **乐观执行与零试探原则**：
  默认假设运行时正常，直接按本文档契约调用业务命令；**严禁在启动时执行 `doctor` 或逐条 `--help` 试探**。只有契约确实存疑时，才跑一次 `--help-all` 自省。
- **`conversation list` 自带前置轻同步，其余取证命令按需同步**：
  `aiwc conversation list` 在列举前**默认会先跑一次轻量本地增量同步**（仅 `session` 记录、跳过联网查价、10 秒预算、带 `--adapter` 时收敛到该适配器），所以 `list` **不需要**任何手工 `sync` 前置，直接调用即可；需要零写入时加 `--no-sync` 显式跳过。`search` / `outline` / `card get` **保持纯读、不自带同步**——只有在确实需要刚落盘的最新记录时，才在其前执行一次 `aiwc conversation sync --incremental --format json`（同一轮任务内一次即可）；如仅需排查本地编程会话可附加 `--kind session`；常规场景严禁擅自使用 `--full` / `--force`；若遇 SQLite 瞬时锁占用按第 5 节间隔 3~5 秒重试。


---

## 1. 逐级取证事实求证协议 (Progressive Evidence & Fact Verification Protocol)

### 双入口取证流 (Dual-Entry Verification Flow)
> **同步边界**：走 `aiwc conversation list` 时**不要**手工前置 `sync`（命令自带一次轻量增量同步），需要零写入时用 `--no-sync`；只有直接走 `search` / `outline` / `card get` 且需要最新记录时，才先执行一次 `aiwc conversation sync --incremental --format json`（同一轮任务内一次即可）。

用户的使用场景分为两种入口，**两者必须最终无缝汇入三档逐级取证链路**：

1. **入口 A：精确短 ID 入口 (Direct Short-ID Entry)**
   - 当用户 Prompt、问题输入或记忆锚点中已提供变长十六进制短 ID（Session/Turn 默认 8 位，遇撞局部自动延伸至 9–10+ 位；Card 默认 12 位；`outline` 支持单次混传 6–64 位长短不一的 Session / Turn / Card 前缀）或完整 ID 时：
   - **直接调用**骨架还原命令（推荐 L1 骨架档，单行紧凑 JSON，读时自动折叠剥离 `AGENTS.md` / `<codex_internal_context>` / `<environment_context>` 等重复系统指令壳，剥壳后总 QA ≤ 48 KiB 时全文不截断一次直出）：
     ```bash
     aiwc conversation outline <id1> [<id2> ...] --layer outline --format json
     # 需要刚落盘的最新记录时，才在前面加一行：
     # aiwc conversation sync --incremental --format json
     ```
   - 若返回 `error.code == "AMBIGUOUS_ID"`，直接读取 `error.details.candidates[*].min_unique_prefix` 与 `title` 精确消歧重查，**严禁猜测**。

2. **入口 B：自然语言模糊回忆与近期工作入口 (Natural Language Recall Entry · 用户核心场景)**
   - 当用户用自然语言提问回忆历史事实、近期研发进展、待探索悬空分支或排查经过时：
   - **第 1 步：定位候选会话或记忆分支**：
     `aiwc conversation list` **自带轻量前置同步**，直接用即可；`aiwc conversation search` 是纯读、不自带同步，若需要刚落盘的最新记录，在 `search` 前补一次增量同步（纯调用 `aiwc memory recent get` / `aiwc memory project get` 读取已沉淀的记忆缓存视图时无需任何同步）：
     ```bash
     # 按关键词跨会话检索命中卡片（需要最新记录时才先执行下面注释掉的那行）
     # aiwc conversation sync --incremental --format json
     aiwc conversation search --query "<关键词>" --limit 10 --format json

     # 或查看近期活跃会话列表（自带前置轻同步；--no-sync 可显式跳过，零写入）
     aiwc conversation list --time 48h --format json

     # 或读取近期工作（读时时间段纯粹切片：--time <N>h|<N>d，或 --all）
     aiwc memory recent get --time 48h --format json
     aiwc memory project get --current-project --format json
     ```
   - **第 1.5 步：先看 `meta` 再决定是否补同步**：`conversation list --format json` 的信封同级带 `meta.sync.status`（`ok` / `partial` / `failed` / `empty` / `skipped`）与 `meta.last_sync_at`。`status` 非 `ok` 时才考虑补一次显式 `sync`；`last_sync_at` 可用来向用户说明数据截止时间（`null` 只表示当前作用域内没有成功同步记录，**不等于**「从未同步过」）。
   - **第 2 步：提取 Session 短 ID 并立刻衔接取证**：
     一旦从搜索命中结果、会话列表或记忆锚点（`[<short-id>#T<turn>]`）中定位到候选会话，**必须当场提取其 8 位短 ID，立即无缝触发 L1 骨架还原**（若有多个候选短 ID，可一次批量传入）：
     ```bash
     aiwc conversation outline <short-id-1> [<short-id-2> ...] --layer outline --format json
     ```
   - **严禁二手摘要交差 (No Second-hand Summary)**：
     对于任何涉及技术方案、Bug 修复细节、关键配置或历史讨论的提问，**严禁仅凭记忆文件中的单行结论草草回复**！必须在第 1 轮对话内下钻到会话骨架或过程卡片完成核实，将原始验证细节连同 **Session 短 ID 与轮次时间** 一同交付给用户。

---

### 命令拓扑与选型标准 (Which Subcommand, and Why)

> 每条命令的完整参数请用 `aiwc <domain> --help-all` 一跳获取。下表只回答「**什么时候用哪条、为什么**」。以下调用无一例外都要带 `--format json`。

| 何时用 | 用哪条 | 为什么是它 |
| --- | --- | --- |
| 接下来要走纯读命令（`search` / `outline` / `card get`）且需要最新记录 | `aiwc conversation sync`（默认 `--incremental`） | 这三条纯读命令**不自带同步**，不先同步就会读到旧索引；`conversation list` 已自带轻同步，不要给它手工前置 `sync`；常规严禁 `--full` / `--force` |
| 只知道关键词，不知道落在哪个会话 | `aiwc conversation search` | 跨全部索引做卡片级检索；命中子代理内部会附带父会话面包屑 |
| 知道大概主题/项目，要挑会话 | `aiwc conversation list` | 会话粒度清单，带 `project_slug`、`watermark`、`unprocessed_turns`；**默认先做一次轻量增量同步**（`--no-sync` 可显式跳过），不需要手工 `sync` 前置；时间一律用 `--time <N>h` / `<N>d`；信封 `meta` 见下 |
| 已拿到 session / turn / card ID（含 8 位短 ID） | `aiwc conversation outline` | 唯一的结构骨架入口，按 `--layer` 选信息量档位 |
| 已定位到某张卡片，要看正文 | `aiwc conversation card get` | O(1) 直读单卡正文，避免为一张卡片展开整个会话 |
| 想先看记忆层已经沉淀了什么，再决定是否下钻原始会话 | `aiwc memory recent get` / `aiwc memory project get` | 读时切片与项目投影，零写入，比扫原始会话省一个数量级 Token |
| 需要强类型状态树做程序化判断 | `aiwc memory state get` | 直接给 `.state/projects/<slug>.json` 的树结构，不受 Markdown 投影裁剪 |
| 要把某个悬空叶子打勾或作废 | `aiwc memory status` | 严格二态的唯一写入口，自动重绘 Markdown |
| 要把一轮提炼结果落盘 | `aiwc memory commit` | 批量、原子，并自动推进水位（详见 `assetiweave-memory-generation` Skill） |

> **`conversation list` 的 `meta` 契约（数据新鲜度）**：`data` 仍是原来的会话数组（结构未变），信封同级新增可选 `meta`：
>
> ```json
> { "ok": true, "data": [ ...会话数组... ],
>   "meta": { "last_sync_at": "2026-12-11T01:20:03+00:00",
>             "sync": { "status": "ok", "warning": null } } }
> ```
>
> - `meta.sync.status` 五态：`ok`（正常）/ `partial`（有数据源成功，但另有数据源失败或已启用插件不可用；主动禁用的插件不触发 `partial`）/ `failed`（整体失败，含超时取消与 SQLite 锁竞争；**超时取消优先于 `partial`**）/ `empty`（无可同步对象，空跑）/ `skipped`（显式 `--no-sync`）。
> - `meta.sync.warning`：失败时的单行告警（JSON 模式下仅通过此字段暴露），无告警为 `null`。
> - `meta.last_sync_at`：当前作用域内最近一次**成功** session 同步的记录时间，与本次是否执行同步无关（`--no-sync` 时仍是历史时间）；`null` 表示本次拿不到成功同步时间（没有记录、web 作用域或读取失败；**不等于**「从未同步过」——适配器被 unregister 后历史记录也会从作用域聚合里消失）。
> - 轻同步失败/超时**不阻塞**：Table 模式在 stderr 输出单行 `Warning: ...`（读取同步时间失败时同样降级为 `Last sync: never` + stderr 提示），JSON 模式经 `meta.sync.warning` 返回且保持 stderr 干净，`data` 照常返回、退出码仍为 0。不带 `meta` 的其他命令输出与之前逐字节一致。

**选型判断标准**：能命中关键词就别遍历列表；能从记忆层读到结论就别下钻原始会话；能读骨架就别拉正文；能批量传 ID 就别逐个 `outline`。

---

### 输出形态：列式 Matrix JSON (Columnar Matrix)

所有骨架统一为 `{"columns": [...], "rows": [[...]]}`：列名只声明一次，行是**定长元组数组**。必须严格按 **columns 的列序**取值。

#### 1. 1–2 跳探索协议（`--layer` 参数体系）
`aiwc conversation outline` 输出**单行紧凑 JSON**，并在读时自动剥离/折叠 `AGENTS.md`、`<codex_internal_context>`、`<environment_context>`、`<t3_code_instructions>` 等重复宿主系统壳（数据库原文与 `card get` 保持 100% 原样）。通过 `--layer <LAYER>` 实现 1–2 跳精准取证：
- **`--layer outline`（L1 自适应 QA 档，主力首选，5 列）**：
  `turns.columns = ["index", "turn_id", "prompt", "answer", "started_at"]`
  剥壳后会话总 QA ≤ **48 KiB** 时，所有 `answer` 全文**不截断一次直出**（大多数回忆任务 **1 跳即可定论**）；超过 48 KiB 时按会话预算动态裁剪，并在省略标记旁直接给出 `answer_card_id`（12 位短 ID）与 `detail_chars`，便于第 2 跳按需单卡补查，**不默认倾倒过程包**。
- **`--layer process`（L2 精炼过程档，6 列）**：
  `turns.columns = ["index", "turn_id", "prompt", "activities", "cards", "started_at"]`
  `activities` 精炼收录关键开发行为：`file_change`（改动文件路径）、`plan`（执行计划）、`command`（运行命令及退出状态）、`subagent`（子代理委派）。**已全面过滤掉只读读文件/搜索等 `ambient` 噪音及 `result` 大文本**。
- **`--layer detail`（L3 细节探查档，6 列）**：
  `turns.columns = ["index", "turn_id", "prompt", "activities", "cards", "started_at"]`
  完整包含 `ambient`（只读环境探查/搜索）与 `result` 卡片及详细内容。仅在必须排查底层上下文时调用。

> **兼容开关说明**：传统详细度开关（`--prompts`、`--full`）与 `--layer` 互斥，在新代码与日常取证中**推荐统一使用 `--layer` 体系**。

列语义说明：
- `index`：**1-based** 轮次序号。
- `turn_id`：变长轮次短 ID（默认 8 位，遇撞局部延伸至 9–10+ 位）。
- `prompt`：读时剥离系统壳后的轮次起始触发输入（纯壳轮次折叠为 `[folded: ...]`）。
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
顶层字段：`card_id`（默认 12 位短 ID）、`session_id`、`turn_id`、`kind`、`command_label`、`status`、`chars`、`content`。配合 `--raw` 可直接获取纯文本。支持 6–64 位变长前缀；遇歧义返回 `AMBIGUOUS_ID` 及候选 `min_unique_prefix` 与 `title`。

---

### 1–2 跳渐进取证范式 (1–2 Hop Progressive Evidence Protocol)

1. **Hop 1 · 自适应完整 QA 直达**：
   `aiwc conversation outline <session-id...> --layer outline --format json`
   单行紧凑 JSON，自动剥离 `AGENTS.md` 等宿主指令壳；总 QA ≤ 48 KiB 时全文无截断一次返回，绝大多数事实回顾 **1 跳收工**。
2. **Hop 2 · 按需单卡补查或精炼过程核实**：
   - 若超长会话触发了 48 KiB 预算裁剪，直接依据省略标记里给出的 `answer_card_id`（12 位）精确补读：
     `aiwc conversation card get <answer_card_id> --raw`
   - 若仅凭问答无法确认改了哪些文件或运行了哪些命令，才调用：
     `aiwc conversation outline <session-id> --layer process --format json`
   - **仅在排查深层工具输出或原始壳内容时**才下钻 `--layer detail`；严禁盲目全量倾倒 `detail`。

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

`aiwc memory recent get` 是读时纯粹时间段机械切片，不修改磁盘持久化文件。时间只有一种写法：**`--time <N>h` 或 `--time <N>d`**（正整数 + `h`/`d`，大小写不敏感），或者用 `--all` 完全不过滤时间。

```bash
# 1. 相对时间切片（小时 / 天）
aiwc memory recent get --time 24h --format json
aiwc memory recent get --time 7d --format json

# 2. 读取全量历史时间段（不过滤时间）
aiwc memory recent get --all --format json
```

- **互斥规则**：`--all` 与 `--time` 互斥，二选一；两者都不给时取后端默认窗口。
- **已移除的旧写法**：绝对日期、起止区间与「窗口」类开关都已从该命令物理移除，`--time 2026-11-01` 会直接报错并提示只能用 `<N>h` / `<N>d`。需要按绝对日期复盘时，改用 `conversation list` / `outline` 定位会话，再用 `recent get` 的粗粒度切片复核。


---

## 5. 开发模式与瞬时锁重试指引

- **开发模式环境变量**：
  在 `assetiweave` 源码工作区内开发联调时，设置 `export ASSETIWEAVE_ENV=development` 以锁定 `./target/debug/` 编译产物。
- **SQLite 瞬时占用重试**：
  若遇到 `error returned from database: (code: 5) database is locked`，说明桌面版正在写库，属瞬时占用；直接间隔 3~5 秒重试同一命令即可，不要放弃取证。
