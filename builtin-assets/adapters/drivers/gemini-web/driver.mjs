import { createWebDriver } from "../../wrappers/web/wrapper.mjs";

const web = createWebDriver({ adapterId: "gemini-web" });

export const { probe, listSessions, readSession } = web;
