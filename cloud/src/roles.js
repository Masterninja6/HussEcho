// Who is on Echo's team. The Moderator and Admin badges and what these people may do are one thing (27 Dec 2026): a badge given on the
// admin page makes the role, a role makes the badge, and taking one away takes both. Before, somebody could wear the Moderator badge and
// not be let in at /mod. A helper has no badge. The table "mods" is what every check of rights reads, this file is the only one that writes it.
const now = () => Math.floor(Date.now() / 1000);
/// the badges that come with rights. Only the owner gives them (badgebook.js: never on a moderator's list)
export const TEAM = ["admin", "mod"];

/// u = { id, email }, role = "admin" | "mod" | "helper" | "" (nobody special). -> the role they had, "" = none
export async function setRole(env, u, role) {
  const had = await env.DB.prepare("SELECT added, level FROM mods WHERE user_id = ?").bind(u.id).first();
  const off = TEAM.filter((b) => b !== role && !(b === "mod" && role === "admin"));   // an Admin may wear both
  await env.DB.batch([
    role ? env.DB.prepare("INSERT OR REPLACE INTO mods (user_id, email, added, level) VALUES (?, ?, ?, ?)").bind(u.id, u.email, had ? had.added : now(), role)
      : env.DB.prepare("DELETE FROM mods WHERE user_id = ?").bind(u.id),
    ...off.map((b) => env.DB.prepare("DELETE FROM badges WHERE user_id = ? AND badge = ?").bind(u.id, b)),
    ...(TEAM.includes(role) ? [env.DB.prepare("INSERT OR IGNORE INTO badges (user_id, badge, at) VALUES (?, ?, ?)").bind(u.id, role, now())] : []),
  ]);
  return had ? had.level || "mod" : "";
}

/// after a team badge was given or taken: the role that goes with the badges they wear now. -> that role
export async function roleOfBadges(env, userId, badge, on) {
  const u = await env.DB.prepare("SELECT id, email FROM users WHERE id = ?").bind(userId).first();
  if (!u) return "";
  const worn = ((await env.DB.prepare("SELECT badge FROM badges WHERE user_id = ? AND badge IN ('admin', 'mod')").bind(userId).all()).results || []).map((r) => r.badge);
  const had = await env.DB.prepare("SELECT level FROM mods WHERE user_id = ?").bind(userId).first();
  // "Moderator" taken from somebody who is only a helper changes nothing about that
  const role = TEAM.find((b) => worn.includes(b)) || (had && had.level === "helper" && !on ? "helper" : "");
  await setRole(env, u, role);
  return role;
}
