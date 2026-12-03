//! Window chrome: the toolbar, the settings panel, and the text-size and
//! window actions behind the standard menus and shortcuts.

use gpui::{
    div, prelude::*, px, svg, App, ClickEvent, Context, FontWeight, Keystroke, MouseButton,
    MouseDownEvent, Pixels, Point, ScrollHandle, SharedString, Subscription, Window, WindowBounds,
};
use reckon_core::sheets;

use super::{
    swatch_el, Calc, CheckForUpdates, CloseSettings, CloseWindow, Minimize, OpenAbout, OpenHelp,
    OpenSettings, ReportIssue, ToggleFullScreen, ZoomIn, ZoomOut, ZoomReset, ZoomWindow, DEFAULT_FONT_SIZE,
};
use crate::hotkey;
use crate::update::{self, State as UpdateState};
use crate::theme::{Theme, THEMES};

pub(super) const TOOLBAR_H: f32 = 38.;
/// Room for the macOS close/minimise/zoom buttons at the toolbar's left.
const WINDOW_BUTTONS_W: f32 = 78.;

const HOME_URL: &str = "https://github.com/appliedsyntax/reckon";
const GUIDE_URL: &str = "https://github.com/appliedsyntax/reckon/blob/main/docs/user-guide.md";
const ISSUES_URL: &str = "https://github.com/appliedsyntax/reckon/issues";
const LICENSES_URL: &str =
    "https://github.com/appliedsyntax/reckon/blob/main/THIRD_PARTY_LICENSES.txt";

pub(super) struct SettingsPanel {
    /// Set while waiting for the user to press a new quick-calc shortcut:
    /// it intercepts every keystroke before key bindings see it.
    recorder: Option<Subscription>,
    /// Outcome of the last shortcut change.
    note: Option<SharedString>,
    /// Whether Reckon starts at login (macOS), read when the panel opens.
    login: bool,
    scroll: ScrollHandle,
}

fn login_enabled() -> bool {
    #[cfg(target_os = "macos")]
    return crate::login::enabled();
    #[cfg(not(target_os = "macos"))]
    return false;
}

/// A small icon button for the toolbar and panels.
fn icon_button(
    id: &'static str,
    icon: &'static str,
    theme: &Theme,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let (muted, text, hover) = (theme.muted, theme.text, theme.highlight);
    div()
        .id(id)
        .group(id)
        .w(px(30.))
        .h(px(24.))
        .rounded(px(6.))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .child(
            svg()
                .path(icon)
                .size(px(16.))
                .text_color(muted)
                .group_hover(id, move |s| s.text_color(text)),
        )
        // Keep a double-click on a button from zooming the window.
        .on_mouse_down(MouseButton::Left, |_: &MouseDownEvent, _, cx| {
            cx.stop_propagation()
        })
        .on_click(move |ev, window, cx| {
            cx.stop_propagation();
            on_click(ev, window, cx)
        })
}

impl Calc {
    // ------------------------------------------------------------ actions

    pub(super) fn zoom_in(&mut self, _: &ZoomIn, _: &mut Window, cx: &mut Context<Self>) {
        self.set_font_size(self.font_size + 1., cx);
    }
    pub(super) fn zoom_out(&mut self, _: &ZoomOut, _: &mut Window, cx: &mut Context<Self>) {
        self.set_font_size(self.font_size - 1., cx);
    }
    pub(super) fn zoom_reset(&mut self, _: &ZoomReset, _: &mut Window, cx: &mut Context<Self>) {
        self.set_font_size(DEFAULT_FONT_SIZE, cx);
    }

    pub(super) fn minimize(&mut self, _: &Minimize, window: &mut Window, _: &mut Context<Self>) {
        window.minimize_window();
    }
    pub(super) fn zoom_window(
        &mut self,
        _: &ZoomWindow,
        window: &mut Window,
        _: &mut Context<Self>,
    ) {
        window.zoom_window();
    }
    pub(super) fn toggle_fullscreen(
        &mut self,
        _: &ToggleFullScreen,
        window: &mut Window,
        _: &mut Context<Self>,
    ) {
        // The floating window stays a small window over other apps.
        if !self.float {
            window.toggle_fullscreen();
        }
    }
    pub(super) fn close_window(
        &mut self,
        _: &CloseWindow,
        window: &mut Window,
        _: &mut Context<Self>,
    ) {
        self.save_sheet();
        self.save_window_bounds();
        window.remove_window();
    }

    pub(super) fn open_settings(
        &mut self,
        _: &OpenSettings,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_settings(false, cx);
    }
    pub(super) fn open_about(&mut self, _: &OpenAbout, _: &mut Window, cx: &mut Context<Self>) {
        self.show_settings(true, cx);
    }
    pub(super) fn check_for_updates(
        &mut self,
        _: &CheckForUpdates,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        update::check(false, cx);
        self.show_settings(true, cx);
    }
    pub(super) fn close_settings(
        &mut self,
        _: &CloseSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings.take().is_some() {
            window.focus(&self.focus);
            cx.notify();
        }
    }
    pub(super) fn open_help(&mut self, _: &OpenHelp, _: &mut Window, cx: &mut Context<Self>) {
        cx.open_url(GUIDE_URL);
    }
    pub(super) fn report_issue(&mut self, _: &ReportIssue, _: &mut Window, cx: &mut Context<Self>) {
        cx.open_url(ISSUES_URL);
    }

    fn show_settings(&mut self, about: bool, cx: &mut Context<Self>) {
        if self.quick {
            return;
        }
        self.picker = None;
        let scroll = ScrollHandle::new();
        if about {
            scroll.scroll_to_bottom();
        }
        self.settings = Some(SettingsPanel {
            recorder: None,
            note: None,
            login: login_enabled(),
            scroll,
        });
        cx.notify();
    }

    /// Rebuilds the menu bar (theme tick, Show/Hide Sidebar).
    pub(super) fn refresh_menus(&self, cx: &mut Context<Self>) {
        let sidebar_open = self.sheets.as_ref().is_some_and(|s| s.open);
        cx.set_menus(crate::app_menus(
            &self.choice,
            sidebar_open,
            self.fullscreen,
        ));
    }

    // ------------------------------------------------------------ window

    /// Remembers the window's size and position for the next launch.
    pub(super) fn note_window_bounds(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let WindowBounds::Windowed(b) = window.window_bounds() {
            self.pending_bounds = Some(b);
        }
        let fullscreen = window.is_fullscreen();
        if fullscreen != self.fullscreen {
            self.fullscreen = fullscreen;
            self.refresh_menus(cx);
        }
        // The toolbar leaves room for the window buttons only when windowed.
        cx.notify();
    }

    pub(super) fn save_window_bounds(&mut self) {
        if let Some(b) = self.pending_bounds.take() {
            let v = |p: gpui::Pixels| f32::from(p).round();
            crate::conf::set(&[(
                if self.float { "float_window" } else { "window" },
                format!(
                    "{},{},{},{}",
                    v(b.origin.x),
                    v(b.origin.y),
                    v(b.size.width),
                    v(b.size.height)
                ),
            )]);
        }
    }

    /// The open sheet's title, for the toolbar and the window title.
    pub(super) fn sheet_title(&self) -> SharedString {
        match &self.sheets {
            Some(_) => sheets::title_of(&self.text).into(),
            None => "Reckon".into(),
        }
    }

    // ------------------------------------------------------------ shortcut

    fn shortcut_label() -> String {
        let s = crate::conf::get("quick_shortcut").unwrap_or_else(|| hotkey::DEFAULT.into());
        hotkey::parse(&s).map_or(s, |sc| hotkey::label(&sc))
    }

    fn start_recording(&mut self, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let recorder = cx.intercept_keystrokes(move |ev, _, cx| {
            cx.stop_propagation();
            let keystroke = ev.keystroke.clone();
            this.update(cx, |this, cx| this.recorded(keystroke, cx))
                .ok();
        });
        if let Some(s) = self.settings.as_mut() {
            s.recorder = Some(recorder);
            s.note = None;
        }
        cx.notify();
    }

    /// Handles the keystroke pressed while recording a shortcut.
    fn recorded(&mut self, k: Keystroke, cx: &mut Context<Self>) {
        let Some(panel) = self.settings.as_mut() else {
            return;
        };
        let m = k.modifiers;
        if k.key == "escape" && !(m.control || m.alt || m.platform) {
            panel.recorder = None;
            cx.notify();
            return;
        }
        let mut parts: Vec<&str> = Vec::new();
        if m.control {
            parts.push("ctrl");
        }
        if m.alt {
            parts.push("alt");
        }
        if m.shift {
            parts.push("shift");
        }
        if m.platform {
            parts.push("cmd");
        }
        parts.push(&k.key);
        let text = parts.join("-");
        let Some(sc) = hotkey::parse(&text) else {
            panel.note = Some(
                "Use a letter, digit or Space together with Control, Option or Command.".into(),
            );
            cx.notify();
            return;
        };
        panel.recorder = None;
        panel.note = Some(match hotkey::rebind(sc) {
            Ok(live) => {
                crate::conf::set(&[("quick_shortcut", text)]);
                if live {
                    format!("Quick calc is now on {}.", hotkey::label(&sc)).into()
                } else {
                    "Saved. Restart Reckon to use the new shortcut.".into()
                }
            }
            Err(e) => format!("Not changed: {e}.").into(),
        });
        cx.notify();
    }

    // ------------------------------------------------------------ toolbar

    pub(super) fn render_toolbar(
        &self,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mac = cfg!(target_os = "macos");
        // The macOS window buttons sit over the toolbar's left edge (they
        // are hidden in full screen).
        let left_pad = if mac && !window.is_fullscreen() {
            WINDOW_BUTTONS_W
        } else {
            8.
        };
        let this = cx.weak_entity();
        let toggle = (!self.float).then(|| {
            let this = this.clone();
            icon_button(
                "toggle-sidebar",
                "icons/sidebar.svg",
                theme,
                move |_, _, cx| {
                    this.update(cx, |this, cx| this.toggle_sidebar(cx)).ok();
                },
            )
        });
        // Main window: show this sheet in the floating window. Floating
        // window: back to the main window, on the same sheet.
        let swap = crate::FLOAT_WINDOW.then(|| {
            let this = this.clone();
            if self.float {
                icon_button(
                    "toolbar-pop-in",
                    "icons/pop-in.svg",
                    theme,
                    move |_, window, cx| {
                        let file = this.read_with(cx, |this, _| this.current_sheet()).ok();
                        window.remove_window();
                        crate::show_main(file.flatten(), cx);
                    },
                )
                .into_any_element()
            } else {
                icon_button(
                    "toolbar-pop-out",
                    "icons/pop-out.svg",
                    theme,
                    move |_, _, cx| {
                        let file = this.read_with(cx, |this, _| this.current_sheet()).ok();
                        crate::open_float(file.flatten(), cx);
                    },
                )
                .into_any_element()
            }
        });
        let new_sheet = {
            let this = this.clone();
            icon_button(
                "toolbar-new",
                "icons/plus.svg",
                theme,
                move |_, window, cx| {
                    this.update(cx, |this, cx| this.new_sheet(window, cx)).ok();
                },
            )
        };
        // A new version: a small button that opens Settings at Updates.
        let update_pill = match update::state(cx) {
            UpdateState::Available(r) => Some(format!("Update to {}", r.version)),
            UpdateState::Installing(_) => Some("Updating…".to_string()),
            _ => None,
        }
        .map(|label| {
            let this = this.clone();
            let t = *theme;
            div()
                .id("toolbar-update")
                .flex_none()
                .mr(px(6.))
                .px(px(8.))
                .h(px(22.))
                .flex()
                .items_center()
                .rounded(px(11.))
                .bg(t.result.opacity(0.15))
                .text_color(t.result)
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .cursor_pointer()
                .hover(move |s| s.bg(t.result.opacity(0.25)))
                .child(label)
                .on_click(move |_, _, cx| {
                    this.update(cx, |this, cx| this.show_settings(true, cx)).ok();
                })
        });
        let settings = icon_button(
            "toolbar-settings",
            "icons/gear.svg",
            theme,
            move |_, _, cx| {
                this.update(cx, |this, cx| this.show_settings(false, cx))
                    .ok();
            },
        );
        div()
            .id("toolbar")
            .h(px(TOOLBAR_H))
            .flex_none()
            .flex()
            .items_center()
            .pl(px(left_pad))
            .pr(px(8.))
            .bg(theme.status_bg)
            .border_b_1()
            .border_color(theme.divider)
            .font_family(".SystemUIFont")
            .text_size(px(13.))
            .line_height(px(20.))
            // Double-clicking the bar does what the system setting says
            // (zoom or minimise), as on a native title bar.
            .on_click(|ev: &ClickEvent, window, _| {
                if ev.click_count() == 2 {
                    window.titlebar_double_click();
                }
            })
            .child(div().flex_1().flex().items_center().children(toggle))
            .child(
                div()
                    .flex_none()
                    .max_w(px(360.))
                    .text_color(theme.muted)
                    .font_weight(FontWeight::MEDIUM)
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .child(self.sheet_title()),
            )
            .child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(2.))
                    .children(update_pill)
                    .children(swap)
                    .child(new_sheet)
                    .child(settings),
            )
    }

    // ------------------------------------------------------------ row menu

    /// The sidebar's right-click menu for one sheet, at `pos` in the
    /// window. A click anywhere else closes it.
    pub(super) fn render_row_menu(
        &self,
        file: String,
        pos: Point<Pixels>,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let close =
            |this: &mut Calc, _: &MouseDownEvent, _: &mut Window, cx: &mut Context<Calc>| {
                this.row_menu = None;
                cx.notify();
            };
        div()
            .id("row-menu-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .on_mouse_down(MouseButton::Left, cx.listener(close))
            .on_mouse_down(MouseButton::Right, cx.listener(close))
            .child(
                div()
                    .id("row-menu")
                    .absolute()
                    .left(pos.x)
                    .top(pos.y)
                    .py(px(4.))
                    .rounded(px(6.))
                    .bg(theme.surface)
                    .border_1()
                    .border_color(theme.border)
                    .shadow_lg()
                    .font_family(".SystemUIFont")
                    .text_size(px(13.))
                    .line_height(px(22.))
                    .text_color(theme.text)
                    .child(
                        div()
                            .id("row-menu-float")
                            .mx(px(4.))
                            .px(px(10.))
                            .rounded(px(4.))
                            .cursor_pointer()
                            .hover(|s| s.bg(theme.highlight))
                            .child("Open in Floating Window")
                            .on_mouse_down(MouseButton::Left, |_: &MouseDownEvent, _, cx| {
                                cx.stop_propagation()
                            })
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.row_menu = None;
                                crate::open_float(Some(file.clone()), cx);
                                cx.notify();
                            })),
                    ),
            )
    }

    // ------------------------------------------------------------ settings

    fn toggle_login(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = self.settings.as_mut() else {
            return;
        };
        #[cfg(target_os = "macos")]
        match crate::login::set(!panel.login) {
            Ok(()) => panel.login = !panel.login,
            Err(e) => panel.note = Some(format!("Could not change Start at login: {e}").into()),
        }
        #[cfg(not(target_os = "macos"))]
        let _ = panel;
        cx.notify();
    }

    pub(super) fn render_settings(
        &self,
        panel: &SettingsPanel,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = *theme;
        let heading = |title: &'static str| {
            div()
                .pt(px(18.))
                .pb(px(8.))
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.muted)
                .child(title)
        };
        let row = |label: &'static str| {
            div()
                .min_h(px(34.))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .child(div().flex_none().text_color(t.text).child(label))
        };
        let button = |id: &'static str, label: SharedString| {
            div()
                .id(id)
                .flex_none()
                .px(px(10.))
                .h(px(24.))
                .flex()
                .items_center()
                .rounded(px(6.))
                .border_1()
                .border_color(t.border)
                .bg(t.bg)
                .text_color(t.text)
                .text_size(px(12.))
                .cursor_pointer()
                .hover(move |s| s.bg(t.highlight))
                .child(label)
        };
        let switch = |id: &'static str, on: bool| {
            div()
                .id(id)
                .flex_none()
                .w(px(32.))
                .h(px(18.))
                .p(px(2.))
                .rounded(px(9.))
                .flex()
                .when(on, |d| d.justify_end())
                .bg(if on { t.result } else { t.border })
                .cursor_pointer()
                .child(div().size(px(14.)).rounded(px(7.)).bg(t.bg))
        };
        let link = |id: &'static str, label: &'static str, url: &'static str| {
            div()
                .id(id)
                .text_color(t.result)
                .cursor_pointer()
                .hover(|s| s.underline())
                .child(label)
                .on_click(move |_: &ClickEvent, _, cx| cx.open_url(url))
        };

        // Theme tiles.
        let choice = self.choice;
        let tile = |id: usize, name: SharedString, halves, selected: bool| {
            div()
                .id(("theme-tile", id))
                .w(px(92.))
                .py(px(8.))
                .rounded(px(8.))
                .border_1()
                .border_color(if selected { t.result } else { t.surface })
                .when(selected, |d| d.bg(t.highlight))
                .when(!selected, |d| {
                    d.hover(move |s| s.bg(t.highlight.opacity(0.5)))
                })
                .flex()
                .flex_col()
                .items_center()
                .gap(px(5.))
                .cursor_pointer()
                .child(swatch_el(halves, &t))
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(t.text)
                        .when(selected, |d| d.font_weight(FontWeight::SEMIBOLD))
                        .child(name),
                )
        };
        let system_tile = tile(
            0,
            "Match System".into(),
            [Theme::swatch(choice.light), Theme::swatch(choice.dark)],
            choice.follow_system,
        )
        .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
            let mut c = this.choice;
            c.follow_system = true;
            this.apply_choice(c, cx);
        }));
        let theme_tiles = |dark: bool, cx: &mut Context<Self>| {
            THEMES
                .iter()
                .enumerate()
                .filter(|(_, th)| th.dark == dark)
                .map(|(i, th)| {
                    let s = Theme::swatch(i);
                    tile(
                        i + 1,
                        th.name.into(),
                        [s, s],
                        !choice.follow_system && choice.fixed == i,
                    )
                    .on_click(cx.listener(
                        move |this, _: &ClickEvent, _, cx| {
                            let mut c = this.choice;
                            c.pick(i);
                            this.apply_choice(c, cx);
                        },
                    ))
                })
                .collect::<Vec<_>>()
        };
        let tiles = |children: Vec<gpui::Stateful<gpui::Div>>| {
            div().flex().flex_wrap().gap(px(6.)).children(children)
        };
        let mut light = vec![system_tile];
        light.extend(theme_tiles(false, cx));
        let dark = theme_tiles(true, cx);

        // Sheets folder.
        let folder: SharedString = self
            .sheets
            .as_ref()
            .map(|s| s.dir.display().to_string())
            .unwrap_or_default()
            .into();
        let reveal = if cfg!(target_os = "macos") {
            "Show in Finder"
        } else {
            "Show Folder"
        };

        // Quick calc.
        let recording = panel.recorder.is_some();
        let shortcut_control = if cfg!(any(target_os = "macos", windows)) {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .text_color(if recording { t.muted } else { t.text })
                        .font_weight(FontWeight::MEDIUM)
                        .child(if recording {
                            "Press the new shortcut (Esc cancels)".to_string()
                        } else {
                            Self::shortcut_label()
                        }),
                )
                .when(!recording, |d| {
                    d.child(button("change-shortcut", "Change…".into()).on_click(
                        cx.listener(|this, _: &ClickEvent, _, cx| this.start_recording(cx)),
                    ))
                })
        } else {
            div()
                .text_color(t.muted)
                .text_size(px(12.))
                .child("Bind `reckon-app --quick` in your desktop's keyboard settings")
        };

        // Updates.
        let current = update::current();
        let state = update::state(cx);
        let status: SharedString = match &state {
            UpdateState::Idle => format!("Reckon {current}"),
            UpdateState::Checking => "Checking for updates…".to_string(),
            UpdateState::Latest => format!("Reckon {current} is the latest version"),
            UpdateState::Available(r) => {
                format!("Reckon {} is out (you have {current})", r.version)
            }
            UpdateState::Installing(r) => format!("Downloading Reckon {}…", r.version),
            UpdateState::Failed(e) => e.clone(),
        }
        .into();
        let update_action = match &state {
            UpdateState::Available(r) => {
                let label = if r.download.is_some() && update::can_install() {
                    "Install and Restart"
                } else {
                    "Download"
                };
                Some(
                    button("update-install", label.into())
                        .on_click(|_: &ClickEvent, _, cx: &mut App| update::install(cx)),
                )
            }
            UpdateState::Checking | UpdateState::Installing(_) => None,
            _ => Some(
                button("update-check", "Check Now".into())
                    .on_click(|_: &ClickEvent, _, cx: &mut App| update::check(false, cx)),
            ),
        };
        let release_notes = match &state {
            UpdateState::Available(r) | UpdateState::Installing(r) => Some(r.page.clone()),
            _ => None,
        }
        .map(|page| {
            div()
                .id("update-notes")
                .flex_none()
                .text_color(t.result)
                .text_size(px(12.))
                .cursor_pointer()
                .hover(|s| s.underline())
                .child("What's new")
                .on_click(move |_: &ClickEvent, _, cx: &mut App| cx.open_url(&page))
        });
        let auto_update = update::automatic();
        let online_rates = super::online_rates();
        let rates_label = self.rates_label();

        let mods = if cfg!(target_os = "macos") {
            "⌘"
        } else {
            "Ctrl "
        };
        let body = div()
            .id("settings-body")
            .flex_1()
            .min_h_0()
            .px(px(22.))
            .pb(px(22.))
            .overflow_y_scroll()
            .track_scroll(&panel.scroll)
            .child(heading("THEME"))
            .child(tiles(light))
            .child(div().h(px(6.)))
            .child(tiles(dark))
            .child(heading("TEXT"))
            .child(
                row("Text size").child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            div()
                                .text_color(t.muted)
                                .text_size(px(11.))
                                .child(format!("{mods}+  {mods}−  {mods}0")),
                        )
                        .child(button("font-smaller", "−".into()).on_click(cx.listener(
                            |this, _: &ClickEvent, window, cx| this.zoom_out(&ZoomOut, window, cx),
                        )))
                        .child(
                            div()
                                .w(px(40.))
                                .flex()
                                .justify_center()
                                .text_color(t.text)
                                .child(format!("{}", self.font_size)),
                        )
                        .child(button("font-larger", "+".into()).on_click(cx.listener(
                            |this, _: &ClickEvent, window, cx| this.zoom_in(&ZoomIn, window, cx),
                        )))
                        .child(button("font-reset", "Reset".into()).on_click(cx.listener(
                            |this, _: &ClickEvent, window, cx| {
                                this.zoom_reset(&ZoomReset, window, cx)
                            },
                        ))),
                ),
            )
            .child(heading("SHEETS"))
            .child(
                row("Folder").child(
                    div()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(
                            div()
                                .min_w_0()
                                .text_color(t.muted)
                                .text_size(px(12.))
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .child(folder),
                        )
                        .child(button("choose-folder", "Choose…".into()).on_click(cx.listener(
                            |this, _: &ClickEvent, window, cx| this.choose_folder(window, cx),
                        )))
                        .child(button("reveal-folder", reveal.into()).on_click(cx.listener(
                            |this, _: &ClickEvent, _, cx| this.reveal_folder(cx),
                        ))),
                ),
            )
            .child(
                div()
                    .text_color(t.muted)
                    .text_size(px(11.))
                    .child("Pick a folder in iCloud Drive, Dropbox or OneDrive to sync sheets between devices."),
            )
            .child(heading("QUICK CALC"))
            .child(row("Shortcut from any app").child(shortcut_control))
            .when(cfg!(target_os = "macos"), |d| {
                d.child(row("Start Reckon at login").child(switch("login-switch", panel.login).on_click(
                    cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_login(cx)),
                )))
                .child(
                    div()
                        .text_color(t.muted)
                        .text_size(px(11.))
                        .child("Reckon waits in the menu bar, without a window, so the shortcut works as soon as you log in."),
                )
            })
            .when_some(panel.note.clone(), |d, note| {
                d.child(div().text_color(t.muted).text_size(px(11.)).child(note))
            })
            .child(heading("EXCHANGE RATES"))
            .child(
                row("Update rates online").child(
                    switch("rates-switch", online_rates).on_click(cx.listener(
                        move |this, _: &ClickEvent, _, cx| this.set_online_rates(!online_rates, cx),
                    )),
                ),
            )
            .child(
                div()
                    .text_color(t.muted)
                    .text_size(px(11.))
                    .child(format!("Twice a day from ExchangeRate-API and CoinGecko. Off, Reckon keeps the rates it has. {rates_label}.")),
            )
            .child(heading("UPDATES"))
            .child(
                div()
                    .min_h(px(34.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.))
                    .child(div().min_w_0().text_color(t.text).child(status))
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .children(release_notes)
                            .children(update_action),
                    ),
            )
            .child(
                row("Check for updates automatically").child(
                    switch("update-switch", auto_update).on_click(cx.listener(
                        move |_, _: &ClickEvent, _, cx| {
                            update::set_automatic(!auto_update, cx);
                            cx.notify();
                        },
                    )),
                ),
            )
            .child(
                div()
                    .text_color(t.muted)
                    .text_size(px(11.))
                    .child("Once a day Reckon asks GitHub whether a new version is out. Nothing about you or your sheets is sent."),
            )
            .child(heading("ABOUT"))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .text_color(t.text)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("Reckon {}", env!("CARGO_PKG_VERSION"))),
                    )
                    .child(
                        div()
                            .text_color(t.muted)
                            .text_size(px(12.))
                            .child("A natural-language calculator. Open source under the MIT License."),
                    )
                    .child(
                        div()
                            .pt(px(4.))
                            .flex()
                            .flex_wrap()
                            .gap_x(px(16.))
                            .gap_y(px(4.))
                            .text_size(px(12.))
                            .child(link("about-home", "Website", HOME_URL))
                            .child(link("about-guide", "User guide", GUIDE_URL))
                            .child(link("about-licenses", "Third-party licenses", LICENSES_URL))
                            .child(link(
                                "about-rates",
                                "Rates By Exchange Rate API",
                                "https://www.exchangerate-api.com",
                            ))
                            .child(link(
                                "about-crypto",
                                "Crypto prices powered by CoinGecko",
                                "https://www.coingecko.com",
                            )),
                    ),
            );

        let close = {
            let this = cx.weak_entity();
            icon_button(
                "settings-close",
                "icons/close.svg",
                theme,
                move |_, window, cx| {
                    this.update(cx, |this, cx| {
                        this.close_settings(&CloseSettings, window, cx)
                    })
                    .ok();
                },
            )
        };
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .justify_center()
            .items_center()
            .child(
                // Backdrop: clicking outside the panel closes it.
                div()
                    .id("settings-backdrop")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .bg(theme.bg.opacity(0.5))
                    .occlude()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseDownEvent, window, cx| {
                            this.close_settings(&CloseSettings, window, cx)
                        }),
                    ),
            )
            .child(
                div()
                    .id("settings-panel")
                    .occlude()
                    .w(px(560.))
                    .max_w(gpui::relative(0.94))
                    .max_h(gpui::relative(0.9))
                    .flex()
                    .flex_col()
                    .bg(theme.surface)
                    .border_1()
                    .border_color(theme.border)
                    .rounded(px(12.))
                    .shadow_lg()
                    .overflow_hidden()
                    .font_family(".SystemUIFont")
                    .text_size(px(13.))
                    .line_height(px(20.))
                    .child(
                        div()
                            .flex_none()
                            .h(px(44.))
                            .pl(px(22.))
                            .pr(px(10.))
                            .flex()
                            .items_center()
                            .justify_between()
                            .border_b_1()
                            .border_color(theme.border)
                            .child(
                                div()
                                    .text_color(theme.text)
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Settings"),
                            )
                            .child(close),
                    )
                    .child(body),
            )
    }
}
