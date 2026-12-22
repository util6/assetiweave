# Spec #219 · CLI 只读启动隔离、启动写入条件化与写事务并发卫生（Multi-phase Plan）

> 目标：让纯只读 `aiwc` 命令在 GUI 持有写锁时仍能在 `< 300 ms` 内返回、不初始化 `control_plane.sqlite`、不执行任何业务写入；让启动链路稳态零冗余 DML / 零全表扫描；消除剩余读优先写事务的 `SQLITE_BUSY_SNAPSHOT (517)` 失败。
>
> 口径：本计划所有基线数字来自 `~/.local/bin/aiwc`（与 `target/debug/aiwc` SHA-256 相同：`ff44f87e…602a`，trunk HEAD `3ab6deb6` 后构建）与隔离临时 `ASSETIWEAVE_HOME`。脚本与原始数据：`.workbuddy/219/verify_baseline.py`、`baseline.json`、`prototypes.py`、`prototypes.json`、`scan_bench.json`。
>
> 状态：**只输出计划，不开始实现；等你放行。** 当前工作区已有的无关未提交改动（`AGENTS.md`、删除的 `agent-docs/feature-plans/t3-control-plane/00-parallel-execution-map.md`、`backend/asset_core/src/store/database_tests.rs` 测试阈值调整）不得混入本计划任何提交。

---

## 0. 先核前提：Spec 断言逐条核验结果

### 0.1 仍成立

| 断言 | 源码证据 | 实测证据（真实 aiwc / 隔离库） |
| --- | --- | --- |
| 纯只读命令仍无条件走 `AppService::open_for_engine` → `bootstrap_runtime` 与 `provider_control_plane::bootstrap()` | `backend/cli/src/service/mod.rs:40`、`:45`；`commands/conversation.rs:16`、`commands/memory.rs:15`、`commands/system.rs:28`、`commands/source.rs:8` 等 handler 入口统一 bootstrap；`application/system/system.rs:5` | 外部连接持 `BEGIN IMMEDIATE` 时，`overview`、`conversation list --no-sync`、`conversation search --query x`、`memory recent get` 各 3 次全部 exit 1，耗时中位数 10.35–10.36 s（范围 10.33–10.40 s），错误 `failed to bootstrap AppService … (code: 5) database is locked`；`version` 0.016 s exit 0。SQLx trace 显示首条阻塞语句是 `UPDATE _sqlx_migrations`。 |
| 只读命令仍会初始化 `control_plane.sqlite` | `service/mod.rs:45` 无条件调用 `provider_control_plane::bootstrap` | 删除 `control_plane.sqlite*` 后运行 `overview` / `conversation list --no-sync` 各 3 次，3/3 次重新生成 `control_plane.sqlite`、`-wal`、`-shm`（exit 0）。 |
| 启动无条件写 #1：`repair_legacy_migration_ledger_versions` 每条启动执行 `UPDATE _sqlx_migrations` | `store/database.rs:179-190`，由 `open_migrated_pool_native` `:127` 调用 | 稳态二次启动（N=5）每次 1 条 `UPDATE _sqlx_migrations`，`rows_affected=0`。 |
| 启动无条件写 #2：`ensure_system_skill_source_sqlx` / `normalize_existing_sources_sqlx` 逐条 upsert sources | `application/system/defaults.rs:96-108`；`store/catalog/source_repo.rs:86`（`pool.begin()` 在 `:90`） | 稳态二次启动（N=5）每次 4 条 `INSERT INTO sources`。 |
| 启动无条件全表扫描：`converge_portable_paths` 扫 8 个路径列 | `store/path_convergence.rs:22-48`（4 个标量列 + 3 个 JSON 列 + `capability_meta_json`） | 稳态二次启动（N=5）每次 8 条 `SELECT rowid, <col> FROM … GLOB …`（中位数 8，范围 8–8）。 |
| 并发 517 可复现 | 读优先 `BEGIN DEFERRED`（`pool.begin()`）升级写锁 | 并发 `aiwc overview`：8 进程 × 8 轮 × 3 批 = 192 次调用；各批 517 次数 12、10、8（每批 64 次）；517 率 18.75% / 15.62% / 12.5%，中位数 15.62%，范围 12.5–18.75%；任意失败率中位数 68.75%（65.62–73.44%）；517 错误耗时中位数 0.0963 s（0.054–0.1708 s）。SQLite 双连接机制试验：读优先 10/10 触发 517，写优先 0/10。SQLx trace 末段可见 `SELECT … FROM sources` 后 `INSERT INTO sources` 失败路径，与 `upsert_source_sqlx` 读优先事务一致。 |
| 外部持锁命令失败不是只由 `control_plane` 造成 | `store/database.rs:127` 在 `bootstrap_runtime` 内先于控制面 | SQLx trace 在锁失败前只打印到 `UPDATE _sqlx_migrations`，直接证明修 `control_plane` 或只修后续写点不够。 |

### 0.2 已过期 / 不准确，移出原范围

| Spec 原断言 | 现状核验（trunk 源码） | 处置 |
| --- | --- | --- |
| “启动链路**剩余 3 类**无条件写 / 全表扫描” | 3 类本身成立，但清单并不完整。稳态二次启动（N=5，成立中位数 49 DML、范围 49–49；含 DDL 51；rows_affected 合计 59；零行写语句 4）：`spec 3 类` 只占 5 条 DML（repair 1 + sources 4）+ 8 次扫描；另有 **导航模型同步 41 条 DML**（`menu_repo.rs:19` → `:75` 全量 upsert/delete-insert）与 **workbuddy 清理 3 条 DML**（`conversation_adapters.rs:350-362`，每次 0 行也执行 DELETE/DELETE/UPDATE）；另有源码可见但本次 fixture（0 adapter / 0 package）未观测的 `normalize_conversation_paths`（`conversation_adapters.rs:249-284`）逐 adapter/package/version 无条件写，以及 `seed_discovered_conversation_adapters_sqlx` 对受管适配器的 upsert 写。 | 保留 3 类原有范围；新增 `PR-06`（导航同步）、`PR-07`（适配器对账/清理/归一化写守卫）。`PR-07` 中 adapter-bearing fixture 的基线需先测。 |
| “全仓剩余读优先写事务 5 处（import / adapters / reproject / conversation_subagent_fold / source_repo）” | **5 个原命名文件中只有 3 个文件 / 4 个事务仍是真正的读优先写 `pool.begin()`**：`import.rs:103`、`:190`（首句 SELECT）；`adapters.rs:104`（先 SELECT existing 再 upsert）；`source_repo.rs:90`（先 SELECT existing 再 upsert）。同类文件其余事务是写优先或纯读：`adapters.rs:201/236` 首句 DELETE；`reproject.rs:74` 是纯只读事务（只 SELECT 后 commit），`:342` 首句 upsert 写；`conversation_subagent_fold.rs:138/304` 首句分别是 `bump…` INSERT 与 upsert 写；`source_repo.rs:131` 首句 DELETE。按判据“事务内第一条 SQL 是否为读”，reproject 与 subagent_fold 已过期。 | 从范围移除 `reproject.rs`、`conversation_subagent_fold.rs`；保留 `import.rs`（2 处）、`adapters.rs:104`、`source_repo.rs:90` 到 `PR-09` / `PR-10`。 |
| 未列出的读优先写事务不存在 | 清单外仍有 10 处 `pool.begin()` 事务首句为读后写：`store/mounting/profile_repo.rs:48`、`store/mounting/mount_snapshot_repo.rs:25`、`store/memory/memory_recall_repo/turns.rs:105`、`:177`、`store/conversations/model_tag_repo.rs:42`、`store/icons/icon_repo.rs:156`、`:221`、`:284`、`store/conversation_turn_identity.rs:92`、`:100`。 | 作为范围补遗 `PR-11`（需你确认是否纳入 #219；见“未证明 / 待决定”）。 |

### 0.3 基线与原型结论（用于每个 PR 的 perf / live 验收）

- **稳态二次启动写语句数**（`RUST_LOG=sqlx=debug` 解析，N=5）：DML 中位数 49（范围 49–49）；含 DDL 中位数 51；`INSERT 37 / DELETE 10 / UPDATE 2`；其中修复迁移 1、sources 4、导航同步 41、workbuddy 清理 3；零行写 4 条；全表扫描 8 次。`overview` 正常耗时中位数 0.0595 s（0.0522–0.0689 s，N=5）。DDL 另有 2 条 `CREATE TABLE IF NOT EXISTS _sqlx_migrations`（sqlx migrator，主库 + 控制面）。
- **只读命令持锁基线**：4 个只读命令各 N=3 全部 exit 1，中位数 10.33–10.40 s；`version` N=3 中位数 0.0165 s exit 0。
- **pending WAL / 缺 `-shm` 基线**（真实 aiwc，N=5）：`pending_wal_with_shm` 与 `pending_wal_missing_shm` 均 exit 0 / JSON ok，耗时中位数 0.0614 s、0.0574 s，pending 探针行 5/5 存活。SQLite 3.50.4 打开矩阵（每次全新副本）：
  - 可写目录 + pending WAL（有/无 `-shm`）：`mode=ro` 成功且读到 pending 行（会创建 `-shm`），写被 `SQLITE_READONLY` 拒绝；`mode=rw` 成功且写允许；`mode=rw + PRAGMA query_only=ON` 成功读到 pending 行，写被拒绝；`mode=ro&immutable=1` **看不到 pending 行（pending_row=0）**，丢弃 WAL，不可采用。
  - 只读目录 + pending WAL + 缺 `-shm`：`mode=ro` 与 `mode=rw` 都报 `SQLITE_CANTOPEN (14)`，回退 rw 也无法恢复；应返回明确错误。
- **517 机制原型**：读优先 `BEGIN DEFERRED → SELECT → 外部 COMMIT → 本事务 UPDATE`：10/10 `517`；写优先 `BEGIN → 外部 COMMIT → 第一条即 UPDATE`：0/10 `517`。`busy_timeout` 不救 517。
- **零写检测原型**：触发器计数对“零行 UPDATE”不触发（0），对“同值 UPDATE”触发（1），不能单独证明零写语句；`PRAGMA query_only=ON` 会拒绝零行 UPDATE 与 INSERT（`SQLITE_READONLY`），且允许 WAL 恢复读取；外部 `BEGIN IMMEDIATE` 锁下只读查询成功、写被 `SQLITE_BUSY` 拒绝。
- **稳态标记存储原型**：`app_settings` 主键行 vs 专用 `store_markers` 表，主键点查 500 次中位数均 2.75–2.79 µs，无性能差异；`app_settings` 已有同类标记先例（`conversation_subagent_fold.rs` 标记、`plugin_enablements` 标记、`legacy_web_capture_cleanup_v1`），无需新迁移，**推荐** `app_settings` 独立行（不与 `settings_id='global'` 混放）。
- **路径扫描基线（50,000 行 `conversation_parts` 合成夹具，N=3）**：`attrs_json` GLOB 扫描中位数 12.57 ms（12.40 / 12.57 / 12.57），带 trace 的 `overview` 总耗时中位数 0.0706 s。
- **CLI 分类枚举原型**：`aiwc --help-all` 根层只展开深度 2，需按 17 个域逐个 `aiwc <domain> --help-all` 才能得到全部 **85 个叶子命令**。现有 `derived.mutates_state` 是启发式：40 true / 45 false，且存在错误：`settings save`、`provider enable/disable`、`conversation adapter enable/disable` 标 false 但会写库；`conversation list --no-sync` 仍标 true；`version --check-updates` 标 false 但当前会走 bootstrap。28 个叶子带可变 flag。**结论**：不能以 `derived` 作为启动路由真相源；必须用类型化枚举穷举 + 单测遍历 clap 树核对 85 个叶子。
- **推荐方案（按观察结果）**：
  1. **只读连接**：首选 `mode=ro`；仅在连接/打开阶段因恢复或 sidecar 不可用失败时回退一次 `mode=rw + PRAGMA query_only=ON`（禁用 `optimize_on_close`、不跑迁移/种子/修复/收敛）；明确拒绝 `immutable=1`；对只读目录等永久失败返回清晰错误（错误文案见待决定）。
  2. **零写检测**：生产上用 `read_only(true)` / fallback 的 `PRAGMA query_only=ON` 做运行时硬守卫；测试验收用“外部 `BEGIN IMMEDIATE` 持锁 + 只读命令 exit 0 且 `< 300 ms` + `control_plane.sqlite` 不存在”作为黑盒主证据，SQLx trace `DML=0` 作为诊断证据；触发器计数只作行级写补充，不能单独验收零写语句。
  3. **`converge_portable_paths` 标记**：`app_settings` 独立行（如 `settings_id='conversation.path_convergence_v1'`），JSON 存规则版本；命中则跳过 8 个列的全部 `GLOB` 扫描；不推进 `state_revisions`；写入只在收敛成功后；首次升级启动仍会执行一次扫描并写 1 条标记。
  4. **只读命令分类**：单一调度入口内按类型化 `CliArgs`/嵌套枚举做穷尽 `match`，返回 `StartupIntent`（`ReadOnly`/`Writable` + `ControlPlane: Skip/Lazy/Eager`）；编译期穷尽保证新增命令必须分类，测试递归遍历 clap 树断言 85 个叶子路径都有分类，并对 `conversation list --no-sync` / `version --check-updates` 等 flag 分支单测；不依赖 `--help-all` 的 `derived.mutates_state`。

---

## 1. 阶段、poteto 流程与 PR 总览

| 阶段 | poteto 流程 | PR | 作用 |
| --- | --- | --- | --- |
| 阶段 0 | Prototype / Multi-phase plan（已完成） | 无代码 PR | 核前提、建验证脚本、基线测量、原型取舍 |
| 阶段 1 | **Feature** | PR-01、PR-02 | 只读启动隔离、只读命令分类、控制面懒启动、启动分段埋点 |
| 阶段 2 | **Perf issue** | PR-03、PR-04、PR-05、PR-06、PR-07 | 启动零冗余写与零全表扫描条件化 |
| 阶段 3 | **Refactoring** | PR-08 | 抽出共享 `begin_immediate_with_retry` 重试辅助并迁移全部调用方 |
| 阶段 4 | **Bug fix** | PR-09、PR-10、PR-11 | 读优先事务 `BEGIN IMMEDIATE` 化，消除 517 |
| 阶段 5 | **Shipping / Opening a PR** | 无新功能 PR | 集成验证、`verify:changed` 全量收口、按审查门禁合入 |

### PR 列表与依赖图

```text
trunk
├─ PR-01 (Feature, core readonly bootstrap)
│   └─ PR-02 (Feature, CLI access routing + lazy control plane)   [人工评审]
├─ PR-03 (Perf, migration ledger repair guard) ── depends PR-01 (database.rs overlap)
├─ PR-04 (Perf, default/source seed guard)                  [独立分支]
├─ PR-05 (Perf, path convergence marker)                    [独立分支; PR 阶段触发 Windows 快轨]
├─ PR-06 (Perf, navigation sync zero-write)                 [独立分支]
├─ PR-07 (Perf, adapter reconciliation zero-write)          [独立分支]
├─ PR-08 (Refactoring, shared retry helper)                 [独立分支]
│   ├─ PR-09 (Bug fix, import/adapters read-first tx) ── also depends PR-07 (adapters.rs overlap)
│   ├─ PR-10 (Bug fix, source_repo upsert read-first tx)
│   └─ PR-11 (Bug fix, unlisted read-first tx)              [PR 阶段触发 Windows 快轨; 人工评审/范围确认]
```

- 建议合入顺序：PR-01 → PR-02 → PR-03 → PR-04 → PR-05 → PR-06 → PR-07 → PR-08 → PR-09 → PR-10 → PR-11。
- 独立分支（`trunk` 直接切）：PR-04、PR-05、PR-06、PR-07、PR-08。等待上游：PR-02 等 PR-01；PR-03 等 PR-01；PR-09 等 PR-07 与 PR-08；PR-10 等 PR-08；PR-11 等 PR-08。
- **Windows 快轨汇总**：PR 阶段命中跨平台敏感路径的只有 **PR-05**（`store/path_convergence.rs`）与 **PR-11**（`store/mounting/**`），CI `pull_request` 事件将 `run_windows=true`。其余 Rust/CLI PR 在 PR 阶段 `run_windows=false`，但 `push` 到主干时仍按既有规则运行 Windows；所有新增测试必须平台无关。
- **人工评审门禁**：PR-02（CLI 交互行为/错误文案变化）、PR-11（超出原 Spec 清单的范围扩展，需确认）。PR-01 的产品文案决定若未回复，PR-02 不得合并。

---

## 2. 分 PR 计划（可勾验收）

### PR-01（阶段 1 · Feature）`AppService` 只读启动接缝

- [ ] 依赖：无（`trunk` 切出）
- 改动文件：
  - `backend/asset_core/src/application/system/system.rs`（新增 `open_readonly`）
  - `backend/asset_core/src/application/system/bootstrap.rs`（新增 `bootstrap_readonly`、阶段 span）
  - `backend/asset_core/src/store/database.rs`（共享连接参数构建；只读/回退连接选项；只读不执行 migrate/repair/seed/converge/optimize）
  - 测试：`backend/asset_core/src/application/system/bootstrap_tests.rs`、`backend/asset_core/src/store/database_tests.rs`（不改动现有无关阈值行）
  - 兼容入口测试：`backend/asset_core/tests/integration_tests.rs` 下的已有允许聚合模块（不得新增 `tests/*.rs` 顶层入口）
- 唯一改动：提供“已初始化库的只读启动”入口；绝不创建/迁移/种子/修复/发现适配器；连接首选只读，遇到 WAL 恢复/缺 `-shm`/连接失败按策略回退一次 rw + `PRAGMA query_only=ON`（禁用 `optimize_on_close`）；为 `bootstrap_runtime` 与 `bootstrap_readonly` 的 `migrate`、`seed`、`discover_adapters` 阶段发结构化 `tracing` span（`control_plane` span 在 PR-02 发）。
- 结果：调用 `AppService::open_readonly` 后可直接 `overview()` 等只读查询；缺失库文件返回“未初始化”明确错误且不创建文件；有未 checkpoint WAL / 缺 `-shm` 的库仍能安全读到 pending 行；所有 SQL 写被 SQLite 拒绝。
- 验证：
  - [ ] **unit**：初始化夹具上 `open_readonly` + `overview` 成功；不存在 DB 报未初始化错误且路径未创建；pending WAL（有/无 `-shm`）读到探针行；`PRAGMA query_only` 拒绝 UPDATE/INSERT（含零行 UPDATE，返回 `SQLITE_READONLY`）；连接回退分支通过可注入 opener 测到“ro 失败 → rw+query_only 成功”；`bootstrap_runtime` 既有行为与测试不变；span 字段/阶段顺序有断言。
  - [ ] **live**：真实 SQLite 文件 + 外部连接持 `BEGIN IMMEDIATE`，调用 `open_readonly` 后 `overview` 返回正确计数且不等待；`RUST_LOG=sqlx=debug` 统计 DML=0；对 pending WAL 与缺 `-shm` 夹具均成功。
  - [ ] **perf**：指标=`open_readonly`+`overview` 5 次墙钟中位数（无锁，已初始化夹具）；探针=隔离临时库子进程/测试计时；trunk 基线=全量启动 `overview` 中位数 0.0595 s（N=5）；失败阈值=中位数 ≥ 0.0595 s（无收益）或任何 migrate/seed/discover/写语句出现。
- 验证命令：
  - `cargo nextest run -p asset_core`
  - `cargo clippy -p asset_core --all-targets -- -D warnings`
  - `pnpm verify:changed`
- Windows 快轨：PR 阶段否（普通 `asset_core`）；主干 `push` 触发。
- 人工评审：否（内部 API；错误文案待 PR-02 产品决定定稿）。

---

### PR-02（阶段 1 · Feature，**人工评审**）CLI 穷举命令分类、只读路由与控制面懒启动

- [ ] 依赖：PR-01
- 改动文件：
  - `backend/cli/src/commands/mod.rs` 及新增分类模块（如 `backend/cli/src/commands/startup.rs` 或 `access.rs`）
  - `backend/cli/src/commands/{conversation,memory,system,source,skill,skill_group,account,provider}.rs`（移除各 handler 顶部无差别 `CliService::bootstrap()`，改由 dispatch 传入已按分类构造的服务/访问器）
  - `backend/cli/src/service/mod.rs`（`bootstrap` / `bootstrap_readonly` 路由；`provider_service` 改懒初始化）
  - `backend/cli/src/provider_control_plane.rs`（懒初始化函数 + `control_plane` 阶段 span）
  - 测试：`backend/cli/src/..._tests.rs`（枚举测试、路由测试）、`backend/cli/tests/cli_tests.rs` 下已有子模块
- 唯一改动：在 parse → dispatch 的唯一入口根据强类型 `CliArgs` 与嵌套命令枚举穷尽 `match` 得出 `StartupIntent { access: ReadOnly|Writable, control_plane: Skip|Lazy|Eager }`；只读命令走 `AppService::open_readonly`，只在 handler 真正访问 `provider`/`account` 时懒初始化控制面；`conversation list` 仅 `--no-sync` 为 ReadOnly，默认保持 Writable（#422 前置同步）；沿线输出既有输出契约与退出码，不改变写命令行为。
- 结果：`aiwc overview`、`conversation list --no-sync`、`conversation search`、`conversation outline`、`conversation card get`、`memory recent/project/state get`、`source list`、`profile list`、`settings show`、`config plugins show`、`asset list` 等在 GUI 写锁存在时正常返回，且不生成/不触碰 `control_plane.sqlite`；`provider`/`account`/`api call`/`version --check-updates`/写命令仍走需要的控制面与写 bootstrap。
- 验证：
  - [ ] **unit**：递归遍历 `CliArgs::command()` 得到全部叶子路径，断言 85 个叶子均映射到明确 `StartupIntent`；表驱动断言 `conversation list --no-sync` = ReadOnly+Skip、`conversation list` 默认 = Writable、`version` = 静态/无 DB、`version --check-updates` = 当前保守分类、`source add --dry-run` 等 dry-run 默认保守 Writable；懒控制面测试断言只读 handler 不触发 `bootstrap_control_plane`（注入计数门面），provider/account handler 触发一次；`control_plane` span 存在。
  - [ ] **live**：构建真实 `target/debug/aiwc`，隔离临时库，外部连接持 `BEGIN IMMEDIATE`：上述只读命令逐个 exit 0 且 `< 300 ms`（实际可用基线脚本的 lock 段复测）；删除 `control_plane.sqlite*` 后运行 `overview` / `conversation list --no-sync`，控制面文件仍不存在；`source add` 写入成功并可 `source list` 读到；`conversation list` 默认路径仍执行前置同步语义（不降级为 skipped）。
  - [ ] **perf**：指标=外部写锁下只读命令墙钟耗时（每命令 N=3 中位数）与 `control_plane.sqlite` 生成数；探针=真实 `aiwc` + 隔离库 + Python `BEGIN IMMEDIATE`；trunk 基线=4 个命令 exit 1 / 中位数 10.33–10.40 s / 控制面重建 3/3；失败阈值=任一命令 exit≠0、耗时 ≥ 300 ms、或创建任何 `control_plane.sqlite*` 文件。
- 验证命令：
  - `cargo nextest run -p cli`
  - `cargo clippy -p cli --all-targets -- -D warnings`
  - `cargo build -p cli --bin aiwc`
  - `python3 .workbuddy/219/verify_baseline.py --aiwc target/debug/aiwc --out .workbuddy/219/after-pr02.json`
  - `pnpm verify:changed`
- Windows 快轨：PR 阶段否（`backend/cli`）；主干 `push` 触发。
- 人工评审：**是**。这改变 CLI 启动交互与未初始化库错误文案；合并前等用户确认文案与保留策略。

---

### PR-03（阶段 2 · Perf issue）迁移账本修复守卫

- [ ] 依赖：PR-01（同改 `store/database.rs` 文件，避免冲突）
- 改动文件：`backend/asset_core/src/store/database.rs`；测试在 `store/database_tests.rs`
- 唯一改动：`repair_legacy_migration_ledger_versions` 先只读判断 `_sqlx_migrations` 是否存在 `version < 10000000000000` 的行，无命中直接返回，严禁执行 `UPDATE`；有命中保持原修复 SQL。
- 结果：稳态启动 SQL trace 不再出现 `UPDATE _sqlx_migrations`；旧库账本行仍被正确重写。
- 验证：
  - [ ] **unit**：收敛库上函数执行零写（外部锁下也可完成或 SQL trace 无 UPDATE）；构造 `version < 1e13` 行后执行一次更新到新编码；无 `_sqlx_migrations` 表直接返回。
  - [ ] **live**：真实 `aiwc overview` 在已初始化临时库上 `RUST_LOG=sqlx=debug`，`UPDATE _sqlx_migrations` 语句数 0（trunk 基线 1）；旧版本迁移账本夹具启动后版本值正确改写。
  - [ ] **perf**：指标=稳态 `overview` 中 `UPDATE _sqlx_migrations` 语句数；探针=SQLx debug trace；trunk 基线=1（N=5，每次 1）；失败阈值=>0。
- 验证命令：`cargo nextest run -p asset_core`、`cargo clippy -p asset_core --all-targets -- -D warnings`、`pnpm verify:changed`、`python3 .workbuddy/219/verify_baseline.py --aiwc target/debug/aiwc`
- Windows 快轨：PR 阶段否；主干 push 触发。

---

### PR-04（阶段 2 · Perf issue）默认来源播种与来源归一化零写守卫

- [ ] 依赖：无（`trunk` 切出）
- 改动文件：`backend/asset_core/src/application/system/defaults.rs`；测试 `application/system/defaults_tests.rs`
- 唯一改动：`ensure_system_skill_source_sqlx` 与 `normalize_existing_sources_sqlx` 先只读加载现有行并做结构比较，目标规范态无差异直接返回；只有缺失/字段不同才调用 `upsert_source_sqlx`。不改 `upsert_source_sqlx` 的事务实现（由 PR-10 处理）。
- 结果：稳态启动 4 条 `INSERT INTO sources` 降为 0；首次空库仍补齐默认来源与系统 skill source；有差异的来源仍写库并推进 `asset_sources` 修订。
- 验证：
  - [ ] **unit**：已收敛 sources 上二次调用零写、`asset_sources` 修订不变；缺失系统来源补齐；字段变更来源被 upsert；外部 `BEGIN IMMEDIATE` 锁下无差异路径不等待（证明无写语句）。
  - [ ] **live**：真实 `aiwc overview` 稳态 SQL trace `INSERT INTO sources` 语句数 0（trunk 基线 4，N=5 稳定）；全新临时库首次启动仍生成预期 3 个来源。
  - [ ] **perf**：指标=稳态 `INSERT INTO sources` 语句数；探针=SQLx debug trace；trunk 基线=4/次（N=5）；失败阈值=>0。
- 验证命令：`cargo nextest run -p asset_core`、`cargo clippy -p asset_core --all-targets -- -D warnings`、`pnpm verify:changed`、`python3 .workbuddy/219/verify_baseline.py --aiwc target/debug/aiwc`
- Windows 快轨：PR 阶段否；主干 push 触发。

---

### PR-05（阶段 2 · Perf issue，**PR 阶段触发 Windows 快轨**）`converge_portable_paths` 稳态标记

- [ ] 依赖：无（`trunk` 切出）
- 改动文件：`backend/asset_core/src/store/path_convergence.rs`（必要时加同文件内 `#[cfg(test)]` 测试模块或已有聚合测试模块）
- 唯一改动：在 `app_settings` 写独立稳态标记行（建议 `settings_id='conversation.path_convergence_v1'`，JSON 含规则版本）；入口先点查标记，规则版本匹配直接返回，跳过 8 个路径列全部扫描；首次收敛完成后写标记（不改 `state_revisions`）；待收敛行仍按既有方式修复并幂等。
- 结果：稳态启动 8 条全表 GLOB 扫描降为 0；首次升级库执行一次扫描并落 1 条标记；规则版本升级可主动重跑。
- 验证：
  - [ ] **unit**：无标记库执行收敛并写标记；第二次调用通过独立只读 watcher `PRAGMA data_version` 断言无提交，且标记存在；存在待收敛绝对路径时正确改写并保留降级路径；规则版本不匹配重新扫描；标记写入不推进业务修订。
  - [ ] **live**：真实 `aiwc overview` 稳态 SQL trace 中 8 条 `SELECT rowid, … GLOB` 扫描 = 0（trunk 基线 8/次）；旧绝对路径夹具首次启动修复并写标记，第二次启动 0 扫描 0 标记写入；`conversation_parts.attrs_json` 大表夹具首次收敛后二次启动无 attrs_json 扫描。
  - [ ] **perf**：指标=收敛扫描 SELECT 数与 50,000 行 `conversation_parts` 夹具 `overview` 总耗时；探针=SQLx debug trace + 隔离合成夹具；trunk 基线=8 次扫描/启动，`attrs_json` 扫描中位数 12.57 ms（N=3），夹具 `overview` 中位数 0.0706 s（N=3）；失败阈值=稳态任意收敛扫描 SELECT >0，或 50k 夹具启动 trace 中位数 > 0.0706 s。
- 验证命令：`cargo nextest run -p asset_core`、`cargo clippy -p asset_core --all-targets -- -D warnings`、`pnpm verify:changed`、`python3 .workbuddy/219/verify_baseline.py --aiwc target/debug/aiwc`
- Windows 快轨：**PR 阶段是**（命中 `backend/asset_core/src/store/path_convergence.rs` 的 `mount-deployment-implementation` 规则，`run_windows=true`）；Windows 测试需覆盖 `C:\` / 盘符路径行为与标记读写。
- 人工评审：否（数据语义需在 PR 描述写明：直接手写 SQL/外部喂入未归一化路径不在标记保护内，写路径负责归一化）。

---

### PR-06（阶段 2 · Perf issue）导航模型同步零写守卫

- [ ] 依赖：无（`trunk` 切出）
- 改动文件：`backend/asset_core/src/store/system/menu_repo.rs`；测试 `store/system/menu_repo_tests.rs`
- 唯一改动：`ensure_navigation_model_items_sqlx` 在合并默认项后与加载的当前模型比较；无差异不调用 `save_navigation_model_sqlx`；`save_navigation_model_sqlx` 保持既有全量写入语义供真实变更使用。
- 结果：稳态启动 41 条导航表 DML（22 INSERT sub_nav / 8 DELETE sub_nav / 8 INSERT header_tab / 2 INSERT rail_menu / 1 INSERT navigation_state）降为 0；首次启动/缺失项补齐仍写入且保留用户排序与状态。
- 验证：
  - [ ] **unit**：第二调用安装导航表写探针（触发器计数或 SQLx trace）断言 insert/update/delete 计数全 0；首次调用/缺项调用产生预期写入；用户自定义激活 tab 不被重置。
  - [ ] **live**：真实 `aiwc overview` 稳态 SQL trace 导航表写语句数 0（trunk 基线 41/次，N=5 稳定）；全新库首次启动后导航表行数与内容符合既有测试。
  - [ ] **perf**：指标=稳态导航表写语句数；探针=SQLx debug trace；trunk 基线=41/次（N=5）；失败阈值=>0。
- 验证命令：`cargo nextest run -p asset_core`、`cargo clippy -p asset_core --all-targets -- -D warnings`、`pnpm verify:changed`、`python3 .workbuddy/219/verify_baseline.py --aiwc target/debug/aiwc`
- Windows 快轨：PR 阶段否；主干 push 触发。

---

### PR-07（阶段 2 · Perf issue）适配器对账 / 清理 / 路径归一化启动零写

- [ ] 依赖：无（`trunk` 切出）；**开始前先测 adapter-bearing fixture 基线**（当前 fresh fixture 为 0 adapter/0 package，见“未证明”）
- 改动文件：`backend/asset_core/src/application/system/conversation_adapters.rs`、`backend/asset_core/src/store/conversations/conversation_repo/adapters.rs`、`.../packages.rs`；相关测试（`conversation_adapters` / `conversation_repo` 测试模块）
- 唯一改动：启动对账写全部先做只读存在性/等价比较——`reconcile_app_conversation_adapters` 的 workbuddy 清理三条 DML 仅在存在匹配行时执行；`normalize_conversation_paths` 对 adapter/package/version 归一化结果与现值相同则跳过 upsert/update；`upsert_conversation_adapter_sqlx` 对完全相同的行直接返回零写；不改变真实变更/信任状态规则。
- 结果：fresh 稳定夹具启动的 3 条 workbuddy 清理 DML 降为 0；带受管 adapter/package/version 的稳定夹具启动不再无条件重写适配器、包与版本安装目录；有真实路径/状态变化时仍写入。
- 验证：
  - [ ] **unit**：fresh 稳定库二次启动断言 workbuddy 清理 DML=0；adapter-bearing 夹具（至少 1 managed adapter + 1 package + 1 version）二次启动对 `conversation_adapters` / `conversation_streams` / `app_extensions` / `app_extension_versions` 写语句=0 且 `adapters` 修订不变；存在 legacy workbuddy 行时仍清理；非便携路径仍被归一化；真实字段变化仍 upsert。
  - [ ] **live**：真实 `aiwc overview` 稳态 fresh 夹具 SQL trace workbuddy 清理语句 0（trunk 基线 3/次，N=5 稳定）；adapter-bearing 夹具真实 `aiwc overview` 二次启动相关 DML=0（基线在 PR 开始时用同一夹具实测记录到 PR 描述）。
  - [ ] **perf**：指标=稳态适配器相关写语句数（fresh 夹具 workbuddy 清理 + adapter-bearing 夹具全部 adapter/package/version 写语句）；探针=SQLx debug trace + 两套隔离夹具；trunk 基线=fresh 夹具 3/次（已测）、adapter-bearing 夹具待 PR 开始前实测（要求先记录）；失败阈值=任一稳态适配器相关写语句 >0。
- 验证命令：`cargo nextest run -p asset_core`、`cargo clippy -p asset_core --all-targets -- -D warnings`、`pnpm verify:changed`、`python3 .workbuddy/219/verify_baseline.py --aiwc target/debug/aiwc`
- Windows 快轨：PR 阶段否（未命中敏感路径）；主干 push 触发。
- 备注：PR-07 与 PR-09 都改 `conversation_repo/adapters.rs`，因此 PR-09 排在 PR-07 后。

---

### PR-08（阶段 3 · Refactoring）共享 `begin_immediate_with_retry` 重试辅助抽取

- [ ] 依赖：无（`trunk` 切出）
- 改动文件：`backend/asset_core/src/store/retry.rs`（新共享模块或 `store/database.rs` 内公开辅助）、`backend/asset_core/src/store/mod.rs`、`backend/asset_core/src/store/conversations/conversation_repo/common.rs`、现有调用方 `import_advanced.rs` / `packages.rs` / `cleanup.rs` / `reproject.rs`（同一波迁移 import 并删除旧 `pub(super)` 版本，按“先迁移调用方再删旧 API”）
- 唯一改动：行为保持地把 `begin_immediate_with_retry` 与 `is_retryable_db_lock_err` 提升到 store 共享层，现有调用方全部切到新路径并删除旧重复；不改变重试次数、延迟公式、错误匹配集合与事务语义。
- 结果：`catalog/source_repo.rs` 等非 conversation 仓库也能复用同一重试辅助；现有 conversation 并发行为不变。
- 验证：
  - [ ] **unit**：先写 characterization 测试钉住重试次数/延迟/`is_retryable_db_lock_err` 匹配集合与最终错误；共享模块单测覆盖 517/code 5/非锁错误；旧路径删除无残留引用。
  - [ ] **live**：已有真实 SQLite 文件并发激活测试（12 并发 writer）继续 12/12 成功、无锁错误；`adversarial_store_m4` 相关并发用例通过。
  - [ ] **perf**：指标=并发激活 12/12 成功率与锁错误数；探针=现有并发夹具；trunk 基线=12/12 成功、0 锁错误；失败阈值=成功数 <12 或任一锁错误。
- 验证命令：`cargo nextest run -p asset_core`、`cargo clippy -p asset_core --all-targets -- -D warnings`、`pnpm verify:changed`
- Windows 快轨：PR 阶段否；主干 push 触发。

---

### PR-09（阶段 4 · Bug fix）`import.rs` 与 `adapters.rs` 读优先事务升级

- [ ] 依赖：PR-07、PR-08
- 改动文件：`backend/asset_core/src/store/conversations/conversation_repo/import.rs`（`:103` 批次事务、`:190` 末尾 prune/水位事务）、`.../adapters.rs`（仅 `:104` upsert 事务）；测试放 `conversation_repo` 单元测试或现有白名单聚合集成测试子模块
- 唯一改动：仅上述 3 处首句为读的 `pool.begin()` 替换为共享 `begin_immediate_with_retry(pool, 8)`；已过期的 `reproject.rs`、`conversation_subagent_fold.rs` 与写优先的 `adapters.rs:201/236` **不改**；不改变导入/去重/墓碑/删除逻辑。
- 结果：导入批次、缺失标记与 adapter upsert 在并发写者提交竞争下不再返回 517，锁竞争按重试策略收敛。
- 验证：
  - [ ] **unit**：并发夹具：一个写者连接反复提交，另一个调用 `import_conversation_sessions_with_control_sqlx`（多批会话）与 `upsert_conversation_adapter_sqlx` 各 100 轮，断言 0 次 517、最终数据与幂等结果一致；补充“跨写者提交窗口”回归测试（失败修复前先红）。
  - [ ] **live**：真实 SQLite 文件（无 mock）上运行同一并发 harness；至少覆盖 100 轮与多批会话，0 次 517/5；会话导入结果、墓碑跳过、同步水位与 adapter 修订推进正确。
  - [ ] **perf**：指标=517 失败次数/100 轮与 517 失败率；探针=真实文件并发 harness；trunk 基线=文档已测真实二进制并发启动 517 率 15.62%（N=192 调用、3 批范围 12.5–18.75%），且确定性读优先机制 10/10 命中；失败阈值=任意 1 次 517（目标 0/100）。
- 验证命令：`cargo nextest run -p asset_core`、`cargo clippy -p asset_core --all-targets -- -D warnings`、`pnpm verify:changed`
- Windows 快轨：PR 阶段否；主干 push 触发。

---

### PR-10（阶段 4 · Bug fix）`catalog/source_repo::upsert_source_sqlx` 读优先事务升级

- [ ] 依赖：PR-08
- 改动文件：`backend/asset_core/src/store/catalog/source_repo.rs`；测试 `store/catalog/source_repo_tests.rs`
- 唯一改动：`upsert_source_sqlx` 的 `pool.begin()` 改为共享 `begin_immediate_with_retry(pool, 8)`；保留“内容变化才推进 `asset_sources` 修订”的既有行为；`delete_source_sqlx` 写优先保持 `pool.begin()` 不动。
- 结果：并发写者下 `source add` / 更新不再出现 517；内容不变时不推进修订。
- 验证：
  - [ ] **unit**：双连接并发：外部写者高频提交，`upsert_source_sqlx` 100 轮 0 次 517；相同 source 二次写入不推进修订、不额外写业务值；真实变更推进修订；删除路径行为不变。
  - [ ] **live**：真实 SQLite 文件并发 `aiwc source add` 压测（如 8 进程并发添加不同 source，多轮）全部 exit 0、0 次 517/5，`source list` 数据正确。
  - [ ] **perf**：指标=并发 `source add` / 启动 source upsert 的 517 次数与失败率；探针=真实 `aiwc` 并发进程 + 隔离库；trunk 基线=并发 `aiwc overview` 517 率中位数 15.62%（范围 12.5–18.75%，192 次调用；其启动路径即含 `upsert_source_sqlx` 读优先事务）；失败阈值=任意 517。
- 验证命令：`cargo nextest run -p asset_core`、`cargo clippy -p asset_core --all-targets -- -D warnings`、`pnpm verify:changed`、`python3 .workbuddy/219/verify_baseline.py --aiwc target/debug/aiwc`
- Windows 快轨：PR 阶段否；主干 push 触发。

---

### PR-11（阶段 4 · Bug fix，**PR 阶段触发 Windows 快轨；人工评审/范围确认**）清单外读优先事务补遗

- [ ] 依赖：PR-08
- 改动文件：`backend/asset_core/src/store/mounting/profile_repo.rs:48`、`backend/asset_core/src/store/mounting/mount_snapshot_repo.rs:25`、`backend/asset_core/src/store/memory/memory_recall_repo/turns.rs:105,177`、`backend/asset_core/src/store/conversations/model_tag_repo.rs:42`、`backend/asset_core/src/store/icons/icon_repo.rs:156,221,284`、`backend/asset_core/src/store/conversation_turn_identity.rs:92,100`；各模块测试
- 唯一改动：上述 10 处已核实“首句为读、随后写”的 `pool.begin()` 统一替换为共享 `begin_immediate_with_retry(pool, 8)`；只做事务开启方式替换，不改业务读写语义与返回值。
- 结果：挂载快照/Profile、memory recall turn、模型标签、品牌图标、轮次身份修复在并发写者下不再出现 517；写优先事务保持原样。
- 验证：
  - [ ] **unit**：逐站点并发双连接测试（外部写者提交 + 调用方 100 轮）0 次 517；各函数原有行为测试（挂载/Profile 等价早退、memory turn 状态流转、model tag 删除重写、icon override/catalog/migration、turn identity 重写）全通过。
  - [ ] **live**：真实 SQLite 文件跑模块并发 harness 100 轮 0 次 517；挂载/Profile 相关的 Windows 路径测试在 `run_windows=true` 快轨通过。
  - [ ] **perf**：指标=各站点并发 517 次数；探针=真实文件并发 harness；trunk 基线=确定性读优先模式 10/10 命中 517（单测已在原型验证），真实二进制 517 率 15.62%；失败阈值=任意 1 次 517。
- 验证命令：`cargo nextest run -p asset_core`、`cargo clippy -p asset_core --all-targets -- -D warnings`、`pnpm verify:changed`；Windows 由 PR 快轨执行 `windows` job，可用 `gh workflow run windows-on-demand.yml -f target_crate=asset_core -f test_filter='...'` 做聚焦验证。
- Windows 快轨：**PR 阶段是**（`store/mounting/**` 命中 `mount-deployment-implementation`）。
- 人工评审：**是**。这 10 处是原 Spec 清单外由本次源码核验发现的同病事务，是否纳入 #219 需你确认；若不纳入，从计划移出并单独立项。

---

## 3. 验证命令与阶段 5 收口

- 每个 PR 提交前：`pnpm verify:changed`（按变更影响自动路由受影响 crate 的 clippy/nextest 与守卫）；只跑相关单测时仍保持 `cargo nextest run -p asset_core` / `-p cli` 与 `cargo clippy -p asset_core --all-targets -- -D warnings` / `-p cli --all-targets -- -D warnings`。
- 每个 PR 合并前必须附：unit / live / perf 三格证据（真实命令输出、耗时/语句数、基线对比）。
- 全阶段集成收口（阶段 5，poteto Shipping + Opening a PR）：
  - `pnpm guards:test`（确认未新增顶层集成测试入口、无租户字段等静态红线；新增测试只挂已白名单聚合文件或模块内 `#[cfg(test)]`）
  - `pnpm verify:changed --full`（完整相关验证；若涉及 `Cargo.toml`/锁文件变更则同时 `pnpm workspace-hack:check`，本计划不预期改依赖）
  - 重新构建真实 `target/debug/aiwc` 并跑 `python3 .workbuddy/219/verify_baseline.py --aiwc target/debug/aiwc --out .workbuddy/219/after.json`；验收期望：稳态 DML 中位数 0（DDL 允许 migrator 的 `CREATE TABLE IF NOT EXISTS` 2 条；若 PR-03..07 全落地）、converge 扫描 0、外部锁下全部只读命令 exit 0 且 `<300ms`、控制面重建 0、517 率 0（广告/启动并发场景），pending WAL/缺 `-shm` 仍 exit 0 且探针行存活。
  - 逐 PR 按 `poteto` 审查门禁：PR-02、PR-11 等用户明示放行后再合并；不把 `.workbuddy/` 临时脚本和当前无关工作区改动纳入提交。

---

## 4. 未证明项（单列）

1. **`SQLITE_READONLY_RECOVERY` 未在本地复现**：Python SQLite 3.50.4 在可写目录的 pending WAL + 缺 `-shm` 下 `mode=ro` 实际成功并读到 pending 行；只复现到只读目录下的 `SQLITE_CANTOPEN (14)`。Spec 所述 264/只读恢复错误需要在 PR-01 用真实 Rust `sqlx` 连接 + Windows 快轨验证；回退触发条件应覆盖打开/连接阶段相关错误类而非只硬编码 517/264。
2. **真实 `sqlx`（bundled SQLite / libsqlite3-sys 0.35）只读连接行为尚未用 Rust 原型验证**：当前连接矩阵用 Python sqlite3 3.50.4 测得；PR-01 必须写 Rust 级集成测试验证 `SqliteConnectOptions::read_only(true)`、`journal_mode=WAL` pragma 串、`optimize_on_close(false)`、fallback `query_only=ON` 在 macOS 与 Windows 上的实际行为。
3. **adapter-bearing 稳态写基线未测**：fresh fixture `conversation_adapters=0 / app_extensions=0`，PR-07 中 `seed_discovered_conversation_adapters` / `normalize_conversation_paths` / package-version 更新的真实稳态写量只是源码推断；PR-07 开始前必须先构造含 adapter/package/version 的隔离夹具测基线并写进 PR 描述。
4. **真实 1.6 GB 用户库的启动耗时/扫描耗时未采集**：只测了 fresh 库 `overview` 中位数 0.0595 s 与 50k 行合成 `conversation_parts` 扫描 12.57 ms（N=3）；大库上的完整启动与扫描墙钟、以及 PR-05 的实际收益需在真实/规模夹具上再测，当前数字不能外推到 1.6 GB 库。
5. **真实并发 517 的逐语句归因尚未插桩**：SQLx trace 末段与源码一致指向启动 source upsert 读优先路径，但未在并发失败进程内逐语句插桩定位；确定性机制 10/10（读优先）与 0/10（写优先）已证。
6. **PR-11 的 10 个清单外站点是本次源码核验新增**：未在真实二进制并发压测中逐一复现 517，只有模式级 10/10 机制证据与源码首句判据；纳入前需你确认范围并逐个补并发测试。
7. **路径收敛标记的外部修改/备份恢复边界**：标记只覆盖经由应用写路径归一化的数据；若外部直接 SQL 写入未归一化绝对路径或恢复的库带有匹配标记但数据被外部改写，启动会跳过扫描。该风险是否接受需在 PR-05 说明并由你确认。
8. **PR-02 边缘命令分类**：`api call`、`provider`/`account` 只读子命令、`doctor`、`completion`、`schema`、`version --check-updates`、带 `--dry-run` 的写命令的启动模式与是否允许懒初始化控制面尚未逐条产品确认；计划默认保守（写/需控制面），需你最终拍板。

## 5. 需要你放行的产品 / 偏好决定

1. **未初始化库运行只读命令的行为**：返回明确“数据库未初始化，请先启动桌面端/执行写命令”错误且不创建文件（推荐，符合零创建/只读语义），还是首次自动回落到一次完整可写 bootstrap？文案如何定？
2. **`--dry-run` 命令是否也走只读启动**：默认保守留在 Writable（推荐，避免预览逻辑意外漏掉必需初始化）；是否希望纳入后续性能优化？
3. **PR-11 是否纳入 #219**：建议纳入（同一 517 根因，独立 PR 可单独回滚）；若希望严格按原 Spec 范围，则从本计划移出并另立 issue。
4. 其余 PR 顺序、合入窗口与是否拆分 PR-07 的 workbuddy 清理/适配器归一化待你给意见。

---

**停在此处。等你明确放行后再按阶段执行。**
