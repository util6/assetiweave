---
name: assetiweave-conversation-organizer
description: 通过 AssetIWeave CLI 整理或接入 AI App 对话记录时使用此 skill。适用于同步 session、检查 turn 与 prompt、导出 Markdown，以及通过外部 adapter 脚本接入新的 App。Codex、Claude Code、OpenCode 或外部适配器 session 都适用。
---

# AssetIWeave 对话记录整理

## 用途

当需要用 AssetIWeave 的 Conversation 模块整理对话记录时，使用此 skill。

本 skill 必须把 AssetIWeave CLI 当作事实来源。正常整理流程不要绕过 CLI 直接读取或修改第三方 session 数据库。开发新 adapter 时，只允许用只读方式分析来源数据结构，adapter 也必须只读来源数据；AssetIWeave 数据库只能由 CLI 经 Rust Engine 写入。

旧的 `codex-session-exporter` skill 继续保留为 Codex 专用兜底工具。本 skill 是基于 AssetIWeave 标准化对话记录的一般工作流。

## 核心规则

- 按 session-first 工作：先同步或列出 session，选中 session 后再检查其中的 turn。
- 把已导入的 turn 和 part 视为源对齐的不可变内容。
- 不提供也不执行 turn 分组的人工合并或拆分：`turn_id` 由同步管线稳定分配。
- 只用只读命令（`outline` / `card get`）检查内容。
- 不擅自删除 session、turn、part 或第三方来源数据。确需清理时，只能引导用户走受控路径：先用 `aiwc conversation data candidates`（只读盘点）复核，再用 `aiwc conversation data cleanup --session <ID>` 或 `--category <category>`（默认干跑，只有显式 `--yes` 才写入），且绝不触碰第三方来源的文件或数据库。
- 不让 AssetIWeave 调用外部 AI API。推理由当前 agent 完成。
- 有用的 tool、command、code、subagent 上下文应与所属 turn 一起检查。
- 把本 Skill 和随软件发布的 adapter 视为 AssetIWeave 产品资产。只有用户明确要求产品开发时，才修改 Rust、Go、前端、内置枚举、默认 source/profile 或生成的 CLI contract。
- 普通用户扩展的新 App adapter 应进入 AssetIWeave 管理的 adapter library；需要随软件发布的官方 adapter 应通过明确的产品开发任务进入 `builtin-assets`。
- 如果现有 CLI、Engine adapter 协议或标准化模型无法表达来源数据，停止并报告具体能力缺口。只有用户另行明确授权产品开发任务后，才能修改 AssetIWeave 源码。

## CLI 工作流

### 1. 确认 CLI 和 schema

```bash
aiwc version
aiwc schema conversation.session.list
```

如果 CLI 不存在，或 schema 中没有 `conversation.*`，停止并说明需要先构建或安装 AssetIWeave。

### 2. 同步对话来源

如果用户要求谨慎，或来源是新加的，先 dry-run：

```bash
aiwc conversation sync --dry-run
aiwc conversation sync
```

同步单个来源：

```bash
aiwc conversation sync --source codex-live
```

### 3. 找到 session

```bash
aiwc conversation session list --query "<keyword>" --limit 20
aiwc conversation session get <session-id>
```

优先选择项目、标题、时间或用户描述主题匹配的 session。

### 4. 检查 turn 与 prompt

```bash
aiwc conversation outline <session-id> --layer outline
aiwc conversation outline <turn-id>
```

`outline` 返回列式 Matrix：默认列为 `[index, turn_id, prompt, activities, cards, started_at]`，`--prompts` 只看 `[index, turn_id, prompt, started_at]`，`--full` 额外带上 `answer`。

重点检查：

- 短确认轮次（例如 `continue`、`继续`、`go ahead`）在步进流水账里是否完整
- 被误切开的命令、代码、工具输出
- 起始 `prompt` 是否与来源事实一致

### 5. 导出 Markdown

每个 session 导出一个 Markdown 文件：

```bash
aiwc conversation session export <session-id> --output-root <directory>
```

如果用户给了目录，使用用户指定目录。未指定时，使用清晰命名的本地导出目录，例如 `~/Desktop/assetiweave-conversations`。

## 外部适配器说明

新增 App 是扩展配置任务，不是 AssetIWeave 产品开发任务。开始前记录产品仓库的 `git status --short`；完成后再次检查，结果不得因本工作流发生变化。

先只读检查新 App 的真实存储位置、schema 和少量结构样本。不要修改来源数据库。然后在产品仓库之外创建 adapter：

```bash
aiwc conversation adapter scaffold --directory <dir> --id <id> --name "<name>"
aiwc conversation adapter validate <manifest>
aiwc conversation adapter try-run <manifest> --method read_session --location <source> --yes
aiwc conversation adapter upgrade <manifest> --yes
aiwc conversation source add \
  --id <source-id> \
  --adapter <adapter-id> \
  --name "<source-name>" \
  --kind <sqlite|file|directory|custom> \
  --location <source> \
  --dry-run
aiwc conversation source add \
  --id <source-id> \
  --adapter <adapter-id> \
  --name "<source-name>" \
  --kind <sqlite|file|directory|custom> \
  --location <source>
aiwc conversation sync --source <source-id> --dry-run
aiwc conversation sync --source <source-id>
```

外部 adapter 是可信可执行脚本。注册前检查 manifest 路径、命令和 hash。不要承诺操作系统级沙箱。

`conversation adapter upgrade` 是唯一的提升入口（已无独立的注册子命令）：它既能刷新已安装适配器，也能首次导入新包。用户模式首次导入需要显式 `--yes`；`-d` / `--developer` 开发模式与 `--dry-run` 预览都不需要。完整参数以 `aiwc conversation adapter upgrade --help-all` 为准。


### ZCode

本 skill 已提供 ZCode adapter：

```text
scripts/zcode-conversation-adapter/conversation-adapter.json
scripts/zcode-conversation-adapter/adapter.mjs
```

它以 SQLite 只读模式读取 `~/.zcode/cli/db/db.sqlite`。使用相对本 `SKILL.md` 的真实绝对路径替换 `<skill-dir>`：

```bash
MANIFEST="<skill-dir>/scripts/zcode-conversation-adapter/conversation-adapter.json"
aiwc conversation adapter validate "$MANIFEST"
aiwc conversation adapter try-run "$MANIFEST" \
  --method read_session \
  --location ~/.zcode/cli/db/db.sqlite \
  --yes
aiwc conversation adapter upgrade "$MANIFEST" --yes
aiwc conversation source add \
  --id zcode-live \
  --adapter zcode \
  --name "ZCode local sessions" \
  --kind sqlite \
  --location ~/.zcode/cli/db/db.sqlite \
  --dry-run
aiwc conversation source add \
  --id zcode-live \
  --adapter zcode \
  --name "ZCode local sessions" \
  --kind sqlite \
  --location ~/.zcode/cli/db/db.sqlite
aiwc conversation sync --source zcode-live --dry-run
aiwc conversation sync --source zcode-live
aiwc conversation session list --adapter zcode --limit 20
```

## 完成检查

- 相关来源已经同步，或已明确跳过。
- 已用具体 ID 识别 session。
- 已用 `outline` 复核 turn 与起始 `prompt`。
- 如果用户要求导出，已执行 session Markdown 导出命令并报告输出路径。
- 新 App 接入使用了外部 adapter 和 CLI source，没有修改 AssetIWeave 产品源码。
- 已确认来源数据库在 adapter 执行前后未被修改。
