---
name: assetiweave-conversation-recall
description: 从 AssetIWeave 的标准化对话 Card 中渐进检索历史证据并回答回忆问题。用户询问“上次怎么处理”“某个对话用了什么方法、命令或代码”“以前关于某项目讨论过什么”，或需要跨 Codex、Claude、OpenCode、网页记录定位原始对话时使用。
---

# Conversation Recall

把 AssetIWeave CLI 当作唯一检索入口。先读取少量搜索命中，再按需展开 Turn 或 Session；不要一开始加载完整对话历史，也不要直接查询 SQLite 或第三方 Session 数据库。

## 检索流程

1. 确认 CLI 与检索契约：

   ```bash
   aiwc version
   aiwc conversation search --help-all   # 零副作用；拿到当前可见参数与 JSON 扩展参数
   ```

2. 从用户问题提取主题、项目、时间范围、记录类型和 Card 类型。用户指向当前项目时，先在 `list` 上用 `--format json --current-project` 缩小会话范围，再去 `search` 检索关键词。

3. 先搜索紧凑证据：

   ```bash
   aiwc conversation search --query "<关键词>" --limit 20 --format json
   ```

   按需要添加（全部参数以 `aiwc conversation search --help-all` 为准）：

   - `--time 24h` / `--time 7d`：只按相对时间切片过滤，单位只认小时 `h` 与天 `d`，绝对日期与区间写法已移除
   - `--kinds <card_kind>`：按原始卡片类型过滤（如 `antigravity.mcp`、`codex.file-change`、`answer`，可多次传入）
   - `--semantic-roles <role>`：按聚合语义角色过滤任意合法过程卡片（如 `file-change`、`command`、`reasoning`、`mcp`，可多次传入；与 `--kinds` 并集生效）
   - `--include-answers true|false`：显式包含或排除轮次最终回答（`Answer`）固定骨架
   - `--timeline`：按时间线排序

4. 如果首次搜索命中不足，改写关键词或分别搜索方法名、命令名、错误文本。不要仅因一次零命中就断言历史中不存在。

5. 对命中的目标会话或轮次，优先 1 跳直读 L1 自适应 QA（单行紧凑 JSON，自动剥离 `AGENTS.md` / `<codex_internal_context>` 等系统壳）：

   ```bash
   aiwc conversation outline <id1> [<id2> ...] --layer outline --format json
   ```

   `outline` 支持混传 6–64 位变长 Session / Turn / Card 前缀（Session/Turn 默认 8 位、遇撞局部延伸至 9–10+ 位；Card 默认 12 位）。剥壳后总 QA ≤ 48 KiB 时全文不截断一次直出；超 48 KiB 时在省略标记旁附带 `answer_card_id`（12 位）与 `detail_chars`。若遇到 `AMBIGUOUS_ID`，按 `error.details.candidates[*].min_unique_prefix` 与 `title` 精确消歧重查，绝不猜测。

6. 仅在超长回答被裁剪或确实需要代码 diff、错误堆栈、配置参数时，在第 2 跳单点补查（或切换 `--layer process` 核实改动与命令）：

   ```bash
   aiwc conversation card get <card-id> --raw
   ```

   **严禁盲目全量 dump `--layer detail` 正文**，每次仅查 1~2 张关键卡片，查完即止。

## 同步边界

默认检索已有数据。**`aiwc conversation list` 已自带一次轻量前置同步**（仅 `session` 记录、跳过联网查价、10 秒预算），所以列会话时**不需要**手工 `sync`；需要严格零写入（翻页、离线排查、验证 `sync --dry-run` 零副作用）时加 `--no-sync`。

`search` / `outline` / `card get` 保持纯读、**不自带同步**：只有用户明确要求最新记录、或结果明显缺少近期 Session 时，才在它们之前按需同步一次（先 dry-run 预览，再执行）：

```bash
aiwc conversation sync --dry-run
aiwc conversation sync
```

用 `conversation list --format json` 时，先看信封同级 `meta.sync.status`（`ok` / `partial` / `failed` / `empty` / `skipped`）与 `meta.last_sync_at`，`status != "ok"` 再决定是否补一次显式 `sync`。注意 `failed` 优先于 `partial`：超时取消一律判 `failed`（即使另有数据源成功）；JSON 模式下告警通过 `meta.sync.warning` 暴露且不污染 stderr，`meta.last_sync_at` 为 `null` 不代表「从未同步过」。

网页对话由浏览器的 AssetIWeave Web Companion 伴侣扩展主动增量同步到本地；`aiwc conversation sync` 仅基于本地已缓存快照做离线卡片重投影。若伴侣同步异常，请通过 `aiwc account list --domain web` / `aiwc account verify <ID>` 或桌面端「网页账号管理」检查伴侣配对与桥接状态。

## 证据与回答

- 为采用的证据保留 `session_id`、`turn_id`、`block_id`、Card 类型和事件时间。
- 区分原始记录、基于多条记录的推断和仍不确定的内容。
- 优先回答方法、原因、结果和可复用步骤；命令或代码必须来自相应 Card，不能凭印象补全。
- 多个 Session 结论冲突时，展示时间顺序并说明后续记录是否替代早期方案。
- 搜索发生分页、时间过滤或来源缺失时，明确说明检索范围，不声称结果穷尽全部历史。
