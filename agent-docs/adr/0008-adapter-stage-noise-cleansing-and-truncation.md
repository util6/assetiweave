# 0008: 适配器阶段前置数据降噪与命令输出裁剪策略

> 状态：已接受
> 决策日期：2026-08-09
> 决策证据：`76805340`, `72312fca`, `177074a7`
> 记录日期：2026-08-25

## 背景

在长时间的真实编码会话中，AI Agent 会频繁执行大量纯读取类命令（如 `cat` 大型源码文件、`find /`、`which` 探测、编译输出海量日志等），并伴随大量的 ANSI 终端转义序列。

如果原样存储这些无意义的原始终端输出，会导致：
1. 本地 SQLite 数据库体积急剧膨胀至数百兆甚至数 G，数据库性能急剧恶化。
2. FTS5 全文搜索索引被无价值的编译日志和重复源码占满，导致检索准确率断崖式下跌。
3. 后续 Memory 提炼与 AI 检索时耗尽 Token。

## 决策

1. **降噪前置至 Adapter 解析管道**：数据过滤与降噪的责任前移至外部适配器归一化阶段，严禁将未清洗的原始终端流写入 Core 存储。
2. **纯读取命令输出过滤**：对于 `cat`、`head` 等单纯读取文件内容的命令，丢弃其大体积 stdout 内容，仅保留命令文本与执行状态，防止源码在数据库中多副本膨胀。
3. **终端转义序列与 ANSI 清洗**：由 Adapter 负责去除 ANSI 控制符、转义光标代码和终端包装层。
4. **结构化 Diff 与结论提取**：对产生文件变更的命令，优先提取精简的结构化 Diff 片段；对长回答进行合理的保护性截断（Truncation），并在必要时提供完整查看通道。

## 备选方案

### 入库后再做异步清理（Post-processing Cleansing）

- 缺点：大体积日志已经写入了 WAL 和 FTS 索引，磁盘膨胀无法自动回缩；且入库过程本身消耗大量 I/O。
- 结论：否决。

## 后果

- SQLite 数据库体积下降 80% 以上，FTS 全文搜索索引质量与响应速度显著提升。
- 上层 AI 在检索历史记录时获得的均是高度浓缩、高信息密度的自包含结论。

## 2026-12-27 修订：取消整会话 384 KiB 配额并统一单 Part 分级安全阀

在多代适配器与 Zstd 分层存储演进后，原有 `MAX_SESSION_TEXT_CHARS = 384 * 1024` 整会话字符总预算会导致长会话前序/后序回答、推理与上下文互相争抢甚至被静默截空，且仅有 `antigravity` / `codex` 两家各自维护了一份重复实现。

本次修订将文本裁剪规则统一收口至 `builtin-assets/adapters/common/payload-policy/text-budget.mjs`（`PAYLOAD_POLICY_VERSION = 17`），并接入全部 6 个本地适配器（`antigravity`、`claude-code`、`codebuddy`、`codex`、`opencode`、`zcode`）：

1. **移除整会话 384 KiB 总配额**：不同轮次与不同 Part 之间不再互相挤压。
2. **统一单 Part 四层安全阀**：
   - `answer` / `user`：1 MiB 极端安全阀；
   - `secondary`（`reasoning` / `plan` / `code` / `skill`）：512 KiB 安全阀；
   - `envelope`（`prompt_envelope` / `protocol_frame`）：64 KiB 安全阀；
   - `standard`（工具 / 结果输出）：先经低信号智能行压缩至 24 KiB（跳过 `diff`、`file_change`、`plan`、`skill`、`envelope`、`ambient`），再以 96 KiB 兜底。
3. **不重复触发清洗**：`applyTextBudgets` 不再在末尾二次调用 `normalizeSessionPayload`，确保 `compactAmbientActions` 顺序不被破坏。
4. **同步修复关联协议与清洗陷阱**：`inferOutcome` 不再将含显式错误标记或行首 FS/CLI 报错的 `read`/`search` 误判为成功并抹除报错文本；`extractLocation` 仅解析显式行号范围；多行/超长/摘要类 `harness` 协议帧改用 `renderer: "accordion"` 且不再混入轻量 `ambient` 折叠条。
