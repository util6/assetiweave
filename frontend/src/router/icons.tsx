import {
  Archive,
  Boxes,
  Brain,
  Command,
  Cpu,
  FileCode2,
  FileText,
  Gauge,
  Grid3X3,
  Layers3,
  Navigation,
  Plug,
  Rocket,
  Settings,
  ShieldCheck,
  Sparkles,
  ListTodo,
  Users,
} from "lucide-react";
import type { NavigationIcon } from "./types";

const iconRegistry = {
  archive: Archive,
  boxes: Boxes,
  brain: Brain,
  command: Command,
  cpu: Cpu,
  "file-code": FileCode2,
  "file-text": FileText,
  gauge: Gauge,
  grid: Grid3X3,
  layers: Layers3,
  navigation: Navigation,
  plug: Plug,
  rocket: Rocket,
  settings: Settings,
  shield: ShieldCheck,
  sparkles: Sparkles,
  tasks: ListTodo,
  users: Users,
} satisfies Record<NavigationIcon, typeof Archive>;

export function MenuIcon({
  name,
  size = 19,
}: {
  name: NavigationIcon;
  size?: number;
}) {
  const Icon = iconRegistry[name];
  return <Icon size={size} />;
}
