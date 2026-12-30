// echoclip.link/changelog with the versions already in the page. The page used to arrive with only "Loading…" and
// site.js filled it in, so search engines and AI answers that don't run scripts saw no versions at all and went by
// older copies. The server now writes a plain list into the page; site.js still swaps in the one with filters.
const esc = (t) => String(t ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);

/// a "What changed?" text in its parts, for this page and for site.js (/changes?parts=1). Newer texts are whole sentences or have a
/// ";" between two things: those stay whole. Only one long sentence is a list of things with commas, as the first texts were (27 Dec 2026:
/// "If Echo crashes, it starts again by itself" stood there as two new things). Nothing is cut inside quotes and brackets.
export function noteParts(n) {
  const t = String(n || ""), cut = (from, at) => {
    const out = []; let cur = "", q = false, br = 0;
    for (let i = 0; i < from.length; i++) {
      const ch = from[i];
      if (ch === '"') q = !q; else if (ch === "(") br++; else if (ch === ")" && br) br--;
      if (!q && !br && at(ch, from.slice(i + 1, i + 3), cur)) { out.push(cur); cur = ""; } else cur += ch;
    }
    return [...out, cur].map((x) => x.trim().replace(/\.$/, "")).filter(Boolean);
  };
  let out = cut(t, (ch, next) => ch === ";" || (ch === "." && /^\s+["A-Z0-9]/.test(next)));
  // "It's off until you turn it on" says nothing without the sentence before it
  out = out.reduce((l, x) => (l.length && /^(It|It's|They|That|This)\b/.test(x) ? [...l.slice(0, -1), `${l.at(-1)}. ${x}`] : [...l, x]), []);
  if (out.length === 1 && !/^Fixed: /.test(out[0])) {
    // a comma right after "Something: Word" is a list of its own ("Light themes: Light, Paper and Match system")
    const list = cut(t, (ch, _, cur) => ch === "," && !/:\s*\S+$/.test(cur));
    if (!list.some((x) => /^(or|but|so) /i.test(x))) out = list.map((x) => x.replace(/^and /, ""));
  }
  return out.map((x) => x[0].toUpperCase() + x.slice(1));
}

const DAY = new Intl.DateTimeFormat("en-GB", { weekday: "long", day: "numeric", month: "long", year: "numeric", timeZone: "UTC" });

/// the plain list: a heading per day, each version with its parts
export function changesHtml(list) {
  if (!list || !list.length) return `<p class="sub">No versions listed yet.</p>`;
  let html = "", last = "";
  for (const x of list) {
    const d = DAY.format(new Date((x.at || 0) * 1000));
    if (d !== last) { html += `<h3 class="cday">${esc(d)}</h3>`; last = d; }
    html += `<article class="crel${x === list[0] ? " clatest" : ""}"><div class="chead"><b>${esc(x.version)}</b>${x === list[0] ? `<span class="new">Latest</span>` : ""}</div><ul>${noteParts(x.notes).map((p) => `<li><span>${esc(p)}</span></li>`).join("")}</ul></article>`;
  }
  return html + `<p class="sub cnote">Missing version numbers were internal test builds that never went out.</p>`;
}

/// the page itself: the site's own changelog.html with the list put in. `list` = the same versions /changes gives.
export async function changelogPage(req, env, list) {
  const page = await env.ASSETS.fetch(new Request(new URL("/changelog.html", req.url)));
  if (!page.ok) return page;
  const html = (await page.text()).replace(`<div class="changes" id="changes"><p class="sub">Loading…</p></div>`, `<div class="changes" id="changes">${changesHtml(list)}</div>`);
  return new Response(req.method === "HEAD" ? null : html, { headers: { "content-type": "text/html; charset=utf-8", "cache-control": "public, max-age=300", "x-content-type-options": "nosniff" } });
}
