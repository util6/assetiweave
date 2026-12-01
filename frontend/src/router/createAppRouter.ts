import { createMemoryHistory, createRouter } from "@tanstack/react-router";
import { routeTree, type AppRouterContext } from "./routeTree";

export function createAppRouter(
  initialPath = "/skills/overview",
  context: AppRouterContext = {},
) {
  const history = createMemoryHistory({ initialEntries: [initialPath] });
  return createRouter({
    routeTree,
    history,
    context,
  });
}

export type AppRouterInstance = ReturnType<typeof createAppRouter>;
