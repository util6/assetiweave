#!/usr/bin/env node
"use strict";

const { projectCommandParts, SHELL_PROJECTOR_VERSION } = require("./shell-projector.cjs");

import("./web-adapter-runtime.mjs")
  .then(({ runWebAdapter }) => runWebAdapter({
    adapterId: "chatgpt-web",
    projectCommandParts,
    shellProjectorVersion: SHELL_PROJECTOR_VERSION,
  }))
  .catch((error) => {
    process.stdout.write(`${JSON.stringify({ type: "error", message: error?.message || String(error) })}\n`);
    process.exit(0);
  });
