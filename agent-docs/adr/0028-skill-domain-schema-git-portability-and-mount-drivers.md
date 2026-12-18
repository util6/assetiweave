# ADR-0028: Skill 领域模型收口、Git 一等可移植源与多驱动零拷贝挂载架构

- **状态**: Accepted
- **日期**: 2026-12-18
- **关联议题**: [#475](https://github.com/util6/assetiweave/issues/475)（子任务 #476 – #482）
- **修订关系**:
  - 修订 [ADR-0001](./0001-direct-symlinks-workspace-architecture.md)（单层直接软链接 → 原生声明式清单优先、单层软链接兜底的双轨零拷贝驱动）
  - 修订 [ADR-0002](./0002-configurable-app-shortcut-mounts.md)（`app_shortcut_items` 与 `profiles` 合并为结构化 `skill_mount_targets`）
  - 延续 [ADR-0020](./0020-asset-paths-as-portable-anchors.md)（便携路径锚点）、[ADR-0025](./0025-declarative-plugin-enablement-and-cross-process-state-sync.md)（同事务 `state_revisions` 门铃）与 [ADR-0027](./0027-single-machine-cockpit-de-tenantization.md)（单机本地 Cockpit 零租户约束）

## 背景与动机

AssetIWeave 早期建立的资产与挂载子系统围绕“泛化多资产”与“单层直接软链接”设计，在长期演进后出现五类结构性瓶颈：

1. **严格沙箱客户端拦截跨边界软链接**：以 Antigravity（`agy` v1.5.29+ / ACP / T3 Code 隔离目录）为代表的客户端对 `read_file` 执行 `realpath` 逃逸校验；受保护配置目录内的软链接指向外部仓库时会被拒绝读取（`Matches hardcoded system protection boundary rule`），叠加 `AuthOverlay` 多账号隔离层后更易冲突。
2. **表命名与实际主航道严重不对称**：早期 `sources`、`assets`、`profiles`、`app_shortcut_items`、`asset_mounts`、`asset_groups`、`asset_group_members`、`skill_remote_sources` 缺少统一领域前缀；实测存量数据 100% 为 Skill，而未来的多模态产出金库（图片、音频、3D 模型等）需要独立建模，不应被旧 `assets` 历史壳绑架。
3. **黑盒配置与缺失引用完整性**：`profiles` 仅以 `(id, payload)` JSON Blob 存储，无法索引与结构化演进；全套表缺少 `FOREIGN KEY` 与 `ON DELETE CASCADE`，迫使业务层到处手工清理孤儿数据；行级 `asset_mounts.strategy` 放错层级，且 `library` 备份路径缺少系统临时目录防污染护栏。
4. **换机 / 重装缺少 Git 一等溯源底座**：用户绝大多数 Skill 来源为 `git_repo`，但旧模型只存本地目录锚点，不持久化 `git_remote_url`、`git_branch`、`git_commit_sha` 与 `scan_subpath`，本地目录缺失时也缺乏防误删保护与一键克隆重建能力。
5. **去租户化与跨层债务残留**：Skill 与挂载应用层仍残留无意义的 `tenant_id` 参数；`state_revisions` 中对应的域仍名为 `asset_sources`；批量切换与巡检缺乏读写分离和单事务聚合。

## 决策内容

### 1. 表体系与修订域正名为 `skill_*`（7 张强外键核心表）

- 将早期 8 张表一次性无损迁移并收敛为 7 张对称、结构化、全外键级联（`ON DELETE CASCADE`）的 `skill_*` 核心表：
  - `skill_sources`：取代 `sources`，合并重叠分类列为 `origin_type`（`git_repo | local_folder | library | system | app_import`）与 `provider_id`，并承载 Git 远端元数据与扫描子路径。
  - `skills`：取代 `assets`，显式建模 `slug`、`invocation_mode`（`auto | manual_only | model_only`）与 `metadata_json`，`source_id` 级联关联 `skill_sources(id)`；扫描替换必须使用就地 upsert + 仅删已消失条目，禁止先删整源再重插以免误触发级联清空挂载与分组。
  - `skill_upstreams`：取代 `skill_remote_sources`，以 `skill_id` 主键级联关联 `skills(id)`。
  - `skill_mount_targets`：取代黑盒 `profiles` 并 1:1 合并 `app_shortcut_items`，结构化承载 `provider_id`、`scope`（`global | workspace`）、`workspace_root`、目标级 `strategy`、`target_dir`、`manifest_path`、`projection_path`、快捷栏属性与对账追踪列。
  - `skill_mounts`：取代 `asset_mounts`，移除冗余行级 `strategy`，以 `(skill_id, target_id)` 双外键级联构成纯粹的挂载意图关系表。
  - `skill_groups` 与 `skill_group_members`：取代 `asset_groups` 与 `asset_group_members`，补齐双外键级联并移除冗余 `asset_kind`。
- `state_revisions` 中的 `asset_sources` 域全链路正名为 `skills`（五域收敛为 `conversations`、`adapters`、`accounts`、`skills`、`settings`）。
- 增加 `library` 本地备份库路径护栏：迁移与运行期均禁止将其落入操作系统临时目录。
- 彻底清理 Skill 与挂载应用层中残留的 `tenant_id` 死参数与手工孤儿清理补丁。

### 2. `git_repo` 一等跨机可移植来源

- `skill_sources` 对 `git_repo` 源显式持久化 `git_remote_url`、`git_branch`、`git_commit_sha`、`scan_subpath` 与 `git_sync_status`。
- 明确防误删红线：持有有效 `git_remote_url` 的 `git_repo` 来源在本地目录缺失时，扫描器严禁删除该来源及其下 `skills` / `skill_mounts` / `skill_groups`，必须将其 `git_sync_status` 标为 `missing_local`。
- 提供 `rehydrate` 能力克隆缺失 Git 源（支持分支最新或锁定 SHA）及拉回 `skill_upstreams`，重扫后保持 `skills.id = sha256(source_id + ":" + relative_path)` 零漂移，并衔接全量 `reconcile` 恢复多端挂载。

### 3. 结构化 `skill_mount_targets` 与目标级策略

- 部署策略 `strategy`（`manifest_reference | symlink_to_source | copy_to_target`）归属 `skill_mount_targets`；目标级路径（`target_dir`、`manifest_path`、`projection_path`、`workspace_root`）一律遵守 ADR-0020 便携路径锚点约定。
- 目标支持 `global` 与 `workspace` 两种作用域，允许按项目仓库隔离装配 Skill。

### 4. 双轨零拷贝 `MountDriver` 与读写分离

- 修订 ADR-0001：在保持“源仓库只读 + 零拷贝 + SQLite 为挂载意图唯一真相源”的前提下，引入 `MountDriver` 抽象，按客户端原生能力分层挂载：
  - **`manifest_reference`（原生清单优先）**：Antigravity 默认采用此策略。入口清单（`~/.gemini/config/skills.json`）仅做最小化幂等 `inherits` 注册以保留用户手写配置；托管投影文件（`~/.assetiweave/projections/antigravity/skills.json`）由 AssetIWeave 独占，按源父目录聚合与精确 `include_only` 白名单原子写回（临时文件 + `sync_all` + `rename`），维持逐个 Skill 开关粒度并彻底规避软链逃逸拦截。
  - **`symlink_to_source`（兜底兼容）**：Claude Code、Codex、Cursor、OpenCode 等目录扫描型客户端继续默认使用单层直接软链接。
- 严格读写分离：`inspect` 保持纯只读且绝不隐式修改文件系统，所有写入与修复显式收口于 `reconcile` / `repair` 与旧软链迁移。
- 严禁静默改写第三方客户端权限配置文件（如 `settings.json` / `config.json`）。

## 影响与约束

- **未来多模态资产解耦**：本次收口将 Skill 能力挂载域与未来的对话/记忆/多模态产出资产金库彻底解耦，避免表名与语义互相掣肘。
- **批量写事务与流水线化**：批量挂载与互斥分组切换必须在单 SQLite 事务内更新挂载意图、同一事务推进一次 `state_revisions('skills')` 并聚合为单次清单对账；长耗时操作按 ADR-0017 接入后台流水线。
