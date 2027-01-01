//! The menu at the top of the screen, which only macOS has. Without it there is no Cmd+Q.
use crate::desk::{About, Back, CloseWindow, Forward, GoTo, OpenFiles, OpenFolder, SearchAll};
use gpui::*;
use gpui_component::input::{Copy, Cut, Paste, SelectAll};

actions!(menu, [Hide, HideOthers, ShowAll, Minimize, Quit]);

pub fn show(cx: &mut App) {
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &Minimize, cx| {
        // the window is busy until this action is over
        cx.defer(|cx| {
            if let Some(window) = cx.active_window() {
                let _ = window.update(cx, |_, window, _| window.minimize_window());
            }
        })
    });
    cx.bind_keys([
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("cmd-alt-h", HideOthers, None),
        KeyBinding::new("cmd-m", Minimize, None),
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-w", CloseWindow, None),
        KeyBinding::new("cmd-o", OpenFiles, None),
        KeyBinding::new("cmd-shift-o", OpenFolder, None),
    ]);
    let item = |name: &'static str, action: Box<dyn Action>| MenuItem::Action { name: name.into(), action, os_action: None, checked: false, disabled: false };
    let line = MenuItem::separator;
    cx.set_menus([
        Menu::new("RPF9 Browser").items([
            item("About RPF9 Browser", Box::new(About)),
            line(),
            item("Hide RPF9 Browser", Box::new(Hide)),
            item("Hide Others", Box::new(HideOthers)),
            item("Show All", Box::new(ShowAll)),
            line(),
            item("Quit RPF9 Browser", Box::new(Quit)),
        ]),
        Menu::new("File").items([item("Open Files...", Box::new(OpenFiles)), item("Open Folder...", Box::new(OpenFolder)), line(), item("Close Window", Box::new(CloseWindow))]),
        Menu::new("Edit").items([
            MenuItem::os_action("Cut", Cut, OsAction::Cut),
            MenuItem::os_action("Copy", Copy, OsAction::Copy),
            MenuItem::os_action("Paste", Paste, OsAction::Paste),
            MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
        ]),
        Menu::new("Go").items([item("Back", Box::new(Back)), item("Forward", Box::new(Forward)), line(), item("Go to a Path...", Box::new(GoTo)), item("Search", Box::new(SearchAll))]),
        Menu::new("Window").items([item("Minimize", Box::new(Minimize))]),
    ]);
}
