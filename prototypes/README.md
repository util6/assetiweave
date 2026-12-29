# 设计原型归档（prototypes/）

> 性质：**可交互设计原型**（单文件 HTML，无构建、无 CDN 外链），用于讨论、决策留痕与历史追溯。
> 不是生产代码，不是当前事实；实现以 `frontend/` 代码、测试与 `agent-docs/governance/` 门禁为准。

## 为什么单独一个顶层目录

- `docs/` 按 `AGENTS.md` §目录隔离 存放**用户手册与长期知识**；`agent-docs/` 存放**治理规范（`governance/`）、架构决策（`adr/`）与专项实施计划（`feature-plans/`）**——两者都是文字事实区。
- 原型是可执行的视觉产物，放进文档树会污染文档结构，也会让 AI 误把 HTML 当作权威文档。
- `.workbuddy/`、`.tmp/`、`.archify/` 都在 `.gitignore` 内，产物放在那里等于**无法追溯**（换机器、新会话即丢失）。
- 因此：原型统一归档到本目录并**纳入 git 追踪**；决策文字记录仍留在 `agent-docs/feature-plans/<计划>/`，通过相对路径互相引用。

## 归档清单

| 主题目录 | 原型 | 状态 | 关联决策文档 |
|---|---|---|---|
| `task-center-rewrite/` | `01-task-center-lanes.html`、`02-memory-unified.html` | 01 为**待实现**（决策已拍板）；02 为后续步骤参考 | `agent-docs/feature-plans/task-center-rewrite/`（`00-index.md`、`01-spec.md`） |
| `memory-recent-date-rail/` | `01-craft-date-rail-mvp.html` | **已实现**（历史决策参考） | 无专项计划；实现见 `frontend/src/components/memory/MemoryRecentWorkspace.tsx` |

各主题目录内含 `README.md`，记录该主题原型的版本、状态、用法与演进。

## 目录约定

```text
prototypes/
├── README.md                     # 本文件：总索引与归档约定
└── <主题-kebab-case>/
    ├── README.md                 # 该主题的原型清单、状态、版本演进、与决策文档的关系
    └── NN-<名称>.html            # 按 NN 递增编号
```

- 主题目录用 kebab-case，尽量与对应的 `agent-docs/feature-plans/<计划名>/` 同名，便于双向追溯。
- 原型文件按 `NN-<名称>.html` 递增编号，**不覆盖旧版本**：需要对比方案时新增编号（如 `03-...`），旧文件保留为历史。
- 每个主题目录必须有 `README.md`；文件头部保留版本注释（版本、日期、状态、来源）。
- 原型必须是**自包含单文件**（内联 CSS/JS，无 CDN、无本地相对资源依赖），保证任意时刻可直接双击打开。

## 维护约定

- 决策变更先改对应的 `agent-docs/feature-plans/<计划>/NN-spec.md`，再同步原型与两侧 README；**不要只在原型里改**。
- 原型中的间距、配色、具体文案属于**设计建议**；实现时以设计系统原语与门禁为准（`agent-docs/governance/frontend-design-system.md`、ADR-0009）。
- 原型不得写入真实业务数据、凭证或绝对路径；演示数据保持为**显式标注的仿真剧本**。
- 原型与决策文档冲突时，以决策文档与用户最新确认为准，并同步修订原型。
- 原型只增不改语义：若某版原型已被推翻，新增编号并在 README 标注「已废弃 + 原因」，不要静默删除历史。

## 与门禁的关系

- `scripts/change-impact.mjs` 已将 `prototypes/` 登记为 docs-only 前缀：改动本目录**不触发**前端 / Rust 验证。
- `pnpm lint`、`pnpm format`、`pnpm knip` 的扫描范围均不含本目录；`.gitattributes` 已声明 `*.html text eol=lf`。
- 本目录不参与 `pnpm guards:test` 的任何结构校验（门禁只扫 `backend/`、`frontend/src`、`desktop`、`scripts`、`extensions`、`builtin-assets`）。
