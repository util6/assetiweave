## Problem Statement

即使底层 `agent_engine` 已具备多驱动与多账号隔离执行能力，仍然缺少一个有状态的控制面中枢来统一管理共享运行时、持久化多账号实例、协调并发维护操作、缓存被动探测状态、承接 Cockpit Tools 账号导入，并将新能力无缝桥接回 `asset_core` 的存量消费方：

1. **旧版单实例模型无法承接多账号真相源**：旧有持久化表与运行时管理器全部按单一 `agent_id` 建模，且与 `asset_core` 主库深度绑定，无法独立演进，也不具备独立数据库隔离高频控制面写入的能力。
2. **并发维护与状态探针缺乏协调**：若多个界面请求同时触发运行时安装、升级、账号登出或状态刷新，极易出现目录损坏、进程踩踏与重复起进程卡顿。
3. **缺少与 Cockpit Tools 生态的平滑导入能力**：用户已在 Cockpit Tools 中维护了大量 Antigravity/Codex/Claude 账号，若必须全部手工重新登录会极大拉高迁移门槛。
4. **消费方需要零侵入接轨**：`asset_core` 的卡片翻译、Memory 提炼/召回与提示词优化在切换至新底座时，必须保持对既有配置（如旧 `agent_id`）的平滑兼容与高可靠性。

## Solution

新建独立 Crate **`agent_providers`**，作为控制面独立数据库（`control_plane.sqlite`）的首个拥有者（Migration M001）与 T3 风格 Providers 领域服务唯一收口：

- **建立独立控制面数据库底座（`control_plane.sqlite` · M001）**：初始化独立 SQLite 连接池（WAL 模式、外键开启、14 位迁移版本规范与 ADR-0020 便携路径锚点编解码），创建 `provider_runtimes`、`provider_instances` 与 `provider_status_cache` 三张核心表；敏感凭据落盘于受控权限（`0600`）本地凭据目录，零系统 Keychain 弹窗。
- **实现 `ProviderService` 唯一业务门面**：支持共享运行时发现/托管安装/升级/卸载（删除前校验无活跃实例）、多账号 `ProviderInstance` 全生命周期增删改查、禁用/登出状态流转、串行维护协调器（`ProviderMaintenanceCoordinator`，按实例/运行时维度消除并发踩踏），以及基于静态离线 `model-manifest.json` + 被动探测 + 显式刷新的 `ProviderStatusCache`。
- **内置 Cockpit Tools 账号一键导入器**：参照本地 Cockpit Tools 现成 Rust 模块的账号与身份数据结构，支持从本机 Cockpit 数据目录发现并导入账号为标准 `ProviderInstance`（支持干跑预览、去重合并与安全失败回滚）。
- **实现 HTTP Quota 源扩展与额度聚合视图**：支持读取各内置驱动的 `UsageReader` 快照，同时支持配置用户自定义 HTTP Quota 接口并关联 `provider_instance_id`，输出统一多账号额度聚合视图。
- **提供面向 `asset_core` 的消费方桥接器**：实现 `agent_contracts::AgentExecutionPort`，将翻译、Memory、提示词优化请求透明路由至目标 `ProviderInstance`（兼容旧 `agent_id` 自动回退匹配该驱动下首个就绪实例）。

## User Stories

1. 作为 AssetIWeave 用户，我希望控制面的 Provider 配置、状态缓存与运行时记录存放在独立的 `control_plane.sqlite` 数据库中，与主资产库物理隔离，以便高并发执行与日常对话同步绝不互相抢锁报错。
2. 作为多账号用户，我希望在同一个已安装的 Antigravity、Codex 或 Claude 运行时下创建、重命名、启用、禁用或删除任意数量的账号实例，且各实例的配置、隔离目录、环境变量与默认模型完全独立。
3. 作为打开设置页的用户，我希望所有 Provider 与账号实例的状态与模型清单能瞬间从离线清单与状态缓存加载呈现，绝不因为打开页面就偷偷启动一堆外部进程拖慢软件或弹出登录窗口。
4. 作为需要核实最新状态的用户，我希望点击显式“刷新状态”时能够安全触发探针更新可用模型与配额快照，且短时间内重复点击会自动合并防重，绝不并发拉起多个相同探针。
5. 作为在执行运行时升级或删除共享二进制时的用户，我希望维护协调器自动检查是否有实例正在占用该运行时，并在存在活跃任务时拒绝破坏性操作或排队串行处理，以便防止文件损坏。
6. 作为老牌 Cockpit Tools 用户，我希望一键扫描并导入我已在 Cockpit 中管理好的账号到 AssetIWeave 的 `ProviderInstance` 列表，先预览冲突与去重结果再确认落盘，以便免去逐个重新登录的繁琐操作。
7. 作为关注多账号额度的用户，我希望控制面不仅能汇总各内置驱动上报的剩余额度与重置倒计时，还允许我接入自定义 HTTP Quota 端点并绑定到指定实例，以便统一查看所有账号的可用余量。
8. 作为日常使用卡片翻译、Memory 提炼与提示词优化的用户，我希望这些内置功能既支持指定到某个具体的账号实例运行，也能自动兼容我之前保存的旧 `agent_id` 配置，升级后无需重新设置即可直接工作。
9. 作为跨机器同步配置或在不同 macOS 用户目录下运行的用户，我希望数据库中所有隔离目录、二进制路径与共享主目录均以 ADR-0020 便携路径锚点（Portable Path Anchor）持久化存储，以便迁移无损。
10. 作为未来可能开启原生目录亲和模式的维护者，我希望 `provider_instances` 表持久化 `storage_layout` 字段（默认 `T3Isolated`），以便后续扩展时无需破坏性改表。

## Implementation Decisions

### 1. 独立控制面数据库（`control_plane.sqlite`）与 M001 表设计
- 默认生产路径位于 `~/.assetiweave/control_plane.sqlite`（支持环境变量覆盖以便测试沙箱完全隔离）；启用 WAL 模式、忙等超时与外键约束；严禁与主库 `assetiweave.db` 建立任何跨库外键。
- M001 建立三张表：
  - `provider_runtimes`：记录共享运行时安装信息（`driver_kind`、安装来源系统 PATH 或托管下载、便携二进制路径、版本号、托管目录便携路径、更新时间）。
  - `provider_instances`：记录多账号实例完整定义（`instance_id` 主键、`driver_kind`、`display_name`、`enabled`、`storage_layout` 默认 `T3Isolated`、`auth_method`、`account_identifier`、隔离目录便携路径、共享主目录便携路径、二进制覆写路径、启动参数 JSON、环境变量覆写 JSON、默认模型、凭据引用标识、创建与更新时间）。
  - `provider_status_cache`：持久化每个实例最近一次探测状态、上报账号、可用模型清单 JSON、结构化限额快照 JSON（含 `resets_at`）、检测时间与结构化错误码/消息。
- 敏感凭据统一存放在受控权限（`0600`）的独立控制面凭据目录，落盘遵循“先写凭据后提交数据库事务，失败回滚清理孤儿文件”的原子约定，绝不触碰系统 Keychain。

### 2. 核心服务组件（对标 T3 Code）
- **`ProviderService`**：`agent_providers` 对外唯一业务门面，收口运行时发现/托管维护、实例 CRUD、状态缓存读写、模型清单合并、额度聚合、Cockpit 导入以及活跃占用查询。
- **`ProviderMaintenanceCoordinator`**：按 `(driver_kind / instance_id)` 粒度的串行异步锁与防重单飞（Singleflight）机制，确保安装、升级、卸载、登出与显式刷新严格有序，绝不踩踏。
- **`ModelManifestStore`**：内置离线 `model-manifest.json`（含 `updatedAt` 版本比较规则与不兼容最低版本策略），合并各驱动动态发现结果与离线元数据，确保离线秒开。
- **`CockpitImporter`**：只读解析本机 Cockpit Tools 账号/身份存储格式（支持显式路径覆盖以利沙箱测试），提供 `preview`（展示新增/已存在跳过/冲突项）与 `apply` 两步安全导入，严格只读绝不回写 Cockpit 目录。
- **`HttpQuotaClient` & `UsageAggregator`**：汇总内置驱动 `UsageReader` 快照与用户配置的 HTTP Quota 端点数据，按 T3 规则计算周限额归零时的池化贡献。
- **`AssetCoreExecutionBridge`**：实现 `agent_contracts::AgentExecutionPort`，仅依赖 `ProviderService` 与驱动注册表，把 `asset_core` 消费方请求按 `provider_instance_id`（或兼容旧 `agent_id` 回退）路由至就绪实例执行。

### 3. 长耗时操作与工程约束
- 所有预期耗时超过 1 秒的管理操作（托管运行时下载解压、全量探针刷新、批量 Cockpit 导入）支持注入进度回调，便于在 S06 接入桌面统一任务中心（Task Center）与 ADR-0017 多阶段流水线。
- 严守单业务文件 500 行关注线（硬上限 1,000 行）与独立 `*_tests.rs` 测试组织规范。

## Testing Decisions

- **什么构成好测试**：只验证 `ProviderService`、`CockpitImporter` 与 `AssetCoreExecutionBridge` 的外部行为——包括 SQLite 迁移幂等性、便携路径锚点往返折叠/展开、多实例并发增删改查与凭据失败回滚、维护协调器串行防重、被动探测零起进程、Cockpit 干跑预览与幂等去重导入、HTTP Quota 聚合计算，以及旧 `agent_id` 回退桥接执行。
- **测试接缝（Testing Seams）**：
  - **最高层持久化与服务接缝**：使用临时文件 `control_plane.sqlite`、临时凭据目录与最高层内存 `ProviderAdapter` 契约替身（完全不依赖 S02～S04 真实子进程即可独立跑通全部测试）；
  - **外部目录沙箱接缝**：为 Cockpit 导入器提供沙箱目录 fixture，为 HTTP Quota 提供本地随机端口测试桩，绝不读取宿主机真实 Cockpit 数据或访问公网。
- **待测模块**：`agent_providers` 的迁移与仓储层、`ProviderService`、`ProviderMaintenanceCoordinator`、`ModelManifestStore`、`CockpitImporter`、`UsageAggregator` 与 `AssetCoreExecutionBridge`。
- **仓库先例（Prior Art）**：延续本仓库 `sqlx` 临时文件 SQLite 迁移测试、ADR-0020 路径锚点往返测试以及 `account_service` 凭据回滚测试先例。

## Out of Scope

- 不在本 Spec 中实现桌面 Tauri 命令、前端设置页 UI 或删除旧版 `Agent 市场`（统一归属 S06）。
- 不在本 Spec 中实现事件溯源编排表（M002）、长对话线程状态机或 Portable Handoff（归属 S07）。
- 不在本 Spec 中修改主库 `assetiweave.db` 中的任何表（包括 `accounts` 与 `app_extensions`）。

## Further Notes

- 本 Spec 属于 **Wave 1（4 路并行线之一）**，仅依赖 S01（`agent_contracts`），内部面向驱动调用一律通过 `agent_contracts::ProviderAdapter` Trait，因此与 S02、S03、S04 **完全不互斥，可同步并行开发**。
- Cockpit 导入的数据格式对照本地 `cockpit-tools` 仓库中既有 Rust T3 账号与 Antigravity 身份模块。
