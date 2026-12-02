import type { TaskView } from "../../types/taskCenter";

/**
 * 网页账号流水线的任务 kind（后端 `TaskKind` 采用 PascalCase）。
 * 任务中心、查询失效注册表与页面接管判定共用这一份常量，避免同一批字符串在多处维护。
 */
export const WEB_ACCOUNT_TASK_KINDS = [
  "WebAccountSync",
  "WebAccountLogin",
  "WebAccountVerify",
] as const;

/**
 * 网页账号任务的后端分类键（`TaskKind::default_category_string()` 的真实取值）。
 * 除上面三种 kind 外还覆盖导入与保活，保证这些任务同样触发账号缓存失效。
 */
export const WEB_ACCOUNT_TASK_CATEGORIES = [
  "account/web_sync",
  "account/web_login",
  "account/web_verify",
  "account/web_import",
  "account/web_keepalive",
] as const;

const WEB_ACCOUNT_TASK_KIND_SET = new Set<string>(
  WEB_ACCOUNT_TASK_KINDS.map((kind) => kind.toLowerCase()),
);

/** 分类键统一 `account/web_*` 前缀；大小写与前后空白都做归一。 */
export function isWebAccountTaskCategory(
  category: string | null | undefined,
): boolean {
  const normalized = (category ?? "").trim().toLowerCase();
  return normalized.startsWith("account/web_");
}

export function isWebAccountTask(task: TaskView): boolean {
  const kind = (task.kind ?? "").trim().toLowerCase();
  if (WEB_ACCOUNT_TASK_KIND_SET.has(kind)) {
    return true;
  }
  return isWebAccountTaskCategory(task.category);
}
