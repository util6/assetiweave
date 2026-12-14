---
name: assetiweave-memory-generation
description: 从未处理对话中增量提炼 AssetIWeave 项目记忆树并推进水位。当用户要求生成、更新、同步记忆，或将近期会话沉淀为项目记忆时使用。
---

# AssetIWeave Memory Generation

将未处理的对话会话按**正序分批**提炼为项目主题树，通过 `aiwc memory commit` **单轨提交**至 `.state/` 并自动渲染 `projects/<slug>.md`。

## 通用约定

- **所有 `aiwc` 命令显式附加 `--format json`**，解析 `{"ok": true, "data": ...}` 信封。
- **参数以 CLI 自省为准**：不确定参数、默认值或输出结构时运行 `aiwc conversation --help-all` 或 `aiwc memory --help-all`。不要读源码猜字段，不要写探查脚本。
- **单轨写入**：只通过 `aiwc memory commit` 写入记忆状态；不要直接编辑 `projects/<slug>.md`，不要删除 `~/.assetiweave/memories/` 下任何文件。
- **瞬时锁重试**：遇到 SQLite `database is locked`，等待 3-5 秒后重试同一命令。

## Step 1: 拉取未处理会话

```bash
aiwc conversation list --unprocessed --limit 200 --format json
```

该命令默认不限时间窗口、按时间**正序（旧 -> 新）**返回，并自带一次轻量本地增量同步，直接调用即可，不要在前面再跑 `conversation sync`（除非用户明确限定范围，否则不要加 `--time`，避免漏掉早期积压）。

检查返回信封的 `meta.sync.status`：

| 状态 | 处理方式 |
| --- | --- |
| `ok` / `empty` | 直接进入下一步 |
| `partial` | 照常提炼；如告警指向关键适配器，再补 `aiwc conversation sync --adapter <id> --format json` |
| `failed` | `data` 为上次缓存；需要刚落盘记录时补一次 `aiwc conversation sync --incremental --format json`，否则按现状继续并在结论里注明数据可能滞后 |

- **`data` 为空数组 `[]`**：立即结束，告知用户所有会话已处理。
- **积压 > 15 条**：取**最早的 10-15 条**作为本批执行 Step 2-4，提交推进水位后再拉下一批，严格保持从旧到新，不跳过早期会话。

## Step 2: 三档取证与读取项目树

1. **批量拉取本批会话骨架（L1）**：

   ```bash
   aiwc conversation outline <short_id_1> <short_id_2> ... --layer outline --format json
   ```

   `watermark > 0` 的会话，将 `index <= watermark` 视为背景，只提炼 `index > watermark` 的新增轮次。

2. **按需升级档位**（逐级下钻，查完即止）：

   | 信息缺口 | 升级命令 |
   | --- | --- |
   | 仅凭问答无法确认改了哪些文件或跑了哪些命令 | `aiwc conversation outline <short_id> --layer process --format json` |
   | 需要查看只读探查、配置细节或单卡原文 | `aiwc conversation outline <short_id> --layer detail --format json` 或 `aiwc conversation card get <card_id> --format json` |

3. **读取本批涉及项目的既有主题树**（重点关注未决的 `unexplored` 叶子及其 `id`、`topic_id`、`summary`）：

   ```bash
   aiwc memory state get --project <project_slug> --format json
   ```

## Step 3: 认知提炼与树演进判断

按会话从旧到新，对照项目既有 `topic_trees` 逐条归类：

- **无信号封口**：闲聊、简单问候或无实质结论的会话不生成节点，放入 `advance_watermarks` 将水位推进至 `turn_count`。
- **复用既有议题**：延续同一技术方向时复用已有 `topic_id`；全新方向才新建英文 kebab-case `topic_id` 与简洁中文 `topic_name`。
- **接续或闭环旧叶子**：本轮解决或否决了既有节点时，填 `parent_node_id`，并将 `parent_new_status` 设为 `completed`（已闭环）或 `dismissed`（明确废案）。
- **二态叶子**：新节点 `status` 只取 `completed`（已落地）或 `unexplored`（待办/悬空）。
- **轮次时间绑定**：`turn_index` 严格填当前会话产出该结论的 1-based `index`（来自 `outline`），后端自动注入真实 `turn_started_at`、节点 ID 与锚点。
- **摘要写法**：15-45 字单行客观技术结论，纯文本，不带 `[short_id#Tn]` 前缀，不照抄长 Prompt 或堆栈。
- **拆分粒度**：
  - 同轮出现多个独立问题：已解决的作主节点（`completed`），其余未决项各自作为条目写入 `unexplored_branches`。
  - 旧打包节点仅部分完成：闭环旧节点的同时，把剩余未决项显式挂入 `unexplored_branches`，防止遗漏。
  - 同一问题的多个未拍板备选方案：合并为 1 条 `unexplored` 节点概括各方案，不按方案切碎。

## Step 4: 单次批量提交

将本批结果写入单个 JSON 文件（如 `/tmp/aiwc_memory_commit.json`），执行一次批量提交：

```bash
aiwc memory commit --file /tmp/aiwc_memory_commit.json --format json
```

```json
{
  "commits": [
    {
      "project": "code-space-assetiweave",
      "session_id": "dff13ef0",
      "turn_index": 3,
      "topic_id": "memory-cli-convergence",
      "topic_name": "Memory CLI 契约收敛",
      "parent_node_id": "21c6034c#T1",
      "parent_new_status": "completed",
      "status": "completed",
      "summary": "收敛 CLI 为纯读写契约并支持三档分层取证",
      "unexplored_branches": [
        { "turn_index": 3, "summary": "将前端 Memory 工作区改为读时切片与二态交互" }
      ],
      "scanned_to_turn": 3
    }
  ],
  "advance_watermarks": [
    { "project": "code-space-assetiweave", "session_id": "a1b2c3d4", "turn": 4 }
  ]
}
```

字段补充（其余由后端自动生成）：`project` 填 `project_slug`；`session_id` 支持 8 位短 ID；`parent_node_id`、`parent_new_status`、`topic_name`、`unexplored_branches` 均为可选；省略 `scanned_to_turn` 时默认封口至该会话最新 `turn_count`。

## Done when

- [ ] 本批所有会话均已按旧 -> 新顺序结清（有信号的已进 `commits`，无信号的已进 `advance_watermarks`），无跳漏。
- [ ] 任何部分解决的旧打包节点，其未决部分已显式挂入 `unexplored_branches`。
- [ ] `aiwc memory commit` 返回 `ok: true`；若未处理列表仍有积压，继续下一批直到清空，或向用户明确说明剩余数量。
