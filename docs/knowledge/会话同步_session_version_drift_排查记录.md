# 会话同步 `[session_version_drift]` 排查与经验记录

> **记录日期**：2026-11-19  
> **状态**：已定位原因（暂不修改代码，归档为已知机制现象与后续优化参考）  
> **关联模块**：`backend/asset_core/src/infrastructure/conversations/readers.rs`、`builtin-assets/adapters/antigravity/adapter.mjs`

---

## 一、 问题现象

执行会话增量同步时，任务中心在 `adapter:antigravity:sync` 阶段报错：

```text
[session_version_drift]
阶段: adapter:antigravity:sync
session content no longer matches the discovered version (expected 1358587:1795074285535.9849, got 1362796:1795074297605.9255)
```

---

## 二、 定位与原因分析

### 1. 直接触发原因：活跃会话在同步窗口内持续写入

在 `builtin-assets/adapters/antigravity/adapter.mjs` 中，`sessionVersionToken` 的计算方式为 `${st.size}:${st.mtimeMs}`。对照报错中的两个版本令牌：

- **发现阶段 (`list_sessions`)**：`1358587:1795074285535.9849`
- **读取阶段 (`read_session`)**：`1362796:1795074297605.9255`

两者间隔约 **12.07 秒**，同一会话文件体积增加了 **4,209 字节**。这说明在同步任务扫描完并排队读取该会话期间，对应的 Antigravity 会话（例如当前正在进行的对话或后台子代理）仍在向 `transcript_full.jsonl`（或 `.db`）持续追加内容。

### 2. 代码链路放大了该现象

1. **发现与读取的串行时间窗较长**
   - `backend/asset_core/src/infrastructure/conversations/readers.rs` 中的 `read_source_sessions_with_progress_listener` 先执行 `discover()` 拿到全部会话描述符与 `version_token`，再在 `for descriptor in active` 循环中逐个串行拉起子进程执行 `read_session`。
   - 当本轮需要同步的活跃会话较多时，排在后面的会话从“发现”到“真正读取”之间的时间差会被拉长到数秒甚至十余秒，极易撞上正在运行的会话写入。

2. **存在 `retryable: true` 标记，但全链路无自动重试**
   - `readers.rs` 的 `resolve_read_result` 在检测到 `source_fingerprint != descriptor.version_token` 时，构造了 `error_code = "session_version_drift"` 且 `retryable: true` 的 `SessionSyncFailure`（注释语义为“读取期间被改写即失败重试”）。
   - 但实际上 `readers.rs`、`conversation_sync_support.rs` 与 `conversation_sync_pipeline.rs` 均未对该单条会话执行原地退避重读，而是直接写入 `session_failures`、清空该会话版本指纹（`record_conversation_session_failure_sqlx`），并把同步阶段标记为 `PartialSuccess` 或 `Failed`。

3. **Antigravity 适配器缺少读取前后一致性校验，且指纹采样时机滞后**
   - 同仓的 `claude-code`、`codex`、`codebuddy` 适配器均实现了 `readStableFile`，在读取文件前后各校验一次版本令牌以防止撕裂读（torn read）。
   - `builtin-assets/adapters/antigravity/adapter.mjs` 中的 `readTranscriptSteps` 直接调用 `readFileSync`，且 `buildSessionTree` / `parseSessionsFromTarget` 均在完成文件读取、轮次解析及子代理递归之后才调用 `sessionVersionToken` 生成 `source_fingerprint`。同时 `buildSessionTree` 还会重新调用 `findTranscriptFile(conversationDir)`，在并发写入场景下进一步增加了版本跳变风险。

---

## 三、 临时应对与后续优化方向

### 临时应对（运维 / 使用侧）
- 该错误具有自愈性：同步失败时系统已经清空了该会话的落库版本指纹。等待正在运行的对话回合结束（文件停止写入）后重新触发一次同步，即可正常补齐。

### 后续工程改进方向（如未来需要彻底消除该报错）
1. **适配器侧防撕裂读**：为 `antigravity/adapter.mjs` 补齐 `readStableFile`（读前与读后取同一 `sessionVersionToken`，不一致时在适配器内短间隔重试 2~3 次），且优先沿用 `read_session` 传入的 `source_locator`，避免重新扫描切换目标文件。
2. **核心侧单会话原地重试**：在 `readers.rs` 遇到 `session_version_drift` 时，对单条会话做有限次短退避重试（并用最新返回的 `source_fingerprint` 刷新基准再重读校验），而不是直接上报整批任务失败。
3. **缩窄同步窗口**：将 `readers.rs` 中对 `active` 会话的串行 `read_session` 调整为有界并发，缩短“发现 → 读取”的时间窗口。
