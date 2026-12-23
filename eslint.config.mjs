import path from "node:path";
import { readFileSync } from "node:fs";
import js from "@eslint/js";
import tseslint from "typescript-eslint";
import reactHooks from "eslint-plugin-react-hooks";
import eslintConfigPrettier from "eslint-config-prettier";

const nativeTitleBaseline = JSON.parse(
  readFileSync(
    new URL("./scripts/native-title-baseline.json", import.meta.url),
    "utf8",
  ),
);

const roundedCornerBaseline = JSON.parse(
  readFileSync(
    new URL("./scripts/rounded-corner-baseline.json", import.meta.url),
    "utf8",
  ),
);

const HARD_CORNER_PATTERN = /\brounded-(?:sm|md)\b/g;

function createNoHardCornersRule(baselineCounts) {
  return {
    meta: {
      type: "problem",
      docs: {
        description:
          "Forbid new rounded-sm/rounded-md hard-corner classes under AssetIWeave UI (ratcheted per file).",
      },
      schema: [],
    },
    create(context) {
      const hits = [];

      function inspectText(node, rawText) {
        if (typeof rawText !== "string") return;
        HARD_CORNER_PATTERN.lastIndex = 0;
        let match;
        while ((match = HARD_CORNER_PATTERN.exec(rawText)) !== null) {
          hits.push({ node, token: match[0] });
        }
      }

      function isTrackedContext(node) {
        let current = node.parent;
        while (current) {
          if (
            current.type === "JSXAttribute" &&
            current.name?.type === "JSXIdentifier" &&
            /^(?:className|.*ClassName)$/.test(current.name.name)
          ) {
            return true;
          }
          if (
            current.type === "CallExpression" &&
            current.callee?.type === "Identifier" &&
            /^(?:cn|clsx|cva)$/.test(current.callee.name)
          ) {
            return true;
          }
          if (
            current.type === "JSXOpeningElement" ||
            current.type === "FunctionDeclaration" ||
            current.type === "ArrowFunctionExpression" ||
            current.type === "Program"
          ) {
            return false;
          }
          current = current.parent;
        }
        return false;
      }

      return {
        Literal(node) {
          if (typeof node.value === "string" && isTrackedContext(node)) {
            inspectText(node, node.value);
          }
        },
        TemplateElement(node) {
          if (isTrackedContext(node)) {
            inspectText(node, node.value?.raw);
          }
        },
        "Program:exit"() {
          if (hits.length === 0) return;
          const relPath = path
            .relative(context.cwd, context.filename)
            .split(path.sep)
            .join("/");
          const allowed = Object.hasOwn(baselineCounts, relPath)
            ? Number(baselineCounts[relPath])
            : 0;
          if (hits.length <= allowed) return;
          for (const hit of hits.slice(allowed)) {
            context.report({
              node: hit.node,
              message: `Hard corner class \`rounded-sm\`/\`rounded-md\` (found \`${hit.token}\`) is forbidden by AssetIWeave UI (AGENTS.md §1/§4). Use \`rounded-xl\`/\`rounded-2xl\` for cards/buttons/controls or \`rounded-full\` for badges/pills instead.`,
            });
          }
        },
      };
    },
  };
}

const assetiweaveEslintPlugin = {
  rules: {
    "no-hard-corners": createNoHardCornersRule(roundedCornerBaseline.counts ?? {}),
  },
};

const isArchitectureOnly = process.env.ESLINT_ARCHITECTURE_ONLY === "1";

const baseConfig = [
  {
    ignores: [
      "dist/**",
      "build/**",
      "target/**",
      "cli/**",
      "desktop/**",
      "backend/**",
      "src-tauri/**",
      "coverage/**",
      "node_modules/**",
      "agent-docs/**",
      "docs/**",
      "scripts/**",
    ],
  },
];

const generalConfig = isArchitectureOnly
  ? [tseslint.configs.base]
  : [
      js.configs.recommended,
      ...tseslint.configs.recommended,
      {
        files: ["frontend/src/**/*.{ts,tsx}"],
        plugins: {
          "react-hooks": reactHooks,
        },
        rules: {
          "react-hooks/rules-of-hooks": "error",
          "react-hooks/exhaustive-deps": "warn",
          "@typescript-eslint/no-explicit-any": "off",
          "@typescript-eslint/no-unused-vars": [
            "warn",
            {
              argsIgnorePattern: "^_",
              varsIgnorePattern: "^_",
              caughtErrorsIgnorePattern: "^_",
            },
          ],
          "@typescript-eslint/no-empty-object-type": "off",
          "no-control-regex": "off",
          "preserve-caught-error": "off",
          "no-useless-assignment": "off",
          "no-useless-escape": "warn",
        },
      },
    ];

const tauriDynamicImportSyntaxRule = {
  selector: "ImportExpression[source.value=/^@tauri-apps\\/(api|plugin-)/]",
  message:
    "Dynamic imports of Tauri runtime APIs are restricted to frontend/src/services/**. Use a service method instead.",
};

const rawTruncationPattern = String.raw`\b(?:truncate|text-ellipsis|line-clamp-[123])\b`;
const rawTruncationMessage =
  "Raw truncation classes (`truncate`, `text-ellipsis`, `line-clamp-1..3`) are forbidden outside TruncatedText/UI primitives. Use <TruncatedText> from `@/components/foundation/TruncatedText` instead.";

const rawTruncationSyntaxRules = [
  {
    selector: `JSXAttribute[name.name=/^(?:className|.*ClassName)$/] Literal[value=/${rawTruncationPattern}/]`,
    message: rawTruncationMessage,
  },
  {
    selector: `JSXAttribute[name.name=/^(?:className|.*ClassName)$/] TemplateElement[value.raw=/${rawTruncationPattern}/]`,
    message: rawTruncationMessage,
  },
  {
    selector: `CallExpression[callee.name=/^(?:cn|clsx|cva)$/] Literal[value=/${rawTruncationPattern}/]`,
    message: rawTruncationMessage,
  },
  {
    selector: `CallExpression[callee.name=/^(?:cn|clsx|cva)$/] TemplateElement[value.raw=/${rawTruncationPattern}/]`,
    message: rawTruncationMessage,
  },
];

const rawTruncationIgnores = [
  "frontend/src/components/foundation/TruncatedText.tsx",
  "frontend/src/components/ui/**",
  "frontend/src/**/*.test.{ts,tsx}",
];

const rawNativeTitleRule = {
  selector: nativeTitleBaseline.selector,
  message:
    "New raw HTML/control `title=` attributes are forbidden (existing ones are handled globally by GlobalNativeTitleBridge). Use <Tooltip> (with `aria-label` on icon controls) or <TruncatedText> instead.",
};

const legacyNativeTitleFiles = Object.keys(nativeTitleBaseline.counts);
const rawNativeTitleIgnores = [
  "frontend/src/components/ui/**",
  "frontend/src/**/*.test.{ts,tsx}",
  "frontend/src/**/__fixtures__/**",
  ...legacyNativeTitleFiles,
];

const architectureRulesConfig = [
  {
    files: ["frontend/src/**/*.{ts,tsx,js,mjs}"],
    ignores: ["frontend/src/services/**"],
    rules: {
      "no-restricted-imports": [
        "error",
        {
          patterns: [
            {
              group: [
                "@tauri-apps/api/core",
                "@tauri-apps/api/event",
                "@tauri-apps/api/window",
                "@tauri-apps/api/app",
                "@tauri-apps/plugin-*",
              ],
              message:
                "Direct runtime calls to Tauri are restricted to frontend/src/services/**. Use a service method instead.",
              allowTypeImports: true,
            },
          ],
        },
      ],
      "no-restricted-syntax": ["error", tauriDynamicImportSyntaxRule],
    },
  },
  // Non-service TypeScript/TSX modules: enforce Tauri + truncation + new-native-title rules cleanly without overwriting.
  {
    files: ["frontend/src/**/*.{ts,tsx}"],
    ignores: [
      "frontend/src/services/**",
      ...rawTruncationIgnores,
      ...rawNativeTitleIgnores,
    ],
    rules: {
      "no-restricted-syntax": [
        "error",
        tauriDynamicImportSyntaxRule,
        ...rawTruncationSyntaxRules,
        rawNativeTitleRule,
      ],
    },
  },
  // Non-service legacy native-title files: preserve Tauri + truncation enforcement (title= ratcheted via architectureBoundaries.test.ts).
  {
    files: legacyNativeTitleFiles,
    ignores: ["frontend/src/services/**", ...rawTruncationIgnores],
    rules: {
      "no-restricted-syntax": [
        "error",
        tauriDynamicImportSyntaxRule,
        ...rawTruncationSyntaxRules,
      ],
    },
  },
  // TruncatedText.tsx is allowed to use truncation classes, still enforces Tauri + new-native-title rules.
  {
    files: ["frontend/src/components/foundation/TruncatedText.tsx"],
    rules: {
      "no-restricted-syntax": [
        "error",
        tauriDynamicImportSyntaxRule,
        rawNativeTitleRule,
      ],
    },
  },
  // Services modules: exempt from Tauri runtime import rule, enforce truncation + new-native-title rules.
  {
    files: ["frontend/src/services/**/*.{ts,tsx}"],
    ignores: [...rawTruncationIgnores, ...rawNativeTitleIgnores],
    rules: {
      "no-restricted-syntax": [
        "error",
        ...rawTruncationSyntaxRules,
        rawNativeTitleRule,
      ],
    },
  },
  // Design-system ratchet: prevent new rounded-sm / rounded-md hard corners in production UI code.
  {
    files: ["frontend/src/**/*.{ts,tsx}"],
    ignores: [
      "frontend/src/**/*.test.{ts,tsx}",
      "frontend/src/**/*.spec.{ts,tsx}",
      "frontend/src/**/__fixtures__/**",
    ],
    plugins: {
      assetiweave: assetiweaveEslintPlugin,
    },
    rules: {
      "assetiweave/no-hard-corners": "error",
    },
  },
];

const prettierConfig = isArchitectureOnly ? [] : [eslintConfigPrettier];

export default tseslint.config(
  ...baseConfig,
  ...generalConfig,
  ...architectureRulesConfig,
  ...prettierConfig,
);
