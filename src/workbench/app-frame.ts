import { invoke } from "@tauri-apps/api/core";

type Bundle = { token: string; js: string; css: string };
type Channel = { port?: MessagePort; state?: unknown; refresh?: () => void };

function frameUrl() {
  // Tauri uses HTTP(S) aliases for custom protocols on Windows and Android.
  const platform = document.documentElement.dataset.platform;
  if (platform === "windows" || platform === "android") {
    return (location.protocol === "https:" ? "https" : "http") + "://dhpage.localhost/frame";
  }
  return "dhpage://localhost/frame";
}

export function mountApp(command: string, frame: HTMLIFrameElement, status: HTMLElement,
  refresh: HTMLButtonElement, page: Channel) {
  page.port?.close();
  const { port1, port2 } = new MessageChannel();
  page.port = port1;
  const active = () => frame.isConnected && page.port === port1;
  page.refresh = () => { if (active()) port1.postMessage({ kind: "refresh" }); };
  // A failed extension can invalidate this page's host token. Remount on
  // explicit reload, while background refreshes leave the UI intact.
  status.hidden = true;
  refresh.onclick = () => { if (active()) mountApp(command, frame, status, refresh, page); };
  const loaded = new Promise<void>((resolve, reject) => {
    frame.onload = () => resolve();
    frame.onerror = () => reject(Error("无法载入隔离页面"));
  });
  frame.src = frameUrl();
  const bundle = invoke<Bundle>("extension_workbench", { request: { op: "webApp", command } });
  void Promise.all([loaded, bundle]).then(([, { js, css, token }]) => {
    if (!active()) return;
    let inflight = 0;
    port1.onmessage = async ({ data: msg }) => {
      if (!active() || !msg || typeof msg !== "object") return;
      // Never accept a Tauri method, extension ID, permission or token from a frame.
      const { kind, id, data } = msg;
      if (kind !== "state" && (kind !== "request" || !Number.isSafeInteger(id))) return;
      try {
        const json = JSON.stringify(data);
        if (json === undefined || new TextEncoder().encode(json).length > 65536) throw Error("消息超过 64 KiB");
        if (kind === "state") { page.state = JSON.parse(json); return; }
        if (inflight >= 8) throw Error("页面请求过多");
        inflight++;
        try {
          const value = await invoke("extension_workbench", {
            request: { op: "webRequest", command, token, data: JSON.parse(json) },
          });
          if (active()) port1.postMessage({ id, value });
        } finally { inflight--; }
      } catch (e) {
        if (active()) port1.postMessage({ id, error: String(e) });
      }
    };
    frame.contentWindow?.postMessage({ kind: "mount", js, css, state: page.state }, "*", [port2]);
  }).catch(error => {
    if (active()) { status.textContent = String(error); status.hidden = false; }
  });
}
