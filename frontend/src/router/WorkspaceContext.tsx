import { createContext, useContext } from "react";
import type { TurnJumpRequest } from "../app/turnJump";
import type { CatalogController } from "../hooks/catalog/useCatalogController";
import type { SettingsPanelId } from "../store/settings/settingsSchema";
import type { MemoryNavigationTarget } from "../types/memory";

export interface WorkspaceContextValue {
  catalog: CatalogController;
  activeSubNavId: string;
  onManualOpen: () => void;
  onOpenSettings: (panel?: SettingsPanelId) => void;
  jumpToTurn: (request: TurnJumpRequest) => void;
  handleMemoryNavigation: (target: MemoryNavigationTarget) => void;
  navigateToWorkspaceRoute: (
    target: {
      headerTabId: string;
      subNavId?: string;
    },
    options?: { preserveTurnJump?: boolean },
  ) => void;
  focusSkillInCatalog?: (skillId: string) => void;
  openSkillInvocations?: (skillId: string) => void;
}

export const WorkspaceContext = createContext<WorkspaceContextValue | null>(
  null,
);

export function useOptionalWorkspaceContext(): WorkspaceContextValue | null {
  return useContext(WorkspaceContext);
}

export function useWorkspaceContext(): WorkspaceContextValue {
  const context = useContext(WorkspaceContext);
  if (!context) {
    throw new Error(
      "useWorkspaceContext must be used within a WorkspaceContext.Provider",
    );
  }
  return context;
}
