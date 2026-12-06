import { Bot, Code2, Cpu, Terminal, Zap, type LucideIcon } from "lucide-react";

export type AgentConnectionState =
  | "checking"
  | "available"
  | "failed"
  | "not-installed"
  | "not-tested";

export interface AgentPresentationItem {
  id: string;
  name: string;
  command: string;
  protocol: string;
  description: string;
  icon: LucideIcon;
}

const agentPresentationMetadata: Record<
  string,
  { name: string; icon: LucideIcon }
> = {
  opencode: { name: "OpenCode", icon: Bot },
  gemini: { name: "Gemini CLI", icon: Zap },
  kiro: { name: "Kiro", icon: Code2 },
  antigravity: { name: "Antigravity", icon: Zap },
  claude: { name: "Claude Code", icon: Cpu },
  codex: { name: "Codex CLI", icon: Terminal },
  hermes: { name: "Hermes", icon: Bot },
  pi: { name: "Pi", icon: Code2 },
  qoder: { name: "Qoder", icon: Cpu },
  codebuddy: { name: "CodeBuddy", icon: Code2 },
};

const fallbackIds = [
  "opencode",
  "gemini",
  "kiro",
  "antigravity",
  "claude",
  "codex",
  "hermes",
  "pi",
  "qoder",
  "codebuddy",
] as const;

export const fallbackAgentPresentationItems: AgentPresentationItem[] =
  fallbackIds.map((id) => ({
    id,
    name: agentPresentationMetadata[id].name,
    command: "managed runtime",
    protocol: "ACP",
    description: agentPresentationMetadata[id].name,
    icon: agentPresentationMetadata[id].icon,
  }));

export function findAgentPresentation(
  agentId: string,
): AgentPresentationItem | undefined {
  return fallbackAgentPresentationItems.find((item) => item.id === agentId);
}
