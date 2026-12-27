import { createWebDriver } from "../../wrappers/web/wrapper.mjs";

const web = createWebDriver({ adapterId: "qwen-web" });

export const { probe, listSessions, readSession } = web;
