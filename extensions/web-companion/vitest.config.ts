import path from "node:path";
import { defineConfig } from "vitest/config";

const extensionRoot = __dirname;

export default defineConfig({
  root: extensionRoot,
  resolve: {
    alias: {
      "@": path.resolve(extensionRoot, "./src"),
    },
  },
  test: {
    include: ["tests/**/*.test.ts"],
    environment: "node",
    pool: "forks",
    maxWorkers: 2,
  },
});
