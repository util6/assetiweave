# AssetIWeave CLI (`aiwc`) 完整用户指南与命令地图手册

> **版本**：v0.7.0+ (Rust Native 纯客户端架构)  
> **二进制名称**：`aiwc`（快捷简称）与 `assetiweave-cli`（标准全称，两者指向同一可执行文件）  
> **架构定位**：AssetIWeave 是本地优先（Local-first）的 AI 文件资产与对话记录管理器。全新的 CLI 是基于纯 Rust 实现的 Native 客户端（`backend/cli`），以 **In-Process CLI** 方式直连统一业务编排门面 `AppService`，实现微秒级响应与零跨进程管道通信开销，与桌面端 (Tauri 2 GUI) 共享完全一致的业务规则、SQLite 事实源与软链接挂载。

---

## 目录

1. [快速入门与编译安装](#1-快速入门与编译安装)
2. [全景命令树拓扑 (Topology Map)](#2-全景命令树拓扑-topology-map)
3. [全局选项、快捷别名与短 Flag 速查](#3-全局选项快捷别名与短-flag-速查)
4. [全命令域深度参考与实战](#4-全命令域深度参考与实战)
   - [4.1 系统概览、诊断与环境配置 (`overview`, `doctor`, `settings`, `version`, `update`, `completion`, `config`)](#41-系统概览诊断与环境配置)
   - [4.2 资产源、资产与 Profile 管理 (`source`, `asset`, `profile`, `tenant`)](#42-资产源资产与-profile-管理)
   - [4.3 Skill 技能扩展全生命周期 (`skill`)](#43-skill-技能扩展全生命周期)
   - [4.4 归一化对话记录与转译器系统 (`conversation`)](#44-归一化对话记录与转译器系统)
   - [4.5 渐进式 Memory 系统 (`memory`)](#45-渐进式-memory-系统)
   - [4.6 强 AI 纯引擎与 Agent 市场 (`agent`)](#46-强-ai-纯引擎与-agent-市场)
   - [4.7 本地网页对话采集器生态 (`harvester`)](#47-本地网页对话采集器生态)
   - [4.8 引擎 Schema 探测与底层 RPC 调试 (`schema`, `api`)](#48-引擎-schema-探测与底层-rpc-调试)
5. [AI Agent 自动化集成与 Token 优化策略](#5-ai-agent-自动化集成与-token-优化策略)
6. [常见排查与诊断手册](#6-常见排查与诊断手册)

---

## 1. 快速入门与编译安装

### 1.1 编译与安装

在仓库根目录下，通过 `cargo` 或 `pnpm` 脚本编译并安装二进制到本地：

```bash
# 1. 运行 CLI 单元测试
cargo test -p cli

# 2. 编译 Release 版本
cargo build -p cli --release

# 3. 安装到系统 PATH (例如 ~/.cargo/bin/aiwc)
cargo install --path backend/cli --bin aiwc --force
```

在本地开发调试阶段，也可以直接通过 cargo 运行：
```bash
cargo run -p cli -- overview
```

### 1.2 环境变量一览

| 环境变量 | 作用说明 |
| --- | --- |
| `ASSETIWEAVE_DB_PATH` | 显式覆盖默认 SQLite 数据库路径，常用于沙盒隔离与自动化测试 |
| `GITHUB_TOKEN` / `GH_TOKEN` | 用于 `aiwc skill search` 与 `aiwc skill acquire` 鉴权，突破 GitHub API 速率限制 |

---

## 2. 全景命令树拓扑 (Topology Map)

```text
aiwc [全局参数: --format table|json, --help-all]
├── version (v, ver)              # 查看 CLI 与运行时版本，支持 --check-updates
├── overview (ov, o)              # 展现系统全局资产/会话/挂载指标大盘
├── source (src)                  # 资产源目录管理
│   ├── list                      # 列出已注册的资产源
│   ├── add                       # 注册新源码目录 (--path, --name, --kind, --dry-run)
│   ├── remove                    # 注销资产源 (<ID>, --yes, --dry-run)
│   └── scan                      # 扫描并同步资产变动 (--kind, --dry-run)
├── asset (as)                    # 资产总览
│   └── list                      # 列出全局或指定类型的资产 (--kind)
├── profile (p, prof)             # 目标应用 Profiles
│   └── list                      # 列举所有受支持的应用环境 (如 cursor, codex, claude 等)
├── tenant (t, tn)                # 多租户工作空间管理
│   ├── list                      # 列出所有租户
│   ├── active                    # 显示当前激活的工作租户
│   ├── switch                    # 切换当前终端空间 (<ID>)
│   └── create                    # 创建隔离租户空间 (<ID>, --name)
├── skill (sk)                    # Skill 技能全生命周期管理
│   ├── list                      # 列出本地库及已发现的所有技能
│   ├── builtin (b)               # 系统内置预置技能
│   │   ├── list                  # 列出所有内置技能
│   │   └── read                  # 读取内置技能 markdown 全文 (<NAME>)
│   ├── read                      # 直接读取内置/本地技能定义正文 (<NAME>)
│   ├── mount                     # 挂载技能到目标应用 Profile (<REF>, --profile, --dry-run)
│   ├── unmount                   # 从目标 Profile 解绑技能 (<REF>, --profile, --dry-run)
│   ├── import                    # 从本地目录导入技能到备份库 (--from, --name, --dry-run)
│   ├── backup                    # 将索引中的技能封存备份到备份库 (<ASSET_ID>)
│   ├── delete                    # 删除指定技能 (<REF>, --profile, --dry-run, --yes, --unmount)
│   ├── group                     # 技能组分组编排管理
│   │   ├── list                  # 列出所有技能组
│   │   ├── show                  # 查看指定技能组详情 (<GROUP_ID>)
│   │   ├── create                # 创建技能组 (--name, --description)
│   │   ├── delete                # 删除技能组 (<GROUP_ID>, --yes)
│   │   ├── mount                 # 批量挂载技能组到 Profile (<GROUP_ID>, --profile)
│   │   └── unmount               # 批量解绑技能组 (<GROUP_ID>, --profile)
│   ├── search                    # 全网/GitHub 技能发现检索 (--query, --provider, --limit)
│   ├── acquire                   # 远程技能下载导入与登记 (--url, --branch, --path, --dry-run, --yes)
│   └── remote                    # 远程技能源与版本漂移追踪
│       ├── list                  # 列出已登记的远程技能源
│       └── check                 # 探测远程仓库是否有上游更新漂移
├── conversation (c, conv)        # 归一化 AI 对话记录系统 (核心)
│   ├── list                      # 会话清单 · 人模式只有 --time/--project/--query/--limit，其余为 JSON 扩展参数
│   ├── search                    # Tantivy 全文/语义卡片检索 (--query, --kinds, --time, --limit, --timeline)
│   ├── outline                   # 会话结构列状骨架还原与降维 (<ID>, --prompts, --full, --layer)
│   ├── card                      # 会话卡片精细读取
│   │   └── get                   # 精确获取单张卡片正文 (<CARD_ID>, --raw)
│   ├── sync                      # 触发本地 Adapter 增量/全量同步 (--adapter, --source, --kind, --full, --dry-run)
│   ├── adapter                   # 转译适配器管理
│   │   ├── list (ls)             # 列出已安装的对话适配器与健康状况
│   │   ├── inspect               # 检查指定适配器元数据与配置 (<ADAPTER_ID>)
│   │   ├── upgrade (up)          # 唯一提升入口，兼顾刷新与首次导入 ([PACKAGE_DIR], -d/--developer, --dry-run, --yes)
│   │   └── unregister            # 注销指定对话适配器 (<ADAPTER_ID>, --dry-run, --yes)
│   ├── source                    # 对话源目录配置
│   │   ├── list                  # 列出注册的对话来源路径
│   │   └── sync                  # 单独重放或解析特定源 (<SOURCE_ID>, --full)
│   └── data                      # 对话底层数据一致性治理
│       ├── audit                 # 审计对话实体与索引投影健康度 (--source, --record-kind)
│       ├── repair                # 修复数据孤岛与索引漂移 (--dry-run, --resync, --yes)
│       ├── rollback              # 从维护快照安全回滚还原 (--backup-path, --dry-run, --yes)
│       ├── compact               # 主库空间体检与紧实 (--health-only, --yes)
│       ├── candidates            # 只读盘点可清理候选会话
│       └── cleanup               # 受控级联清理 (--session/--category，默认干跑，--yes 才写入)
├── memory (m, mem)               # 渐进式记忆与持久化召回系统
│   ├── recent                    # 近期记忆快照
│   │   └── get                   # 读时时间段切片 (--time <N>h|<N>d, --all)
│   ├── project                   # 项目级别长期记忆
│   │   └── get                   # 获取指定项目或当前目录的长期项目记忆 ([PATH], --current-project)
│   ├── state                     # 强类型记忆状态树
│   │   └── get                   # 读取 .state/projects/<slug>.json (--project, --current-project, --raw)
│   ├── commit                    # 提交主题树演进节点并封口水位 (--payload, --file, ...)
│   ├── status                    # 单节点二态状态修正 (<NODE_ID>, completed|dismissed|unexplored)
│   └── watermark                 # 会话水位账本
│       ├── check                 # 只读检查会话水位
│       ├── advance               # 推进会话水位到指定轮次
│       └── reset                 # 重置单个或全部项目的水位

├── agent (ag)                    # 强 AI 纵切纯引擎与 Agent 市场管理
│   ├── market                    # 官方与受控市场目录
│   │   ├── list                  # 浏览市场精选 Agent (--query, --protocol, --installed-only)
│   │   ├── inspect               # 检查市场中某个 Agent 的详细分发规格 (<AGENT_ID>)
│   │   └── refresh               # 刷新远程市场索引缓存 (--yes)
│   ├── installed                 # 本地已安装 Agent
│   │   ├── list                  # 列出所有本地托管的 Agent
│   │   └── get                   # 获取某个已安装 Agent 的详细配置 (<AGENT_ID>)
│   ├── install                   # 安装 Agent (<AGENT_ID>, --distribution, --yes)
│   ├── update                    # 更新 Agent (<AGENT_ID>, --yes)
│   ├── reinstall                 # 重新部署 Agent (<AGENT_ID>, --yes)
│   ├── uninstall                 # 卸载 Agent (<AGENT_ID>, --yes)
│   ├── enable                    # 启用已禁用的 Agent (<AGENT_ID>)
│   ├── disable                   # 禁用 Agent (<AGENT_ID>)
│   └── check                     # 探针检测 Agent 运行时健康度与沙箱连通性 ([AGENT_ID])
├── harvester (hv)                # 本地 Web 对话采集器生态
│   ├── template                  # 采集器官方打包模板
│   │   └── list                  # 列出官方附带的采集器模板 (--root)
│   ├── install                   # 安装采集器模板到 ~/.assetiweave (<ID>, --from, --force)
│   ├── update                    # 更新本地采集器模板 ([ID], --all)
│   ├── list                      # 列出已安装的 Web 采集器 (--root)
│   ├── doctor                    # 诊断采集器运行时与依赖环境 (<ID>)
│   ├── repair                    # 修复损坏的采集器脚本但保留凭据 (<ID>, --yes)
│   └── run                       # 执行指定采集脚本 (<ID>, --timeout, --yes, -- [ARGS...])
├── settings (st)                 # 应用全局配置与存储路径
│   ├── show                      # 显示当前生效配置项与持久化路径
│   └── save                      # 更新全局配置 (--json <JSON>)
├── doctor (doc)                  # 全局健康体检与依赖自诊断
├── config (cfg)                  # 客户端配置检查
│   └── plugins show              # 查看 CLI 插件清单及配置项
├── update (up, u)                # CLI 二进制自我更新与版本探测 (--check, --yes)
├── completion (comp)             # 生成 Shell 补全脚本 (bash, zsh, fish, powershell, elvish)
├── schema (sch)                  # 底层 Engine 内部 RPC 方法 Schema 探测 ([METHOD])
└── api (rpc)                     # 底层 RPC 接口直通车 (开发者高级调试)
    └── call                      # 直接发送 JSON 参数调用后端方法 (<METHOD>, --json, --yes)
```

---

## 3. 全局选项、快捷别名与短 Flag 速查

### 3.1 全局参数面（只有两个）

`aiwc` 的全局参数面被刻意收敛到最小，只有 `--format` 与 `--help-all` 两个开关（外加 clap 自带的 `-h/--help`、`-V/--version`）。其余一切参数都属于具体命令，取消命令就会取消对应参数。

| 全局参数 | 取值 | 作用 |
| :--- | :--- | :--- |
| `--format <table\|json>` | `table`（默认）/ `json` | `table` 面向人：紧凑表格与折叠提示；`json` 面向 AI 与脚本：标准信封 `{"ok":true,"data":...}`（错误时为 `{"ok":false,"error":...}`，走 stderr） |
| `--help-all` | 无值 | 一次性自省整棵命令子树（零副作用、不连库、不写盘）。默认输出 Markdown；配合 `--format json` 输出结构化命令树 |

> [!IMPORTANT]
> 历史上散落的 `--engine` / `--policy` / `--json` 等全局开关不属于当前 Rust Native CLI；请一律以 `aiwc --help` 的 Options 区为准。

### 3.2 常用顶层别名与缩写

| 标准命令 | 快捷别名 | 说明 |
| :--- | :--- | :--- |
| `overview` | `ov`, `o` | 展现全局数据与资产指标大盘 |
| `source` | `src` | 资产源管理 |
| `skill` | `sk` | Skill 技能扩展全生命周期管理 |
| `conversation` | `c`, `conv` | 归一化对话记录与转译器系统 |
| `memory` | `m`, `mem` | 渐进式 Memory 与语义召回 |
| `agent` | `ag` | Agent 市场与运行时生命周期 |
| `harvester` | `hv` | 本地网页对话采集器管理 |
| `profile` | `p`, `prof`, `target-profile` | 目标 Profile 查看 |
| `tenant` | `t`, `tn` | 隔离租户管理 |
| `settings` | `st` | 应用设置查看与保存 |
| `doctor` | `doc` | 系统与存储健康诊断 |
| `config` | `cfg` | CLI 配置与插件列表 |
| `update` | `up`, `u` | CLI 自更新检测与执行 |
| `completion` | `comp` | 生成终端自动补全脚本 |
| `schema` | `sch` | Engine 方法契约自省 |
| `api` | `rpc` | 底层 RPC 方法直调 |
| `version` | `v`, `ver` | 版本诊断探针 |

---

### 3.3 一跳自省：`--help-all`

`--help-all` 是这台 CLI 唯一的「说明书入口」：**一次调用就把整棵子树递归展开**，包含别名、参数分级、默认值、冲突关系、Affordance 说明与 Output 契约。它是零副作用的——不连数据库、不写盘、不做任何试探性 IO，因此 AI Agent 可以放心地在开工前跑一次。

四种用法，从全景到单命令：

```bash
# L0 全景：顶层域清单与全局参数面
aiwc --help-all

# 域级子树递归：该域下所有子孙命令一次展开
aiwc conversation --help-all
aiwc memory --help-all

# 别名路径同样可用（别名会被自动解析回规范路径）
aiwc c --help-all
aiwc m --help-all

# 叶子收敛：只看某条命令自己的参数与契约
aiwc memory recent get --help-all
aiwc conversation adapter upgrade --help-all
```

**二态输出**：默认渲染为 Markdown（适合直接喂给模型或人看），`--format json` 输出结构化命令树（适合脚本断言）：

```bash
aiwc conversation list --help-all --format json
```

```json
{
  "ok": true,
  "data": {
    "schema_version": 1,
    "scope": "subtree",
    "path": "conversation list",
    "command": {
      "path": "conversation list",
      "aliases": ["ls"],
      "human_options": [ { "long": "--time", "value_name": "N h|N d", ... } ],
      "json_only_options": [ { "long": "--offset", "json_only": true, ... } ],
      "hidden_options": [],
      "derived": { "mutates_state": false, "supports_dry_run": false, "requires_confirmation": false },
      "affordance": { "use_this_when": "...", "avoid_when": "...", "examples": ["..."], "risk": "...", "output": "...", "related_skills": ["..."] },
      "subcommands": [ ... ]
    }
  }
}
```

每个命令节点都会渲染这些分区（有内容才出现）：`Aliases`、`Derived`（`mutates_state` / `supports_dry_run` / `requires_confirmation`）、`Positionals`、`Human options`、`JSON-mode Options (requires --format json)`、`Hidden options`、`Defaults`、`Conflicts`、`Affordance`（Use this when / Avoid when / Examples / Risk / Output）、`Subcommands`、`Scope`（子树命令计数）。

> [!TIP]
> `--help-all` 与 `--help` 的分工：`--help` 只列**当前命令**的显式参数，且隐藏参数不出现；`--help-all` 递归给出**整棵子树**的语法与隐藏参数，并把 JSON 扩展参数单独分栏。不确定某条命令怎么用时，别猜、别翻文档——直接 `aiwc <path> --help-all`。

### 3.4 参数分级：人模式极简 + JSON 扩展参数

CLI 的命令参数被明确分成两层，这是一条贯穿全仓的通用机制，而不是个别命令的特例：

| 层级 | 可见性 | 使用门槛 | 典型例子 |
| :--- | :--- | :--- | :--- |
| **Human options** | `--help` 与 `--help-all` 都可见 | 直接可用 | `conversation list` 的 `--time` / `--project` / `--query` / `--limit` / `--no-sync` |
| **JSON 扩展参数** | `--help` 中隐藏，只在 `--help-all` 的 `JSON-mode Options` 分栏出现 | 必须显式带 `--format json` | `conversation list` 的 `--offset` / `--unprocessed` / `--parent` / `--adapter` / `--current-project` |

在人类模式下误用 JSON 扩展参数，CLI 会直接拒绝并给出可直接照抄的修复提示，错误码为 `JSON_MODE_REQUIRED`：

```bash
$ aiwc conversation list --offset 20
Error: flag '--offset' requires '--format json'
Hint: run 'aiwc conversation list --format json --offset 20'
```

这套分级的意图是：给人用的默认路径只留高频参数，避免帮助信息被低频精密参数淹没；AI 与脚本想要游标翻页、按适配器过滤、按父会话枚举子代理会话时，用 `--format json` 显式「开门」，语义与输出形态一起对齐。

> [!NOTE]
> `conversation list` 的 `--no-sync` **不属于** JSON 扩展层：它是人类可见参数，`--help` 里就能看到，人模式与 JSON 模式都可直接使用（用途见下文「4.4.1 会话列表与相对时间过滤」）。

### 3.5 时间过滤语法：`--time <N>h` / `<N>d`

时间过滤在全仓只有一种写法：**正整数 + 单位**，单位只认小时 `h` 与天 `d`，大小写不敏感（`24h`、`48H`、`7d`、`30D` 都合法）。

```bash
# 最近 24 小时产生的会话
aiwc c list --time 24h

# 最近 7 天的卡片检索
aiwc c search --query "tantivy index" --time 7d

# 最近 48 小时的近期记忆切片
aiwc m recent get --time 48h --format json

# 关闭时间过滤（仅 memory recent get 提供）
aiwc m recent get --all
```

- 适用命令只有三条：`conversation list`、`conversation search`、`memory recent get`。
- `memory recent get` 中 `--all` 与 `--time` 互斥；两者都不给时取后端默认窗口。
- 绝对日期、起止区间、自然语言与「窗口」类开关已全部移除。传入非法值时命令会明确报错，不会静默降级：

```bash
$ aiwc conversation list --time 2026-10-13
Error: invalid --time value '2026-10-13': expected a positive integer followed by 'h' (hours) or 'd' (days)
Hint: run with '<N>h' or '<N>d' (e.g. --time 24h, --time 7d)
```

---

## 4. 全命令域深度参考与实战

### 4.1 系统概览、诊断与环境配置

#### 查看全局大盘 (`overview`)
```bash
aiwc overview
# 或
aiwc o
```

#### 健康诊断 (`doctor`)
全面检查 SQLite 连接、存储路径可写性与当前租户状态：
```bash
aiwc doctor
```

#### 查看与保存设置 (`settings`)
```bash
# 查看设置
aiwc settings show

# 通过 JSON 保存修改
aiwc settings save --json '{"density":"compact"}'
```

#### 生成 Shell 补全 (`completion`)
```bash
# 为当前终端 (如 zsh) 生成补全配置
aiwc completion zsh > ~/.zfunc/_aiwc
```

---

### 4.2 资产源、资产与 Profile 管理

#### 资产源注册与扫描 (`source`)
```bash
# 列出注册的源码目录
aiwc src list

# 注册新的技能源目录 (带预览)
aiwc src add --path "~/workspace/my-skills" --name "MySkills" --kind skill --dry-run
# 正式登记
aiwc src add --path "~/workspace/my-skills" --name "MySkills" --kind skill

# 触发资产变更扫描
aiwc src scan --kind skill
```

#### 查看目标应用 Profile (`profile`)
```bash
aiwc profile list
```

#### 多租户空间隔离 (`tenant`)
```bash
# 查看所有租户
aiwc tenant list

# 显示当前激活租户
aiwc tenant active

# 切换租户
aiwc tenant switch corp-project
```

---

### 4.3 Skill 技能扩展全生命周期

#### 本地 Skill 导入、管理与挂载
```bash
# 列出已索引的所有 Skill
aiwc skill list

# 从本地文件夹导入 Skill 到 AssetIWeave 集中备份库
aiwc skill import --from ./my-custom-skill --name "my-skill"

# 试运行挂载技能到 cursor profile
aiwc skill mount my-skill --profile cursor --dry-run

# 正式建立单层软链接挂载
aiwc skill mount my-skill --profile cursor

# 解绑技能 (安全移除软链接，绝不伤害源资产)
aiwc skill unmount my-skill --profile cursor
```

#### 内置预置技能读取 (`builtin`)
```bash
# 列出系统内置的官方技能
aiwc skill builtin list

# 直接查看某个内置技能的 Markdown 正文
aiwc skill builtin read assetiweave-memory
```

#### 远程技能搜索与安全获取 (`search`, `acquire`, `remote`)
```bash
# 在 GitHub 搜索开源技能
aiwc skill search --query "frontend test" --limit 5

# 从 GitHub 安全下载并收纳到库中
aiwc skill acquire --url "https://github.com/example/skills" --path "skills/vitest" --yes

# 检查已收纳的远程技能是否有上游更新漂移
aiwc skill remote check
```

---

### 4.4 归一化对话记录与转译器系统

AssetIWeave 的杀手级能力之一：将 Claude Code、Codex、Cursor、Antigravity、OpenCode 等外部工具的历史对话统一结构化，提供三级逐级下钻机制。

#### 4.4.1 会话列表与相对时间过滤 (`conversation list`)
`list` 的人类模式暴露五个参数：`--time`、`--project`、`--query`、`--limit`、`--no-sync`。其余过滤维度（`--offset`、`--unprocessed`、`--parent`、`--adapter`、`--current-project`）属于 JSON 扩展参数，必须显式带 `--format json`：

```bash
# 查看最近 24 小时产生的对话（相对时间切片）
aiwc conversation list --time 24h

# 收敛到某个项目 / 关键词
aiwc c list --project assetiweave --limit 10
aiwc c list --query "memory cli"

# 显式跳过内置的前置同步（翻页、离线排查、验证 sync --dry-run 零副作用）
aiwc c list --time 24h --no-sync

# JSON 扩展参数：必须带 --format json，否则报 JSON_MODE_REQUIRED
aiwc c list --format json --current-project
aiwc c list --format json --adapter codex
aiwc c list --format json --unprocessed --limit 200
aiwc c list --format json --parent 8f3a1c2b
```

> [!NOTE]
> 时间只认 `--time <N>h` / `--time <N>d`。绝对日期、区间表达式与自然语言时间已移除，详见上文「3.5 时间过滤语法」。

**列表前会自动做一次轻量增量同步。** `list` 不再是一条纯只读的快照命令：在列举之前，它会先执行一次轻量本地增量同步（仅 `session` 记录、跳过按需联网查价、默认 10 秒预算、带 `--adapter` 时收敛到该适配器、指向 web 适配器时判为无可同步对象）。所以：

- **不要**再在 `list` 前手工跑 `aiwc conversation sync`——那会叠加一次含 8 秒查价的重同步，白等一倍时间；
- `search` / `outline` / `card get` 仍保持纯读、不自带同步，只有在需要刚落盘的最新记录时才按需先同步一次；
- 需要严格零写入时加 `--no-sync`（同步状态将记为 `skipped`）。

**数据新鲜度：`Last sync` 与 JSON `meta`。** 人类模式的表格底部固定多一行：

```text
Showing latest 15 sessions (sorted by recent activity)
Hint: use --time 24h to see delta activity, or aiwc conversation outline <SHORT_ID> to inspect
Last sync: 2h ago
```

`Last sync` 三态：有成功 session 同步记录 → 相对时间（`45s ago` / `3m ago` / `2h ago` / `5d ago`，超过 30 天显示 `YYYY-MM-DD`）；当前作用域内无成功同步记录 → 字面量 `never`（**不等于**「从未同步过」——适配器 unregister 后历史时间会从作用域聚合里消失）；`--adapter` 指向 web 适配器 → `—`（session 同步时间对 web 作用域无意义）。**其中 `—` 在人类表格里当前取不到**：`--adapter` 是 JSON 扩展参数（必须带 `--format json`），所以表格实际只会出现「相对时间」与 `never` 两种；web 作用域只在 JSON 侧体现为 `last_sync_at: null` + `sync.status: "empty"`。

**读取失败也降级，不会让 list 失败**：同步时间读不出来（SQLite 锁竞争等）时，命令照常出表并展示 `Last sync: never`，同时在 stderr 打一行 `Warning: could not read the last sync time (...)`；`--adapter` 下适配器表读不出来时，按「非 web 作用域」继续读历史时间，stderr 是一行 `Warning: could not read conversation adapters (...); assuming a non-web scope for the Last sync line`。两种情况都不带 `Hint:`、退出码 0。所以 `never` 有两种来源（确实无记录 / 读取失败），展示上不可区分，只能靠 stderr 留痕分辨；反过来，没有告警也不能断定「一定同步过」。

`--format json` 的信封同级新增可选 `meta`，`data` 结构完全不变（旧消费逻辑零破坏）：

```json
{
  "ok": true,
  "data": [
    {
      "short_id": "dff13ef0",
      "session_id": "conversation-session-dff13ef0...",
      "updated_at": "2026-12-11T00:58:12.331Z",
      "updated_at_human": "22m ago",
      "latest_prompt": "把 conversation list 的前置同步补上",
      "turn_count": 12,
      "project_name": "assetiweave",
      "project_path": "~/code-space/assetiweave",
      "adapter_id": "codex",
      "project_slug": "code-space-assetiweave",
      "watermark": 10,
      "unprocessed_turns": 2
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

- `meta.sync.status` 五态：`ok` / `partial`（有数据源成功，但另有数据源失败**或被跳过**）/ `failed`（整体失败，含超时取消与 SQLite 锁竞争）/ `empty`（无可同步对象，空跑）/ `skipped`（`--no-sync`，只读缓存快照）。**超时取消一律判 `failed`，优先于 `partial`**：即使另有数据源成功，本轮也是被掐断的，不能当成「部分成功」。
- `meta.sync.warning`：失败时的单行摘要（与 stderr 的 `Warning: ...` 同源），无告警为 `null`。
- `meta.last_sync_at`：「当前作用域内最近一次成功 session 同步的记录时间」，与本次是否执行同步无关（`--no-sync` 时仍是历史时间）；`null` 表示本次拿不到成功同步时间（没有记录，或读取失败——后者 stderr 会有告警）。
- **降级不阻塞**：轻同步 `partial` / `failed` / 超时都不会让命令失败——stderr 打一行 `Warning: ...`，`data` 照常返回，**退出码仍为 0**。
- 只有 `conversation list` 带 `meta`；其余命令的 JSON 输出与改造前**逐字节一致**（不会出现 `"meta": null`）。


#### 4.4.2 三级下钻骨架还原 (`conversation outline`)
在深入长对话前，**严禁无差别全量读取消息**。使用 `outline` 进行紧凑列状骨架还原：

```bash
# 1. 紧凑列状结构 (默认显示 Turns、卡片类型、参与角色与行动)
aiwc c outline <SESSION_ID>

# 2. 仅起始 Prompt 模式 (--prompts): 每轮只保留 [index, turn_id, prompt, started_at]，极省 Token
aiwc c outline <SESSION_ID> --prompts

# 3. 全量结构大纲 (--full): 包含 activities 与卡片引用
aiwc c outline <SESSION_ID> --full

# 4. 三档探索 (--layer outline|process|detail): 逐级加细节的过程与证据
aiwc c outline <SESSION_ID> --layer outline
```
> [!TIP]
> `outline` 命令的 `<ID>` 参数支持模糊输入！你可以直接传入完整的 Session ID、Turn ID、Card ID，甚至仅传入 **8 位十六进制前缀**，系统将自动定位。

#### 4.4.3 单张卡片无损提取 (`conversation card get`)
在通过 `outline` 定位到目标卡片后，精准读取单张卡片：
```bash
# 查看卡片元数据与格式化内容
aiwc c card get <CARD_ID>

# 获取纯原始 Markdown/代码，供重定向或输入到后续管道
aiwc c card get <CARD_ID> --raw
```

#### 4.4.4 会话增量同步与健康修复 (`sync`, `data`)
```bash
# 增量同步本地所有已安装适配器的会话
aiwc c sync

# 强制全量重新同步某个适配器
aiwc c sync --adapter claude-code --full

# 审计对话数据库与 Tantivy 索引的一致性
aiwc c data audit

# 试运行修复孤岛或索引漂移
aiwc c data repair --dry-run

# 确认执行安全修复
aiwc c data repair --yes
```

> [!NOTE]
> `conversation list` 已自带一次轻量增量同步（仅 `session`、跳过联网查价、10 秒预算），日常「刚聊完想看到会话」**不需要**手动跑上面的 `aiwc c sync`。显式 `sync` 用在更重的场景：要采集 web 记录、要按需联网查价、只同步某一个数据源，或强制全量重扫。

审计输出除了实体一致性问题，还会带一个 `search_index_storage` 区块，用双口径暴露索引的磁盘实占：

```json
{
  "search_index_storage": {
    "health": "ready",
    "active_generation": "generation-4f2c...",
    "document_count": 182340,
    "size_bytes": 41287680,
    "active_size_bytes": 41287680,
    "total_disk_bytes": 22903869440,
    "orphan_generation_count": 81
  }
}
```

`active_size_bytes` 是当前活跃代目录的体积，`total_disk_bytes` 是整个索引根目录（含所有代际与中断遗留的临时目录）的磁盘实占。两者相差悬殊或 `orphan_generation_count` 明显大于 1 时，说明存在可回收的孤儿代——重建一次索引即可收敛。

#### 4.4.5 数据库空间体检与紧实 (`data compact`)

> 索引孤儿代、漂移目录、备份保留的完整阈值表见 [存储维护](storage-maintenance.md)。


长跑之后 SQLite 主库会积累大量 `freelist` 空洞页（实测可达库体积的 77%）。空间紧实是一次**显式维护动作**，绝不会在启动、同步或搜索路径上自动发生：

```bash
# 只体检：报告 page_count / freelist_count / 空洞率 / 库体积 / auto_vacuum 模式
aiwc c data compact --health-only

# 确认执行：首次会把主库切到 auto_vacuum = INCREMENTAL（需要约等于库体积的空闲磁盘），
# 之后每次只做有界的渐进回收
aiwc c data compact --yes
```

首次执行会做唯一一次全量 `VACUUM`（整库重写），此后只走 `PRAGMA incremental_vacuum`。备份流水线只做渐进回收，不会替你在关闭钩子里触发整库重写。

#### 4.4.6 对话清理候选只读盘点 (`data candidates`)

`data candidates` 只读地列出三类可清理会话，供清理前人工复核，**不写会话事实、不写墓碑、不递增检索修订号，也不改写或删除记忆 `.json` 与 Markdown 投影文件**（记忆锚点装载走纯读内存合并路径）：

- `missing_migrated`：已标 `missing` 且 `external_id` 命中调用方传入认领集合的旧原生 UUID（已被 `t3code:<threadId>` 接管）；
- `missing_stale`：标记 `missing` 且超过保留宽限期的僵尸记录（默认 14 天）；
- `low_value_noise`：轮次不超过阈值、无工具执行/文件变更/子代理派生、首轮命中探活词表或短于字符阈值，**且估算体积小于字节阈值**（默认 4096）的噪声会话。字节阈值是安全护栏：即使首轮只有一句 `hi`，只要产出体积达到阈值就不会被误判为噪声。

```bash
# 预览全部候选（默认规则极保守）
aiwc c data candidates

# 机器可读：标准 {"ok":true,"data":...} 信封
aiwc c data candidates --format json

# 只盘点迁移残留：认领集合由清理 Skill 从 T3 编排库算出后传入
aiwc c data candidates \
  --claimed-native-id <NATIVE_UUID> \
  --claimed-native-id <NATIVE_UUID>

# 放宽僵尸判定并只看该类
aiwc c data candidates --category missing_stale --stale-grace-days 30

# 覆盖低价值规则
aiwc c data candidates --low-value-max-turns 1 --low-value-max-chars 8 \
  --low-value-max-bytes 4096 \
  --low-value-keyword hi --low-value-keyword PILOT_OK
```

被项目记忆主题树节点（`source_session_id`）引用的候选仍会出现在清单里，但会带 `memory_referenced: true` 与 `protected: true`，表格中以 `PROTECTED` 标出，提醒不要误删。

#### 4.4.7 受控级联清理 (`data cleanup`)

`data cleanup` 把候选盘点变成「可执行、可回退、可审计」的删除，但**默认什么都不删**：

- 目标二选一：`--session <ID|SHORT_ID>`（可重复，只接受完整 `conversation-session-<hash>` 或 8 位短 ID，**不接受 `external_id`**）或 `--category <missing_migrated|missing_stale|low_value_noise>`（可重复，复用 `data candidates` 的分类判定），二者互斥，都不给会报错（绝不静默全删）。
- **分类阈值**：`--stale-grace-days`、`--low-value-max-turns`、`--low-value-max-chars`、`--low-value-max-bytes`、`--low-value-keyword` 与 `data candidates` 同名、同义、同默认（字节护栏默认 4096）。`--source` 只在 `--category` 路径生效；`--category` 不分页，命中多少删多少。
- **默认干跑**：不带 `--yes` 时只输出报告、零写入（不删行、不写墓碑、不递增检索修订号）；`--dry-run` 是显式同义词，便于脚本自证。
- **记忆保护**：被项目记忆主题树锚点引用的会话默认跳过并列入 `skipped_protected`，只有显式 `--force-referenced` 才允许删除。
- **级联与防复活**：确认执行时在单事务内按 `parts → turns → 递归子代理会话 → sessions` 级联删除，写入清理墓碑（同来源后续全量同步不会复活），并递增检索源修订号。
- **索引收敛**：删除后调用既有索引收敛入口，报告的 `index_status` 为 `stale_scheduled`（已提交后台重建，不代表已完成；CLI 退出后该任务可能随之结束，索引通常要等下次桌面端启动才真正收敛）或 `ready`；`post_check` 会如实给出删除后的 `orphan_turns` / `orphan_parts`（复用 `data audit` 的孤儿检查口径）。

```bash
# 预览将删除什么（零写入）
aiwc c data cleanup --session <SHORT_ID>
aiwc c data cleanup --category low_value_noise

# 机器可读
aiwc c data cleanup --format json --session <SHORT_ID>

# 确认执行（高危，务必先预览）
aiwc c data cleanup --session <SHORT_ID> --yes
aiwc c data cleanup --category missing_stale --stale-grace-days 30 --yes
aiwc c data cleanup --category low_value_noise --low-value-max-bytes 4096 --yes

# 删除被记忆引用的会话（覆盖默认保护）
aiwc c data cleanup --session <SHORT_ID> --force-referenced --yes
```

`--format json` 输出标准 `{"ok":true,"data":...}` 信封，字段包括 `dry_run`、`confirm`、`requested`、`resolved_count`、`deleted{sessions,subagent_sessions,turns,parts}`、`targets`、`skipped_protected`、`not_found`、`tombstoned_count`、`search_revision`、`index_status` 与 `post_check{orphan_turns,orphan_parts}`。`not_found` 里的标识只做提示，不会让命令失败。

#### 4.4.8 适配器提升与重算指纹 (`adapter upgrade` / `unregister`)

`conversation adapter upgrade` 是**唯一的提升入口**（已无独立的注册子命令）：它同时承担「刷新一个已安装适配器」和「首次导入一个全新适配器包」两件事。当在开发环境中修改了对话解析脚本（如 `builtin-assets/adapters/*`）后，直接同步会因内容哈希（Fingerprint）不匹配被防御门禁拦截；`upgrade` 会完成探测校验、重算 SHA-256 指纹并不可变提升到系统运行时库（若全局 `aiwc` 提示迁移版本落后，可先执行 `pnpm cli:install` 更新全局二进制，或直接运行 `./target/debug/aiwc`）。

```bash
# 开发态智能增量提升（自动识别并仅提升有实际内容变更的适配器，未变更项跳过）
# -d/--developer 模式不需要 --yes
aiwc conversation adapter upgrade --developer
# 极简缩写
aiwc c ad up -d

# 只同步并提升单个仓库适配器
aiwc conversation adapter upgrade --developer codebuddy
aiwc c ad up -d ./builtin-assets/adapters/codebuddy

# 针对托管区单个已同步适配器目录提升
aiwc c ad upgrade ~/.assetiweave/conversation-adapters/codex

# 试运行预览（只校验语法与目录结构，不写运行时库；--dry-run 同样不需要 --yes）
aiwc c ad up -d --dry-run
aiwc c ad upgrade ./path/to/adapter-pkg --dry-run

# 用户模式首次导入新适配器：必须显式 --yes 确认（也可先 --dry-run 预览）
aiwc conversation adapter upgrade ./path/to/conversation-adapter.json --yes

# 注销已注册的适配器
aiwc conversation adapter unregister <ADAPTER_ID> --yes
```

`--yes` 的边界很明确：**开发模式（`-d`/`--developer`）与 `--dry-run` 永不需要确认；只有用户模式下的首次导入需要 `--yes`**。`upgrade` 的 JSON 输出已做二态精简——只发射 `dry_run`、`developer`、`developer_synced`、`summary{total,upgraded,installed,unchanged,skipped,actionable}` 与 `upgraded[]`（逐条剥离 `package`/`adapter`/`validation`/`preflight` 四个巨型对象，仅保留规范字段与结构化 `file_diff`）；人类模式则打印一行摘要 + 只对变更/告警项画精简表，未变更项折叠成一行。完整参数见 `aiwc conversation adapter upgrade --help-all`。

---

### 4.5 渐进式 Memory 系统

管理 AssetIWeave 的多层次记忆（读时 Recent 切片 -> 项目主题树 -> 强类型状态树）。`memory` 域只有六个子命令：`recent get`、`project get`、`state get`、`commit`、`status`、`watermark check|advance|reset`。完整语法与字段契约用 `aiwc memory --help-all` 一跳获取。

#### 4.5.1 近期记忆切片与项目长期记忆
```bash
# 最近 24 小时的记忆切片（读时计算，不落盘）
aiwc memory recent get --time 24h

# 最近 7 天
aiwc m recent get --time 7d --format json

# 关闭时间过滤
aiwc m recent get --all

# 获取当前工作区项目的长期架构记忆
aiwc m project get --current-project
```

#### 4.5.2 强类型状态树 (`state get`)
需要程序化判断（节点 `status`、`parent_id`、`turn_started_at`）时，直接读 `.state/projects/<slug>.json` 的结构化视图：
```bash
aiwc m state get --current-project --format json
aiwc m state get --project code-space-assetiweave --raw
```

#### 4.5.3 演进提交与二态修正 (`commit` / `status`)
写路径只有两处，都不允许手改 Markdown：
```bash
# 单次批量提交主题树演进节点与水位（推荐走 --file 保证原子性）
aiwc m commit --file /tmp/aiwc_memory_commit.json --format json

# 二态状态修正：completed / dismissed / unexplored（严禁 continued）
aiwc m status <NODE_ID> completed
aiwc m status <NODE_ID> dismissed --project code-space-assetiweave
```

#### 4.5.4 会话水位账本 (`watermark`)
```bash
# 只读检查：这个会话处理到第几轮了
aiwc m watermark check --project code-space-assetiweave --session-id <SESSION_ID>

# 提交后把游标推进到指定轮次（推进超过未提交的轮次会丢工作）
aiwc m watermark advance --project code-space-assetiweave --session-id <SESSION_ID> --turn 3

# 重置单个项目的水位（省略 --project 会重置全部项目，慎用）
aiwc m watermark reset --project code-space-assetiweave
```

---

### 4.6 强 AI 纯引擎与 Agent 市场

管理自主 Agent 进程的部署、沙箱与通信（支持 ACP 协议与 Native 进程）。

```bash
# 浏览精选 Agent 市场
aiwc agent market list

# 筛选支持 ACP 协议的 Agent
aiwc ag market list --protocol acp

# 检查 Agent 详细分发规格与沙箱声明
aiwc ag market inspect "agent-memory-synthesizer"

# 安装并初始化运行时环境
aiwc ag install "agent-memory-synthesizer" --yes

# 探针检测 Agent 通信健康度
aiwc ag check "agent-memory-synthesizer"

# 控制 Agent 启停
aiwc ag disable "agent-memory-synthesizer"
aiwc ag enable "agent-memory-synthesizer"
```

---

### 4.7 本地网页对话采集器生态

支持从 ChatGPT、Claude.ai 等网页平台爬取对话并无缝收录到本地存储中。

```bash
# 列出打包的官方采集器模板
aiwc harvester template list

# 安装 ChatGPT 采集器到本地 ~/.assetiweave/harvesters
aiwc hv install chatgpt-web

# 诊断采集器本地环境 (浏览器驱动、登录态等)
aiwc hv doctor chatgpt-web

# 运行采集任务
aiwc hv run chatgpt-web --timeout 300 --yes -- --export-path ~/Downloads/conversations
```

---

### 4.8 引擎 Schema 探测与底层 RPC 调试

面向高级开发者与系统测试：

```bash
# 列出后置服务暴露给客户端的所有 RPC 接口
aiwc schema

# 查看具体方法的输入输出 Schema
aiwc schema conversation.list

# 以裸 JSON 格式直接调用底层业务方法
aiwc api call list_asset_mounts --json '{"assetId":null}'
```

---

## 5. AI Agent 自动化集成与 Token 优化策略

### 5.1 JSON 标准信封消费

当在 Agent 工作流、子代理（Subagent）或自动化脚本中调用时，**务必始终添加 `--format json`**。

输出为标准的强类型 JSON 信封（成功走 stdout，失败走 stderr）：
```json
{
  "ok": true,
  "data": { ... }
}
```
```json
{
  "ok": false,
  "error": {
    "code": "JSON_MODE_REQUIRED",
    "message": "flag '--offset' requires '--format json'",
    "hint": "run 'aiwc conversation list --format json --offset 20'"
  }
}
```

### 5.2 极致防 Token 爆炸三步法（Agent 必读）

针对超大上下文环境，AI Agent 请严格遵循以下 SOP：

1. **第零步：语法自省（一次即可）**  
   用 `aiwc conversation --help-all --format json` 或 `aiwc memory --help-all` 拿到当前版本的真实语法，别凭记忆写参数。
2. **第一步：定位会话**  
   使用 `aiwc --format json c list --time 24h --limit 5`（需要项目/水位过滤时再叠加 `--current-project` 等 JSON 扩展参数）获取候选 Session ID。
3. **第二步：骨架筛选**  
   使用 `aiwc --format json c outline <SESSION_ID> --layer outline` 仅拉取 QA 骨架，评估相关度。
4. **第三步：按需下钻**  
   仅对真正包含目标代码或方案的卡片，使用 `aiwc c card get <CARD_ID> --raw` 读取具体内容。

---

## 6. 常见排查与诊断手册

1. **终端命令找不到 `aiwc`**：  
   确保 `~/.cargo/bin` 在你的 `PATH` 中（`export PATH="$HOME/.cargo/bin:$PATH"`）。
2. **需要静默自动化脚本**：  
   凡涉及删除、重置、网络下载或代码运行的操作，必须显式附加 `--yes`（或 `-y`），配合 `--format json` 实现纯无人值守运行。
3. **发现新对话没有出现在搜索中**：  
   运行 `aiwc c sync`。若刚添加了外部对话目录，可先执行 `aiwc c source sync <SOURCE_ID> --full`。
4. **数据索引损坏**：  
   执行 `aiwc c data audit` 进行健康体检；必要时通过 `aiwc c data repair --yes` 安全修复。
