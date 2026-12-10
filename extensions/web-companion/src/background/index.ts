/**
 * @file index.ts — MV3 service worker 入口（只做装配，不含业务逻辑）。
 */

import { createController } from "@/background/controller";
import { getBrowser } from "@/shared/browser";
import type { PopupRequest } from "@/shared/messages";

const browser = getBrowser();
const controller = createController({ browser, fetchImpl: fetch });

browser.runtime.onMessage.addListener((message, _sender, sendResponse) => {
  void controller
    .handleMessage(message as PopupRequest)
    .then(sendResponse)
    .catch((error: unknown) => sendResponse({ ok: false, message: String(error) }));
  return true;
});

void controller.bootstrap();
