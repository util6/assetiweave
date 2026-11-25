/** 从 Turn 列表中扫描并推断项目根目录 CWD */
export function inferProjectPath(turns) {
  for (const turn of turns) {
    for (const part of turn.parts) {
      if (part.cwd?.trim()) return part.cwd;
    }
  }
  return null;
}
