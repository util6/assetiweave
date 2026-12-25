import { useState } from "react";

export function useExpandedAssets() {
  const [expandedIds, setExpandedIds] = useState<Set<string>>(new Set());

  function toggleAsset(id: string) {
    setExpandedIds((current) => {
      if (current.has(id)) {
        return new Set();
      }
      return new Set([id]);
    });
  }

  function focusAsset(id: string) {
    setExpandedIds(new Set([id]));
  }

  return { expandedIds, focusAsset, toggleAsset };
}
