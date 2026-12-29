# 任务中心弹窗重写 · 原型

> 性质：可交互设计原型（单文件 HTML，无外链依赖），用于讨论与决策留痕；不是生产代码。
> 数据声明：任务 / 批次 / 运行历史为**仿真剧本**（字段名与结构对齐真实契约），几何指标为真实 DOM 测量。
> 决策文档：`agent-docs/feature-plans/task-center-rewrite/`（索引 `00-index.md`，决策 `01-spec.md`）。

## 清单

| 文件 | 版本 | 日期 | 状态 | 说明 |
|---|---|---|---|---|
| `01-task-center-lanes.html` | v1 | 2026-12-29 | **第一步产品范围**（已按 `01-spec.md` 对齐，待实现） | 方案 A 泳道拓扑 + 紧凑摘要 + 覆盖式检查器 + 左栏调度分组 + 现场一级视图；实验台保留 B 矩阵 / C 甘特 / 现状对照供对比（标注非产品范围） |
| `02-memory-unified.html` | v2 | 2026-12-29 | 后续步骤参考（本步不实现） | 记忆认知统一进任务中心：批次流水 / 执行现场 / 运行记录三视图 + 现状独立抽屉对照；用「现有字段 / 待后端」标签区分数据来源 |

## 打开与使用

- 直接用浏览器打开任一文件即可（无构建、无 CDN）。
- 顶部实验台可切换：候选视图、场景剧本、主题（promptStudio / midnight / sunlight）、模拟桌面尺寸、仿真时间轴（可暂停 / 拖动）、尺寸实测标注、弹窗裸样式（语义可读性校验）、一键离屏实测对比。
- 页面内「已锁定决策」面板与实测报告说明当前原型与 spec 的对应关系；实测只反映当前弹窗外框与场景下的排版结果。

## 版本演进

- v1 初始：四方案（泳道 / 矩阵 / 甘特 / 现状）控制变量对比 + 调度不变量自检。
- v1 对齐：按拍板决策改动左栏（去 Tab、三组可折叠与排序、组头清空）、顶栏计数不可点击、摘要窄宽隐藏优先级与短 ID 复制、视图栏增加「拓扑 | 现场」、泳道去掉「异常优先」、检查器分区顺序与「查看执行现场」联动、底栏只留槽位与关闭、实测报告不再跨方案自动推荐。
- v2：记录 memory 统一方向与数据缺口（可见性、runId、动作通道、探索步骤流），供后续步骤与后端迁移讨论使用。

## 与 spec 的关系

- `agent-docs/feature-plans/task-center-rewrite/01-spec.md` 是决策的文字记录；原型是决策的可执行说明。
- 两者冲突时以 `01-spec.md` 与用户最新确认为准，并同步修订原型。
- 原型中的交互细节（间距、配色、具体文案）属于设计建议，实现时以设计系统原语与门禁为准（见 `agent-docs/feature-plans/task-center-rewrite/03-research-design-system-and-guardrails.md` 与 `agent-docs/governance/frontend-design-system.md`）。

## 维护约定

- 新增原型按 `NN-名称.html` 递增编号，并在本文件登记；决策侧同步更新 `agent-docs/feature-plans/task-center-rewrite/00-index.md`。
- 每个原型文件头部保留版本注释（版本、日期、状态、来源）。
- 不在原型中写入真实业务数据、凭证或绝对路径。

## 归档记录

- 2026-12-29：原型由 `agent-docs/feature-plans/task-center-rewrite/prototypes/` 迁入 `prototypes/task-center-rewrite/`（原型与文字文档分离，见 `../README.md`）。
