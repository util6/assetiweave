import fs from "node:fs";
import path from "node:path";
import process from "node:process";

/**
 * 关注线：越过这条线不算违规，但应优先评估拆分，并在评审中说明理由。
 */
export const SOFT_LINE_LIMIT = 500;

/**
 * 硬上限：越过这条线必须先拆分出子业务模块，门禁直接失败。
 */
export const MAX_LINES = 1000;

/**
 * 统计文件行数。以换行符结尾时不额外计一行，兼容 CRLF 与缺失尾部换行。
 */
export function countLines(content) {
  if (content.length === 0) return 0;
  const normalized = content.endsWith("\r\n")
    ? content.slice(0, -2)
    : content.endsWith("\n")
      ? content.slice(0, -1)
      : content;
  return normalized.length === 0 ? 0 : normalized.split(/\r?\n/).length;
}

/**
 * 通用行限扫描入口：遍历多个扫描根，按「软线提示 + 硬限失败」分类。
 *
 * 传入 `baseline`（`{ 相对路径: 允许的最大行数 }`）即切换为棘轮模式：
 * 已登记文件以基线行数为硬上限，只允许持平或下降；未登记文件仍以 `maxLimit` 为上限。
 *
 * @param {object} options
 * @param {string} [options.root] 输出相对路径的基准目录，默认当前工作目录。
 * @param {string[]} options.scanRoots 待扫描的绝对目录列表。
 * @param {(directory: string) => string[]} options.collectFiles 收集目录下候选文件。
 * @param {(file: string) => boolean} [options.isExcluded] 过滤测试等非业务文件。
 * @param {Record<string, number>} [options.baseline] 棘轮基线。
 * @param {number} [options.softLimit] 默认 {@link SOFT_LINE_LIMIT}。
 * @param {number} [options.maxLimit] 默认 {@link MAX_LINES}。
 * @returns {{
 *   scannedCount: number,
 *   overLimit: Array<{file: string, lineCount: number, limit: number, baseline?: number}>,
 *   overSoftLimit: Array<{file: string, lineCount: number, limit: number, baseline?: number}>,
 * }}
 */
export function scanLineLimits({
  root = process.cwd(),
  scanRoots,
  collectFiles,
  isExcluded = () => false,
  baseline = {},
  softLimit = SOFT_LINE_LIMIT,
  maxLimit = MAX_LINES,
}) {
  const overLimit = [];
  const overSoftLimit = [];
  let scannedCount = 0;

  for (const directory of scanRoots) {
    for (const file of collectFiles(directory)) {
      if (isExcluded(file)) continue;
      const relPath = path.relative(root, file).replace(/\\/g, "/");
      const recordedBaseline = baseline[relPath];
      const limit = recordedBaseline ?? maxLimit;
      scannedCount += 1;
      const lineCount = countLines(fs.readFileSync(file, "utf8"));
      const item = { file: relPath, lineCount, limit, baseline: recordedBaseline };
      if (lineCount > limit) overLimit.push(item);
      else if (lineCount > softLimit) overSoftLimit.push(item);
    }
  }

  return { scannedCount, overLimit, overSoftLimit };
}
