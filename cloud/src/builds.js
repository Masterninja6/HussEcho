// The newest Echo build for the admin page: which version it makes, which parts are done, and whether it came out. It's
// read from GitHub's open run list of the public repo and kept for a minute (statcache.js).
import { kept, peek, remake } from "./statcache.js";

const REPO = "https://api.github.com/repos/Resister0/echoclip";
/// the parts shown, in the order they run; "release" is the one that puts the version out
const PARTS = { windows: "Windows", linux: "Linux", flatpak: "Flatpak", "smoke-windows": "Windows test", "smoke-linux": "Linux test", "update-test": "Update test", release: "Release" };
const at = (s) => Math.floor(Date.parse(s || "") / 1000) || 0;

/// Which build the card is about: the newest one, but a build waits until the one before it is through and has no parts till then (26 Dec
/// 2026: "Building" with nothing under it for 48 minutes). So the one that runs is shown, and `next` is the one that waits.
export function pick(runs) {
  const all = (runs || []).filter((r) => r.name === "Build Echo"), newest = all[0] || null;
  if (!newest || newest.status === "completed" || newest.status === "in_progress") return { run: newest, next: null };
  const now = all.find((r) => r.status === "in_progress");
  return now ? { run: now, next: newest } : { run: newest, next: null };
}

/// GitHub's run and its jobs -> what the page shows. "out" as soon as the release part is done: a test that runs on
/// after it can't take the version back.
export function state(run, jobs, version) {
  const by = new Map((jobs || []).map((j) => [j.name, j]));
  const parts = Object.entries(PARTS).filter(([k]) => by.has(k)).map(([k, name]) => {
    const j = by.get(k);
    return { name, s: j.status === "completed" ? (j.conclusion === "success" ? "done" : ["skipped", "cancelled"].includes(j.conclusion) ? "skipped" : "failed") : j.status === "in_progress" ? "running" : "waiting" };
  });
  const rel = by.get("release"), out = !!rel && rel.conclusion === "success";
  // stopped by hand: nothing broke. A part that failed before the stop still counts as failed
  const stopped = run.conclusion === "cancelled" && !parts.some((p) => p.s === "failed");
  const s = out ? "out" : run.status !== "completed" ? (run.status === "in_progress" || parts.some((p) => p.s !== "waiting") ? "building" : "waiting") : stopped ? "cancelled" : "failed";
  // the run's own start is when it was sent, also when it waited an hour behind another
  const begun = Math.min(...(jobs || []).filter((j) => j.status !== "queued" && j.started_at).map((j) => at(j.started_at)).filter(Boolean));
  // GitHub lists a job only once everything it needs is through, so the release would come out of nowhere
  if (s === "building" && parts.length && !rel) parts.push({ name: PARTS.release, s: "waiting" });
  return { version, branch: String(run.head_branch || ""), state: s, since: Number.isFinite(begun) ? begun : at(run.run_started_at || run.created_at),
    done: out ? at(rel.completed_at) : s === "failed" || s === "cancelled" ? at(run.updated_at) : 0, parts };
}

async function read(gh) {
  const j = async (u) => { const r = await gh(u); if (!r.ok) throw new Error(`GitHub answered ${r.status}`); return r.json(); };
  const { run, next } = pick((await j(`${REPO}/actions/runs?per_page=10`)).workflow_runs);
  if (!run) return null;
  const version = (r) => gh(`${REPO}/contents/ci/version.txt?ref=${r.head_sha}`, "application/vnd.github.raw+json").then((x) => (x.ok ? x.text() : "")).catch(() => "")
    .then((t) => (String(t).match(/\d+\.\d+\.\d+(?:-[a-z]+\.\d+)?/) || [""])[0]);
  const [jobs, v, after] = await Promise.all([
    j(`${REPO}/actions/runs/${run.id}/jobs?per_page=30`),
    version(run),
    next ? version(next) : "",
  ]);
  return { ...state(run, jobs.jobs, v), ...(next && { next: { version: after, since: at(next.created_at) } }) };
}

/// how old a copy may be to be shown while a fresh one is fetched behind it, and how long the page waits for GitHub when it's older
const FINE = 150, WAIT = 2500;

/// the newest build with the age of this copy, or null (GitHub never answered, no build yet). A copy of a moment ago goes out at once and a
/// fresh one is fetched after the answer. An older one is made again first: opened after an hour, the page showed a build as it was an hour
/// ago (26 Dec 2026). GitHub gets WAIT ms for that, then it's the old copy with its age, so the page is never held up for long.
export async function lastBuild(env, ctx, ghFetch, nowS = Math.floor(Date.now() / 1000), wait = WAIT) {
  const gh = async (u, accept = "application/vnd.github+json") => {
    const r = await ghFetch(env, u, accept);
    return !r.ok && env.GITHUB_TOKEN ? ghFetch(env, u, accept, false) : r;
  };
  try {
    const old = await peek(env, "build", nowS);
    if (old && old.age > FINE) {
      const job = remake(env, "build", () => read(gh), nowS).catch((e) => { console.log("builds:", e && e.message); return null; });
      if (ctx && ctx.waitUntil) ctx.waitUntil(job);
      let t; const late = new Promise((r) => { t = setTimeout(() => r(null), wait); });
      const v = await Promise.race([job, late]); clearTimeout(t);
      return v ? { ...v, age: 0 } : old.v && { ...old.v, age: old.age };
    }
    const copy = await kept(env, ctx, "build", 50, () => read(gh), { nowS, tooOld: 30 * 86400 });
    return copy.v && { ...copy.v, age: copy.age };
  } catch (e) { console.log("builds:", e && e.message); return null; }
}
