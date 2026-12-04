import type { ReactNode } from "react";
import type { i18n as I18nInstance } from "i18next";
import { QueryClientProvider } from "@tanstack/react-query";
import { createAppQueryClient } from "./query/queryClient";
import { QueryScopeProvider } from "./query/QueryScopeProvider";
import { I18nProvider } from "../i18n/I18nProvider";
import { I18nEffects } from "../i18n/I18nEffects";
import { SettingsEffects } from "../store/settings/SettingsEffects";
import { ConversationSyncProvider } from "./backgroundTasks/ConversationSyncProvider";
import { AiExecutionTaskProvider } from "./backgroundTasks/AiExecutionTaskProvider";
import { AgentLifecycleTaskProvider } from "./backgroundTasks/AgentLifecycleTaskProvider";
import { SearchIndexProvider } from "./backgroundTasks/SearchIndexProvider";
import { SkillBackupProvider } from "./backgroundTasks/SkillBackupProvider";
import { MemoryTaskProvider } from "./backgroundTasks/MemoryTaskProvider";
import { AppUpdateProvider } from "./updates/AppUpdateProvider";
import { ConversationCardKindRegistryProvider } from "../components/conversations/ConversationCardKindRegistry";
import { CatalogTaskProvider } from "./backgroundTasks/CatalogTaskProvider";
import { ConversationDataMaintenanceProvider } from "./backgroundTasks/ConversationDataMaintenanceProvider";
import { ConversationSearchProvider } from "./backgroundTasks/ConversationSearchProvider";
import { TaskCenterProvider } from "./backgroundTasks/TaskCenterProvider";
import { TooltipProvider } from "../components/ui/tooltip";
import { GlobalNativeTitleBridge } from "../components/ui/NativeTitleBridge";
import { StateInvalidationBridge } from "./state/StateInvalidationBridge";

const appQueryClient = createAppQueryClient();

export interface AppProvidersProps {
  children: ReactNode;
  i18n?: I18nInstance;
}

export function AppProviders({ children, i18n }: AppProvidersProps) {
  return (
    <QueryClientProvider client={appQueryClient}>
      <QueryScopeProvider>
        <I18nProvider i18n={i18n}>
          <TooltipProvider delayDuration={300} skipDelayDuration={150}>
            <GlobalNativeTitleBridge />
            <StateInvalidationBridge />
            <I18nEffects />
            <SettingsEffects />
            <ConversationCardKindRegistryProvider>
              <ConversationSyncProvider>
                <ConversationDataMaintenanceProvider>
                  <AiExecutionTaskProvider>
                    <AgentLifecycleTaskProvider>
                      <MemoryTaskProvider>
                        <SkillBackupProvider>
                          <CatalogTaskProvider>
                            <TaskCenterProvider>
                              <ConversationSearchProvider>
                                <AppUpdateProvider>
                                  <SearchIndexProvider />
                                  {children}
                                </AppUpdateProvider>
                              </ConversationSearchProvider>
                            </TaskCenterProvider>
                          </CatalogTaskProvider>
                        </SkillBackupProvider>
                      </MemoryTaskProvider>
                    </AgentLifecycleTaskProvider>
                  </AiExecutionTaskProvider>
                </ConversationDataMaintenanceProvider>
              </ConversationSyncProvider>
            </ConversationCardKindRegistryProvider>
          </TooltipProvider>
        </I18nProvider>
      </QueryScopeProvider>
    </QueryClientProvider>
  );
}
