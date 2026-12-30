// Which address an update downloads from (16 Dec 2026).
// "latest" is deleted and made again at every publish, so an update offered a moment before a publish downloaded the
// NEW file (or nothing, while it was gone) and failed its signature check with the OLD signature. A Stable release's
// Windows installer is also kept at releases/download/v<version>/, which a publish never touches - but only when that
// copy was made by the same run as the signature: the release job says so ("fixed": true). A second run of the same
// version keeps the first run's copy (other bytes, other signature), and says false; so does a run whose copy failed.

/// files the fixed copy v<version> holds that the updater downloads (ci/public-build.yml "Fixed copy of this version")
export const FIXED_FILES = ["Echo-Setup.exe"];

/// the release push's "fixed" field: true only for Stable and only when the job said it made the copy in this run
export function fixedFlag(body, channel) {
  return channel === "stable" && body !== null && typeof body === "object" && body.fixed === true;
}

/// the download address for `file` of the release `rel` (version `version`) in the public repo `repo`
export function updateUrl(rel, file, version, repo) {
  const a = ((rel && rel.assets) || []).find((x) => x.name === file);
  const moving = a ? a.browser_download_url : "";
  if (rel && rel.fixed === true && /^\d+\.\d+\.\d+$/.test(String(version || "")) && FIXED_FILES.includes(file) && repo) {
    return `https://github.com/${repo}/releases/download/v${version}/${encodeURIComponent(file)}`;
  }
  return moving;
}

// ----- our own copy of the update files (28 Dec 2026) -----
// GitHub's server near somebody often has to fetch a new release from America first, at 0.3 to 3 MB/s. The release job also puts the
// two files the updater loads into our storage (ci/own-files.py), one folder per build, and names the folder in its push. An answer to
// Echo keeps `url` = GitHub and gets our address as `own`: a newer Echo tries that first, an older one doesn't know it and stays on GitHub.
// On purpose: Russia and Spain slow Cloudflare down or block it, and an old Echo there would never get an update again.
export const OWN_BASE = "https://files.echoclip.link/";
export const OWN_FILES = ["Echo-Setup.exe", "Echo-x86_64.AppImage"];
const OWN_FOLDER = /^app\/(\d{1,4}\.\d{1,4}\.\d{1,6}(?:-(?:beta|dev)\.\d{1,6})?)-[0-9a-f]{12}$/;

/// the push's "own": the folder, only when it's a folder of this very version
export function ownFolder(body, version) {
  const f = body && typeof body.own === "string" ? body.own : "", m = OWN_FOLDER.exec(f);
  return m && m[1] === version ? f : undefined;
}

/// {own: address} for the answer to Echo, or {} (no copy, another file, the switch off:own_files)
export function ownAnswer(rel, file, version, flags) {
  const folder = ownFolder(rel, version);
  if (!folder || !OWN_FILES.includes(file) || !((rel && rel.assets) || []).some((a) => a.name === file) || (flags || []).includes("off:own_files")) return {};
  return { own: `${OWN_BASE}${folder}/${file}` };
}

/// every folder the server can still name, for the tidying up after a release: the newest build of each channel, held and paused ones too.
/// undefined = it couldn't be read, then nothing may be removed
export async function ownFolders(env) {
  try {
    const rows = ((await env.DB.prepare("SELECT rel FROM pushedrel").all()).results) || [];
    return rows.map((r) => JSON.parse(r.rel).own).filter((f) => typeof f === "string");
  } catch { return undefined; }
}
