import { getBrowser } from "@/shared/browser";
import type { PopupReply, PopupRequest } from "@/shared/messages";
import { renderPopup } from "@/popup/view";

const root = document.getElementById("app");
if (!root) {
  throw new Error("Popup root #app is missing");
}

async function send(request: PopupRequest): Promise<void> {
  const reply = (await getBrowser().runtime.sendMessage(request)) as PopupReply;
  render(reply.snapshot);
}

function render(snapshot: PopupReply["snapshot"]): void {
  renderPopup(root as HTMLElement, snapshot, { send });
}

void send({ type: "status" });
