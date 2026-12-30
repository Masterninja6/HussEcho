//! The sidebar's folder tree (Huss, 27 Dec 2026): a folder with folders in it opens and closes like in Windows. The open ones
//! are remembered in native_ui.json ("folders_open"); all are closed at first. The nav model keeps every row - the Move
//! menu and the list's name need them - a row in a closed folder only has `hide`.

use crate::{AppWindow, NavItem};
use slint::{ComponentHandle, Model};
use std::cell::RefCell;
use std::collections::BTreeSet;

thread_local! {
    static OPEN: RefCell<Option<BTreeSet<String>>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut BTreeSet<String>) -> R) -> R {
    OPEN.with(|o| {
        f(o.borrow_mut().get_or_insert_with(|| {
            crate::lib_fx::ui_get("folders_open").as_array().map(|v| v.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default()
        }))
    })
}

/// every folder above this one: "PS4/Call of Duty/BO" -> "PS4", "PS4/Call of Duty"
fn above(f: &str) -> impl Iterator<Item = &str> {
    f.match_indices('/').map(move |(i, _)| &f[..i])
}

/// has it folders inside, is it open, is it in a closed one. `next` is the row below (sub-folders come right after their folder)
fn state(f: &str, next: &str, open: &BTreeSet<String>) -> (bool, bool, bool) {
    let kids = next.strip_prefix(f).is_some_and(|r| r.starts_with('/'));
    (kids, kids && open.contains(f), above(f).any(|p| !open.contains(p)))
}

/// fills kids / open / hide of a new list
pub fn mark(nav: &mut [NavItem]) {
    with(|open| {
        for i in 0..nav.len() {
            if nav[i].folder.is_empty() {
                continue;
            }
            let next = nav.get(i + 1).map(|n| n.folder.clone()).unwrap_or_default();
            (nav[i].kids, nav[i].open, nav[i].hide) = state(&nav[i].folder, &next, open);
        }
    });
}

/// the same on the list that is shown, only the rows that change
fn show(a: &AppWindow) {
    let nav = a.get_nav();
    let mut all: Vec<NavItem> = nav.iter().collect();
    mark(&mut all);
    let alias = crate::library::folder_alias();
    for (i, mut n) in all.into_iter().enumerate() {
        if !n.hide && !n.folder.is_empty() && nav.row_data(i).is_some_and(|o| o.hide) {
            crate::LIB.with(|l| {
                if let Some(lib) = l.borrow().as_ref() { lib.fill_folder_icon(&mut n, &alias); }
            });
        }
        if nav.row_data(i).is_some_and(|o| (o.kids, o.open, o.hide) != (n.kids, n.open, n.hide)) {
            nav.set_row_data(i, n);
        }
    }
}

fn change(a: &AppWindow, f: impl FnOnce(&mut BTreeSet<String>) -> bool) {
    let list = with(|o| f(o).then(|| o.iter().cloned().collect::<Vec<_>>()));
    if let Some(l) = list {
        crate::lib_fx::ui_set("folders_open", serde_json::json!(l));
        show(a);
    }
}

/// opens this folder and the ones above it
pub fn reveal(a: &AppWindow, folder: &str) {
    if folder.is_empty() {
        return;
    }
    change(a, |o| {
        let n = o.len();
        o.extend(above(folder).map(String::from));
        o.insert(folder.to_string());
        o.len() != n
    });
}

pub fn wire(app: &AppWindow) {
    let w = app.as_weak();
    app.on_folder_fold(move |folder| {
        let Some(a) = w.upgrade() else { return };
        let closing = with(|o| o.contains(folder.as_str()));
        // the open list is in a folder that closes: its folder takes over, like in Windows
        if closing && a.get_view() == "library" && a.get_filter().starts_with(&format!("game:{folder}/")) {
            a.invoke_pick_filter(format!("game:{folder}").into());
        }
        change(&a, |o| if closing { o.remove(folder.as_str()) } else { o.insert(folder.to_string()) });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tree() {
        let open: BTreeSet<String> = ["PS4".to_string()].into();
        assert_eq!(state("PS4", "PS4/Apex Legends", &open), (true, true, false));
        assert_eq!(state("PS4/Call of Duty", "PS4/Call of Duty/BO", &open), (true, false, false));
        assert_eq!(state("PS4/Call of Duty/BO", "PS4/Call of Duty/MW", &open), (false, false, true));
        assert_eq!(state("Call of Duty", "Call of Duty 2", &open), (false, false, false));
    }
}
