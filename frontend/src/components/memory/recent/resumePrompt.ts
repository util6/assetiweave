import type { RecentTreeNodeView } from "../../../types/memory";
import { parseNodeAnchor } from "./recentModel";

export interface BuildNodeResumePromptInput {
  node: RecentTreeNodeView;
  projectTitle?: string | null;
  projectPath?: string | null;
  topicName?: string | null;
  locale: "zh" | "en";
}

function cleanText(value: string | null | undefined): string | null {
  const trimmed = value?.trim();
  return trimmed ? trimmed : null;
}

export function resolveSessionShortId(
  node: Pick<RecentTreeNodeView, "id" | "sourceSessionId">,
): string | null {
  const parsed = parseNodeAnchor(node.id);
  if (parsed?.shortId) {
    return parsed.shortId;
  }
  const rawSessionId = cleanText(node.sourceSessionId);
  if (!rawSessionId) {
    return null;
  }
  const stripped = rawSessionId.startsWith("conversation-session-")
    ? rawSessionId.slice("conversation-session-".length)
    : rawSessionId;
  if (/^[0-9a-f]{13,}$/i.test(stripped)) {
    return stripped.slice(0, 8);
  }
  return stripped;
}

function formatProjectLine(
  projectTitle: string | null,
  projectPath: string | null,
): string | null {
  if (projectTitle && projectPath) {
    return `${projectTitle} (${projectPath})`;
  }
  return projectTitle ?? projectPath ?? null;
}

function formatAnchorLabel(
  node: RecentTreeNodeView,
  shortId: string | null,
): string {
  const parsed = parseNodeAnchor(node.id);
  if (parsed) {
    return node.id;
  }
  if (shortId && node.turnIndex != null) {
    return `${shortId}#T${node.turnIndex}`;
  }
  return shortId ?? node.id;
}

export function buildNodeResumePrompt({
  node,
  projectTitle,
  projectPath,
  topicName,
  locale,
}: BuildNodeResumePromptInput): string {
  const isZh = locale === "zh";
  const projectLine = formatProjectLine(
    cleanText(projectTitle),
    cleanText(projectPath),
  );
  const topic = cleanText(topicName);
  const summary = cleanText(node.summary) ?? node.id;
  const context = cleanText(node.context);
  const whyPending = cleanText(node.todo?.whyPending);
  const nextStep = cleanText(node.todo?.nextStep);
  const shortId = resolveSessionShortId(node);
  const anchorLabel = formatAnchorLabel(node, shortId);

  const lines: string[] = [
    isZh
      ? "请先核对当前代码仓库的最新状态（分支、相关文件与测试），确认下面这条悬空任务是否仍然需要继续，再给出行动或直接推进："
      : "Please check the current state of the repository first (branch, relevant files, and tests) to verify whether this pending task still needs to be done, then recommend or continue the next step:",
    "",
  ];

  if (projectLine) {
    lines.push(isZh ? `- 项目：${projectLine}` : `- Project: ${projectLine}`);
  }
  if (topic) {
    lines.push(isZh ? `- 主题：${topic}` : `- Topic: ${topic}`);
  }
  lines.push(isZh ? `- 任务：${summary}` : `- Task: ${summary}`);
  if (context) {
    lines.push(isZh ? `- 前因：${context}` : `- Context: ${context}`);
  }
  if (whyPending) {
    lines.push(
      isZh ? `- 搁置原因：${whyPending}` : `- Why paused: ${whyPending}`,
    );
  }
  if (nextStep) {
    lines.push(
      isZh ? `- 建议下一步：${nextStep}` : `- Suggested next step: ${nextStep}`,
    );
  }

  lines.push(
    isZh
      ? `- 原对话锚点：\`${anchorLabel}\``
      : `- Original session anchor: \`${anchorLabel}\``,
  );

  if (shortId) {
    const command = `aiwc conversation outline ${shortId} --layer outline`;
    lines.push(
      isZh
        ? `- 如需回看原对话脉络，可先执行：\`${command}\``
        : `- To review the original conversation outline first, run: \`${command}\``,
    );
  }

  return lines.join("\n");
}
