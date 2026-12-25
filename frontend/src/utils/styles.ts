import { badgeRecipe } from "../theme/recipes";
import type { AssetKind } from "../types";

export function kindBadgeClass(kind: AssetKind) {
  const tone =
    kind === "skill"
      ? "primary"
      : kind === "rule"
        ? "conflict"
        : kind === "agent"
          ? "create"
          : "neutral";
  return badgeRecipe({ tone });
}

export function planActionClass(actionType: string) {
  const tone =
    actionType === "create"
      ? "create"
      : actionType === "update"
        ? "update"
        : actionType === "conflict"
          ? "conflict"
          : actionType === "remove"
            ? "remove"
            : "neutral";
  return `${badgeRecipe({ tone })} justify-center uppercase`;
}
