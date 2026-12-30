// Which update each channel is offered: every channel gets its own builds and the more stable ones, always the newest, never an older one.
import { test } from "node:test";
import assert from "node:assert/strict";
import { testSite } from "./testsite.mjs";

const FILE = "Echo-Setup.exe";
const rel = (version, channel) => ({ id: 1, name: `Echo ${version}`, tag_name: channel === "stable" ? "latest" : channel, body: "Built from: words", published_at: "2026-12-27T00:00:00Z", created_at: "2026-12-27T00:00:00Z",
  public: true, pushed: true, channel, assets: [{ id: `${version}:e`, name: FILE, size: 9, browser_download_url: `https://example.com/${version}/${FILE}` }, { id: `${version}:s`, name: `${FILE}.sig`, size: 9, sig_text: "sig", browser_download_url: "https://example.com/s" }] });

let later = 0, site = null;
/// what `current` on `channel` is offered while these three are out ("" = nothing)
async function offers(t, out, asks) {
  later += 7200e3;   // the server keeps the releases for some minutes
  const real = Date.now.bind(Date), by = later;
  t.mock.method(Date, "now", () => real() + by);
  const s = site || (site = await testSite());
  s.env.DEV_CODE = "test-code";
  s.db.exec("CREATE TABLE IF NOT EXISTS pushedrel (id INTEGER PRIMARY KEY, rel TEXT NOT NULL, at INTEGER NOT NULL)");
  const put = s.db.prepare("INSERT OR REPLACE INTO pushedrel (id, rel, at) VALUES (?, ?, ?)");
  Object.entries(out).forEach(([ch, v]) => put.run({ stable: 1, beta: 2, dev: 3 }[ch], JSON.stringify(rel(v, ch)), Math.floor(Date.now() / 1000)));
  const got = [];
  for (const [channel, current] of asks) {
    const r = await s.get(`/update/windows/x86_64/${current}${channel === "stable" ? "" : `?ch=${channel}`}`, { headers: { "x-echo-code": "test-code", "cf-connecting-ip": "203.0.113.77" } });
    got.push(r.status === 200 ? (await r.json()).version : "");
  }
  return got;
}

test("while a beta and a dev build are out before their Stable", async (t) => {
  assert.deepEqual(await offers(t, { stable: "2.0.66", beta: "2.0.67-beta.4", dev: "2.0.67-dev.2" }, [
    ["beta", "2.0.66-beta.1"], ["beta", "2.0.67-beta.3"], ["beta", "2.0.66"], ["beta", "2.0.67-beta.4"],
    ["dev", "2.0.67-dev.2"], ["dev", "2.0.61-dev.7"], ["dev", "2.0.67-beta.4"],
    ["stable", "2.0.65"], ["stable", "2.0.67-beta.4"], ["stable", "2.0.64-beta.2"],
  ]), ["2.0.67-beta.4", "2.0.67-beta.4", "2.0.67-beta.4", "", "2.0.67-beta.4", "2.0.67-beta.4", "", "2.0.66", "", "2.0.66"]);
});

test("when their Stable is out, everybody lands on it", async (t) => {
  assert.deepEqual(await offers(t, { stable: "2.0.67", beta: "2.0.67-beta.4", dev: "2.0.67-dev.2" }, [
    ["beta", "2.0.67-beta.4"], ["dev", "2.0.67-dev.2"], ["dev", "2.0.67-beta.4"], ["stable", "2.0.67-beta.4"], ["beta", "2.0.67"], ["dev", "2.0.67"],
  ]), ["2.0.67", "2.0.67", "2.0.67", "2.0.67", "", ""]);
});

test("a dev build newer than the beta is only for Dev", async (t) => {
  assert.deepEqual(await offers(t, { stable: "2.0.66", beta: "2.0.67-beta.4", dev: "2.0.67-dev.5" }, [["dev", "2.0.67-beta.4"], ["beta", "2.0.67-beta.4"], ["dev", "2.0.67-dev.2"]]), ["2.0.67-dev.5", "", "2.0.67-dev.5"]);
});
