import { useRef, useState } from "react";

export interface AssetFocusRequest {
  id: string;
  seq: number;
}

export function useExpandedAssets() {
  const [expandedIds, setExpandedIds] = useState<Set<string>>(new Set());
  const [focusRequest, setFocusRequest] = useState<AssetFocusRequest | null>(
    null,
  );
  const focusSeqRef = useRef(0);

  function toggleAsset(id: string) {
    setExpandedIds((current) => {
      if (current.has(id)) {
        return new Set();
      }
      return new Set([id]);
    });
  }

  function focusAsset(id: string) {
    focusSeqRef.current += 1;
    setExpandedIds(new Set([id]));
    setFocusRequest({ id, seq: focusSeqRef.current });
  }

  return { expandedIds, focusAsset, focusRequest, toggleAsset };
}
