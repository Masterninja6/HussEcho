//! Clips picked in the Library and sent to the cloud together (27 Dec 2026). They are kept in cloud.json and go up with the round of
//! automatic uploads (clouds.rs `cloud_sync`), whatever "Upload automatically" says. So a full cloud, a clip that fails, "3 of 12", Cancel
//! and a restart in the middle work the way they do there.

use super::*;
use std::collections::BTreeSet;

/// The picks that still have to go up. One that's only there for its share link counts as not there: it would go with the link
fn left(st: &CloudState, in_cloud: impl Fn(&str) -> bool, here: impl Fn(&str) -> bool) -> BTreeSet<String> {
    let there = |rel: &String| in_cloud(rel) && !st.share_only.contains(rel) || st.dups.get(rel).is_some_and(|o| in_cloud(o));
    st.asked.iter().filter(|rel| here(rel) && !there(rel)).cloned().collect()
}

/// A clip's name in the cloud, with the ending it has on the disk: "x.MP4" was looked for as "x.mp4" and never found
pub(super) fn name_in_cloud(c: &ClipInfo) -> String {
    let file = Path::new(&c.path).file_name().map_or_else(|| format!("{}.mp4", c.name), |n| n.to_string_lossy().to_string());
    if c.folder.is_empty() { file } else { format!("{}/{file}", c.folder) }
}

/// The cloud's list has only .mp4 files, so the round would never send one of another kind
fn can_go(rel: &str) -> bool {
    Path::new(rel).extension().is_some_and(|x| x.eq_ignore_ascii_case("mp4"))
}

/// Signed out of a cloud. Without any left (`last`) nobody waits to go up any more: the next cloud can be somebody else's
pub(super) fn signed_out(st: &mut CloudState, last: bool) {
    st.files.clear();
    if last {
        st.asked.clear();
    }
}

impl Recorder {
    /// These clips go to the cloud. Returns how many of them aren't there yet, and their size
    pub fn cloud_ask(&self, paths: &[String]) -> Result<(usize, u64), String> {
        if !self.cloud_on() {
            return Err("Set up the cloud first (Settings → Cloud)".into());
        }
        let rels: BTreeSet<String> = paths.iter().filter_map(|p| self.rel_of(p)).filter(|r| can_go(r)).collect();
        if rels.is_empty() && !paths.is_empty() {
            return Err("Only MP4 clips can go to the cloud".into());
        }
        let _held = super::statelock::hold();
        let mut st = self.cloud_state();
        let had = std::mem::replace(&mut st.asked, rels);
        let cloud: std::collections::HashSet<&str> = st.files.iter().map(|f| f.rel.as_str()).collect();
        let root = self.clips_dir();
        let new = left(&st, |r| cloud.contains(r), |r| root.join(r).exists());
        let size = new.iter().filter_map(|r| fs::metadata(root.join(r)).ok()).map(|m| m.len()).sum();
        // asked for by hand: a Cancel or a failed try from before doesn't count any more
        UP_SKIPPED.lock().unwrap().retain(|r| !new.contains(r));
        uphold::again(&new);
        let n = new.len();
        st.asked = had;
        st.asked.extend(new);
        self.save_cloud_state(&st);
        Ok((n, size))
    }

    /// The round for them. One that runs already may have begun before they were picked, so it's waited for
    pub fn cloud_sync_asked(&self) {
        drop(self.cloud_lock.lock().unwrap_or_else(|e| e.into_inner()));
        self.cloud_sync_behind();
    }

    /// What is left of the picks at the start of a round
    pub(super) fn asked_left(&self, in_cloud: &std::collections::HashSet<String>) -> BTreeSet<String> {
        let _held = super::statelock::hold();
        let mut st = self.cloud_state();
        if st.asked.is_empty() {
            return BTreeSet::new();
        }
        let root = self.clips_dir();
        let still = left(&st, |r| in_cloud.contains(r), |r| root.join(r).exists());
        if still != st.asked {
            st.asked = still.clone();
            self.save_cloud_state(&st);
        }
        still
    }

    /// Cancel on one of them stops the rest too: nobody wants to press it forty times
    pub(super) fn asked_cancelled(&self) {
        let _held = super::statelock::hold();
        let mut st = self.cloud_state();
        log_line(&format!("cloud: the picked clips were cancelled ({} on the list)", st.asked.len()));
        st.asked.clear();
        self.save_cloud_state(&st);
    }

    /// Renamed or moved while it waits
    pub(super) fn asked_renamed(&self, old: &str, new: &str) {
        let _held = super::statelock::hold();
        let mut st = self.cloud_state();
        if st.asked.remove(old) {
            st.asked.insert(new.to_string());
            self.save_cloud_state(&st);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(v: &[&str]) -> BTreeSet<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn only_what_is_not_in_the_cloud_yet_goes_up() {
        let st = CloudState {
            asked: set(&["new.mp4", "there.mp4", "link.mp4", "twice.mp4", "deleted.mp4"]),
            share_only: set(&["link.mp4"]),
            dups: [("twice.mp4".to_string(), "there.mp4".to_string())].into(),
            ..Default::default()
        };
        let got = left(&st, |r| r == "there.mp4" || r == "link.mp4", |r| r != "deleted.mp4");
        assert_eq!(got, set(&["new.mp4", "link.mp4"]));
    }

    #[test]
    fn signing_out_empties_the_list() {
        let mut st = CloudState { asked: set(&["a.mp4"]), files: vec![Default::default()], ..Default::default() };
        signed_out(&mut st, false);
        assert!(st.files.is_empty() && st.asked.len() == 1, "another cloud is still there for it");
        signed_out(&mut st, true);
        assert!(st.asked.is_empty());
    }

    #[test]
    fn only_what_the_round_can_send_is_taken() {
        assert!(can_go("CS2/a.mp4") && can_go("a.MP4") && !can_go("a.mkv") && !can_go("a.webm") && !can_go("mp4"));
        let c = |path: &str, folder: &str| ClipInfo { path: path.into(), name: "a".into(), folder: folder.into(), size: 1, modified: 1 };
        assert_eq!(name_in_cloud(&c("/clips/CS2/a.MP4", "CS2")), "CS2/a.MP4");
        assert_eq!(name_in_cloud(&c("/clips/a.mp4", "")), "a.mp4");
    }

    /// Against a real cloud, a folder on this PC: HOME, XDG_CONFIG_HOME and TMPDIR on a scratch folder with rclone in it, ECHO_ASKED_CLOUD = an
    /// empty folder there.
    #[test]
    #[ignore]
    fn picked_clips_go_up_with_automatic_uploads_off() {
        let Ok(cloud) = std::env::var("ECHO_ASKED_CLOUD") else { return };
        let dir = std::env::temp_dir().join("asked-clips");
        fs::create_dir_all(dir.join("CS2")).unwrap();
        let rec = Recorder::new(Settings { clips_dir: dir.to_string_lossy().to_string(), ..Default::default() });
        rec.cloud_connect("folder", "", "", "", &std::collections::HashMap::from([("path".to_string(), cloud)])).unwrap();
        let mut s = rec.settings();
        (s.cloud_upload, s.cloud_free_after) = ("off".into(), true);
        rec.apply(s);
        for (i, n) in ["a.mp4", "CS2/b.mp4", "c.mp4", "fav.mp4"].iter().enumerate() {
            fs::write(dir.join(n), format!("clip {n}")).unwrap();
            let old = SystemTime::now() - Duration::from_secs(60 + i as u64);
            fs::File::options().write(true).open(dir.join(n)).unwrap().set_modified(old).unwrap();
        }
        rec.set_favorite("fav", true).unwrap();
        let p = |n: &str| dir.join(n).to_string_lossy().to_string();
        let names = || { let mut l: Vec<String> = rec.cloud_refresh().unwrap().into_iter().map(|f| f.rel).collect(); l.sort(); l };
        rec.cloud_sync();
        assert!(names().is_empty(), "automatic uploads are off");
        assert_eq!(rec.cloud_ask(&[p("a.mp4"), p("CS2/b.mp4")]).unwrap().0, 2);
        rec.cloud_sync_asked();
        assert_eq!(names(), ["CS2/b.mp4", "a.mp4"], "the picked ones and no others, not the favourite either");
        assert!(dir.join("a.mp4").exists(), "picked by hand: it stays on this PC, also with Free up space after uploading");
        assert_eq!(rec.cloud_ask(&[p("a.mp4"), p("c.mp4")]).unwrap().0, 1, "one is there already");
        // moved while it waits
        fs::rename(dir.join("c.mp4"), dir.join("CS2/c.mp4")).unwrap();
        rec.asked_renamed("c.mp4", "CS2/c.mp4");
        rec.cloud_sync_asked();
        assert_eq!(names(), ["CS2/b.mp4", "CS2/c.mp4", "a.mp4"]);
        assert!(rec.cloud_state().asked.is_empty(), "nothing waits any more");
        // taken out of the cloud on purpose: it doesn't come back by itself, but it does when it's picked again
        rec.cloud_delete("a.mp4").unwrap();
        rec.cloud_sync();
        assert!(!names().contains(&"a.mp4".to_string()));
        assert_eq!(rec.cloud_ask(&[p("a.mp4")]).unwrap().0, 1);
        rec.cloud_sync_asked();
        assert!(names().contains(&"a.mp4".to_string()));
        // cancelled: none of them goes up later
        assert_eq!(rec.cloud_ask(&[p("fav.mp4")]).unwrap().0, 1);
        rec.asked_cancelled();
        rec.cloud_sync_asked();
        assert!(!names().contains(&"fav.mp4".to_string()));
    }
}
