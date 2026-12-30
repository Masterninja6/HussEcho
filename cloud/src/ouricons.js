// The icons of our own list (cloud/site/game-icons/, only pictures somebody looked at) before what players' Echos sent:
// "CS2" and "Resident Evil 7" stood there with a letter, and most Echos send Java's icon for Minecraft (27 Dec 2026). Such an icon's address is /g/<its file's name>.png.
import { sameKey } from "./onegame.js";

const at = (env, file) => env.ASSETS.fetch(new Request(`https://echoclip.link/game-icons/${file}`));
let list = null;

async function icons(env) {
  if (list) return list;
  try {
    const r = await at(env, "list.json");
    if (r.ok) list = (await r.json()).icons;
  } catch { /* a page without icons is better than no page */ }
  return list || {};
}

/// "" = we have none either
export async function ourIcon(env, game) {
  const all = await icons(env), k = sameKey(game);
  return Object.hasOwn(all, k) ? all[k].replace(/\.png$/, "") : "";
}

/// our icon in each row whose game has one
export async function withOurs(env, rows) {
  for (const r of rows) r.icon = (await ourIcon(env, r.game)) || r.icon;
  return rows;
}

/// GET /g/<name>-<number>.png
export async function ourIconFile(req, env, name) {
  const r = await at(env, `${name}.png`);
  if (!r.ok) return new Response("Not found", { status: 404 });
  return new Response(req.method === "HEAD" ? null : r.body, { headers: { "content-type": "image/png", "cache-control": "public, max-age=31536000, immutable", "x-content-type-options": "nosniff" } });
}
