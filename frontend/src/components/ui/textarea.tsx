import * as React from "react";

import { cn } from "@/lib/utils";
import { controlRecipe } from "../../theme/recipes";

const Textarea = React.forwardRef<
  HTMLTextAreaElement,
  React.ComponentProps<"textarea">
>(({ className, ...props }, ref) => {
  return (
    <textarea
      className={cn(
        controlRecipe({ variant: "textarea" }),
        "flex w-full resize-y focus:border-primary-strong/65",
        className,
      )}
      ref={ref}
      {...props}
    />
  );
});
Textarea.displayName = "Textarea";

export { Textarea };
