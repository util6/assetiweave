/**
 * @file 从已解析轮次反推项目工作目录
 */

export function inferProjectPathFromTurns(turns) {
  for (const turn of turns) {
    for (const part of turn.parts) {
      if (part.cwd?.trim()) return part.cwd.trim();
    }
  }
  return null;
}
