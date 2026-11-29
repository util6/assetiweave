import { useCallback, useEffect, useMemo, useState } from "react";

export interface ConversationSearchFilterValues {
  adapterId: string | null;
  cardKinds: string[];
  includePrompts: boolean;
  semanticRoles: string[];
}

export interface UseConversationSearchDraftFiltersOptions {
  committedAdapterId?: string | null;
  committedCardKinds: string[];
  committedIncludesPrompts: boolean;
  committedSemanticRoles: string[];
  onAdapterChange?: (adapterId: string | null) => void;
  onApplyFilters?: (filters: ConversationSearchFilterValues) => void;
  onCardKindToggle?: (kind: string) => void;
  onPromptToggle?: () => void;
  onResetFilters?: () => void;
  onSemanticRoleToggle?: (role: string) => void;
  open?: boolean;
}

function areSetsEqual(a: readonly string[], b: readonly string[]): boolean {
  if (a.length !== b.length) return false;
  const setA = new Set(a);
  return b.every((item) => setA.has(item));
}

export function useConversationSearchDraftFilters({
  committedAdapterId = null,
  committedCardKinds,
  committedIncludesPrompts,
  committedSemanticRoles,
  onAdapterChange,
  onApplyFilters,
  onCardKindToggle,
  onPromptToggle,
  onResetFilters,
  onSemanticRoleToggle,
  open = true,
}: UseConversationSearchDraftFiltersOptions) {
  const [draftAdapterId, setDraftAdapterId] = useState<string | null>(
    committedAdapterId ?? null,
  );
  const [draftCardKinds, setDraftCardKinds] =
    useState<string[]>(committedCardKinds);
  const [draftSemanticRoles, setDraftSemanticRoles] = useState<string[]>(
    committedSemanticRoles,
  );
  const [draftIncludesPrompts, setDraftIncludesPrompts] = useState<boolean>(
    committedIncludesPrompts,
  );

  // Synchronize draft state when committed props change or dialog opens
  useEffect(() => {
    if (open) {
      setDraftAdapterId(committedAdapterId ?? null);
      setDraftCardKinds(committedCardKinds);
      setDraftSemanticRoles(committedSemanticRoles);
      setDraftIncludesPrompts(committedIncludesPrompts);
    }
  }, [
    open,
    committedAdapterId,
    committedCardKinds,
    committedSemanticRoles,
    committedIncludesPrompts,
  ]);

  const handleDraftAdapterChange = useCallback((id: string | null) => {
    setDraftAdapterId(id);
  }, []);

  const handleDraftCardKindToggle = useCallback((kind: string) => {
    setDraftCardKinds((prev) =>
      prev.includes(kind) ? prev.filter((k) => k !== kind) : [...prev, kind],
    );
  }, []);

  const handleDraftSemanticRoleToggle = useCallback((role: string) => {
    setDraftSemanticRoles((prev) =>
      prev.includes(role) ? prev.filter((r) => r !== role) : [...prev, role],
    );
  }, []);

  const handleDraftPromptToggle = useCallback(() => {
    setDraftIncludesPrompts((prev) => !prev);
  }, []);

  const handleDraftReset = useCallback(() => {
    setDraftAdapterId(null);
    setDraftCardKinds([]);
    setDraftSemanticRoles([]);
    setDraftIncludesPrompts(true);
  }, []);

  const handleDiscardDraft = useCallback(() => {
    setDraftAdapterId(committedAdapterId ?? null);
    setDraftCardKinds(committedCardKinds);
    setDraftSemanticRoles(committedSemanticRoles);
    setDraftIncludesPrompts(committedIncludesPrompts);
  }, [
    committedAdapterId,
    committedCardKinds,
    committedSemanticRoles,
    committedIncludesPrompts,
  ]);

  // Compute pending differences between draft and committed state
  const hasPendingFilterChanges = useMemo(() => {
    if (draftAdapterId !== (committedAdapterId ?? null)) return true;
    if (draftIncludesPrompts !== committedIncludesPrompts) return true;
    if (!areSetsEqual(draftCardKinds, committedCardKinds)) return true;
    if (!areSetsEqual(draftSemanticRoles, committedSemanticRoles)) return true;
    return false;
  }, [
    draftAdapterId,
    committedAdapterId,
    draftIncludesPrompts,
    committedIncludesPrompts,
    draftCardKinds,
    committedCardKinds,
    draftSemanticRoles,
    committedSemanticRoles,
  ]);

  const pendingChangeCount = useMemo(() => {
    let count = 0;
    if (draftAdapterId !== (committedAdapterId ?? null)) count += 1;
    if (draftIncludesPrompts !== committedIncludesPrompts) count += 1;
    const addedKinds = draftCardKinds.filter(
      (k) => !committedCardKinds.includes(k),
    );
    const removedKinds = committedCardKinds.filter(
      (k) => !draftCardKinds.includes(k),
    );
    count += addedKinds.length + removedKinds.length;
    const addedRoles = draftSemanticRoles.filter(
      (r) => !committedSemanticRoles.includes(r),
    );
    const removedRoles = committedSemanticRoles.filter(
      (r) => !draftSemanticRoles.includes(r),
    );
    count += addedRoles.length + removedRoles.length;
    return count;
  }, [
    draftAdapterId,
    committedAdapterId,
    draftIncludesPrompts,
    committedIncludesPrompts,
    draftCardKinds,
    committedCardKinds,
    draftSemanticRoles,
    committedSemanticRoles,
  ]);

  const applyDraftFilters = useCallback(() => {
    const nextFilters: ConversationSearchFilterValues = {
      adapterId: draftAdapterId,
      cardKinds: draftCardKinds,
      includePrompts: draftIncludesPrompts,
      semanticRoles: draftSemanticRoles,
    };

    if (onApplyFilters) {
      onApplyFilters(nextFilters);
    } else {
      // Fallback compatibility for discrete legacy callbacks
      if (draftAdapterId !== (committedAdapterId ?? null)) {
        onAdapterChange?.(draftAdapterId);
      }
      if (draftIncludesPrompts !== committedIncludesPrompts) {
        onPromptToggle?.();
      }
      for (const kind of draftCardKinds) {
        if (!committedCardKinds.includes(kind)) {
          onCardKindToggle?.(kind);
        }
      }
      for (const kind of committedCardKinds) {
        if (!draftCardKinds.includes(kind)) {
          onCardKindToggle?.(kind);
        }
      }
      for (const role of draftSemanticRoles) {
        if (!committedSemanticRoles.includes(role)) {
          onSemanticRoleToggle?.(role);
        }
      }
      for (const role of committedSemanticRoles) {
        if (!draftSemanticRoles.includes(role)) {
          onSemanticRoleToggle?.(role);
        }
      }
    }
  }, [
    draftAdapterId,
    draftCardKinds,
    draftIncludesPrompts,
    draftSemanticRoles,
    onApplyFilters,
    committedAdapterId,
    committedIncludesPrompts,
    committedCardKinds,
    committedSemanticRoles,
    onAdapterChange,
    onPromptToggle,
    onCardKindToggle,
    onSemanticRoleToggle,
  ]);

  const isDraftAnyFilterActive =
    Boolean(draftAdapterId) ||
    draftCardKinds.length > 0 ||
    draftSemanticRoles.length > 0 ||
    !draftIncludesPrompts;

  const isDraftAllSelected =
    draftIncludesPrompts &&
    draftCardKinds.length === 0 &&
    draftSemanticRoles.length === 0 &&
    !draftAdapterId;

  return {
    applyDraftFilters,
    draftAdapterId,
    draftCardKinds,
    draftIncludesPrompts,
    draftSemanticRoles,
    handleDiscardDraft,
    handleDraftAdapterChange,
    handleDraftCardKindToggle,
    handleDraftPromptToggle,
    handleDraftReset,
    handleDraftSemanticRoleToggle,
    hasPendingFilterChanges,
    isDraftAllSelected,
    isDraftAnyFilterActive,
    pendingChangeCount,
  };
}
