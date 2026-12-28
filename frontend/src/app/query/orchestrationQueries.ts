/**
 * Query key factories for AI orchestration runs and gates (ADR-0031 T07).
 */
export const orchestrationKeys = {
  root: () => ["orchestration"] as const,
  runs: () => ["orchestration", "runs"] as const,
  runDetail: (id: string) => ["orchestration", "runs", id] as const,
  gates: () => ["orchestration", "gates"] as const,
};
