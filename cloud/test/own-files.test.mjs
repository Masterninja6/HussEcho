// Our own copy of the update files (src/updurl.js, 28 Dec 2026): what the release build says, and what Echo is told. Everything goes
// through the real /release/push and /update, for all three channels.
import { test } from "node:test";
import assert from "node:assert/strict";
import { testSite } from "./testsite.mjs";

const KEY = "a-release-key-only-for-this-test";
const s = await testSite();
Object.assign(s.env, { RELEASE_KEY: KEY, DEV_CODE: "test-code" });
globalThis.fetch = async (u) => { throw new Error(`asked ${u}`); };
let later = 0;
const FILES = ["Echo-Setup.exe", "Echo-Setup.exe.sig", "Echo-x86_64.AppImage", "Echo-x86_64.AppImage.sig", "Echo-Windows-portable.zip"];
const sigs = { "Echo-Setup.exe.sig": "sig w", "Echo-x86_64.AppImage.sig": "sig l" };
const push = async (version, own, o = {}) => (await s.get("/release/push", { method: "POST", headers: { "x-release-key": KEY, "content-type": "application/json", "cf-connecting-ip": `198.51.100.${(later += 1) % 250}` },
  body: JSON.stringify({ version, notes: "words", files: FILES, sigs, own, ...o }) })).json();
const ask = async (os, ch = "", have = "2.0.1") => {
  const r = await s.get(`/update/${os}/x86_64/${have}${ch ? `?ch=${ch}` : ""}`, { headers: { "x-echo-code": "test-code", "cf-connecting-ip": "203.0.113.78" } });
  return r.status === 200 ? r.json() : { status: r.status };
};
const A = "app/2.0.80-0123456789ab", B = "app/2.0.81-beta.1-aaaabbbbcccc", D = "app/2.0.81-dev.2-ffffeeee0000";

test("Stable, beta and dev: GitHub stays the address, ours comes along", async () => {
  assert.deepEqual((await push("2.0.80", A, { fixed: true })).own, [A]);
  assert.deepEqual((await push("2.0.81-beta.1", B, { channel: "beta" })).own, [A, B]);
  assert.deepEqual((await push("2.0.81-dev.2", D, { channel: "dev" })).own, [A, B, D]);
  const git = "https://github.com/Resister0/echoclip/releases/download/", own = "https://files.echoclip.link/";
  for (const [os, ch, url, mine] of [
    ["windows", "", "v2.0.80/Echo-Setup.exe", `${A}/Echo-Setup.exe`], ["linux", "", "latest/Echo-x86_64.AppImage", `${A}/Echo-x86_64.AppImage`],
    ["windows", "beta", "beta/Echo-Setup.exe", `${B}/Echo-Setup.exe`], ["linux", "dev", "dev/Echo-x86_64.AppImage", `${D}/Echo-x86_64.AppImage`],
  ]) {
    const a = await ask(os, ch);
    assert.deepEqual([a.url, a.own], [git + url, own + mine], `${os} ${ch}`);
  }
});

test("a build without a copy, or with a folder that isn't its own, is GitHub's alone", async () => {
  for (const own of [undefined, "", 7, "app/2.0.79-0123456789ab", "app/2.0.82", "app/2.0.82-0123456789ab/..", "https://example.com/app/2.0.82-0123456789ab", "app/2.0.82-0123456789AB", "app/2.0.82-beta.1-0123456789ab", "app/2.0.82-0123456789ab\n"]) {
    assert.deepEqual((await push("2.0.82", own)).own, [B, D], String(own));
    const a = await ask("windows");
    assert.equal(a.version, "2.0.82");
    assert.ok(a.url.startsWith("https://github.com/") && !("own" in a), String(own));
  }
});

test("a file the build didn't make has no address of ours", async () => {
  await push("2.0.83-beta.1", "app/2.0.83-beta.1-0123456789ab", { channel: "beta", files: FILES.slice(2, 4) });
  assert.ok((await ask("linux", "beta")).own);
  assert.equal((await ask("windows", "beta")).version, "2.0.82");
});

test("off:own_files takes our address away, and a held version still counts as named", async (t) => {
  const real = Date.now.bind(Date);
  const wait = () => { later += 1; const by = later * 7200e3; t.mock.method(Date, "now", () => real() + by); };
  const F = "app/2.0.84-0123456789ab";
  await push("2.0.84", F);
  assert.ok((await ask("windows")).own);
  s.db.exec("CREATE TABLE IF NOT EXISTS switches (name TEXT PRIMARY KEY, at INTEGER NOT NULL, note TEXT)");
  s.db.prepare("INSERT INTO switches (name, at) VALUES ('off:own_files', 1)").run();
  wait();
  const a = await ask("windows");
  assert.deepEqual([a.version, "own" in a], ["2.0.84", false]);
  s.db.exec("DELETE FROM switches");
  s.db.prepare("INSERT INTO switches (name, at) VALUES ('hold-updates@2.0.84', 1)").run();
  wait();
  assert.equal((await ask("windows")).status, 204);
  assert.ok((await push("2.0.85-dev.1", undefined, { channel: "dev" })).own.includes(F));
});
