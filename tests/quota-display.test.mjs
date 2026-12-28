import assert from "node:assert/strict";
import { compactExtraBalance, displayRemainingPercent } from "../src/quota-display.ts";
assert.equal(compactExtraBalance("剩余 40 亿个词元"), "40亿");
assert.equal(compactExtraBalance("剩余 9.8 亿个口令"), "9.8亿");
assert.equal(compactExtraBalance("剩余 0 个词元"), "0");
assert.equal(compactExtraBalance("Remaining 4 billion tokens"), "4 billion");
assert.equal(compactExtraBalance("已使用 5%"), null);
assert.equal(compactExtraBalance(null), null);
assert.equal(compactExtraBalance("剩余 100%"), null);
assert.equal(displayRemainingPercent(0), "0%");
assert.equal(displayRemainingPercent(65), "65%");
assert.equal(displayRemainingPercent(100), "100%");
assert.equal(displayRemainingPercent(undefined), "—");
assert.equal(displayRemainingPercent(-1), "—");
assert.equal(displayRemainingPercent(NaN), "—");
console.log("quota-display: 13 assertions passed");

// Exercise the actual sidebar summary and HTML functions using fake account data;
// no Tauri app, credentials, or network are required.
import { readFileSync } from "node:fs";
import { stripTypeScriptTypes } from "node:module";
import vm from "node:vm";
const main = readFileSync(new URL("../src/main.ts", import.meta.url), "utf8");
function extract(from, until) {
  const start = main.indexOf(from);
  const end = main.indexOf(until, start);
  assert.ok(start >= 0 && end > start);
  return main.slice(start, end);
}
const part = extract("type SidebarQuotaTone", "let activeQuotaHoverKey")
  + extract("function splitQuotaValue(", "type QuotaStatus")
  + extract("function formatShortResetText(", "type CookieExpiryTone");
const t = (source, ...args) => source.replace(/\{(\d+)\}/g, (_, i) => String(args[i]));
const escapeHtml = source => String(source).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
const ctx = { t, tBackend: x=>x, escapeHtml, compactExtraBalance };
vm.runInNewContext(stripTypeScriptTypes(part) + "\nthis.summary = buildSidebarQuotaSummary; this.strip = renderSidebarQuotaStrip; this.reset = renderSidebarQuotaReset;", ctx);
const muse = { providerId: "muse", uuid: "fixture", quotaText: "已使用 5%", quotaDetail: {
  planUsedPercent: 5, planSubtext: "周限额重置时间：12月31日", planValue: "已使用 5%",
  planLabel: "免费版", extraLabel: "额外的使用额度",
  extraValue: "已使用 0%（剩余 40 亿个词元）", extraUsedPercent: 0
} };
const online = { state: "online", label: "在线可聊", resetText: "" };
const normal = { status: "normal", label: "", extraDepleted: false };
const summary = ctx.summary(muse, online, normal);
assert.equal(summary.wideText, "已用 5% +额外40亿");
assert.equal(summary.resetText, "12月31日重置");
assert.match(ctx.reset(summary), /12月31日重置/);
assert.doesNotMatch(ctx.strip(muse, summary, false), /12月31日重置/);
assert.match(ctx.strip(muse, summary, true), /12月31日重置/);
assert.match(ctx.strip(muse, summary, false), /已用 5% \+额外40亿/);
const exhausted = {...muse, quotaDetail: {...muse.quotaDetail, planUsedPercent: 100, extraValue:"已使用 100%（剩余 0 个词元）", extraUsedPercent:100}};
assert.equal(ctx.summary(exhausted, { ...online, state: "limited" }, {status:"critical", label:"用尽", extraDepleted:true}).wideText, "已用 100% +额外0");
assert.equal(ctx.summary(muse, {...online, state:"offline"}, normal), null);
const unknown = { ...muse, quotaDetail: {...muse.quotaDetail, extraValue: "已使用 3%"} };
assert.equal(ctx.summary(unknown, online, normal).wideText, "已用 5% +额外");
assert.ok(main.indexOf("renderSidebarQuotaReset(sidebarQuota)") < main.indexOf("renderSidebarQuotaStrip(acc, sidebarQuota, false)"));
assert.ok(main.includes("GPT 5h余 {0} · 周余 {1}"));
console.log("sidebar summary and markup: 11 assertions passed");
