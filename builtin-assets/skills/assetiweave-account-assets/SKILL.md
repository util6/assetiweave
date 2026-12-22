---
name: assetiweave-account-assets
description: 当需要用 AssetIWeave 的 aiwc account 命令查询本机 Agent 账号资产（存储隔离模式、协议能力、配额/余额摘要、职责备注）、做单账号按需探活或显式配额刷新，或从外部账号库只读预览/确认导入时使用此 skill。也用于为多智能体编排做选号决策家底查询。
---

# AssetIWeave 账号资产查询与外部导入

## 用途

`aiwc account` 有两个**互不混淆**的面：

- `--scope unified`（默认，历史面）：主库里的统一账号（网页同步账号 + ACP 账号）。`aiwc account list` / `aiwc account verify <ACCOUNT_ID>` 属于这一面，JSON 载荷与人类表格长期稳定，**不要**给它加 `--engine` / `--state`（会被明确拒绝）。
- `--scope agent`（#420 新增）：控制面里的**本机 Agent 账号资产**。它直连 `control_plane.sqlite`，输出账号标识、存储隔离模式、#404 协议能力摘要、最新**缓存**配额/余额摘要与 `role_notes` 职责备注。

本 skill 必须把 `aiwc` 当作事实来源。禁止绕过 CLI 直接读写 `control_plane.sqlite`、`~/.assetiweave/credentials` 或任何外部账号源目录。

## 核心规则

- **一切查询默认只读**：`account list --scope agent` 与 `account show <ID>` 只读缓存，不拉起任何子进程、不发任何上游请求。列表与详情里的配额数字是**缓存快照**，不是实时值。
- **唯一的探活命令**是 `aiwc account probe <ID>`：它跑零会话 `initialize` 握手，只写回控制面的能力缓存，不在厂商自己的会话存储里留下任何会话。
- **唯一允许读上游配额的命令**是 `aiwc account quota <ID> --refresh`。不带 `--refresh` 时永远只读缓存。Antigravity 账号被硬绑定为 `manual_only`（#419 护栏）：它只在这条显式命令下才会被读取，**任何自动路径都不会读它**。看到 `refreshPolicy: "manual_only"` 时，不要把它当成「已经自动刷新过」。
- **能力摘要必须连 `probeState` 一起读**：`unprobed` / `version_changed_needs_revalidation` / `config_changed_needs_revalidation` 下的 `supported` 列表只是「待探活确认」，绝不能当成已支持的能力徽章。`confirmed` 才是实测结论。
- **连通态以 `connectivity` 为准**：`list` / `show` / `probe` 返回的 `connectivity`（`connected` / `unverified` / `auth_required` / `error` / `disabled`）、`modelsRetained` 与 `cooldownUntil` 与桌面端同源，只有 `connected` 才代表可派发。
- **外部导入永远先预览**：`aiwc account import --preview` 是严格只读的；`--apply` 必须同时给 `--yes` 才写入。`--source <DIR>` 指向一个不存在的目录会直接报错，不会静默回落到环境探测。
- **外部账号源目录严格只读**：AssetIWeave 从不写入、重命名或删除源目录里的任何文件。
- 未知能力或缺口一律**停下来说明**，不要用猜测的命令或猜测的字段名补齐。厂商 OAuth 授权握手尚未真机核验。

## CLI 工作流

```bash
# 1. 账号资产家底（选号决策入口）
aiwc account list --scope agent --format json
aiwc account list --scope agent --engine codex --state enabled --format json
aiwc account show <INSTANCE_ID> --format json

# 2. 单账号按需零污染探活（唯一探活路径）
aiwc account probe <INSTANCE_ID> --format json

# 3. 配额：默认读缓存；--refresh 是唯一上游读路径
aiwc account quota <INSTANCE_ID> --format json
aiwc account quota <INSTANCE_ID> --refresh --format json

# 4. 外部账号库：先只读预览，再显式确认
aiwc account import --preview --format json
aiwc account import --preview --source /path/to/data-root --format json
aiwc account import --apply --yes --format json
```

历史面（保持不变）：

```bash
aiwc account list --format json
aiwc account verify <ACCOUNT_ID> --format json
```

## 输出契约

- AI 调用任何 `aiwc account` 命令时**必须显式加 `--format json`**，统一解析 `{"ok": true, "data": ...}` 信封；失败时是 `{"ok": false, "error": {code, message, hint, details}}`。
- `account list --scope agent` 的 `data` 是**数组**；`account show` / `probe` / `quota` 的 `data` 是**对象**。
- 人类表格模式（默认）与 `--format json` 是**双模式契约**：每条命令两者都有，字段稳定为 camelCase。
- `account import --preview` 与 `--apply` 的 `data.mode` 分别是 `"preview"` 与 `"apply"`，两者永不混用。

## 已知上限（不要绕过、不要假装）

- **Antigravity 的生产用量读取器尚未接线**：线上 `read_usage_limits` 返回 `None`，所以配额数字可能为空。被断言的是 `manual_only` 护栏本身，不是真实配额数据。
- **`balances` 目前恒为空**：模型、持久化与 UI 都在，但没有任何驱动或 HTTP 配额源产出余额。
- **外部账号库的磁盘 schema 是推断的**：索引文件名、信封字段名都来自工单文件名 + 宽容多别名解析，没有真实数据验证过。读不到时表现为「没有账号」或「凭据无法只读解码」，绝不会导入错误的数据。
- **厂商 OAuth 授权握手未经真机核验**：只对仓内有字符串证据的条目（`codex login` / `claude login` / `agy acp --login`）生成入口。
