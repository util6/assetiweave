#!/usr/bin/env node

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { scanCrossPlatformGuards } from "./check-cross-platform-guards.mjs";

const SCRIPT = path.join(import.meta.dirname, "check-cross-platform-guards.mjs");
const REPO_ROOT = path.resolve(import.meta.dirname, "..");

const VALID_GITATTRIBUTES = [
  "* text=auto eol=lf",
  "*.md text eol=lf",
  "*.json text eol=lf",
  "*.mjs text eol=lf",
  "*.js text eol=lf",
  "*.ts text eol=lf",
  "*.tsx text eol=lf",
  "*.rs text eol=lf",
  "*.sql text eol=lf",
  "*.toml text eol=lf",
  "*.yaml text eol=lf",
  "*.yml text eol=lf",
  "*.css text eol=lf",
  "*.html text eol=lf",
  "*.svg text eol=lf",
  "*.sh text eol=lf",
  "*.ps1 text eol=lf",
  "*.nsh text eol=lf",
  "",
].join("\n");

const VALID_MAIN_RS = [
  '#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]',
  "",
  "fn main() {}",
  "",
].join("\n");

const VALID_TAURI_CONF = {
  productName: "AssetIWeave",
  version: "0.7.0",
  app: {
    windows: [
      {
        title: "AssetIWeave",
        width: 1280,
        height: 820,
        minWidth: 1024,
        minHeight: 720,
      },
    ],
  },
};

const VALID_TAURI_WINDOWS_CONF = {
  app: {
    windows: [
      {
        title: "AssetIWeave",
        width: 1280,
        height: 820,
        minWidth: 1024,
        minHeight: 720,
        decorations: false,
      },
    ],
  },
};

function writeFixtureFile(root, relPath, content) {
  const full = path.join(root, relPath);
  fs.mkdirSync(path.dirname(full), { recursive: true });
  fs.writeFileSync(full, content, "utf8");
}

function createValidFixture(root) {
  writeFixtureFile(root, ".gitattributes", VALID_GITATTRIBUTES);
  writeFixtureFile(root, "desktop/src/main.rs", VALID_MAIN_RS);
  writeFixtureFile(
    root,
    "desktop/tauri.conf.json",
    `${JSON.stringify(VALID_TAURI_CONF, null, 2)}\n`,
  );
  writeFixtureFile(
    root,
    "desktop/tauri.windows.conf.json",
    `${JSON.stringify(VALID_TAURI_WINDOWS_CONF, null, 2)}\n`,
  );
  writeFixtureFile(
    root,
    "builtin-assets/skills/demo/SKILL.md",
    "---\nname: demo\n---\n# Demo\n",
  );
}

function withFixtureRepo(fn) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "assetiweave-cross-platform-guard-"));
  try {
    createValidFixture(root);
    fn(root);
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
}

function rulesOf(result) {
  return result.violations.map((violation) => violation.rule);
}

function formatViolations(result) {
  return result.violations.map((violation) => `[${violation.rule}] ${violation.message}`).join("\n");
}

test("real repository passes every cross-platform static guard", () => {
  const result = scanCrossPlatformGuards(REPO_ROOT);
  assert.deepEqual(
    result.violations,
    [],
    `expected zero cross-platform guard violations, got:\n${formatViolations(result)}`,
  );
  assert.ok(result.scannedFiles > 0, "expected guard to scan repository files");
});

test("a clean synthetic fixture passes", () => {
  withFixtureRepo((root) => {
    const result = scanCrossPlatformGuards(root);
    assert.deepEqual(result.violations, [], formatViolations(result));
  });
});

test("removing or downgrading the Windows GUI subsystem attribute fails", () => {
  withFixtureRepo((root) => {
    writeFixtureFile(root, "desktop/src/main.rs", "fn main() {}\n");
    let result = scanCrossPlatformGuards(root);
    assert.ok(
      result.violations.some(
        (violation) =>
          violation.rule === "desktop-windows-subsystem" &&
          violation.file === "desktop/src/main.rs",
      ),
      formatViolations(result),
    );

    writeFixtureFile(
      root,
      "desktop/src/main.rs",
      '#[cfg_attr(not(debug_assertions), windows_subsystem = "windows")]\nfn main() {}\n',
    );
    result = scanCrossPlatformGuards(root);
    assert.ok(
      rulesOf(result).includes("desktop-windows-subsystem"),
      `outer attribute without #! must fail:\n${formatViolations(result)}`,
    );

    writeFixtureFile(
      root,
      "desktop/src/main.rs",
      '#![cfg_attr(not(debug_assertions), windows_subsystem = "console")]\nfn main() {}\n',
    );
    result = scanCrossPlatformGuards(root);
    assert.ok(rulesOf(result).includes("desktop-windows-subsystem"), formatViolations(result));
  });
});

test("bare script execution fails while explicit interpreter invocation passes", () => {
  withFixtureRepo((root) => {
    writeFixtureFile(
      root,
      "desktop/src/bad_script.rs",
      'fn run() { let _ = std::process::Command::new("scripts/deploy.sh"); }\n',
    );
    writeFixtureFile(
      root,
      "backend/asset_core/src/bad_binding.rs",
      [
        "fn run(root: &std::path::Path) {",
        '    let runner = root.join("adapters/demo/adapter.mjs");',
        "    let _ = tokio::process::Command::new(&runner);",
        "}",
        "",
      ].join("\n"),
    );
    writeFixtureFile(
      root,
      "builtin-assets/adapters/demo/bad_spawn.mjs",
      'import { spawnSync } from "node:child_process";\nspawnSync("./adapter.mjs", []);\n',
    );
    writeFixtureFile(
      root,
      "builtin-assets/adapters/demo/bad_binding.mjs",
      [
        'import { execFileSync } from "node:child_process";',
        'const script = new URL("./helper.py", import.meta.url).pathname;',
        "execFileSync(script, []);",
        "",
      ].join("\n"),
    );

    let result = scanCrossPlatformGuards(root);
    const hits = result.violations.filter(
      (violation) => violation.rule === "bare-script-execution",
    );
    assert.equal(hits.length, 4, formatViolations(result));

    // Valid explicit interpreter/runtime invocations must not be flagged.
    fs.rmSync(path.join(root, "desktop/src/bad_script.rs"));
    fs.rmSync(path.join(root, "backend/asset_core/src/bad_binding.rs"));
    fs.rmSync(path.join(root, "builtin-assets/adapters/demo/bad_spawn.mjs"));
    fs.rmSync(path.join(root, "builtin-assets/adapters/demo/bad_binding.mjs"));
    writeFixtureFile(
      root,
      "desktop/src/good.rs",
      [
        "// Do not call Command::new(\"scripts/example.py\") directly.",
        "/* Command::new(\"scripts/block_comment.sh\") */",
        "fn run() {",
        '    let _ = std::process::Command::new("node").arg("adapter.mjs");',
        '    let _ = std::process::Command::new("powershell");',
        '    let _ = std::process::Command::new("sqlite3");',
        "}",
        "",
      ].join("\n"),
    );
    writeFixtureFile(
      root,
      "backend/asset_core/src/sample_tests.rs",
      'fn test_only() { let _ = std::process::Command::new("scripts/fixture.py"); }\n',
    );
    writeFixtureFile(
      root,
      "builtin-assets/adapters/demo/good.mjs",
      [
        'import { spawnSync } from "node:child_process";',
        'const adapterPath = new URL("./adapter.mjs", import.meta.url).pathname;',
        "spawnSync(process.execPath, [adapterPath], { encoding: \"utf8\" });",
        'spawnSync("node", [adapterPath]);',
        'spawnSync("sqlite3", ["-json", "db.sqlite", "select 1"]);',
        "",
      ].join("\n"),
    );
    result = scanCrossPlatformGuards(root);
    assert.deepEqual(
      result.violations.filter((violation) => violation.rule === "bare-script-execution"),
      [],
      formatViolations(result),
    );
  });
});

test("CRLF or lone CR in protected assets fails while ignored/binary files are skipped", () => {
  withFixtureRepo((root) => {
    writeFixtureFile(
      root,
      "builtin-assets/skills/demo/SKILL.md",
      "line one\r\nline two\r\n",
    );
    writeFixtureFile(root, "scripts/critical-tool.mjs", "const a = 1;\rconst b = 2;\n");
    // Ignored build outputs and binary assets may legitimately contain CR bytes.
    writeFixtureFile(root, "node_modules/pkg/readme.md", "ignored\r\n");
    writeFixtureFile(root, "builtin-assets/assets/icon.png", "MZ\r\nbinary\r\n");

    const result = scanCrossPlatformGuards(root);
    const hits = result.violations.filter((violation) => violation.rule === "line-endings");
    assert.equal(hits.length, 2, formatViolations(result));
    assert.deepEqual(
      hits.map((violation) => violation.file).sort(),
      ["builtin-assets/skills/demo/SKILL.md", "scripts/critical-tool.mjs"],
    );
    assert.ok(hits.some((violation) => violation.message.includes("CRLF")));
    assert.ok(hits.some((violation) => violation.message.includes("lone CR")));
  });
});

test("missing or weakened .gitattributes LF policy fails", () => {
  withFixtureRepo((root) => {
    writeFixtureFile(root, ".gitattributes", "*.md text eol=lf\n");
    let result = scanCrossPlatformGuards(root);
    let hits = result.violations.filter(
      (violation) => violation.rule === "line-ending-policy",
    );
    assert.ok(hits.some((violation) => violation.message.includes("* text=auto eol=lf")));
    assert.ok(hits.some((violation) => violation.message.includes("*.json")));

    writeFixtureFile(root, ".gitattributes", `${VALID_GITATTRIBUTES}*.sh text eol=crlf\n`);
    result = scanCrossPlatformGuards(root);
    hits = result.violations.filter((violation) => violation.rule === "line-ending-policy");
    assert.ok(hits.some((violation) => violation.message.includes("eol=crlf")), formatViolations(result));

    fs.rmSync(path.join(root, ".gitattributes"));
    result = scanCrossPlatformGuards(root);
    assert.ok(
      result.violations.some(
        (violation) =>
          violation.rule === "line-ending-policy" && violation.message.includes(".gitattributes"),
      ),
      formatViolations(result),
    );
  });
});

test("damaged, deleted, or mismatched platform window config fields fail", () => {
  withFixtureRepo((root) => {
    const decorated = structuredClone(VALID_TAURI_WINDOWS_CONF);
    decorated.app.windows[0].decorations = true;
    writeFixtureFile(
      root,
      "desktop/tauri.windows.conf.json",
      `${JSON.stringify(decorated, null, 2)}\n`,
    );
    let result = scanCrossPlatformGuards(root);
    assert.ok(
      result.violations.some(
        (violation) =>
          violation.rule === "platform-window-configs" &&
          violation.message.includes("decorations"),
      ),
      formatViolations(result),
    );

    const missingField = structuredClone(VALID_TAURI_WINDOWS_CONF);
    delete missingField.app.windows[0].decorations;
    writeFixtureFile(
      root,
      "desktop/tauri.windows.conf.json",
      `${JSON.stringify(missingField, null, 2)}\n`,
    );
    result = scanCrossPlatformGuards(root);
    assert.ok(
      result.violations.some((violation) => violation.message.includes("decorations")),
      formatViolations(result),
    );

    const mismatched = structuredClone(VALID_TAURI_WINDOWS_CONF);
    mismatched.app.windows[0].height = 900;
    writeFixtureFile(
      root,
      "desktop/tauri.windows.conf.json",
      `${JSON.stringify(mismatched, null, 2)}\n`,
    );
    result = scanCrossPlatformGuards(root);
    assert.ok(
      result.violations.some(
        (violation) =>
          violation.rule === "platform-window-configs" &&
          violation.message.includes("height"),
      ),
      formatViolations(result),
    );

    const damagedBase = structuredClone(VALID_TAURI_CONF);
    delete damagedBase.app.windows[0].minHeight;
    damagedBase.app.windows[0].minWidth = 2000;
    writeFixtureFile(
      root,
      "desktop/tauri.conf.json",
      `${JSON.stringify(damagedBase, null, 2)}\n`,
    );
    writeFixtureFile(
      root,
      "desktop/tauri.windows.conf.json",
      `${JSON.stringify(VALID_TAURI_WINDOWS_CONF, null, 2)}\n`,
    );
    result = scanCrossPlatformGuards(root);
    const hits = result.violations.filter(
      (violation) => violation.rule === "platform-window-configs",
    );
    assert.ok(hits.some((violation) => violation.message.includes("minHeight")), formatViolations(result));
    assert.ok(hits.some((violation) => violation.message.includes("minWidth")), formatViolations(result));
  });
});

test("guard CLI exits 0 on the real repo and 1 on a broken fixture", () => {
  const realRun = spawnSync(process.execPath, [SCRIPT], {
    cwd: REPO_ROOT,
    encoding: "utf8",
  });
  assert.equal(
    realRun.status,
    0,
    `guard CLI must exit 0 on real repo\nstdout:\n${realRun.stdout}\nstderr:\n${realRun.stderr}`,
  );
  assert.match(realRun.stdout, /跨平台静态守卫通过/);

  withFixtureRepo((root) => {
    fs.rmSync(path.join(root, "desktop/src/main.rs"));
    const brokenRun = spawnSync(process.execPath, [SCRIPT, root], {
      cwd: REPO_ROOT,
      encoding: "utf8",
    });
    assert.equal(brokenRun.status, 1, `guard CLI must exit 1 on broken fixture\n${brokenRun.stdout}`);
    assert.match(brokenRun.stderr, /desktop-windows-subsystem/);
  });
});

test("rejects CRLF line endings in .nsh files and validates NSIS installerHooks", () => {
  withFixtureRepo((root) => {
    const winConf = {
      ...VALID_TAURI_WINDOWS_CONF,
      bundle: {
        windows: {
          nsis: {
            installMode: "currentUser",
            installerHooks: "./windows/nsis/installer-hooks.nsh",
          },
        },
      },
    };
    writeFixtureFile(
      root,
      "desktop/tauri.windows.conf.json",
      `${JSON.stringify(winConf, null, 2)}\n`,
    );
    let result = scanCrossPlatformGuards(root);
    assert.ok(
      result.violations.some((v) => v.rule === "platform-window-configs" && v.message.includes("missing file")),
      formatViolations(result),
    );

    writeFixtureFile(
      root,
      "desktop/windows/nsis/installer-hooks.nsh",
      "!macro NSIS_HOOK_POSTINSTALL\r\n!macroend\r\n!macro NSIS_HOOK_POSTUNINSTALL\r\n!macroend\r\n",
    );
    result = scanCrossPlatformGuards(root);
    assert.ok(
      result.violations.some((v) => v.rule === "line-endings" && v.file.endsWith(".nsh")),
      formatViolations(result),
    );

    writeFixtureFile(
      root,
      "desktop/windows/nsis/installer-hooks.nsh",
      "!macro NSIS_HOOK_POSTINSTALL\n!macroend\n!macro NSIS_HOOK_POSTUNINSTALL\n!macroend\n",
    );
    result = scanCrossPlatformGuards(root);
    assert.deepEqual(result.violations, [], formatViolations(result));
  });
});

test("failure proof: rejects CRLF in .ps1 and bash 4+ / syntax errors in scripts/*.sh (#572)", () => {
  withFixtureRepo((root) => {
    writeFixtureFile(root, "scripts/bad-installer.ps1", "Write-Host 'hi'\r\n");
    writeFixtureFile(
      root,
      "scripts/bad-bash4.sh",
      "#!/bin/sh\ndeclare -A table\necho \"${var,,}\"\n",
    );
    writeFixtureFile(
      root,
      "scripts/bad-syntax.sh",
      "#!/bin/sh\nif [ 1 -eq 1 ]; then echo oops\n",
    );
    writeFixtureFile(
      root,
      "scripts/git-hooks/pre-commit",
      "#!/bin/sh\r\ndeclare -A hook_map\r\n",
    );

    const result = scanCrossPlatformGuards(root);
    assert.ok(
      result.violations.some((v) => v.rule === "line-endings" && v.file === "scripts/bad-installer.ps1"),
      formatViolations(result),
    );
    assert.ok(
      result.violations.some((v) => v.rule === "line-endings" && v.file === "scripts/git-hooks/pre-commit"),
      formatViolations(result),
    );
    assert.ok(
      result.violations.some(
        (v) => v.rule === "shell-script-portability" && v.file === "scripts/git-hooks/pre-commit",
      ),
      formatViolations(result),
    );
    const bash4Hits = result.violations.filter(
      (v) => v.rule === "shell-script-portability" && v.file === "scripts/bad-bash4.sh",
    );
    assert.equal(bash4Hits.length, 2, formatViolations(result));
    if (process.platform !== "win32") {
      assert.ok(
        result.violations.some(
          (v) => v.rule === "shell-script-portability" && v.file === "scripts/bad-syntax.sh",
        ),
        formatViolations(result),
      );
    }
  });
});
