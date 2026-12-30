// Version alerts: a new version is only called worse with enough PCs and a clear difference, the crash-free target
// is checked on its own, and each finding is posted once.
import { test } from "node:test";
import assert from "node:assert/strict";
import { judge, numbersOf, runAlerts, countCrash, CRASH_FREE_TARGET } from "../src/alerts.js";
import { testSite } from "./testsite.mjs";

const base = { pcs: 400, crashPcs: 0, crashLogs: 1, encPcs: 4, saveErrs: 3, saveErrsPcs: 3, recordErrs: 3, recordErrsPcs: 3, mem: 80, cpu: 10 };
const tray = (windows, linux = windows) => ({ tray: { windows: { pcs: 300, mem: 46, memHigh: 110, cpu: 10, ...windows }, linux: { pcs: 60, mem: 120, memHigh: 300, cpu: 7, ...linux } } });
Object.assign(base, tray({}, {}));
const whats = (cur, prev) => judge(cur, prev).map((f) => f.what).sort();

test("a version like the one before says nothing", () => {
  assert.deepEqual(whats({ ...base, ...tray({ mem: 48, cpu: 11 }, {}), encPcs: 5 }, base), []);
});

test("few PCs never alert", () => {
  assert.deepEqual(whats({ ...base, pcs: 20, crashPcs: 10 }, base), []);
});

test("crashes below the target and worse than before", () => {
  const cur = { ...base, crashPcs: 6 };
  assert.ok(1 - 6 / 400 < CRASH_FREE_TARGET);
  assert.deepEqual(whats(cur, base), ["crash", "crash-target"]);
});

test("memory, CPU and encoder failures clearly up", () => {
  assert.deepEqual(whats({ ...base, ...tray({ mem: 55, cpu: 16 }, {}), encPcs: 20 }, base), ["cpu-windows", "encoder", "memory-windows"]);
  assert.deepEqual(whats({ ...base, ...tray({}, { mem: 140 }) }, base), ["memory-linux"]);
  assert.deepEqual(whats({ ...base, ...tray({ memHigh: 200 }, {}) }, base), ["memory-windows"], "only some PCs");
  assert.deepEqual(whats({ ...base, ...tray({}, { memHigh: 900 }) }, base), [], "60 Linux PCs: a tenth of them is six");
});

test("more Linux PCs than before is not more memory", async () => {
  const env = await testSite(), add = env.db.prepare("INSERT INTO perf (at, day, h, os, ver, state, m, c, n) VALUES (1, '2026-12-26', ?, ?, ?, 'tray', ?, 10, ?)");
  for (let i = 0; i < 40; i++) {
    add.run(`w${i}`, "windows", "2.0.63", 49, 100); add.run(`w${i}`, "windows", "2.0.65", 47, 100);
    add.run(`l${i}`, "linux", "2.0.63", 120, 10); add.run(`l${i}`, "linux", "2.0.65", 121, 60);
  }
  const [cur, prev] = [await numbersOf(env.env, "2.0.65", "2026-12-20"), await numbersOf(env.env, "2.0.63", "2026-12-20")];
  assert.ok(cur.mem > prev.mem * 1.3, "all PCs in one number look heavier");
  assert.deepEqual([cur.tray.windows.mem, cur.tray.linux.mem, cur.tray.linux.pcs], [47, 121, 40]);
  assert.deepEqual(judge({ ...cur, pcs: 80 }, { ...prev, pcs: 80 }), []);
});

test("clips that can't be saved: a clear jump is said, a few more are not", () => {
  assert.deepEqual(whats({ ...base, saveErrs: 16 }, base), ["saveErrs"]);
  assert.deepEqual(whats({ ...base, recordErrs: 40 }, base), ["recordErrs"]);
  assert.deepEqual(whats({ ...base, saveErrs: 6 }, base), []);
  assert.deepEqual(whats({ ...base, pcs: 100, encPcs: 1, saveErrs: 4 }, { ...base, saveErrs: 0 }), [], "four reports are no trend");
  assert.deepEqual(whats({ ...base, saveErrs: 16, saveErrsPcs: 1 }, base), [], "one PC with a full drive");
  // twice the PCs, twice the reports
  assert.deepEqual(whats({ ...base, pcs: 800, saveErrs: 6 }, base), []);
});

test("the crash target is checked even without an earlier version", () => {
  assert.deepEqual(whats({ ...base, crashPcs: 5 }, null), ["crash-target"]);
});

// a D1 stand-in: releases, the numbers per version, and the alerts table
function db(numbers) {
  const said = new Set();
  return {
    said,
    prepare(sql) {
      const st = { sql, args: [] };
      st.bind = (...a) => ({ ...st, args: a });
      st.all = async function () { const m = (numbers[this.args[0]] || {}).winMem || 46; if (/FROM perf/.test(sql)) return { results: Array.from({ length: 40 }, () => ({ os: "windows", m, c: 10 })) }; return { results: /FROM releases/.test(sql) ? [{ version: "2.0.48", notes: "x", at: 1000, paused: 0 }, { version: "2.0.47", notes: "y", at: 500, paused: 0 }] : [] }; };
      st.first = async function () {
        const v = this.args[0], n = numbers[v] || numbers[this.args.find((a) => numbers[a])] || {};
        if (/FROM upc/.test(sql)) return { n: (numbers[v] || {}).pcs };
        if (/FROM encfail/.test(sql)) return { n: (numbers[v] || {}).encPcs };
        if (/FROM errrep/.test(sql)) return { n: (numbers[v] || {})[`${this.args[2]}Errs`], pcs: (numbers[v] || {})[`${this.args[2]}ErrsPcs`] };
        if (/FROM perf/.test(sql)) return { m: (numbers[v] || {}).mem, c: (numbers[v] || {}).cpu };
        if (/FROM stats/.test(sql)) { const key = this.args[1] || ""; const ver = key.split(":")[2]; const o = numbers[ver] || {}; return { n: key.startsWith("crashpc") ? o.crashPcs : o.crashLogs }; }
        return n;
      };
      st.run = async function () { const k = this.args.slice(0, 2).join("|"); const fresh = !said.has(k); said.add(k); return { meta: { changes: fresh ? 1 : 0 } }; };
      return st;
    },
    async batch() { },
  };
}

test("the cron posts a finding once", async () => {
  const posts = [];
  const env = { DB: db({ "2.0.48": { ...base, winMem: 100 }, "2.0.47": base }), ALERT_WEBHOOK: "https://discord.example/x" };
  const post = async (url, o) => { posts.push(JSON.parse(o.body)); return { ok: true }; };
  const first = await runAlerts(env, 1000 + 2 * 86400, post);
  assert.deepEqual(first.map((f) => f.what), ["memory-windows"]);
  assert.match(posts[0].content, /2\.0\.48.*worse than 2\.0\.47/);
  const again = await runAlerts(env, 1000 + 3 * 86400, post);
  assert.deepEqual(again, []);
  assert.equal(posts.length, 1);
});

test("a fresh release waits a day", async () => {
  const env = { DB: db({ "2.0.48": { ...base, winMem: 100 }, "2.0.47": base }), ALERT_WEBHOOK: "x" };
  assert.deepEqual(await runAlerts(env, 1000 + 3600, async () => ({ ok: true })), []);
});

test("crash counts take only real versions and are limited per network", async () => {
  const bumped = [];
  let left = 3;
  const deps = { bump: async (env, k) => bumped.push(k), allow: async () => left-- > 0, netOf: () => "net" };
  await countCrash({}, {}, "windows", "2.0.48", deps);
  await countCrash({}, {}, "mac", "2.0.48", deps);
  await countCrash({}, {}, "linux", "2.0.48'; DROP", deps);
  await countCrash({}, {}, "linux", "2.0.48-beta.2", deps);
  for (let i = 0; i < 4; i++) await countCrash({}, {}, "linux", "2.0.48", deps);
  assert.deepEqual(bumped, ["crashpc:windows:2.0.48", "crashpc:linux:2.0.48-beta.2", "crashpc:linux:2.0.48"]);
});
