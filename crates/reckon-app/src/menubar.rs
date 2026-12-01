//! The Reckon icon in the macOS menu bar, and the window settings that keep
//! the floating sheet window above other apps. GPUI has neither, so both
//! talk to AppKit directly.
//!
//! The menu is rebuilt each time it opens (`menuNeedsUpdate:`), so it always
//! lists the sheets as they are in the folder. A click is sent down a channel
//! to the app, which handles it outside AppKit's menu tracking.

// objc 0.2's macros test `feature = "cargo-clippy"`, which newer Rust warns
// about in every crate that uses them.
#![allow(unexpected_cfgs)]

use std::cell::RefCell;
use std::sync::mpsc::Sender;
use std::sync::Once;

use gpui::Window;
use objc::declare::ClassDecl;
use objc::runtime::{Class, Object, Sel, NO, YES};
use objc::{class, msg_send, sel, sel_impl};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

type Id = *mut Object;
const NIL: Id = std::ptr::null_mut();

/// What a click in the menu bar menu asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// Open this sheet (a file name in the sheets folder) in the floating
    /// window.
    OpenSheet(String),
    /// A new sheet in the floating window.
    NewSheet,
    /// Bring the main window forward (opening it if it was closed).
    OpenMain,
    QuickCalc,
    Quit,
}

/// How many sheets the menu lists, most recently edited first.
const MENU_SHEETS: usize = 12;
/// Longest sheet title shown in the menu, in characters.
const MENU_TITLE_CHARS: usize = 44;

const TAG_NEW: isize = -1;
const TAG_MAIN: isize = -2;
const TAG_QUICK: isize = -3;
const TAG_QUIT: isize = -4;

thread_local! {
    static TX: RefCell<Option<Sender<Command>>> = const { RefCell::new(None) };
    /// The file behind each sheet item, by its tag, as last listed.
    static FILES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// The status item, for `report`.
    static ITEM: RefCell<usize> = const { RefCell::new(0) };
}

fn ns_string(s: &str) -> Id {
    unsafe {
        let obj: Id = msg_send![class!(NSString), alloc];
        let obj: Id = msg_send![obj, initWithBytes: s.as_ptr() length: s.len() encoding: 4usize];
        msg_send![obj, autorelease]
    }
}

/// The menu's target: it rebuilds the menu before it opens and passes
/// clicks on.
fn target_class() -> &'static Class {
    static DECLARE: Once = Once::new();
    DECLARE.call_once(|| {
        let mut decl = ClassDecl::new("ReckonMenuTarget", class!(NSObject))
            .expect("ReckonMenuTarget is declared once");
        unsafe {
            decl.add_method(
                sel!(menuNeedsUpdate:),
                menu_needs_update as extern "C" fn(&Object, Sel, Id),
            );
            decl.add_method(sel!(pick:), pick as extern "C" fn(&Object, Sel, Id));
        }
        decl.register();
    });
    Class::get("ReckonMenuTarget").expect("ReckonMenuTarget is registered")
}

fn add_item(menu: Id, target: Id, title: &str, tag: isize, enabled: bool) -> Id {
    unsafe {
        let item: Id = msg_send![class!(NSMenuItem), alloc];
        let item: Id = msg_send![item,
            initWithTitle: ns_string(title)
            action: sel!(pick:)
            keyEquivalent: ns_string("")];
        let _: () = msg_send![item, setTarget: target];
        let _: () = msg_send![item, setTag: tag];
        let _: () = msg_send![item, setEnabled: if enabled { YES } else { NO }];
        let _: () = msg_send![menu, addItem: item];
        let _: () = msg_send![item, release];
        item
    }
}

fn add_separator(menu: Id) {
    unsafe {
        let sep: Id = msg_send![class!(NSMenuItem), separatorItem];
        let _: () = msg_send![menu, addItem: sep];
    }
}

/// A sheet's title cut to fit the menu.
fn menu_title(title: &str) -> String {
    let title = title.trim();
    if title.is_empty() {
        return "Untitled".into();
    }
    if title.chars().count() <= MENU_TITLE_CHARS {
        return title.to_string();
    }
    let cut: String = title.chars().take(MENU_TITLE_CHARS - 1).collect();
    format!("{}…", cut.trim_end())
}

extern "C" fn menu_needs_update(this: &Object, _: Sel, menu: Id) {
    let target = this as *const Object as Id;
    let sheets = crate::calc::sheets_dir()
        .map(|d| reckon_core::sheets::list(&d))
        .unwrap_or_default();
    unsafe {
        let _: () = msg_send![menu, removeAllItems];
    }
    add_item(menu, target, "Open in Floating Window", 0, false);
    let shown: Vec<_> = sheets.into_iter().take(MENU_SHEETS).collect();
    if shown.is_empty() {
        add_item(menu, target, "No sheets", 0, false);
    }
    for (i, sheet) in shown.iter().enumerate() {
        let item = add_item(menu, target, &menu_title(&sheet.title), i as isize, true);
        unsafe {
            let _: () = msg_send![item, setIndentationLevel: 1isize];
        }
    }
    FILES.with(|f| *f.borrow_mut() = shown.into_iter().map(|s| s.file).collect());
    add_item(menu, target, "New Sheet", TAG_NEW, true);
    add_separator(menu);
    add_item(menu, target, "Open Reckon Window", TAG_MAIN, true);
    add_item(menu, target, "Quick Calc", TAG_QUICK, true);
    add_separator(menu);
    add_item(menu, target, "Quit Reckon", TAG_QUIT, true);
}

extern "C" fn pick(_: &Object, _: Sel, sender: Id) {
    let tag: isize = unsafe { msg_send![sender, tag] };
    let command = match tag {
        TAG_NEW => Some(Command::NewSheet),
        TAG_MAIN => Some(Command::OpenMain),
        TAG_QUICK => Some(Command::QuickCalc),
        TAG_QUIT => Some(Command::Quit),
        i if i >= 0 => FILES.with(|f| f.borrow().get(i as usize).cloned().map(Command::OpenSheet)),
        _ => None,
    };
    if let Some(c) = command {
        TX.with(|tx| {
            if let Some(tx) = tx.borrow().as_ref() {
                let _ = tx.send(c);
            }
        });
    }
}

/// Puts the Reckon icon in the menu bar. Clicks arrive on `tx`.
pub fn install(tx: Sender<Command>) {
    TX.with(|t| *t.borrow_mut() = Some(tx));
    unsafe {
        let bar: Id = msg_send![class!(NSStatusBar), systemStatusBar];
        // NSVariableStatusItemLength
        let item: Id = msg_send![bar, statusItemWithLength: -1.0f64];
        // Kept for the life of the app: the status bar does not own it.
        let _: () = msg_send![item, retain];
        let button: Id = msg_send![item, button];
        let image: Id = msg_send![class!(NSImage),
            imageWithSystemSymbolName: ns_string("plus.forwardslash.minus")
            accessibilityDescription: ns_string("Reckon")];
        if image != NIL {
            // A template image takes the menu bar's colours, light or dark.
            let _: () = msg_send![image, setTemplate: YES];
            let _: () = msg_send![button, setImage: image];
        } else {
            let _: () = msg_send![button, setTitle: ns_string("±")];
        }
        let _: () = msg_send![button, setToolTip: ns_string("Reckon")];

        let target: Id = msg_send![target_class(), new];
        let menu: Id = msg_send![class!(NSMenu), alloc];
        let menu: Id = msg_send![menu, initWithTitle: ns_string("Reckon")];
        let _: () = msg_send![menu, setAutoenablesItems: NO];
        // The menu does not keep its delegate, so the target lives on (it
        // is never released).
        let _: () = msg_send![menu, setDelegate: target];
        let _: () = msg_send![item, setMenu: menu];

        ITEM.with(|i| *i.borrow_mut() = item as usize);
    }
}

/// With RECKON_DEBUG set: whether the icon is in the menu bar, and where.
pub fn report() {
    let item = ITEM.with(|i| *i.borrow()) as Id;
    if item == NIL {
        return;
    }
    unsafe {
        let visible: bool = msg_send![item, isVisible];
        let button: Id = msg_send![item, button];
        let window: Id = msg_send![button, window];
        let frame: [f64; 4] = if window == NIL {
            [0.; 4]
        } else {
            msg_send![window, frame]
        };
        let on_screen: bool = if window == NIL {
            false
        } else {
            msg_send![window, isVisible]
        };
        eprintln!("reckon-app: menu bar icon visible {visible}, window on screen {on_screen}, frame {frame:?}");
    }
}

/// Whether Reckon is the active app.
pub fn app_is_active() -> bool {
    unsafe {
        let app: Id = msg_send![class!(NSApplication), sharedApplication];
        msg_send![app, isActive]
    }
}

fn ns_window(window: &Window) -> Option<Id> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::AppKit(h) = handle.as_raw() else {
        return None;
    };
    let w: Id = unsafe { msg_send![h.ns_view.as_ptr() as Id, window] };
    (w != NIL).then_some(w)
}

/// Lets a window show while Reckon is hidden (⌘H). Otherwise showing it
/// would unhide Reckon, and the main window would come back with it.
pub fn show_while_hidden(window: &Window) {
    if let Some(w) = ns_window(window) {
        unsafe {
            let _: () = msg_send![w, setCanHide: NO];
        }
    }
}

/// Keeps a pop-up window above other apps' windows and on screen when
/// Reckon is not the active app, instead of hiding with it.
pub fn keep_on_top(window: &Window) {
    let Some(w) = ns_window(window) else {
        return;
    };
    unsafe {
        let _: () = msg_send![w, setHidesOnDeactivate: NO];
        // NSFloatingWindowLevel: above ordinary windows, below menus and
        // system alerts.
        let _: () = msg_send![w, setLevel: 3isize];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_titles_are_cut_for_the_menu() {
        assert_eq!(menu_title("Groceries"), "Groceries");
        assert_eq!(menu_title("  "), "Untitled");
        let long = "A".repeat(60);
        let cut = menu_title(&long);
        assert_eq!(cut.chars().count(), MENU_TITLE_CHARS);
        assert!(cut.ends_with('…'));
    }
}
