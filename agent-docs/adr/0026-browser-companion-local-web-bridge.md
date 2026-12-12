# ADR-0026: 浏览器伴侣扩展与 127.0.0.1 本地网页桥接底座

- **状态**: Accepted (Wave 1 / Issue #409：#410 ~ #414)
- **日期**: 2026-12-12
- **关联 Issue**: [#409](https://github.com/util6/assetiweave/issues/409)（子单 [#410](https://github.com/util6/assetiweave/issues/410)、[#411](https://github.com/util6/assetiweave/issues/411)、[#412](https://github.com/util6/assetiweave/issues/412)、[#413](https://github.com/util6/assetiweave/issues/413)、[#414](https://github.com/util6/assetiweave/issues/414)）
- **关系说明**:
  - 遵循 [ADR-0025](./0025-declarative-plugin-enablement-and-cross-process-state-sync.md)：网页站点的启用决策以 SQLite `plugin_enablements` 为唯一声明式真相源，伴侣入库在同一事务内自增 `state_revisions`。
  - 遵循 [ADR-0017](./0017-unified-background-task-pipeline-and-dual-track-elimination.md)：网页伴侣触发同步通过 `AppService::spawn_pipeline_task` 纳管为两阶段流水线任务（`companion_dispatch` -> `companion_collect`），并通过统一 `task-updated` 广播。
  - 替代并彻底退役旧的三条桌面端网页抓取路线：受控浏览器宿主（`browser_host` / CDP `--remote-debugging-port`）、系统钥匙串 Cookie 解密（`system_browser` / `manual_credential`）与节点内嵌网页抓取 SDK（`web_plugin_v2` / `web_plugin_protocol` / `aiwc harvester`）。

---

## 1. 背景与问题 (Context)

既有的桌面端网页对话采集架构存在四项结构性不可持续问题：

1. **高脆弱与权限入侵**：读取 Chrome/Safari/Edge 系统 Cookie 触发 macOS/Windows 系统钥匙串敏感授权弹窗；手动启动受控浏览器（CDP `--remote-debugging-port`）易被站点反爬识别且无法自然维持用户主浏览器登录态。
2. **多账号槽位串流风险**：Google/Gemini 等站点在同一浏览器下存在 `/u/0..N` 多个登录槽位；旧 `Cookie` 文本采集难以低成本且确定性地将槽位变动映射到独立账号与流分区。
3. **双套运行协议维护成本**：桌面端除了要维护 Rust + Node 的本地会话适配器管线外，还要维护 `browser_host` 进程托管、`web_plugin_protocol` 长进程与 `aiwc harvester` 模板，安全依赖面（AES-GCM/CBC/PBKDF2/macOS security-framework/winreg）庞杂。
4. **静默失败与假状态**：当登录态失效或系统浏览器锁库时，旧管线需要复杂的接管态（`takeover`）、保活定时器（`keepalive`）与反复校验。

因此，Wave 1 决定把「网页端身份与数据拉取」完全留在用户日常正在使用的主浏览器内部（免上架 MV3 伴侣扩展 `extensions/web-companion/`），桌面端仅提供受严格 Origin 与令牌保护的 `127.0.0.1` 本地 HTTP 桥接底座，专注于配对管理、离线快照投影、FTS 全文检索与卡片沉淀。

---

## 2. 核心架构与数据流 (Architecture)

```text
用户日常浏览器 (Chrome/Edge/Arc/Firefox MV3, chrome.storage.local 持久化配对令牌)
  └── extensions/web-companion/ (无 content_scripts，零 AI 站点 DOM 注入)
        │  1. 带凭据后台请求 (credentials: "include") 拉取站点 API（如 Gemini /u/0..N batchexecute）
        │  2. 归一化 sessions/turns/parts + 增量水位 cursor
        ▼  仅访问 http://127.0.0.1:<port>（默认 47329）
AssetIWeave 桌面端 LocalWebBridge (axum on 127.0.0.1:<port>)
  ├── POST /v1/hello             (公开探活，返回 server_id / protocol_version / paired)
  ├── POST /v1/pair              (8 位随机一次性配对码交换，锁定扩展 Origin 与生成仅返一次的 Bearer Token)
  ├── POST /v1/ext/poll          (wait 25s 长轮询 / immediate，下发 enabled_sites/disabled_accounts/cursors + 同步任务)
  ├── POST /v1/ext/ingest        (校验站点启用与账号状态 -> 合并本地快照 -> 经 Adapter 离线投影入库 + 推 cursor)
  └── POST /v1/ext/task/result   (结算伴侣采集任务)
        │
        ▼
AppService / SQLite / Tantivy FTS
  - web_companion_pairings (仅存 token SHA-256 摘要，永不落盘 Cookie 文件)
  - accounts (auth_type = 'companion_bridge') + web_sync_account_configs + conversation_streams
  - web_record_sessions / web_record_turns / web_record_parts / search_conversation_records
  - 同事务推进 state_revisions (Accounts + Conversations) -> state-invalidated 驱动 UI 无感刷新
```

---

## 3. 决策与边界 (Decisions & Invariants)

### 3.1 零网页注入与静态防回流红线
- **严禁 DOM/页面脚本注入**：`extensions/web-companion/manifest.json` 严禁声明 `content_scripts`、`web_accessible_resources` 或 `scripting` 权限。扩展仅使用 `alarms`、`storage`、`tabs` 及最小 `host_permissions`（站点 API 与 `http://127.0.0.1/*`）。
- **静态架构守卫**：`scripts/check-plugin-architecture-guards.mjs` 新增双规则永久门禁：
  1. `no-legacy-web-capture-regression`：禁止在生产 Rust/TS/JS 及 `builtin-assets/adapters/` 中重新引入 `--remote-debugging-port`、`web_plugin_protocol` 或 `harvester.json`。
  2. `no-companion-ai-content-scripts`：强制校验伴侣扩展清单不含 `content_scripts`、`web_accessible_resources` 与 `scripting`。

### 3.2 `127.0.0.1` 桥接安全模型
- **仅环回绑定**：HTTP 服务仅监听 `127.0.0.1:<port>`（端口允许配置且校验 `>= 1024`，修改设置即时热重绑监听并重建扩展调度器，无需重启应用）。
- **一次性 8 位配对码 + 仅哈希存储**：桌面端按需生成短时有效 8 位大写字母数字配对码（一次性使用，防重放）；交换后的明文 Bearer Token 仅在 `/v1/pair` 响应返回一次，服务端数据库 `web_companion_pairings` **仅保存 `token_sha256` 摘要**，即使 SQLite 被读取也不会泄露有效凭证。
- **Origin 严格锁定**：`/v1/pair` 与所有 `/v1/ext/*` 端点校验请求头 `Origin` 必须是 `chrome-extension://...` 或 `moz-extension://...`；且每个已配对实例将令牌与 `locked_origin` 强绑定，异源重放统一返回 `403 Forbidden`。
- **多浏览器实例支持**：同一本机的 Chrome、Edge、Firefox 或多个独立 Profile 可分别配对并持有多行 `web_companion_pairings`，互不覆盖且支持按 `instance_id` 单独吊销。
- **零本地 Cookie/Profile 落盘**：`companion_bridge` 账号不写 `credentials/` 文件、不创建 `web-profiles/` 目录；升级迁移（`20261210000001_local_web_bridge.sql` 与一次性启动清理 `legacy_web_capture_cleanup_v1`）在保留全部历史会话与带真实邮箱旧账号的前提下，清理旧 Web Cookie 文件、孤立浏览器目录及空壳账号。

### 3.3 与 ADR-0025 / ADR-0017 的协同约束
- **插件启用守卫**：`/v1/ext/poll` 的 `enabled_sites` 实时查询 `plugin_enablements`；`/v1/ext/ingest` 入口严格校验目标站点已启用，未启用则返回 `409 plugin_disabled`，绝不允许绕过用户启用声明自动建号。
- **账号停用 fail-closed**：被用户在 UI 停用（`accounts.status == Disabled`）的账号在 `/v1/ext/poll` 的 `disabled_accounts` 清单下发，扩展跳过拉取；即便收到 `ingest` 请求亦强制拒绝（`409 account_disabled`），永不自动重新启用。
- **同事务修订推进**：单次 `ingest` 落盘会话与 `conversation_streams.config_json.web_sync_cursor` 水位的同时，在同一 SQLite 事务内推进 `StateDomain::Accounts` 与 `StateDomain::Conversations`，经由 `StateInvalidationBridge` 触发前端局部精确刷新；伴侣断连与在线数量由 `bridge_status_updated` / 任务事件统一收敛，不私造第二套持久化表。
- **离线重投边界**：`aiwc conversation sync --adapter <web-site>` 仅基于已入库加密隔离目录外的本地缓存快照（`web-sources`）执行适配器离线重投；彻底移除受控浏览器/抓包触发。

### 3.4 Wave 2 多站点扩展约定
后续新增网页站点（如 `chatgpt-web`、`qwen-web`）必须遵循同一契约：
1. 站点桌面端包（`builtin-assets/adapters/<site>/`）仅包含 `conversation-adapter.json`（含声明式 `card_kinds` 如 `reasoning` 过程卡片与 `site_url`）及纯离线投影 `adapter.js`；
2. 在线账号发现、槽位强绑定（如按账户邮箱 rebind）与水位截断分页全部实现为 `extensions/web-companion/src/drivers/<site>/` 下的独立 `SiteDriver`，向后兼容同一 `SyncConfig` / `NormalizedConversationSession` 协议；
3. 每个站点进入 Wave 2 前必须补齐端到端真实 `dist/background.js -> LocalWebBridge -> FTS` 集成用例并通过全部离线与真机门禁。

---

## 4. 后果与影响 (Consequences)
- **正面收益**：卸载全部 AES/CBC/PBKDF2/plist/macOS Keychain/Winreg 加密依赖与受控浏览器进程栈（`cargo-deny` 清洁通过）；系统零权限弹窗；Gemini `/u/0..N` 多账号自动发现并严格隔离；工作区 UI 收敛为单一浏览器伴侣配对流且同步支持一级「账号 -> 网页同步账号」与「对话记录」双入口。
- **权衡代价**：用户首次使用网页同步需要在常用浏览器加载免上架 `extensions/web-companion/dist` 并完成一次 8 位配对码输入；离线状态仅能重投已拉取到本地的快照，实时增量拉取依赖配对浏览器至少处于打开状态。
