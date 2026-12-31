//! Home: rows of what is worth a look, and only the rows that have something - the clips nobody watched since they were saved (else the
//! latest ones), the edits that were left open, clips from this day in earlier years, and every game. Its clips are cards like the
//! library's (Card.idx = HOME_BASE + place), so playing, copying, sharing and the menu work the same.
//! Settings > Appearance switches the page off.
//!
//! "Seen" (stored in native_ui.json, never in the clips): a time + the names of newer clips already looked at. Everything saved before that
//! time counts as seen; when no new clip is left the time moves up and the names are dropped, so the list stays small. The first start
//! marks everything older than a day as seen. A clip becomes seen by playing, sending or editing it.

use crate::library::{self, Clip, LibModel};
use crate::{AppWindow, HomeEdit, HomeGame, HomeState};
use slint::{ComponentHandle, Image, ModelRc, VecModel};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

const KEY_T: &str = "home_seen_t";
const KEY_N: &str = "home_seen";
const KEY_ROOT: &str = "home_seen_root"; //: the clips folder the seen state belongs to
const FIRST_RUN_BACK: u64 = 24 * 3600;
/// how many clips a row has at most (the page shows as many as fit); together never more than 16 (hdr_home::open_clip)
const NEW: usize = 10;
const DAY: usize = 6;

struct Seen {
    t: u64,
    names: HashSet<String>,
}

thread_local! {
    static SEEN: RefCell<Option<Seen>> = const { RefCell::new(None) };
    /// the clips folder Home works on (set by fill): another folder = another seen state
    static ROOT: RefCell<String> = const { RefCell::new(String::new()) };
    /// new clips that were looked at while this Home is open: they stay where they are until it opens again
    static RUN: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
    /// pictures by file + its modification time
    static PICS: RefCell<HashMap<PathBuf, (SystemTime, Option<Image>)>> = RefCell::new(HashMap::new());
    /// the clips in the "Keep editing" row
    static EDITS: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
    /// clips a game tile waits for a picture of
    static TILES: RefCell<HashSet<PathBuf>> = RefCell::new(HashSet::new());
    static REFILL: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
}

/// Settings > Appearance > Home page
pub fn on() -> bool {
    library::echo_settings().and_then(|s| s.get("home_page").and_then(|v| v.as_bool())) != Some(false)
}

/// Echo opens in the library: picked so, or there is no Home
pub fn starts_in_library() -> bool {
    !on() || library::echo_settings().is_some_and(|s| s.get("start_page").and_then(|v| v.as_str()) == Some("library"))
}

/// Home is opened from another page: what was looked at meanwhile isn't new any more
pub fn opened() {
    RUN.with(|r| r.borrow_mut().clear());
}

/// something on Home changed that the library doesn't know of
pub fn again() {
    if let Some(f) = REFILL.with(|r| r.borrow().clone()) {
        f();
    }
}

fn secs(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn with_seen<R>(f: impl FnOnce(&mut Seen) -> R) -> R {
    SEEN.with(|s| {
        let mut s = s.borrow_mut();
        if s.is_none() {
            //: saved for another clips folder (the folder was changed) = start over for this one. A state saved
            // before the folder was stored (no home_seen_root yet) is taken for the current folder.
            let root = ROOT.with(|r| r.borrow().clone());
            let saved_root = crate::lib_fx::ui_get(KEY_ROOT).as_str().map(String::from);
            let same = saved_root.as_deref().is_none_or(|r| r == root);
            let t = crate::lib_fx::ui_get(KEY_T).as_u64().filter(|_| same);
            let names: HashSet<String> = if same {
                crate::lib_fx::ui_get(KEY_N).as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default()
            } else {
                HashSet::new()
            };
            let fresh = t.is_none() || saved_root.is_none();
            let t = t.unwrap_or_else(|| secs(SystemTime::now()).saturating_sub(FIRST_RUN_BACK));
            *s = Some(Seen { t, names });
            if fresh {
                let names: Vec<&String> = s.as_ref().map(|x| x.names.iter().collect()).unwrap_or_default();
                crate::lib_fx::ui_set(KEY_T, serde_json::json!(t));
                crate::lib_fx::ui_set(KEY_ROOT, serde_json::json!(root));
                crate::lib_fx::ui_set(KEY_N, if names.is_empty() { serde_json::Value::Null } else { serde_json::json!(names) });
            }
        }
        f(s.as_mut().unwrap())
    })
}

fn save_seen() {
    with_seen(|s| {
        let mut v: Vec<&String> = s.names.iter().collect();
        v.sort();
        crate::lib_fx::ui_set(KEY_T, serde_json::json!(s.t));
        crate::lib_fx::ui_set(KEY_ROOT, serde_json::json!(ROOT.with(|r| r.borrow().clone())));
        crate::lib_fx::ui_set(KEY_N, if v.is_empty() { serde_json::Value::Null } else { serde_json::json!(v) });
    });
}

/// clips that can be "new": real clips saved by Echo on this PC (not edited copies you made, not cloud-only
/// clips from another PC, not sound files)
fn can_be_new(c: &Clip) -> bool {
    !c.edited && !c.sound && c.cloud.is_none() && !c.gone.get()
}

/// a clip's key in the seen list and this run's list: "p:" + its place in the clips folder ("p:Valorant/Clip 1.mp4").
/// 11 Nov 2026: by name, two clips with one file name in two folders were one - seeing one hid the other.
fn key(c: &Clip) -> String {
    let file = c.path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_else(|| c.name.clone());
    if c.folder.is_empty() { format!("p:{file}") } else { format!("p:{}/{file}", c.folder) }
}

fn is_seen(c: &Clip) -> bool {
    // a bare name (no "p:") was saved by an older Echo: it still counts for clips of that name, until the list is
    // cleared (no new clip left)
    with_seen(|s| secs(c.mtime) <= s.t || s.names.contains(&key(c)) || s.names.contains(&c.name))
}

/// not looked at since it was saved (Home's "new since you last looked", the library's NEW tag)
pub fn is_new(c: &Clip) -> bool {
    can_be_new(c) && !is_seen(c)
}

/// mark one clip seen (and remember it for this run's list). Saves at once (a tiny file).
fn mark_seen(lib: &LibModel, idx: usize) {
    let c = lib.clip(idx);
    if !is_new(&c) {
        return;
    }
    with_seen(|s| {
        s.names.insert(key(&c));
    });
    RUN.with(|r| r.borrow_mut().insert(key(&c)));
    // no new clip left: move the time up to the newest clip and forget the names (keeps the file small)
    let all = lib.all();
    if !all.iter().any(|c| is_new(c)) {
        let newest = all.iter().map(|c| secs(c.mtime)).max().unwrap_or(0);
        with_seen(|s| {
            s.t = s.t.max(newest);
            s.names.clear();
        });
    }
    save_seen();
}

/// every new clip was looked at (the button on Home)
fn all_seen(lib: &LibModel) {
    let newest = lib.all().iter().map(|c| secs(c.mtime)).max().unwrap_or(0);
    with_seen(|s| {
        s.t = s.t.max(newest);
        s.names.clear();
    });
    RUN.with(|r| r.borrow_mut().clear());
    save_seen();
    lib.changed_all();
}

/// the first row: (clip ids, newest first; how many are new). None new = the latest clips
fn first_row(lib: &LibModel) -> (Vec<usize>, usize) {
    let mut ids: Vec<usize> = (0..lib.len()).filter(|&i| !lib.clip(i).gone.get()).collect();
    ids.sort_by(|&a, &b| lib.clip(b).mtime.cmp(&lib.clip(a).mtime).then(b.cmp(&a)));
    let run = RUN.with(|r| r.borrow().clone());
    let new: Vec<usize> = ids.iter().copied().filter(|&i| is_new(&lib.clip(i)) || run.contains(&key(&lib.clip(i)))).collect();
    let n = new.len();
    let mut row = if n > 0 { new } else { ids };
    row.truncate(NEW);
    (row, n)
}

/// Home's rows. `refill` = fills it again
pub fn fill(a: &AppWindow, lib: &Rc<LibModel>, refill: Rc<dyn Fn()>) {
    REFILL.with(|r| *r.borrow_mut() = Some(refill));
    //: the clips folder changed (Settings) -> its own seen state; this run's list starts over
    let root = lib.root().to_string_lossy().to_string();
    if ROOT.with(|r| *r.borrow() != root) {
        ROOT.with(|r| *r.borrow_mut() = root);
        SEEN.with(|s| *s.borrow_mut() = None);
        opened();
    }
    a.set_home_on(on());
    if !on() {
        return lib.set_home(vec![]);
    }
    let t0 = std::time::Instant::now();
    let (row, new) = first_row(lib);
    let day: Vec<usize> = crate::hdr_home::this_day(lib).into_iter().filter(|i| !row.contains(i)).take(DAY).collect();
    let h = a.global::<HomeState>();
    h.set_first(row.len() as i32);
    h.set_new(new as i32);
    h.set_day(day.len() as i32);
    lib.set_home([row, day].concat());
    // the rest is only made while it can be seen
    if a.get_view() == "home" {
        edits(a, lib);
        games(a, lib);
    }
    let ms = t0.elapsed().as_millis();
    if ms > 150 {
        crate::edui::elog(format!("home: filled in {ms} ms"));
    }
}

/// another video took this clip's place (Replace)
pub fn new_file(path: &std::path::Path) {
    PICS.with(|p| p.borrow_mut().remove(path));
    again();
}

/// "Keep editing": the edits that were left open (drafts.rs)
fn edits(a: &AppWindow, lib: &LibModel) {
    let list = crate::drafts::list(lib);
    let cards: Vec<HomeEdit> = list
        .iter()
        .take(DAY)
        .map(|(c, _, at)| {
            let p = pic(&c.thumb());
            HomeEdit { title: c.shown.as_str().into(), when: library::ago(*at).into(), has_pic: p.is_some(), pic: p.unwrap_or_default() }
        })
        .collect();
    EDITS.with(|e| *e.borrow_mut() = list.into_iter().take(DAY).map(|(c, _, _)| c.path.clone()).collect());
    a.global::<HomeState>().set_edits(ModelRc::new(VecModel::from(cards)));
}

/// a click in Home. True = it has to be filled again
pub fn act(a: &AppWindow, lib: &Rc<LibModel>, what: &str) -> bool {
    let edit = |n: &str| EDITS.with(|e| e.borrow().get(n.parse::<usize>().ok()?).cloned()).and_then(|f| Some((lib.index_of_path(&f)?, f)));
    if what == "seen" {
        all_seen(lib);
        return true;
    }
    if let Some(id) = what.strip_prefix("game:") {
        a.invoke_pick_filter(id.into());
    } else if let Some((i, _)) = what.strip_prefix("edit:").and_then(edit) {
        crate::ed_session::STRAIGHT.with(|s| s.set(Some(true)));
        crate::open_editor(i);
    } else if let Some((i, f)) = what.strip_prefix("edit-x:").and_then(edit) {
        let ask = format!("The clip \"{}\" stays. What you changed in the editor goes.", lib.clip(i).shown);
        crate::confirm_box(a, "Delete this edit?", &ask, "Delete", move |_| {
            crate::drafts::gone(&f);
            again();
        });
    }
    false
}

/// "Your games": every top folder with clips (the library's FOLDERS list), the most recently played first, each with
/// its icon, "N clips · size" and the picture of its newest clip. Open = the library on that folder.
fn games(a: &AppWindow, lib: &LibModel) {
    let all = lib.all();
    // which top folders are games - Echo detected the game (games.json), it has a game icon, a game's clips go
    // there (folder_alias), or Echo named its clips after it ("FiveM 2026-11-08 ..."). Others ("Mixed", "escape") are
    // plain folders: a folder icon and "folder · N clips"
    let known: HashSet<String> = library::json_cached(&crate::settings::path().with_file_name("games.json"))
        .and_then(|v| v.as_object().map(|m| m.keys().map(|k| k.to_lowercase()).collect()))
        .unwrap_or_default();
    let alias: HashSet<String> = library::echo_settings()
        .and_then(|v| v.get("folder_alias").and_then(|m| m.as_object().map(|m| m.values().filter_map(|x| x.as_str().map(|s| s.to_lowercase())).collect())))
        .unwrap_or_default();
    let mut out: Vec<(SystemTime, HomeGame)> = vec![];
    for n in lib.nav_items().into_iter().filter(|n| n.id.starts_with("game:") && n.depth == 0) {
        let f = n.folder.to_string();
        let clips: Vec<&Rc<Clip>> = all.iter().filter(|c| c.game == f || c.folder == f || c.folder.starts_with(&format!("{f}/"))).collect();
        let Some(newest) = clips.iter().max_by_key(|c| c.mtime) else { continue };
        let bytes: u64 = clips.iter().map(|c| c.size).sum();
        let fl = f.to_lowercase();
        // "<folder> 2026-..." = a clip Echo named after this game
        let named = |c: &&Rc<Clip>| {
            let nl = c.name.to_lowercase();
            nl.strip_prefix(&fl).is_some_and(|rest| rest.starts_with(" 20") && rest.chars().nth(5).is_some_and(|d| d == '-'))
        };
        let game = n.has_img || known.contains(&fl) || alias.contains(&fl) || clips.iter().any(named);
        let many = format!("{} clip{}", clips.len(), if clips.len() == 1 { "" } else { "s" });
        let p = pic(&newest.thumb());
        // a clip no card has shown yet (just imported) has no picture: have it made, the tile gets it when it's there
        if p.is_none() && newest.cloud.is_none() && !newest.gone.get() && !newest.thumb().exists() {
            if let Some(i) = lib.index_of_path(&newest.path) {
                TILES.with(|t| t.borrow_mut().insert(newest.path.clone()));
                crate::lib_thumbs::missing(i, &newest.path, &newest.thumbs);
            }
        }
        out.push((
            newest.mtime,
            HomeGame {
                id: n.id.clone(),
                name: n.label.clone(),
                sub: if game { format!("{many} · {}", library::fmt_size(bytes)) } else { format!("folder · {many}") }.into(),
                initial: n.label.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default().into(),
                has_icon: n.has_img,
                icon: n.img.clone(),
                game,
                has_pic: p.is_some(),
                pic: p.unwrap_or_default(),
            },
        ));
    }
    // games first (most recently played first), then plain folders (newest first)
    out.sort_by(|x, y| y.1.game.cmp(&x.1.game).then(y.0.cmp(&x.0)));
    a.global::<HomeState>().set_games(ModelRc::new(VecModel::from(out.into_iter().map(|g| g.1).collect::<Vec<_>>())));
}

/// a clip's missing picture was made (lib_thumbs.rs): a game tile waited for it
pub fn made(clip: &std::path::Path) {
    if TILES.with(|t| t.borrow_mut().remove(clip)) {
        again();
    }
}

fn pic(p: &std::path::Path) -> Option<Image> {
    let t = std::fs::metadata(p).and_then(|m| m.modified()).ok()?;
    if let Some((t0, img)) = PICS.with(|c| c.borrow().get(p).cloned()) {
        if t0 == t {
            return img;
        }
    }
    let img = library::decode(p).map(Image::from_rgb8);
    PICS.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() > 64 {
            c.clear();
        }
        c.insert(p.to_path_buf(), (t, img.clone()));
    });
    img
}

///: ffprobe's AVERAGE frame rate of a 60 fps recording is often 59.6-59.9 (uneven frames): show the usual rate
/// it was recorded at when it is within 2 % of one (59.94 / 29.97 shown as 60 / 30, like games do), else the number
pub fn fps_text(f: f64) -> String {
    const STD: [f64; 12] = [23.976, 24.0, 25.0, 29.97, 30.0, 48.0, 50.0, 59.94, 60.0, 120.0, 144.0, 240.0];
    let near = STD.iter().copied().filter(|s| (f - s).abs() / s < 0.02).min_by(|a, b| (f - a).abs().total_cmp(&(f - b).abs()));
    match near {
        Some(s) if (s - 23.976).abs() < 0.001 => "23.976".into(),
        Some(s) => format!("{:.0}", s.round()),
        None if (f - f.round()).abs() < 0.05 => format!("{:.0}", f.round()),
        None => format!("{f:.2}"),
    }
}

pub fn res_short(w: u32, h: u32) -> String {
    let s = w.min(h);
    match s {
        2160 => "4K".into(),
        0 => "-".into(),
        _ => format!("{s}p"),
    }
}

/// a clip played, sent or edited anywhere has been looked at: not new on Home any more
pub fn seen_idx(lib: &LibModel, idx: usize) {
    if idx < lib.len() {
        mark_seen(lib, idx);
    }
}

/// 11 Nov 2026: the clip `idx` is about to be rewritten in place (player Trim > Replace): the new file gets a
/// new date, which made an old, already seen clip "NEW SINCE YOU LAST LOOKED" again. Call BEFORE the library reloads
/// it (its old date still decides whether it was seen); a seen clip stays seen under its place in the folder.
pub fn keep_seen(lib: &LibModel, idx: usize) {
    if idx >= lib.len() {
        return;
    }
    let c = lib.clip(idx);
    if !can_be_new(&c) || is_new(&c) {
        return;
    }
    with_seen(|s| {
        s.names.insert(key(&c));
    });
    save_seen();
}

/// a button on a clip card, in the library or on Home: sending or editing a clip is looking at it
pub fn card_act(lib: &LibModel, row: usize, what: &str) {
    if what.starts_with("copy") || matches!(what, "link" | "cloud" | "edit" | "cap") {
        if let Some(i) = lib.index_at(row) {
            seen_idx(lib, i);
        }
    }
}

// ---------- a Community clip ----------
/// The window side of an open clip: its player, asking for it and its comments, and everything that is pressed on its page.
pub mod clip {
    use crate::copy::home::{refresh, sign_in, swap, token, SITE};
    use crate::community::clip::{self, chat, clock, door, full, parse, Press, Stop};
    use crate::community::play::{Do, Now, Player};
    use crate::community::state::{with, CLIP};
    use crate::community::turns::{self, After};
    use crate::community::{clip_draw, draw, onscreen};
    use crate::hover_vid::shown;
    use crate::i18n::tr;
    use crate::{AppWindow, Cc, CcSaid, CcSide, Play};
    use serde_json::{json, Value};
    use slint::{ComponentHandle, Model, VecModel};
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::time::Instant;

    thread_local! {
        static ON: RefCell<Option<Player>> = const { RefCell::new(None) };
        /// one more with every clip: an answer or a picture of the one before is dropped
        static GEN: Cell<u64> = const { Cell::new(0) };
        static SAID: Rc<VecModel<CcSaid>> = Rc::default();
        /// the player was let go while the window was hidden, at this second
        static SLEPT: Cell<Option<f64>> = const { Cell::new(None) };
        static HOLD: RefCell<clip::Hold> = RefCell::default();
    }

    /// the server's word for a clip that was taken down or never was on the page
    const GONE: &str = "This clip isn't public";

    fn go(d: Do) {
        ON.with(|p| if let Some(p) = p.borrow().as_ref() { p.go(d) });
    }
    fn still(gen: u64) -> bool {
        GEN.with(|g| g.get()) == gen
    }

    pub fn wire(a: &AppWindow) {
        crate::hover_vid::feed::setup(a);
        a.global::<crate::Emo>().on_find(|t| crate::pl_sticker::over(&t));
        super::suggest::wire(a);
        let g = a.global::<Cc>();
        g.set_said(SAID.with(|s| s.clone()).into());
        let w = a.as_weak();
        g.on_act(move |what, arg| {
            if let (Some(a), Some(x)) = (w.upgrade(), parse(&what, &arg)) {
                press(&a, x);
            }
        });
        let w = a.as_weak();
        g.on_seek(move |f, rough| {
            if let Some(a) = w.upgrade() {
                let g = a.global::<Cc>();
                let to = (f * g.get_dur()) as f64;
                g.set_at(f);
                g.set_now(clock(to).into());
                // like on the website: it stands still while the line is dragged and plays on after it
                if rough && HOLD.with(|h| h.borrow_mut().grab(!g.get_paused() && !g.get_ended())) {
                    go(Do::Pause(true));
                }
                go(Do::Seek(to, rough));
                if !rough && HOLD.with(|h| h.borrow_mut().drop_at(to, Instant::now())) {
                    go(Do::On);
                }
            }
        });
        let w = a.as_weak();
        g.on_wide(move |px, round| {
            if let Some(a) = w.upgrade() {
                let real = a.window().scale_factor();
                go(Do::Wide((px * real) as u32, (round * real) as u32));
                go(Do::Screen(crate::hdr_home::screen_hz(&a)));
            }
        });
        g.on_sight(|on| {
            SIGHT.set(on);
            go(Do::Sight(on));
        });
    }

    /// starts playing it at once and asks what it is meanwhile
    pub fn open(a: &AppWindow, id: &str) {
        if ON.with(|p| p.borrow().is_some()) && with(|s| s.watch.id == id) {
            return;
        }
        let gen = GEN.with(|g| g.replace(g.get() + 1) + 1);
        with(|s| {
            s.watch.open(id);
            s.watch.played.insert(id.into());
            s.came(CLIP, true);
        });
        let g = a.global::<Cc>();
        g.set_has_frame(false);
        shown::clear(a, onscreen::Place::Page);
        for f in [Cc::set_paused, Cc::set_ended, Cc::set_failed, Cc::set_held, Cc::set_has_next, Cc::set_sending] {
            f(&g, false);
        }
        g.set_wait(true);
        g.set_at(0.0);
        g.set_ahead(0.0);
        g.set_now(clock(0.0).into());
        HOLD.with(|h| *h.borrow_mut() = Default::default());
        // the speed that was picked last, also after a restart
        let speed = with(|s| {
            s.watch.speed = s.watch.speed.or_else(|| crate::lib_fx::ui_get("community_speed").as_f64().filter(|v| (0.1..=4.0).contains(v)));
            s.watch.speed()
        });
        g.set_speed(speed as f32);
        g.set_talk("".into());
        g.set_draft("".into());
        g.set_reply("".into());
        g.set_answer("".into());
        SAID.with(|s| s.set_vec(vec![]));
        SLEPT.set(None);
        // back from the Library or Settings: it stands where it was
        let from = with(|s| s.left_at.take()).filter(|l| l.0 == id).map(|l| l.1);
        begin(a, gen, from.unwrap_or(0.0));
        if from.is_some() { go(Do::Pause(true)) }
        load(a);
    }

    thread_local!(static SIGHT: std::cell::Cell<bool> = const { std::cell::Cell::new(true) });

    fn begin(a: &AppWindow, gen: u64, from: f64) {
        let w = a.as_weak();
        let p = Player::start(move || {
            let _ = w.upgrade_in_event_loop(move |a| frame(&a, gen));
        });
        crate::uistall::mark("a Community clip opened");
        onscreen::begins();
        let (id, speed) = with(|s| (s.watch.id.clone(), s.watch.speed()));
        p.go(Do::Sight(SIGHT.get()));
        p.go(Do::Screen(crate::hdr_home::screen_hz(a)));
        p.go(Do::Volume(volume(a)));
        p.go(Do::Speed(speed));
        p.go(Do::From(from));
        p.go(Do::Load(format!("{}/s/{id}.mp4", crate::lib_net::ec_api())));
        ON.with(|x| *x.borrow_mut() = Some(p));
    }

    /// the window was hidden for a while: the player and its picture go from memory, `beat` brings them back where it was
    pub fn rest() {
        let Some(p) = ON.with(|p| p.borrow_mut().take()) else { return };
        SLEPT.set(Some(p.take().1.at));
        if let Some(a) = crate::UI.with(|u| u.borrow().as_ref().and_then(|w| w.upgrade())) {
            a.global::<Cc>().set_has_frame(false);
            shown::clear(&a, onscreen::Place::Page);
        }
    }

    pub fn stop(a: &AppWindow) {
        let at = ON.with(|p| p.borrow_mut().take()).map(|p| p.take().1).map(|n| if n.end { 0.0 } else { n.at });
        let Some(at) = at.or(SLEPT.take()) else { return };
        if a.get_view() != "home" { with(|s| s.left_at = Some((s.watch.id.clone(), at))) }
        GEN.with(|g| g.set(g.get() + 1));
        let g = a.global::<Cc>();
        if g.get_full() {
            screen(a, false);
        }
        g.set_has_frame(false);
        shown::clear(a, onscreen::Place::Page);
        with(|s| {
            s.watch.open("");
            // a new round: a clip may come up again the next time somebody watches
            s.watch.played.clear();
        });
    }

    /// once a second: Echo's own player and a hidden window have the sound to themselves
    pub fn beat(a: &AppWindow) {
        let g = a.global::<Cc>();
        if a.window().is_visible() && !a.window().is_minimized() {
            if let Some(at) = SLEPT.take() {
                begin(a, GEN.with(|g| g.get()), at);
                go(Do::Pause(true));
            }
        }
        if ON.with(|p| p.borrow().is_some()) && !g.get_paused() && (a.get_player_open() || !a.window().is_visible()) {
            go(Do::Pause(true));
        }
    }

    fn volume(a: &AppWindow) -> f64 {
        let p = a.global::<Play>();
        if p.get_muted() { 0.0 } else { p.get_volume() as f64 * 100.0 }
    }

    /// there is a new picture, or the time moved
    fn frame(a: &AppWindow, gen: u64) {
        if !still(gen) {
            return;
        }
        let Some((pic, now)) = ON.with(|p| p.borrow().as_ref().map(|p| p.take())) else { return };
        let g = a.global::<Cc>();
        if let Some(b) = pic {
            shown::put(a, onscreen::Place::Page, b);
            g.set_has_frame(true);
        }
        if let Some(m) = ON.with(|p| p.borrow().as_ref().map(|p| p.made())) { onscreen::made(&m, !now.paused && !now.wait && !now.end && SIGHT.get()) }
        let Now { at, dur, ahead, paused, wait, end, failed } = now;
        if dur > 0.0 {
            g.set_dur(dur as f32);
            g.set_len(clock(dur).into());
            g.set_ahead((ahead / dur) as f32);
        }
        if HOLD.with(|h| h.borrow_mut().free(at, Instant::now())) {
            g.set_now(clock(at).into());
            if dur > 0.0 {
                g.set_at((at / dur) as f32);
            }
        }
        // while the line is dragged neither the button changes nor does the end card come up
        if HOLD.with(|h| h.borrow().dragging()) {
            return;
        }
        g.set_paused(paused && !end);
        g.set_wait(wait || !g.get_has_frame());
        g.set_failed(failed);
        if end && !g.get_ended() {
            let next = with(|s| clip::next(&s.watch.sides, &s.watch.played).cloned());
            g.set_has_next(next.is_some());
            if let Some(n) = next {
                g.set_next(clip_draw::mini(&n).c);
            }
            g.set_next_in(0.0);
            g.set_held(a.global::<crate::Po>().get_step() > 0 || !crate::community::mode::wants("co_next"));
        }
        g.set_ended(end);
        if with(|s| s.watch.seen(at)) {
            let url = format!("{}/s/{}/view", crate::lib_net::ec_api(), with(|s| s.watch.id.clone()));
            crate::lib_net::bg(move || crate::lib_net::request("POST", &url, vec![], None, 15), |_| {});
        }
    }

    pub fn load(a: &AppWindow) {
        let gen = GEN.with(|g| g.get());
        let id = with(|s| s.watch.id.clone());
        crate::lib_net::call_ui(a, "GET", &format!("/app/clip?id={id}"), String::new(), None, move |a, r| {
            if !still(gen) {
                return;
            }
            // gone only when the server says so. Any other no leaves a clip that is here alone
            let (gone, v) = match r {
                Ok(v) => (false, full(&v)),
                Err(e) => (e.starts_with(GONE), None),
            };
            with(|s| {
                s.watch.gone = gone;
                s.came(CLIP, v.is_some() || gone || s.watch.full.is_some());
                if let Some((f, mut sides)) = v {
                    let blocked = s.mine.as_ref().map(|m| m.blocked.clone()).unwrap_or_default();
                    for x in &mut sides {
                        x.clips.retain(|c| !blocked.contains(&c.by.h));
                    }
                    sides.retain(|x| !x.clips.is_empty());
                    (s.watch.full, s.watch.sides) = (Some(f), sides);
                }
            });
            if gone {
                stop(a);
                with(|s| s.watch.gone = true);
            }
            refresh(a);
        });
        talk(a);
    }

    fn talk(a: &AppWindow) {
        let gen = GEN.with(|g| g.get());
        let id = with(|s| s.watch.id.clone());
        // a Like that is on its way: what the server says now is from before it
        let busy = turns::busy(&id);
        crate::lib_net::call_ui(a, "GET", &format!("/s/{id}/talk"), token(), None, move |a, r| {
            if !still(gen) {
                return;
            }
            let c = r.ok().as_ref().and_then(chat);
            a.global::<Cc>().set_talk_missing(c.is_none() && with(|s| s.watch.chat.is_none()));
            let Some(mut c) = c else { return };
            with(|s| {
                if let Some(old) = s.watch.chat.as_ref().filter(|_| busy || turns::busy(&id)) {
                    (c.liked, c.likes) = (old.liked, old.likes);
                }
                s.watch.chat = Some(c);
            });
            refresh(a);
        });
    }

    /// what is known about the clip, into its page
    pub fn draw(a: &AppWindow) {
        let g = a.global::<Cc>();
        let signed = !token().is_empty();
        with(|s| {
            let Some(f) = s.watch.full.as_ref() else { return };
            let c = draw::cell(&crate::community::pages::Cell::Clip(f.card.clone(), 0), 960, false, false);
            let me = s.mine.as_ref().and_then(|m| m.me.as_ref()).is_some_and(|m| m.h == f.card.by.h);
            g.set_follows(s.follows(&f.card.by.h));
            g.set_mine(me || s.watch.chat.as_ref().is_some_and(|c| c.owner));
            if g.get_len().is_empty() || !g.get_has_frame() {
                g.set_len(c.dur.clone());
            }
            // the badges once per clip: each one with a picture of its own fetches that
            if g.get_c().id != c.id {
                crate::lib_badges::fill(&f.marks, f.premium, f.made, |m| g.set_badges(m));
            }
            g.set_c(c);
            g.set_icon(crate::community::pics::at(&f.card.icon, 28, 0.0));
            g.set_about(f.about.clone().into());
            g.set_stats(clip_draw::stats(&f.card).into());
            g.set_fans(if f.fans > 0 { crate::pagelook::counted(f.fans, "{} follower", "{} followers") } else { format!("@{}", f.card.by.h) }.into());
            set(&g.get_facts(), clip::facts(f).into_iter().map(Into::into).collect(), |m| g.set_facts(m));
            let sides = s.watch.sides.iter().map(|x| CcSide { title: clip_draw::heading(x, &s.watch).into(), clips: Rc::new(VecModel::from(x.clips.iter().map(clip_draw::mini).collect::<Vec<_>>())).into() }).collect::<Vec<_>>();
            // the same clips stay as they are, or every picture would come up again
            let ids = |v: &[CcSide]| v.iter().flat_map(|x| x.clips.iter().map(|m| (m.c.id, m.c.pic))).collect::<Vec<_>>();
            if ids(&sides) != ids(&g.get_sides().iter().collect::<Vec<_>>()) {
                g.set_sides(Rc::new(VecModel::from(sides)).into());
            }
            let Some(c) = s.watch.chat.as_ref() else {
                g.set_likes(if f.card.likes > 0 { f.card.likes.to_string() } else { String::new() }.into());
                return;
            };
            g.set_likes(if c.likes > 0 { c.likes.to_string() } else { String::new() }.into());
            g.set_liked(c.liked);
            g.set_talk(if c.talk { "on" } else { "off" }.into());
            g.set_talk_on(c.talk);
            g.set_signed(signed);
            let door = door(signed, c);
            g.set_door(door.into());
            g.set_can_write(door.is_empty());
            g.set_likes_first(s.watch.by_likes);
            g.set_hint(match (door, &c.stop) {
                ("signin", _) => tr("Sign in to write a comment"),
                ("profile", _) => tr("Make a profile to write a comment"),
                ("said", Stop::Said(s)) => tr(s),
                _ => tr("Only people the clip's owner follows can comment here."),
            }.into());
            g.set_count(clip_draw::count(c).into());
            let blocked = s.mine.as_ref().map(|m| m.blocked.clone()).unwrap_or_default();
            SAID.with(|m| draw::sync(m, clip_draw::said(c, signed, &blocked, s.watch.by_likes)));
        });
    }
    /// a small list that is only handed over when it changed
    fn set(old: &slint::ModelRc<slint::SharedString>, new: Vec<slint::SharedString>, f: impl FnOnce(slint::ModelRc<slint::SharedString>)) {
        if old.iter().collect::<Vec<_>>() != new {
            f(Rc::new(VecModel::from(new)).into());
        }
    }

    fn screen(a: &AppWindow, on: bool) {
        a.global::<Cc>().set_full(on);
        a.window().set_fullscreen(on);
        if !on {
            crate::focus::back(a);
        }
    }

    fn press(a: &AppWindow, x: Press) {
        let g = a.global::<Cc>();
        let id = with(|s| s.watch.id.clone());
        match x {
            Press::Play => go(Do::Pause(!g.get_paused())),
            Press::Replay => {
                g.set_ended(false);
                if g.get_failed() {
                    // it broke off in the middle: on from there, with a new player (the old one may never have started)
                    let at = if g.get_has_frame() { g.get_at() as f64 * g.get_dur() as f64 } else { 0.0 };
                    g.set_failed(false);
                    begin(a, GEN.with(|g| g.get()), at);
                } else {
                    go(Do::Seek(0.0, false));
                    go(Do::Pause(false));
                }
            }
            Press::Speed(v) => {
                with(|s| s.watch.speed = Some(v));
                crate::lib_fx::ui_set("community_speed", v.into());
                g.set_speed(v as f32);
                go(Do::Speed(v));
            }
            Press::Volume => go(Do::Volume(volume(a))),
            Press::Full => screen(a, !g.get_full()),
            Press::Next => {
                // Echo went to the tray while it counted down: the next clip played there for a moment, with its sound
                if !a.window().is_visible() {
                    a.global::<Cc>().set_held(true);
                } else if let Some(n) = with(|s| clip::next(&s.watch.sides, &s.watch.played).map(|c| c.id.clone())) {
                    swap(a, n);
                }
            }
            Press::Link => {
                if let Some(l) = with(|s| s.watch.full.as_ref().map(clip::link)) {
                    let ok = crate::lib_net::copy_text(&l).is_ok();
                    crate::toast(a, tr(if ok { "Link copied" } else { "Couldn't copy" }));
                }
            }
            Press::Web => {
                go(Do::Pause(true));
                crate::open_url(&format!("{SITE}/s/{id}"));
            }
            Press::Get => {
                let title = with(|s| s.watch.full.as_ref().map(|f| f.card.title.clone())).unwrap_or_default();
                crate::getclip::start(format!("{}/s/{id}.mp4", crate::lib_net::ec_api()), title);
            }
            Press::Report(0) => crate::open_url(&format!("{SITE}/report?s={id}")),
            Press::Report(n) => crate::open_url(&format!("{SITE}/report?c={n}")),
            Press::Like => {
                let on = !g.get_liked();
                if token().is_empty() {
                    return sign_in(a);
                }
                // whether I like it already isn't known yet
                if with(|s| s.watch.chat.is_none()) {
                    return talk(a);
                }
                like(a, id, on);
            }
            Press::LikeWord(n) => {
                if token().is_empty() {
                    return sign_in(a);
                }
                let on = with(|s| s.watch.chat.as_ref().and_then(|c| c.said.iter().find(|s| s.id == n)).is_some_and(|s| !s.liked));
                like_word(a, n, on);
            }
            Press::TalkAgain => talk(a),
            Press::Order => {
                with(|s| s.watch.by_likes = !s.watch.by_likes);
                draw(a);
            }
            Press::Answer(n) => {
                g.set_fail("".into());
                if !g.get_can_write() {
                    return sign_in(a);
                }
                let shut = with(|s| {
                    s.watch.answer = if s.watch.answer == n { 0 } else { n };
                    s.watch.answer == 0
                });
                let who = with(|s| s.watch.chat.as_ref().and_then(|c| c.said.iter().find(|s| s.id == n)).map(|s| s.by.name.clone())).unwrap_or_default();
                g.set_reply("".into());
                g.set_answer_hint(crate::i18n::tr_with("Answer {}", &who).into());
                g.set_answer(if shut { String::new() } else { n.to_string() }.into());
                if shut {
                    crate::focus::back(a);
                }
            }
            Press::Say(t) => say(a, id, t, 0),
            Press::Reply(t) => say(a, id, t, with(|s| s.watch.answer)),
            Press::Delete(n) => {
                let mine = with(|s| s.watch.chat.as_ref().and_then(|c| c.said.iter().find(|s| s.id == n)).is_some_and(|s| s.mine));
                crate::confirm_box(a, "Delete this comment?", if mine { "It's gone for everybody, answers to it too." } else { "The comment is gone for everybody, answers to it too." }, "Delete", move |a| {
                    write(a, format!("/c/{n}/remove"), json!({}), |a, r| if r.is_ok() { talk(a) });
                });
            }
            Press::Block(h) => {
                let title = crate::i18n::tr_with("Block {}?", &format!("@{h}"));
                crate::confirm_box(a, &title, "They can't like or comment on your clips or your wall anymore and stop following you. You can undo it on their profile page.", "Block", move |a| {
                    write(a, "/block".into(), json!({ "handle": h.clone(), "on": true }), move |a, r| {
                        if r.is_ok() {
                            crate::home_inbox::people::blocked(a, &h, true);
                        }
                    });
                });
            }
            Press::Talk => {
                let on = !g.get_talk_on();
                write(a, "/my/public".into(), json!({ "id": id, "talk": on }), |a, r| if r.is_ok() { talk(a) });
            }
            Press::Edit => {
                if let Some(f) = with(|s| s.watch.full.clone()) {
                    crate::copy::post::edit(a, &f, g.get_talk_on());
                }
            }
            Press::Off => crate::confirm_box(a, "Take this clip off the Community page?", "Its link keeps working for everybody who has it.", "Take it off", move |a| {
                let gen = GEN.with(|g| g.get());
                write(a, "/my/public".into(), json!({ "id": id, "public": false }), move |a, r| {
                    if r.is_ok() {
                        with(|s| s.lapse());
                        leave(a, gen);
                    }
                });
            }),
            Press::End => crate::confirm_box(a, "Stop sharing this clip?", "The link stops working for everybody, and the clip leaves the Community page with its likes and comments. The clip itself stays in Echo.", "Stop sharing", move |a| {
                let gen = GEN.with(|g| g.get());
                write(a, "/share/remove".into(), json!({ "id": id }), move |a, r| {
                    if r.is_ok() {
                        crate::cloud::refresh_views(); // the server says it's gone, and the Shared marks go
                        with(|s| s.lapse());
                        leave(a, gen);
                    }
                });
            }),
        }
    }

    /// this clip isn't on the page any more: back to where it was opened from, or the list that is open by now is asked again
    fn leave(a: &AppWindow, gen: u64) {
        if still(gen) { crate::copy::home::back(a) } else { crate::copy::home::changed_there(a) }
    }

    /// a moderator did something about clip `id` ("" = a comment under it); off = it isn't on the page any more
    pub fn moderated(a: &AppWindow, id: &str, off: bool) {
        if !off { return talk(a) }
        with(|s| s.lapse());
        if with(|s| s.watch.id == id) { leave(a, GEN.with(|g| g.get())) }
    }

    /// shown at once; `turns` sends one at a time, and a no takes it back
    fn like(a: &AppWindow, id: String, on: bool) {
        show_like(a, &id, on);
        if turns::press(&id, on) {
            send_like(a, id, on);
        }
    }
    fn show_like(a: &AppWindow, id: &str, on: bool) {
        if with(|s| s.watch.id == id && { s.watch.like(on); true }) {
            draw(a);
        }
    }
    fn send_like(a: &AppWindow, id: String, on: bool) {
        write(a, format!("/s/{id}/like"), json!({ "on": on }), move |a, r| match turns::back(&id, r.is_ok()) {
            After::Send(on) => send_like(a, id, on),
            After::Undo(was) => show_like(a, &id, was),
            After::Same => {}
        });
    }
    fn like_word(a: &AppWindow, n: i64, on: bool) {
        with(|s| s.watch.like_word(n, on));
        draw(a);
        if turns::press(&n.to_string(), on) {
            send_word(n, on, a, |a, n, on| {
                with(|s| s.watch.like_word(n, on));
                draw(a);
            }, talk);
        }
    }
    /// a like on a comment, under a clip or on a wall; `show` puts it back, `again` asks for the comments anew
    pub fn send_word(n: i64, on: bool, a: &AppWindow, show: fn(&AppWindow, i64, bool), again: fn(&AppWindow)) {
        write_then(a, format!("/c/{n}/like"), json!({ "on": on }), true, move |a, r| match turns::back(&n.to_string(), r.is_ok()) {
            After::Send(on) => send_word(n, on, a, show, again),
            After::Undo(was) => show(a, n, was),
            After::Same => {}
        }, again);
    }

    fn say(a: &AppWindow, id: String, text: String, parent: i64) {
        if a.global::<Cc>().get_sending() {
            return;
        }
        let gen = GEN.with(|g| g.get());
        a.global::<Cc>().set_sending(true);
        write(a, format!("/s/{id}/comment"), json!({ "text": text, "parent": parent }), move |a, r| {
            if !still(gen) {
                return;
            }
            let g = a.global::<Cc>();
            g.set_sending(false);
            g.set_fail(r.as_ref().err().map(|e| tr(e)).unwrap_or_default().into());
            if r.is_ok() {
                sent(a, Some(parent > 0));
                crate::focus::back(a);
                talk(a);
            }
        });
    }

    /// the words are on the page now: their field is empty again, the other one keeps what's in it
    fn sent(a: &AppWindow, answer: Option<bool>) {
        let g = a.global::<Cc>();
        match answer {
            Some(true) => {
                with(|s| s.watch.answer = 0);
                g.set_answer("".into());
                g.set_reply("".into());
            }
            Some(false) => g.set_draft("".into()),
            None => {}
        }
    }

    /// asks the server to keep something of mine. What it says no to is shown here; the two questions it may have (a profile, 13 or
    /// older) are asked, and after a yes it goes once more
    fn write(a: &AppWindow, path: String, body: Value, done: impl FnOnce(&AppWindow, Result<Value, String>) + 'static) {
        // what was written says so itself, under the words that weren't taken
        let loud = !path.ends_with("/comment");
        let answer = clip::is_answer(&body);
        write_then(a, path, body, loud, done, move |a| {
            sent(a, answer);
            talk(a);
        });
    }
    /// `loud` = a no is shown at the bottom of the window; `again` = after the yes to a question it went once more and the server took it
    pub fn write_then(a: &AppWindow, path: String, body: Value, loud: bool, done: impl FnOnce(&AppWindow, Result<Value, String>) + 'static, again: impl Fn(&AppWindow) + Clone + 'static) {
        let t = token();
        if t.is_empty() {
            done(a, Err(String::new()));
            return sign_in(a);
        }
        let (p, b) = (path.clone(), body.clone());
        crate::lib_net::call_ui(a, "POST", &path, t.clone(), Some(body), move |a, r| match r {
            Err(e) if e.contains("or older?") => {
                // taken back now, done after the yes
                done(a, Err(String::new()));
                crate::ask(a, &tr(&e), "It's asked once, before your first comment.", &[("No", "", ""), ("Yes, I am", "ok", "primary")], None, "ok", move |a, v, _| {
                    if v != "ok" {
                        return;
                    }
                    let (p, b, t, again) = (p.clone(), b.clone(), t.clone(), again.clone());
                    crate::lib_net::call_ui(a, "POST", "/my/age", t.clone(), Some(json!({})), move |a, r| match r {
                        Ok(_) => crate::lib_net::call_ui(a, "POST", &p, t, Some(b), move |a, r| match r {
                            Ok(_) => again(a),
                            Err(e) => crate::toast(a, tr(&e)),
                        }),
                        Err(e) => crate::toast(a, tr(&e)),
                    });
                });
            }
            Err(e) if e.starts_with("You need a profile first") => {
                done(a, Err(String::new()));
                crate::ask(a, "Make your profile first", "Your comments have your name next to them, so it takes a profile. It's free and takes a minute.", &[("Cancel", "", ""), ("Make my profile", "ok", "primary")], None, "ok", |a, v, _| {
                    if v == "ok" {
                        sign_in(a);
                    }
                });
            }
            r => {
                if let (Err(e), true) = (&r, loud) {
                    crate::toast(a, tr(e));
                }
                done(a, r);
            }
        });
    }
}

// ---------- the one question ----------
/// "Do you want Community in Echo?" over Home, once, for people who had Echo before it. community/choice.rs decides when.
pub mod choice {
    use crate::community::{choice, mode};
    use crate::{AppWindow, Ch, Dlg, DropG, Ecm, Ed, Play, Po, Shots, Su, Tour, Upd, S};
    use slint::ComponentHandle;
    use std::cell::Cell;

    thread_local! {
        static CALM: Cell<u32> = const { Cell::new(0) };
        /// what the open setup knew about it
        static OFFERED: Cell<bool> = const { Cell::new(false) };
        /// "What's new" had its turn at this start
        static NEWS: Cell<bool> = const { Cell::new(false) };
    }
    pub fn after_news() {
        NEWS.with(|n| n.set(true));
    }

    pub fn wire(a: &AppWindow) {
        let w = a.as_weak();
        a.global::<Ch>().on_done(move |yes| {
            let Some(a) = w.upgrade() else { return };
            // a yes that can't be written leaves the window open, so the click isn't lost (a no is what Echo does anyway)
            if let (Err(e), true) = (keep(yes), yes) {
                crate::edui::elog(format!("community: the answer couldn't be saved: {e}"));
                return crate::toast(&a, crate::i18n::tr("Couldn't save that. Try again in a moment."));
            }
            a.global::<Ch>().set_open(false);
            super::super::copy::home::changed(&a);
            crate::cloud::redraw();
            crate::focus::back(&a);
        });
    }

    fn keep(yes: bool) -> Result<(), String> {
        let Some(st) = crate::setup::store() else { return Err(String::new()) };
        st.borrow_mut().write(&[("community", yes.into())])?;
        // the recorder writes the same file: a save of its own in the same moment could have put the old one back
        slint::Timer::single_shot(std::time::Duration::from_secs(2), move || {
            if !mode::chosen(crate::library::echo_settings().as_ref()) {
                let _ = st.borrow_mut().write(&[("community", yes.into())]);
            }
        });
        Ok(())
    }
    /// the setup is done or was skipped: its step counts as an answer, so the question never comes on top of it
    pub fn setup_done() {
        if mode::offered() && !mode::chosen(crate::library::echo_settings().as_ref()) {
            let _ = keep(false);
        }
    }

    fn look(a: &AppWindow) -> choice::Look {
        let (su, play, upd) = (a.global::<Su>(), a.global::<Play>(), a.global::<Upd>());
        let open = a.get_player_open();
        choice::Look {
            chosen: mode::chosen(crate::library::echo_settings().as_ref()),
            offered: true,
            home: a.get_view() == "home",
            front: crate::hover_vid::may_play(a),
            game: !a.get_rec_game().is_empty(),
            playing: open && !play.get_paused(),
            other: su.get_open() || su.get_pick_open() || a.global::<Tour>().get_step() >= 0 || upd.get_on() && upd.get_btn() == "Got it"
                || a.global::<Dlg>().get_open() || a.global::<Ed>().get_open() || a.global::<Po>().get_step() > 0
                || open || !NEWS.with(|n| n.get()) || a.global::<S>().get_listening() || a.global::<Ecm>().get_open()
                || a.global::<Shots>().get_view_open() || a.global::<DropG>().get_on() || crate::over::any_menu(a),
        }
    }

    /// once a second
    pub fn beat(a: &AppWindow) {
        let offered = mode::offered();
        // the server's answer came while the setup is open: its step comes too
        if a.global::<Su>().get_open() {
            if OFFERED.with(|o| o.replace(offered)) != offered {
                crate::setup::redraw();
            }
        }
        if !offered || a.global::<Ch>().get_open() {
            return;
        }
        let l = look(a);
        let mut calm = CALM.with(|c| c.get());
        let now = choice::ask(&mut calm, &l, || crate::lib_fx::once("community_choice"));
        CALM.with(|c| c.set(calm));
        if now {
            a.global::<Ch>().set_yes(false);
            a.global::<Ch>().set_open(true);
        }
    }
}

/// Who I follow and who I blocked: every button for it - on a clip, in the lists, on a person's page, on a wall - ends here,
/// so the other pages show it at once too.
pub mod people {
    use crate::community::state::with;
    use crate::community::turns::{self, After};
    use crate::AppWindow;
    use serde_json::json;
    use std::rc::Rc;

    /// Follow or not. `show` draws the button that was pressed: right away, and again if the server says no
    pub fn follow(a: &AppWindow, token: String, h: &str, on: bool, show: Rc<dyn Fn(&AppWindow, bool)>) {
        set(a, h, on);
        show(a, on);
        if turns::press(&format!("@{h}"), on) {
            send(a, token, h.into(), on, show);
        }
    }

    fn send(a: &AppWindow, token: String, h: String, on: bool, show: Rc<dyn Fn(&AppWindow, bool)>) {
        crate::lib_net::call_ui(a, "POST", "/follow", token.clone(), Some(json!({ "handle": h, "on": on })), move |a, r| match turns::back(&format!("@{h}"), r.is_ok()) {
            After::Send(on) => send(a, token, h, on, show),
            After::Same => with(|s| s.asked = None),
            After::Undo(was) => {
                set(a, &h, was);
                show(a, was);
                if let Err(e) = r {
                    crate::toast(a, crate::i18n::tr(&e));
                }
            }
        });
    }

    fn set(a: &AppWindow, h: &str, on: bool) {
        with(|s| s.set_follow(h, on));
        crate::copy::home::refresh(a);
    }

    /// the server has blocked @h, or let them be again
    pub fn blocked(a: &AppWindow, h: &str, on: bool) {
        with(|s| {
            s.set_block(h, on);
            s.asked = None;
        });
        crate::copy::home::refresh(a);
    }
}

/// The Community search box while somebody types: asks for what fits and fills the list under it.
pub mod suggest {
    use crate::community::state::{find_path, with};
    use crate::community::suggest::{rows, step, words, Row};
    use crate::community::{draw, pics};
    use crate::i18n::tr;
    use crate::pagelook::counted;
    use crate::{AppWindow, Sug, SugRow};
    use slint::{ComponentHandle, ModelRc, VecModel};
    use std::cell::RefCell;

    thread_local! {
        /// the newest words (an answer for older ones comes too late) and the rows that are shown
        static LAST: RefCell<(String, Vec<Row>)> = RefCell::default();
    }

    pub fn wire(a: &AppWindow) {
        let g = a.global::<Sug>();
        let w = a.as_weak();
        g.on_step(move |down| {
            let Some(a) = w.upgrade() else { return };
            let g = a.global::<Sug>();
            let to = LAST.with(|l| step(&l.borrow().1, usize::try_from(g.get_on()).ok(), down));
            g.set_on(to.map_or(-1, |i| i as i32));
        });
        let w = a.as_weak();
        g.on_ask(move |typed| {
            let Some(a) = w.upgrade() else { return };
            let q = words(&typed).unwrap_or_default();
            LAST.with(|l| l.borrow_mut().0 = q.clone());
            if q.is_empty() || show(&a, &q) {
                return a.global::<Sug>().set_open(!q.is_empty());
            }
            crate::lib_net::call_ui(&a, "GET", &find_path(&q), String::new(), None, move |a, r| {
                let Ok(v) = r else { return };
                with(|s| s.finds(&q, v));
                if LAST.with(|l| l.borrow().0 == q) {
                    a.global::<Sug>().set_open(show(a, &q));
                }
            });
        });
    }

    fn show(a: &AppWindow, q: &str) -> bool {
        let Some(found) = with(|s| s.found(q).map(|l| rows(q, l, s.mine.as_ref().map_or(&[], |m| &m.blocked)))) else { return false };
        let g = a.global::<Sug>();
        g.set_on(-1);
        g.set_rows(ModelRc::new(VecModel::from(found.iter().cloned().map(row).collect::<Vec<_>>())));
        LAST.with(|l| l.borrow_mut().1 = found);
        true
    }

    fn row(r: Row) -> SugRow {
        let clips = |n: u64| if n > 0 { counted(n, "{} clip", "{} clips") } else { String::new() };
        let base = SugRow { pic: -1, ..Default::default() };
        match r {
            Row::Head(h) => SugRow { k: "head".into(), title: tr(h).into(), ..base },
            Row::Game(g) => SugRow { k: "game".into(), id: g.name.clone().into(), pic: pics::at(if g.icon.is_empty() { &g.pic } else { &g.icon }, 64, 0.0), title: g.name.into(), n: clips(g.n).into(), ..base },
            Row::Person(p) => {
                let by = draw::by(&p.by);
                SugRow { k: "person".into(), id: p.by.h.clone().into(), title: by.name.clone(), sub: format!("@{}", p.by.h).into(), n: clips(p.n).into(), by, ..base }
            }
            Row::Clip(c) => {
                let c = draw::cell(&crate::community::pages::Cell::Clip(c, 0), 160, false, false);
                let sub = if c.game.is_empty() { c.by.name.to_string() } else { format!("{} · {}", c.by.name, c.game) };
                SugRow { k: "clip".into(), id: c.id, title: c.title, sub: sub.into(), pic: c.pic, ..base }
            }
            Row::All(q) => SugRow { k: "all".into(), title: crate::i18n::tr_with("See everything for “{}”", &q).into(), id: q.into(), ..base },
            Row::None(q) => SugRow { k: "none".into(), title: crate::i18n::tr_with("Nothing found for “{}”.", &q).into(), ..base },
        }
    }
}
