// A link whose sound is turned off gives out the picture byte for byte and nothing of the sound, whatever piece a player asks for.
import { test } from "node:test";
import assert from "node:assert/strict";
import { signIn, testSite } from "./testsite.mjs";
import { blank, pictureOnly, stillQuiet } from "../src/soundoff.js";

const site = await testSite();
site.db.exec("INSERT INTO mods (user_id, email, added, level) VALUES ('u1', 'u1@example.com', 1, 'helper')");
const MOD = await signIn(site.db, "u1", "echo_u1");
const text = (s) => [...s].map((c) => c.charCodeAt(0)), u32 = (...n) => n.flatMap((x) => [x >>> 24, (x >>> 16) & 255, (x >>> 8) & 255, x & 255]);
const box = (t, ...c) => { const b = c.flat(); return [...u32(b.length + 8), ...text(t), ...b]; };
const PIC = 0xaa, SOUND = 0x55, CLEAN = 0x33;
/// a small MP4: two pieces of picture (sizes 5 and 7, then 9) with sound (each 4 long) between them
function mp4({ inPieces = false, cut = false, soundOnly = false } = {}) {
  const trak = (kind, sizes, per, at) => box("trak", box("mdia", box("hdlr", u32(0, 0), text(kind), u32(0, 0, 0)), box("minf", box("stbl",
    box("stsc", u32(0, per.length), per.flatMap(([c, n]) => u32(c, n, 1))), box("stsz", u32(0, 0, cut ? sizes.length + 99 : sizes.length), u32(...sizes)), box("stco", u32(0, at.length), u32(...at))))));
  const make = (d) => [...box("ftyp", text("isom"), u32(0)), ...box("moov", box("mvhd", u32(1, 2, 3)), ...(soundOnly ? [] : [trak("vide", [5, 7, 9], [[1, 2], [2, 1]], [d, d + 20])]), trak("soun", [4, 4, 4], [[1, 2], [2, 1]], [d + 12, d + 29]), ...(inPieces ? [box("mvex")] : []))];
  const head = make(0).length + 8, data = [...Array(12).fill(PIC), ...Array(8).fill(SOUND), ...Array(9).fill(PIC), ...Array(4).fill(SOUND)];
  return new Uint8Array([...make(head), ...box("mdat", data)]);
}
const plan = (b) => pictureOnly(async (a, n) => b.slice(a, a + n), b.length);

test("the picture stays, the sound and its track go, in every piece", async () => {
  const b = mp4(), p = await plan(b), whole = blank(p, 0, b);
  assert.deepEqual([...whole.slice(-33)], [...Array(12).fill(PIC), ...Array(8).fill(0), ...Array(9).fill(PIC), ...Array(4).fill(0)]);
  const name = Buffer.from(whole).toString("latin1");
  assert.ok(name.includes("vide") && name.includes("free") && !name.includes("soun"));
  assert.equal(name.split("trak").length, 2);
  for (let a = 0; a < b.length; a++) for (const n of [1, 3, 50]) assert.deepEqual(blank(p, a, b.subarray(a, a + n)), whole.slice(a, a + n), `${a} ${n}`);
});

test("a file that can't be read is refused, never sent with its sound", async () => {
  for (const o of [{ inPieces: true }, { cut: true }, { soundOnly: true }]) assert.equal(await plan(mp4(o)), null, JSON.stringify(o));
  assert.equal(await plan(mp4().slice(0, 90)), null);
  assert.equal(await plan(new Uint8Array(text("not a video at all, only some text"))), null);
});

test("a moderator turns it off and on, and a new link for the same clip has none either", async () => {
  const { env, db, get } = site, id = "longn001", { key, user_id: owner } = db.prepare("SELECT key, user_id FROM shares WHERE id = ?").get(id);
  let file = mp4(), tag = "e1";
  const meta = () => ({ size: file.length, etag: tag, httpEtag: `"${tag}"` });
  env.BUCKET = { ...env.BUCKET, head: async (k) => (k === key ? meta() : null), get: async (k, { range } = {}) => {
    if (k !== key) return null;
    let offset = 0, length = file.length;
    if (range instanceof Headers) { const m = /bytes=(\d+)-(\d*)/.exec(range.get("range")); offset = +m[1]; length = (m[2] ? +m[2] + 1 : file.length) - offset; } else if (range) ({ offset, length } = range);
    const part = file.slice(offset, offset + length);
    return { ...meta(), range: { offset, length }, body: new Blob([part]).stream(), arrayBuffer: async () => part.buffer };
  } };
  const call = async (what, b) => { const r = await get("/mod/" + what, { method: "POST", headers: MOD, body: JSON.stringify(b) }); return { status: r.status, ...(await r.json()) }; };
  const bytes = async (range) => { const r = await get(`/s/${id}.mp4`, range ? { headers: { range } } : {}); return { r, b: new Uint8Array(await r.arrayBuffer()) }; };
  assert.deepEqual((await bytes()).b, file);
  assert.match((await call("quiet", { id })).error, /Say why/);
  assert.equal((await call("quiet", { id, why: "Copyright claim" })).ok, true);
  const { r, b } = await bytes();
  assert.ok(!b.includes(SOUND) && b.includes(PIC) && b.length === file.length);
  assert.equal(r.headers.get("cache-control"), "private, no-store");
  assert.equal(r.headers.get("etag"), '"e1-q"');
  const part = await bytes(`bytes=${file.length - 25}-${file.length - 10}`);
  assert.equal(part.r.status, 206);
  assert.deepEqual(part.b, b.slice(-25, -9));
  assert.match(await (await get("/s/" + id, { headers: { accept: "text/html" } })).text(), /The sound of this clip was turned off/);
  // the link goes, a new one for the same clip comes, also under another name when it's the same file
  db.prepare("INSERT OR REPLACE INTO objects (key, user_id, hash) VALUES (?, ?, 'h1'), ('other name', ?, 'h1'), ('other clip', ?, 'h2')").run(key, owner, owner, owner);
  await call("quiet", { id, why: "Copyright claim" });
  const is = async (k) => { db.prepare("UPDATE shares SET quiet = 0 WHERE id = ?").run(id); await stillQuiet(env, owner, k, id); return db.prepare("SELECT quiet FROM shares WHERE id = ?").get(id).quiet; };
  assert.deepEqual([await is(key), await is("other name"), await is("other clip")], [1, 1, 0]);
  assert.match((await call("loud", { id })).error, /Only an admin/, "a helper turns it off, never on");
  db.exec("UPDATE mods SET level = 'admin' WHERE user_id = 'u1'");
  assert.equal((await call("loud", { id })).ok, true);
  assert.deepEqual((await bytes()).b, file);
  assert.deepEqual([await is(key), await is("other name")], [0, 0], "forgotten");
  // a file it can't do that with: said at once, and nothing goes out when one takes the place of the clip later
  file = mp4({ inPieces: true }); tag = "e2";
  assert.match((await call("quiet", { id, why: "x" })).error, /can't be turned off/);
  db.prepare("UPDATE shares SET quiet = 1 WHERE id = ?").run(id);
  const none = await bytes();
  assert.equal(none.r.status, 403);
  assert.ok(!none.b.includes(SOUND));
});

/// a copy as Echo makes it: the whole mix, and a second track that players leave alone
function twoTracks(name = "Without music") {
  const tr = (kind, title, flags, size, at) => box("trak", box("tkhd", [0, 0, 0, flags], u32(1, 2, 3)), box("mdia", box("hdlr", u32(0, 0), text(kind), u32(0, 0, 0), text(title), [0]), box("minf", box("stbl",
    box("stsc", u32(0, 1, 1, 1, 1)), box("stsz", u32(0, 0, 1, size)), box("stco", u32(0, 1, at))))));
  const make = (d) => [...box("ftyp", text("isom"), u32(0)), ...box("moov", box("mvhd", u32(1, 2, 3)), tr("vide", "VideoHandler", 3, 6, d), tr("soun", "Mix", 3, 4, d + 6), tr("soun", name, 2, 5, d + 10))];
  return new Uint8Array([...make(make(0).length + 8), ...box("mdat", [...Array(6).fill(PIC), ...Array(4).fill(SOUND), ...Array(5).fill(CLEAN)])]);
}

test("music off: the track without music plays, nothing of the mix goes out", async () => {
  const b = twoTracks(), p = await pictureOnly(async (a, n) => b.slice(a, a + n), b.length, true), whole = blank(p, 0, b);
  assert.equal(p.music, true);
  assert.deepEqual([...whole.slice(-15)], [...Array(6).fill(PIC), ...Array(4).fill(0), ...Array(5).fill(CLEAN)]);
  const s = Buffer.from(whole).toString("latin1");
  assert.ok(s.includes("Without music") && !s.includes("Mix"));
  assert.equal(whole[s.lastIndexOf("tkhd") + 7], 3, "marked to be played now");
  for (let a = 0; a < b.length; a++) for (const n of [1, 3, 50]) assert.deepEqual(blank(p, a, b.subarray(a, a + n)), whole.slice(a, a + n), `${a} ${n}`);
  // turning off all sound takes that track too, and a second track with another name (a clip with all its own tracks) is never taken for it
  const data = (x) => new Set(x.slice(-15));
  assert.deepEqual(data(blank(await plan(b), 0, b)), new Set([PIC, 0]));
  const d = twoTracks("Desktop"), q = await pictureOnly(async (a, n) => d.slice(a, a + n), d.length, true);
  assert.equal(q.music, false);
  assert.deepEqual(data(blank(q, 0, d)), new Set([PIC, 0]));
});

test("music off by a moderator, back only by an admin, also from the menu", async () => {
  const { env, db, get } = site, id = "longn001", { key, user_id: owner } = db.prepare("SELECT key, user_id FROM shares WHERE id = ?").get(id);
  const H = { mod: await signIn(db, "u2", "echo_u2"), admin: await signIn(db, "u1", "echo_u1") };
  db.exec("INSERT OR REPLACE INTO mods (user_id, email, added, level) VALUES ('u2', 'u2@example.com', 1, 'mod'), ('u1', 'u1@example.com', 1, 'admin')");
  db.prepare("UPDATE shares SET quiet = 0 WHERE id = ?").run(id); db.exec("DELETE FROM quiet_clips");
  let file = twoTracks(), tag = "m1";
  const meta = () => ({ size: file.length, etag: tag, httpEtag: `"${tag}"` });
  env.BUCKET = { ...env.BUCKET, head: async (k) => (k === key ? meta() : null), get: async (k, { range } = {}) => {
    const { offset = 0, length = file.length } = range && !(range instanceof Headers) ? range : {}, part = file.slice(offset, offset + length);
    return k === key ? { ...meta(), body: new Blob([part]).stream(), arrayBuffer: async () => part.buffer } : null;
  } };
  const lines = async (who) => (await (await get(`/mod/menu?kind=s&target=${id}`, { headers: H[who] })).json()).items.map((i) => i.id).filter((i) => ["music", "quiet", "loud"].includes(i));
  const act = async (who, what, v = {}) => { const r = await get("/mod/do", { method: "POST", headers: H[who], body: JSON.stringify({ kind: "s", target: id, act: what, v }) }); return { status: r.status, ...(await r.json()) }; };
  const bytes = async () => { const r = await get(`/s/${id}.mp4`); return { r, b: new Uint8Array(await r.arrayBuffer()) }; };
  const state = () => db.prepare("SELECT quiet FROM shares WHERE id = ?").get(id).quiet;
  assert.deepEqual(await lines("mod"), ["music", "quiet"]);
  assert.match((await act("mod", "music", { why: "" })).error, /Say why/);
  assert.equal((await act("mod", "music", { why: "Copyright claim about the music" })).ok, true);
  const { r, b } = await bytes();
  assert.ok(b.includes(CLEAN) && b.includes(PIC) && !b.includes(SOUND));
  assert.equal(r.headers.get("etag"), '"m1-m"');
  assert.match(await (await get("/s/" + id, { headers: { accept: "text/html" } })).text(), /The music of this clip was turned off/);
  await stillQuiet(env, owner, key, id); assert.equal(state(), 2, "a new link of the clip starts without music too");
  assert.deepEqual([await lines("mod"), await lines("admin")], [["quiet"], ["loud", "quiet"]]);
  assert.equal((await act("mod", "loud")).status, 400);
  // all of it off; then a moderator can't make that weaker again
  assert.equal((await act("mod", "quiet", { why: "x" })).ok, true);
  assert.equal((await get("/mod/quiet", { method: "POST", headers: H.mod, body: JSON.stringify({ id, music: true, why: "x" }) })).status, 403);
  assert.equal(state(), 1);
  assert.equal((await act("admin", "loud")).ok, true);
  assert.deepEqual((await bytes()).b, file);
  // a clip without that track: no line for it, and the call says what to do. One that takes its place later goes out without any sound
  db.prepare("UPDATE shares SET quiet = 2 WHERE id = ?").run(id); file = mp4(); tag = "m2";
  assert.ok(!(await bytes()).b.includes(SOUND));
  db.prepare("UPDATE shares SET quiet = 0 WHERE id = ?").run(id);
  assert.deepEqual(await lines("mod"), ["quiet"]);
  assert.match((await (await get("/mod/quiet", { method: "POST", headers: H.mod, body: JSON.stringify({ id, music: true, why: "x" }) })).json()).error, /no version without music/);
});
