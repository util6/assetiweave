import { createWebDriver } from "../../wrappers/web/wrapper.mjs";

const web = createWebDriver({ adapterId: "chatgpt-web" });

export const { probe, listSessions, readSession } = web;
