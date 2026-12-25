import * as React from "react";
import { type VariantProps } from "class-variance-authority";

import { cn } from "@/lib/utils";
import { badgeRecipe } from "../../theme/recipes";

export interface BadgeProps
  extends
    React.HTMLAttributes<HTMLSpanElement>,
    VariantProps<typeof badgeRecipe> {}

const Badge = React.forwardRef<HTMLSpanElement, BadgeProps>(
  ({ className, emphasis, size, tone, ...props }, ref) => (
    <span
      className={cn(badgeRecipe({ emphasis, size, tone }), className)}
      data-badge-size={size ?? "xs"}
      ref={ref}
      {...props}
    />
  ),
);
Badge.displayName = "Badge";

export { Badge };
