// The Moderator and Admin badges and the rights behind them are one thing, whichever of the two is changed.
import test from "node:test";
import assert from "node:assert/strict";
import { signIn, testSite } from "./testsite.mjs";

const S = await testSite();
S.env.ADMIN_EMAIL = "u5@example.com";
const owner = await signIn(S.db, "u5", "site_u5"), them = await signIn(S.db, "u4", "echo_u4"), mod = await signIn(S.db, "u2", "echo_u2");
const post = async (path, b, headers = owner) => { const r = await S.get(path, { method: "POST", headers, body: JSON.stringify(b) }); return { status: r.status, ...(await r.json()) }; };
const at = "longnames_with_20ch", badge = (b, on, who = owner) => post("/mod/badge", { who: "@" + at, badge: b, on }, who);
const now = () => [S.db.prepare("SELECT level FROM mods WHERE user_id = 'u4'").get()?.level || "", S.db.prepare("SELECT badge FROM badges WHERE user_id = 'u4' AND badge IN ('admin', 'mod') ORDER BY badge").all().map((r) => r.badge).join()];
const letIn = async () => (await S.get("/mod/me", { headers: them })).status === 200;

test("a badge brings the rights, and takes them along when it goes", async () => {
  assert.equal(await letIn(), false);
  assert.equal((await badge("mod", true)).role, "mod");
  assert.deepEqual([now(), await letIn()], [["mod", "mod"], true]);
  assert.equal((await badge("admin", true)).role, "admin");
  assert.deepEqual(now(), ["admin", "admin,mod"]);
  assert.equal((await badge("admin", false)).role, "mod", "still wears Moderator");
  assert.equal((await badge("mod", false)).role, "");
  assert.deepEqual([now(), await letIn()], [["", ""], false]);
});

test("a role brings the badge; a helper has none", async () => {
  for (const [role, want] of [["mod", ["mod", "mod"]], ["admin", ["admin", "admin,mod"]], ["mod", ["mod", "mod"]], ["helper", ["helper", ""]], ["", ["", ""]]]) {
    assert.equal((await post("/mod/role", { who: "@" + at, role })).ok, true, role);
    assert.deepEqual(now(), want, role);
  }
  // other badges have nothing to do with it
  await post("/mod/role", { who: "@" + at, role: "helper" });
  assert.equal((await badge("tester", true)).ok, true);
  assert.deepEqual(now(), ["helper", ""]);
});

test("only the owner gives the two: not a moderator, not an Admin", async () => {
  for (const level of ["mod", "admin"]) {
    S.db.prepare("INSERT OR REPLACE INTO mods (user_id, email, added, level) VALUES ('u2', 'u2@example.com', 1, ?)").run(level);
    for (const b of ["mod", "admin"]) assert.equal((await badge(b, true, mod)).status, 403, `${level} ${b}`);
  }
  assert.deepEqual(now(), ["helper", ""]);
});
