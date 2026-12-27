import { mountApp } from "./app-frame";
import { invoke } from "@tauri-apps/api/core";
import type { DesktopExtensionTab } from "../extensions";
import { escapeHtml as esc, tHtml as tr, t } from "../i18n";
import { mountView, type Control } from "./webview";

type ViewCommand = { menu: string; command: string; title: string; owner: string };
type Tree = { token: string; controls: Control[] };
type Page = {
  command: string;
  tree?: Tree;
  port?: MessagePort;
  state?: unknown;
  error?: string;
  values: Record<string,string>;
  busy: boolean;
  refresh?: () => void;
  queued?: boolean;
};

let commands: ViewCommand[] = [];
let page: Page | undefined;
export const pageId = (command: string) => "wb:" + command;
export const clearPage = () => { page?.port?.close(); page = undefined; };

export function registerPages(items: ViewCommand[], changedId?: string) {
  commands = items;
  if (page && ((changedId && page.command.startsWith(changedId + ".")) || !items.some(i => i.command === page?.command))) {
    clearPage();
  }
}

export function refreshPages(ids: string[]) {
  if (page && ids.includes(page.command)) page.refresh?.();
}

export function pageRail(active: string) {
  return commands.map(({ command, title, owner }) => {
    const id = pageId(command);
    const label = esc(owner + " · " + title);
    return {
      hasAlert: false,
      html: `<button class="wx-rail-btn ${active === id ? "active" : ""}" data-desktop-tab="${esc(id)}"
        title="${label}" aria-label="${label}" type="button"><span class="wx-rail-icon">
        <span class="lg-dock-app-tile wb-tile">${esc(Array.from(title.trim())[0])}</span></span></button>`
    };
  });
}

export function renderPage(command: string) {
  const item = commands.find(c => c.command === command);
  if (!item) return "";
  return `<section class="wb-page" data-wb-page="${esc(command)}">
    <header><strong>${esc(item.title)}</strong><small>${tr("扩展")} · ${esc(command.slice(0, command.lastIndexOf(".")))}</small>
      <button class="mini-btn" data-wb-refresh type="button">${tr("刷新")}</button></header>
    <div role="status" hidden></div>
    <iframe title="${esc(item.title)}" sandbox="${item.menu === "webApp" ? "allow-scripts" : "allow-same-origin"}"></iframe>
  </section>`;
}

// The manager implements the desktop tab. The guest never receives a desktop
// context, account data, a WebView handle or the manager's DOM.
export function findWorkbenchPage(id: string): DesktopExtensionTab | undefined {
  const item = commands.find(c => pageId(c.command) === id);
  if (!item) return;
  return {
    id, label: () => item.title, hidesNativeWebview: true, fullWidthStage: true,
    renderStage: () => renderPage(item.command), onDeselect: clearPage,
    renderList: () => "", searchPlaceholder: () => "", plusTitle: () => "", onPlusClick: () => {},
  };
}

export function bindPage(run: (command: string) => void) {
  const root = document.querySelector<HTMLElement>("[data-wb-page]");
  const command = root?.dataset.wbPage;
  if (!command || !root) return;
  if (page?.command !== command) {
    clearPage();
    page = { command, values: Object.create(null), busy: false };
  }
  const current = page;
  const refresh = root.querySelector<HTMLButtonElement>("[data-wb-refresh]")!;
  const status = root.querySelector<HTMLElement>('[role="status"]')!;
  const frame = root.querySelector("iframe")!;

  if (commands.some(c => c.command === command && c.menu === "webApp")) {
    return mountApp(command, frame, status, refresh, current);
  }

  // Keep unsubmitted input across refreshes without submitting removed fields.
  function preserve(edits: Record<string,string>, items: Control[], result: Record<string,string>) {
    for (const item of items) {
      if ("controls" in item) preserve(edits, item.controls, result);
      if (item.type === "input" || item.type === "select") {
        const value = edits[item.key];
        if (value !== undefined && (item.type === "input" || item.options.includes(value))) result[item.key] = value;
      }
    }
  }

  async function update(action?: string) {
    if (page !== current || current.busy) return;
    current.busy = true;
    current.error = "";
    draw();
    try {
      const request = action === undefined ? { op: "renderView", command }
        : { op: "renderView", command, token: current.tree?.token, action, values: current.values };
      current.tree = await invoke<Tree>("extension_workbench", { request });
      const before = current.values;
      current.values = Object.create(null);
      if (!action) preserve(before, current.tree.controls, current.values);
    } catch (e) {
      current.error = String(e);
    } finally {
      current.busy = false;
      // A manager snapshot can have replaced the entire desktop while in flight.
      if (page === current) bindPage(run);
    }
  }

  function draw() {
    refresh.disabled = current.busy;
    status.textContent = current.busy ? t("正在处理…") : current.error ?? "";
    status.hidden = !status.textContent;
    if (current.tree) {
      mountView(frame, current.tree.controls, current.values, current.busy, key => void update(key), run);
    }
  }

  current.refresh = () => {
    if (current.busy) current.queued = true;
    else void update();
  };
  refresh.onclick = current.refresh;
  if (!current.busy && (current.queued || (!current.tree && !current.error))) {
    current.queued = false;
    void update();
  }
  else draw();
}
