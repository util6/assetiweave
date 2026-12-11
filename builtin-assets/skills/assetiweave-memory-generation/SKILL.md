---
name: assetiweave-memory-generation
description: AssetIWeave 记忆认知提炼工作流 SOP 与 CLI 契约说明书（无窗口全量增量水位过滤、三档分层探索、JSON 数据中枢演进提交与严格二态规则）
---

# AssetIWeave Memory Generation SOP & CLI Contract

本 Skill 定义 AssetIWeave 项目记忆（Project Memory）的标准全量增量提炼流程与 CLI 工具调用契约。

> **参数以 CLI 自省为准**：本文件不再手抄命令参数表。执行前若不确定某条命令的可见参数、JSON 扩展参数（隐藏参数，需显式 `--format json` 才能用）、默认值或冲突关系，跑一次域级自省即可（零副作用）：
>
> ```bash
> aiwc conversation --help-all   # 对话域全景（含参数分级与 Output 契约）
> aiwc memory --help-all         # 记忆域全景
> ```
>
> 下面是**工作流、铁律与判断标准**；语法细节交给 `--help-all`，避免与代码漂移。


---

## 0. 核心架构与最高执行红线 (Architecture & Iron Rules)

### 架构定性：单轨 `.state/` JSON 数据中枢 + 纯函数单向 Markdown 投影
1. **唯一数据中枢（`.state/projects/<slug>.json`）**：
   `~/.assetiweave/memories/<tenant>/.state/projects/<slug>.json` 是项目记忆多叉树（Topic Tree）、交互轮次真实开始时间戳（`turn_started_at`）与二态生命周期的**唯一持久化真相源**。
   会话扫描游标由全局单文件水位账本 `~/.assetiweave/memories/<tenant>/.state/watermarks.json` 集中管理；轻量级同步回执 `~/.assetiweave/memories/<tenant>/.state/last_sync.json` 记录每次同步的变动节点与摘要。
2. **彻底剥离 Recent 写入心智（读时纯粹时间段机械切片）**：
   `.state/recent.json` 与 `recent/latest.md` 的磁盘写入已被物理清退。Recent 记忆不再作为磁盘持久化文件写入，而是完全作为**读时纯粹时间段机械切片**，在调用 `aiwc memory recent get`（传 `--time <N>h` / `--time <N>d`，或 `--all` 关闭时间过滤）时按需动态计算并纯函数呈现。
3. **零手写 Markdown（单向确定性投影）**：
   `projects/<slug>.md` 完全由 Rust 后端根据 `.state/projects/<slug>.json` 数据中枢**自动纯函数覆盖渲染**。
   **Agent 只需生成并提交结构化 JSON（调用 `aiwc memory commit --format json`），严禁手动编辑或直接写入 `projects/<slug>.md`！**
4. **严格二态生命周期法则（`continued` 已彻底废弃）**：
   - `unexplored`（- [ ] 待探索悬空叶子）：代表未完成待办或悬空分支，在 Markdown 与 GUI 中常驻展示；
   - `completed`（- [x] 已完成闭环任务）：代表已彻底落地或解决的任务，直接打勾；
   - `dismissed`（🗑️ 已废弃/误报墓碑）：代表废案或 AI 误判。在 `.state/` JSON 中持久化保留以防后续重扫复活，但在 Markdown 与 GUI 默认视图中**自动隐藏**；
   - 🚨 **严禁使用 `continued` 状态**：内部机制 `continued` 已从业务状态中彻底废弃。树形结构的演进脉络直接通过父子节点关系与消融机制体现，用户与展示模型是极简的二态待办（`- [ ]` / `- [x]`），CLI 校验会直接拦截并报错拒绝任何包含 `continued` 的提交。

### 六条最高执行红线（违反将导致严重耗时劣化、因果倒置或记忆丢失）
1. **强制 `--format json`**：
   AI 调用任何 `aiwc` CLI 命令时，**必须显式加上 `--format json` 参数**，统一解析 `{"ok": true, "data": ...}` 标准信封，严禁在默认的人类终端表格（Table）模式下调用。
2. **`conversation list` 自带前置轻量同步，不要再手工 `sync` 叠一层**：
   `aiwc conversation list` 在列举前会**默认先跑一次轻量本地增量同步**（仅 `session` 记录、跳过联网查价、10 秒预算超时保护、带 `--adapter` 时收敛到该适配器），所以提炼流程**直接从** `aiwc conversation list --unprocessed --limit 200 --format json` 起步即可。
   **严禁**再在 `list` 前手工前置 `aiwc conversation sync`——显式 `sync` 会走含 8 秒按需查价的全量同步，与 `list` 内置的轻同步叠加即双重同步，纯属白等一倍时间。
   只有两种情况才需要显式 `sync`：① 直接走 `conversation search` / `conversation outline` / `conversation card get`（这三条**保持纯读**、不自带同步）且确实需要最新记录；② 想强制全量重扫（`--full`）或只同步某个数据源。常规提炼严禁 `--full` / `--force`。
3. **严禁契约摸索、源码逆向与临时采集脚本**：
   命令的可见参数、隐藏的 JSON 扩展参数、默认值与冲突关系，一律以 `aiwc <domain> --help-all` 一跳自省为准。执行过程中**严禁 `grep` 或读取仓库 Rust 源码查字段、严禁编写临时 Python 脚本循环调用 CLI 试探**；只有 `--help-all` 与本文档都答不上来时，才可停下来说明能力缺口。
4. **防因果倒置与时间正序分批**：
   默认执行不限时间窗口的 `aiwc conversation list --unprocessed --limit 200 --format json`。CLI 返回的结果已按**时间正序（从旧到新，ASC 顺序）**排列，**必须严格按从旧到新正序处理**，严禁倒序提炼，以防新会话先于旧会话扫描而导致无法承接旧节点的因果倒置；积压较多时按批次（每批 10~15 个会话）分步推进。
5. **三档探索逐级下钻，防止挤爆上下文**：
   主力采用 `--layer outline` 批量拉取问答骨架；仅在缺少文件改动或命令信息时升级到 `--layer process`；仅在需排查路径或核实具体细节时单点下钻 `--layer detail` 或 `card get`。
6. **🚨 严禁对记忆存储目录执行任何物理删除命令（`rm` / `rm -rf` / `find -delete` 等）**：
   记忆目录（`~/.assetiweave/memories/<tenant>/`）是累计状态真源。状态修正一律走 CLI 增量写接口：`aiwc memory commit` 或 `aiwc memory status`。

---

## 1. 标准执行工作流（4 步极速提炼，`list` 自带前置轻同步）

一次完整的近期记忆生成应在 **3~6 次工具调用** 内完成：

### Step 1：单次调用获取全部未处理增量会话（默认不限时间窗口）
`conversation list` 在列举前**已自动完成一次轻量增量同步**，因此这里**不需要**任何手工 `sync` 前置步骤，直接调用即可。调用时开启 `--unprocessed` 过滤（该参数属 JSON 扩展层，必须同时带 `--format json`）。**默认不要叠加 `--time`**——窄窗口会漏掉「起始时间早已滑出窗口、但水位仍为 0 的历史积压会话」：
```bash
aiwc conversation list --unprocessed --limit 200 --format json
```
- **数据新鲜度自检（可选，零额外调用）**：本次返回的信封同级带 `meta`，先看 `meta.sync.status` 再决定是否补救——
  - `ok`：轻同步正常完成，直接用这份 `data` 开始提炼，**无需**再调 `sync`；
  - `partial`：有数据源成功，但另有数据源失败或已启用插件不可用（`meta.sync.warning` 里点名哪个；主动禁用的插件不触发 `partial`），其余数据仍是新的，**照常提炼**，必要时按 warning 提示单独补一次 `aiwc conversation sync --adapter <失败的适配器> --format json`；
  - `failed`：轻同步整体失败或**超时取消**（10 秒预算，含 SQLite 锁竞争）——**超时取消一律判 `failed`，优先于 `partial`**，即使另有数据源成功也不算「部分成功」；`data` 仍是上次同步后落库的数据，若要最新记录，补一次 `aiwc conversation sync --incremental --format json`，否则按现状提炼并在结论里说明数据可能滞后；
  - `empty`：当前作用域没有可同步对象（未安装/未启用/不可用的本地 session 适配器，或 `--adapter` 指向 web 适配器），零写入，属正常空跑，不是错误。
  `meta.last_sync_at` 是「当前作用域内最近一次成功 session 同步的记录时间」（`null` 表示当前作用域拿不到成功同步时间，**不等于**「从未同步过」），可用它向用户说明数据截止时间。
- **瞬时锁重试**：若遇 `error returned from database: (code: 5) database is locked`，属桌面端并发写库瞬时占用，间隔 3~5 秒重试同一命令即可。
- **时间正序与因果防倒置**：
  - `aiwc conversation list --unprocessed` 返回的所有会话**天然按时间正序（ASC，从最早发生的会话到最新发生的会话）排列**。
  - **铁律**：必须严格按返回列表的顺序（从旧到新）处理，绝不能按更新时间倒序挑拣，确保先发生的会话先落地、后发生的会话能够自然接续和闭环先前的未决节点。
- **0-Token 短路判定**：
  若返回的 `data` 为空数组 `[]`，说明所有会话均已处理完毕，**立即结束流程并告知用户无需更新**。
- **积压较多时的分批推进策略**：
  若 `data` 条数较多（例如 > 15 条），**取前 10~15 个最早的会话作为第一批**进行 Step 2~Step 4 的提炼和落盘提交。第一批提交成功后水位即刻推进，接着再拉取下一批，直至未处理列表清空。**严禁为图省事随意断崖式跳过历史会话**。
- **返回字段（`data` 数组每项）**：
  - `short_id`：8 位会话短 ID（如 `"dff13ef0"`）
  - `session_id`：完整会话 ID
  - `project_path`：项目物理路径或便携路径锚点（如 `"~/code-space/assetiweave"`）
  - `project_slug`：后端已归一化好的项目标识（如 `"code-space-assetiweave"`，后续命令直接使用此值）
  - `turn_count`：会话当前总轮次数（1-based 上限）
  - `watermark`：该会话当前已处理到的轮次水位
  - `unprocessed_turns`：尚未处理的增量轮次数（`turn_count - watermark`）

### Step 2：三档探索协议抽取 & 读取涉及项目的既有状态
1. **批量拉取增量会话大纲（L1 主力档）**：
   将 Step 1 本批筛出的增量会话 `short_id` 一次性传给 `outline --layer outline`（首选，返回 5 列问答摘要骨架，防爆上下文）：
   ```bash
   aiwc conversation outline <id1> <id2> <id3> --layer outline --format json
   ```
   - **增量关注范围**：对于 `watermark > 0` 的会话，前 `watermark` 轮仅作为背景，**重点提炼 `index > watermark` 的新增轮次**。
   - **升级至 L2（精炼过程档）**：若仅凭问答无法判定改动了哪些文件、执行了什么命令，针对该会话调用：
     ```bash
     aiwc conversation outline <short_id> --layer process --format json
     ```
     `--layer process` 返回精炼的过程活动（文件改动路径、命令及状态、计划概要、子代理委派），**绝不包含** `ambient`（只读读文件/搜索）与 `result` 噪音。
   - **升级至 L3（细节与环境探查）**：若需核实深层配置、文件路径细节或查看只读探查内容，才针对具体轮次或卡片查看：
     ```bash
     aiwc conversation outline <short_id> --layer detail --format json
     # 或针对单卡 O(1) 直读：
     aiwc conversation card get <card_id> --format json
     ```
2. **读取涉及项目的既有主题树状态**：
   对本批中涉及到的每个 `project_slug`，调用 `memory state get` 查看该项目现有的 `topic_trees`（重点关注现有的 `unexplored` 悬空叶子节点及其 `id`、`topic_id`、`summary`）：
   ```bash
   aiwc memory state get --project <project_slug> --format json
   ```

### Step 3：认知提炼与多叉树分支演进推理
结合各会话的增量问答/过程与该项目既有 `topic_trees` 进行推理：

1. **判定会话是否有实质技术信号**：
   - 若某会话全篇为闲聊、简单问候或无实质结论的试探，将其归入 **无信号会话（Zero-Signal）**。
   - 严禁为无信号会话凭空捏造虚假记忆节点，仅将其记录到批量提交的 `advance_watermarks` 列表中推进水位封口。
2. **与既有主题树（Topic Tree）融合演进**：
   - **接续或闭环旧悬空叶子**：若本次新轮次解决或废弃了该项目 `topic_trees` 中已有的悬空节点（如 `73c20273#T1`）：
     - 将 `topic_id` 设为该既有 Topic；
     - 将 `parent_node_id` 设为旧节点 ID `"73c20273#T1"`；
     - 将 `parent_new_status` 设为 `"completed"`（已彻底解决/落地）或 `"dismissed"`（明确废除该旧方案）；**严禁设为 `continued`**；
     - 新节点自身的 `status` 设为 `"completed"`。
   - **优先复用既有 `topic_id`**：若属于既有议题的延续但非单节点接续，直接复用既有的 `topic_id`，防止同一项目内议题碎片化。
   - **开启新议题分支**：若属于全新技术方向，命名清晰的语义化 `topic_id`（英文 kebab-case，如 `"memory-cli-convergence"`）与中文 `topic_name`（如 `"Memory CLI 契约收敛"`），`parent_node_id` 置为 `null`。
3. **固化质量与状态铁律**：
   - 🚨 **严格二态**：新节点 `status` 仅允许 `"completed"`（已解决）或 `"unexplored"`（悬空待办），**严禁输出 `"continued"`**！
   - 🚨 **轮次时间严格绑定**：多轮结论严格绑定当前会话最新产出该结论的轮次 `turn_index`（1-based 序号）。绝不沿用被承接父会话的时间，后端会自动从 SQLite 会话轮次表提取该轮真实的 `turn_started_at` 时间戳。
   - 🎯 **单轮多独立问题精准拆分**：若同一轮诊断出多个互不相关的独立问题，已解决的记入主节点（`status: "completed"`），其余未解决的独立问题拆为独立 `[ ]` 叶子放入 `unexplored_branches`。
   - 🎯 **部分解决旧打包节点**：若旧节点包含多项任务，本轮仅部分完成，在将旧节点打勾闭环（或接续）的同时，**必须在 `unexplored_branches` 中显式挂出剩余未决项**，防止未竟事项蒸发。
   - 🎯 **单问题多备选方案不切碎**：若同一轮针对同一个问题探讨了备选方案 A/B/C 且未拍板，只生成 1 条涵盖方案概述的悬空分支（`status: "unexplored"`），严禁切成 3 个碎片叶子。
   - ❌ **严禁照抄长 Prompt 原文或报错堆栈**：必须提炼为 15~45 字的单行客观技术结论，**严禁手写 `[short_id#Tn](aiwc://...)` 锚点前缀**（后端投影器会自动生成锚点与时间戳）。

### Step 4：单次批量提交演进 JSON（自动重绘 Markdown）
将本批所有项目的演进提交项与无信号会话水位组装为一个 JSON 文件（例如写入 `/tmp/aiwc_memory_commit.json`），执行 **1 次** `memory commit` 命令：
```bash
aiwc memory commit --file /tmp/aiwc_memory_commit.json --format json
```
- **自动封口机制**：`commits` 数组中的会话，后端默认自动将其水位封口推进至该会话在数据库中的最新总轮次 `turn_count`；如果只提炼了前 N 轮，可通过在 commit 对象中指定 `scanned_to_turn: N` 显式设置游标。
- **无信号会话封口**：无信号会话放入 `advance_watermarks` 数组，将其 `turn` 推进至 `turn_count`。
- **提交结果**：后端原子更新 `.state/projects/<slug>.json`、写入单文件全局水位 `.state/watermarks.json`、生成轻量同步回执 `.state/last_sync.json`，并自动覆盖渲染 `projects/<slug>.md`。

---

## 2. JSON 输出契约与写接口模板 (Output Contracts & Payload Schemas)

> **注意**：以下所有命令均必须携带 `--format json`。本节只固化**输出/提交的数据契约**（字段语义、列序、锚点规则），命令自身的可见参数与隐藏的 JSON 扩展参数以 `aiwc <domain> --help-all` 为准，不在此重复抄写。


### 2.1 `aiwc conversation sync` —— 按需显式同步（常规提炼不必调用）
> `conversation list` 已自带前置轻量同步（仅 `session`、跳过联网查价、10 秒预算），**常规提炼流程不需要本节命令**。仅在下列场景才显式调用：直接走 `search` / `outline` / `card get` 且需要最新记录；`meta.sync.status` 为 `partial` / `failed` 需要补救；或要强制全量 / 指定单一数据源。
```bash
# 需要最新记录时补一次增量同步（含 web 记录与按需查价，比 list 内置的轻同步更重）
aiwc conversation sync --incremental --format json

# 仅增量同步本地编程会话（跳过 web 记录）
aiwc conversation sync --incremental --kind session --format json
```
- 统一返回 `{"ok": true, "data": ...}` 标准 JSON 信封（汇总本次同步的会话与增量结果）。
- **禁止全量重扫**：常规记忆提炼严禁附加 `--full` / `--force`，避免触发全量会话重解析。

### 2.2 `aiwc conversation list` —— 查询未处理增量会话（默认全量正序，自带前置轻同步）
```bash
# 推荐口径：不限时间窗口，按时间正序回溯全部未处理会话（内置轻量增量同步，无需手工 sync）
aiwc conversation list --unprocessed --limit 200 --format json

# 仅在用户明确要求「只看最近 N 天」时追加相对时间切片
aiwc conversation list --time 48h --unprocessed --format json

# 需要零写入时显式跳过内置同步（翻页、离线排查、验证 sync --dry-run 零副作用时用）
aiwc conversation list --unprocessed --limit 200 --no-sync --format json
```
输出信封示例（`data` 结构不变，新增同级可选 `meta`）：
```json
{
  "ok": true,
  "data": [
    {
      "short_id": "dff13ef0",
      "session_id": "conversation-session-dff13ef0...",
      "updated_at": "2026-11-03T15:14:38.860Z",
      "turn_count": 3,
      "watermark": 1,
      "unprocessed_turns": 2,
      "project_path": "~/code-space/assetiweave",
      "project_name": "assetiweave",
      "project_slug": "code-space-assetiweave"
    }
  ],
  "meta": {
    "last_sync_at": "2026-12-11T01:20:03+00:00",
    "sync": {
      "status": "ok",
      "warning": null
    }
  }
}
```
- `meta.sync.status` 五态：`ok`（正常）/ `partial`（有数据源成功，但另有数据源失败或已启用插件不可用；主动禁用的插件不触发 `partial`）/ `failed`（整体失败，含超时取消与 SQLite 锁竞争；**超时取消优先于 `partial`**）/ `empty`（无可同步对象，空跑）/ `skipped`（显式 `--no-sync`）。
- `meta.sync.warning` 是失败时的单行告警文本（JSON 模式下仅通过此字段暴露），无告警为 `null`。
- `meta.last_sync_at` = 当前作用域内最近一次**成功** session 同步的记录时间；与本次是否执行同步无关（`--no-sync` 时仍是历史时间），`null` 表示本次拿不到成功同步时间（没有记录、web 作用域或读取失败）。
- **降级不阻塞**：轻同步失败/超时绝不阻塞列举（Table 模式在 stderr 输出单行 `Warning: ...`，JSON 模式经 `meta.sync.warning` 返回且保持 stderr 干净），`data` 照常返回、退出码仍为 0。

### 2.3 `aiwc conversation outline` —— 三档探索协议（支持批量）
```bash
# L1 主力档：仅 QA 骨架与时间戳（5 列，防爆上下文）
aiwc conversation outline <id1> <id2> --layer outline --format json

# L2 精炼过程档：关键开发动作（改动文件、执行命令、计划、子代理，不含 ambient/result，6 列）
aiwc conversation outline <id1> --layer process --format json

# L3 细节探查档：完整卡片与包含 ambient/result 的全量过程
aiwc conversation outline <id1> --layer detail --format json
```
- **纯读、不自带同步**：`outline` / `card get` 与 `search` 一样没有隐式同步；若需要刚落盘的最新记录，先执行一次 `aiwc conversation sync --incremental --format json`。
- **三档列序契约**：
  - **`--layer outline`（5 列）**：
    `columns = ["index", "turn_id", "prompt", "answer", "started_at"]`
    - `index`（列 0）：**1-based** 轮次序号（提交 `commit` 时的 `turn_index` 必须严格使用此序号）。
    - `turn_id`（列 1）：轮次 8 位短 ID。
    - `prompt`（列 2）：轮次起始触发输入原文（中性，不绑定 User）。
    - `answer`（列 3）：AI 最终回复摘要（超过 500 字时保留首尾高信号内容）。
    - `started_at`（列 4）：该交互轮次真实的开始时间戳（RFC3339）。
  - **`--layer process`（6 列）**：
    `columns = ["index", "turn_id", "prompt", "activities", "cards", "started_at"]`
    `activities` 为去重精炼动作列表，仅收录文件修改、命令、计划、子代理委派，**过滤掉只读读文件、搜索等 ambient 噪音**。
  - **`--layer detail`（6 列）**：
    `columns = ["index", "turn_id", "prompt", "activities", "cards", "started_at"]`
    包含全部动作与 `ambient` 环境探查内容。
- **单 ID 与多 ID 返回结构**：
  - 传入 1 个 ID 时：`data` 为 `{"level": "session", "session_id": "...", "total_turns": 3, "turns": {"columns": [...], "rows": [...]}}`。
  - 传入多个 ID 时：`data` 为批量容器 `{"level": "batch", "items": [ {"level": "session", ...}, ... ], "truncated": false}`。

### 2.4 `aiwc conversation card get` —— 单卡精确正文直读
```bash
aiwc conversation card get <card_id> --format json
```

### 2.5 `aiwc memory state get` —— 读取既有项目状态树
```bash
# 读取指定项目的 .state/projects/<slug>.json
aiwc memory state get --project <project_slug_or_path> --format json

# 读取当前工作目录所属项目的状态树
aiwc memory state get --current-project --format json
```
返回该项目已有的 `topic_trees`（各 Topic 下的节点 `id`、`parent_id`、`summary`、`status`、`turn_started_at`）。

### 2.6 `aiwc memory commit` —— 批量提交演进节点与推进水位（核心写接口）
推荐使用 `--file <json_path> --format json` 一次性批量提交。

#### 批量提交 JSON 标准模板：
```json
{
  "commits": [
    {
      "project": "code-space-assetiweave",
      "session_id": "dff13ef0",
      "turn_index": 3,
      "topic_id": "memory-cli-convergence",
      "topic_name": "Memory CLI 契约收敛与单轨重构",
      "parent_node_id": "21c6034c#T1",
      "parent_new_status": "completed",
      "status": "completed",
      "summary": "收敛 CLI 为零 AI 纯读写定位，全面支持三档分层探索与单轨增量提交 (#240)",
      "unexplored_branches": [
        {
          "turn_index": 3,
          "summary": "升级前端 Memory 工作区为自选时间段纯粹切片与二态打勾交互 (#251)"
        }
      ],
      "scanned_to_turn": 3
    }
  ],
  "advance_watermarks": [
    {
      "project": "code-space-assetiweave",
      "session_id": "a1b2c3d4",
      "turn": 4
    }
  ]
}
```

#### 字段说明与规则：
| 字段路径 | 必填 | 类型与取值说明 |
| :--- | :--- | :--- |
| `commits[].project` | **必填** | 项目标识，填 `conversation list` 返回的 `project_slug` 或 `project_path` |
| `commits[].session_id` | **必填** | 会话 ID，支持 8 位 `short_id` 或完整 UUID，后端自动解析 |
| `commits[].turn_index` | **必填** | 产生该结论的 **1-based** 轮次序号（严格对应 outline 的 `index` 列） |
| `commits[].topic_id` | **必填** | 议题英文标识（如 `"memory-cli-convergence"`）；若接续既有 Topic 则填既有 `topic_id` |
| `commits[].topic_name` | 推荐 | 议题人类可读中文名称（如 `"Memory CLI 契约收敛与单轨重构"`） |
| `commits[].parent_node_id` | 可选 | 若接续/闭环既有节点，填既有节点 ID（如 `"21c6034c#T1"`）；新议题根节点填 `null` 或省略 |
| `commits[].parent_new_status` | 可选 | 当指定 `parent_node_id` 时父节点的新状态：仅限 `"completed"` 或 `"dismissed"`（**严禁 `"continued"`**） |
| `commits[].status` | **必填** | 当前新节点状态：仅限 `"completed"`（已闭环）或 `"unexplored"`（待探索悬空），**严禁 `"continued"`** |
| `commits[].summary` | **必填** | 单行精炼技术结论（15~45 字，**严禁手写锚点前缀**，投影器会自动生成锚点与时间戳） |
| `commits[].unexplored_branches` | 可选 | 衍生出的待探索悬空分支数组，每项含 `summary`（单行描述）与可选 `turn_index`（默认同主节点） |
| `commits[].scanned_to_turn` | 可选 | 显式指定该会话的水位封口游标（省略时后端默认自动封口至会话数据库总轮次 `turn_count`） |
| `advance_watermarks[]` | 可选 | 针对无信号会话，将其水位直接推进至最新轮次（含 `project`、`session_id`、`turn`） |

> **后端自动完成的事项（Agent 严禁自行冗余处理）**：
> - 自动按规范生成节点 ID（`<short_id>#T<turn>` 或子节点 `.1/.2`）；
> - 自动从 SQLite 读取真实的轮次开始时间戳 `turn_started_at` 注入节点；
> - 自动将水印持久化至 `watermarks.json`；
> - 自动原子重绘 `projects/<slug>.md` 并生成 `.state/last_sync.json` 同步回执；
> - 严禁在提交 JSON 中包含已废弃的 `window` 字段。

### 2.7 `aiwc memory status` —— 单节点状态修正（严格二态）
当用户指出某条悬空叶子“其实已经做完”或“是个废案不再考虑”时调用：
```bash
# 标记为已完成闭环（打勾）
aiwc memory status <node_id> completed --format json

# 标记为废案/忽略（保留 JSON 墓碑防重扫，但在 Markdown 中隐藏）
aiwc memory status <node_id> dismissed --format json

# 标记为待探索悬空
aiwc memory status <node_id> unexplored --format json
```

### 2.8 `aiwc memory recent get` / `aiwc memory project get` —— 读取 Markdown 视图
```bash
# 读时纯粹时间段切片（--time <N>h|<N>d；--all 关闭时间过滤）
aiwc memory recent get --time 48h --format json
aiwc memory recent get --all --format json

# 读取项目全量记忆
aiwc memory project get --current-project --format json
```

---

## 3. 提炼正反例速查表 (Extraction Do's & Don'ts)

| 场景 | ❌ 错误做法（严禁） | ✅ 正确做法（标准） |
| :--- | :--- | :--- |
| **同步前置误解** | 在 `conversation list` 前手工再跑一次 `aiwc conversation sync --incremental`，两轮同步叠加白等一倍时间；或误以为 `list` 是纯只读快照、在需要零写入的场景（翻页、离线排查、验证 `sync --dry-run`）不知道用 `--no-sync` | `list` 默认就带轻量前置同步，直接调用即可；需要零写入时加 `--no-sync`；只有 `search` / `outline` / `card get` 需要最新记录、或 `meta.sync.status` 非 `ok` 需补救时才显式 `sync` |
| **状态赋值** | 节点或父节点设置 `status: "continued"`（导致 CLI 报错拒绝） | 严格二态：仅使用 `completed`、`unexplored`，废案使用 `dismissed` |
| **增量发现顺序** | 倒序挑选会话进行提炼（因果倒置，后发生的会话先提炼导致无法承接旧节点） | 严格按 `conversation list --unprocessed` 返回的时间正序（从旧到新）依次提炼 |
| **多轮时间绑定** | 节点沿用数周前父会话的轮次时间，或随意捏造时间戳 | 绑定当前会话最新产出结论的真实 `turn_index`，由后端自动注入真实 `turn_started_at` |
| **锚点前缀重复** | 在 `summary` 内手写 `"[dff13ef0#T3](aiwc://...): 确立 CLI..."` | `summary` 只写纯文本结论，由后端投影器统一冠上锚点与时间戳 |
| **无信号会话** | 为闲聊或问候会话捏造虚假技术节点，或者直接忽略导致下次重复扫描 | 不生成节点，在 `advance_watermarks` 中将其推进至最新 `turn_count` 封口 |
| **单轮多独立问题** | 把已修好的功能和未修的另外两项缺陷混为一谈全部标为完成 | 主节点记录已闭环功能（`status: "completed"`），未修缺陷分别作为独立叶子放入 `unexplored_branches` |
| **部分解决旧打包节点** | 解决了一部分就将旧打包节点标记完成，剩余未决部分随之丢失 | 标记旧节点完成的同时，在 `unexplored_branches` 中显式挂出剩余未决项 |
| **提交携带 window** | 在提交 JSON 中写 `"window": "48h"`（将读时切片混入写入链路） | 移除 `window` 字段，提交纯粹的 `commits` 与 `advance_watermarks` |
