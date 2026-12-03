# Architecture

## Crates

```text
reckon-core   engine library                  std only (+ xlsx feature)
   ▲  ▲  ▲
   │  │  └── reckon-cli   `reckon` binary      xlsx feature
   │  └───── reckon-app   desktop app          gpui, xlsx feature
   └──────── reckon-ffi   C interface          std only
                ▲    ▲
                │    └── android/  Java + JNI shim (framework views)
                └─────── ios/      Swift (SwiftUI + UIKit)
```

The engine has no UI and no dependencies, so every front end shares it.
The optional `xlsx` feature adds Excel import (`xlsx.rs`) with two small
pure-Rust crates, `miniz_oxide` and `roxmltree`, that the desktop app
already used through GPUI; the phone library builds without it.

## Evaluating a line

```text
text ─► prepare ─► lexer ─► classify ─► parser ─► eval ─► format
        (label,    (tokens   (units,     (AST)     (Value)  (string)
        quotes,    + spans)  keywords,
        comments)            zones…)
```

1. **prepare** (`lib.rs`) decides whether a line is a header, comment or
   expression. It blanks out labels (`Price:`), quoted text and trailing
   `//` comments with spaces, so byte offsets still match the original line
   and highlighting stays accurate.
2. **lexer** (`lexer.rs`) produces numbers (including `0x`, `5 300`,
   `1.5e3`), words, symbols, `2:30`-style times and ISO dates.
3. **classify** (`parser.rs`) gives words meaning by matching the longest
   phrase first (`nautical miles`, `New York`, `multiplied by`). Its
   priority order is: assignment target, keyword, variable, function, scale,
   constant, unit, zone, month. Words that match nothing are **dropped**,
   which is why prose like `prev - 5% discount` works. Statistics names
   that are also everyday words (`count`, `slope`) are functions only when
   a `(` follows, so notes that use them keep their results.
4. **parser** (`parser.rs`) is recursive descent. From loosest to tightest
   binding:
   conversion (`in`/`as`, `as a % of`) → `|` → `xor` → `&` → shifts →
   `+ -` → `* / mod` and implicit juxtaposition → `of / on / off` → unary
   minus → `^` → postfix (units, `%`, `!`, scales, `am/pm`, zones, `ago`,
   `from now`) → primary.
5. **eval** (`eval.rs`) works on four kinds of `Value`: `Num(Quantity)`
   (a number with a compound unit and a display format), `Percent`,
   `Time(DateTime)` and `List` (numbers that share one unit, converted when
   the list is written). The statistics themselves are in `stats.rs`, on
   plain numbers; two of its tests validate against NIST reference data
   sets. The method-comparison fits (Passing-Bablok, Deming, and confidence
   intervals for least squares) are validated against values computed in R
   by independent code. Student's t comes from the regularised incomplete
   beta function; Deming's jackknife leaves each point out by downdating
   the centred sums, so it costs O(n). `DocState` keeps the last
   Passing-Bablok fit with the two lists it came from, so its slope,
   intercept and intervals on four lines cost one fit. Bland-Altman
   (`bland_altman`) is validated against the peak flow data of Bland and
   Altman's 1986 paper.
6. **format** (`value.rs`) handles grouping, precision, currency symbols,
   radix formats and date display.

`DocState` carries variables, `prev`, the current `sum` block and the
`ppi`/`em` values from line to line.

## Charts

`chart.rs` turns `scatter`, `bland_altman`, `bars` and `line` into a
`Value::Chart`: the points, guide lines (the fit, the line of agreement,
the bias and limits), axis titles, a title for the larger view, a corner
note and a text summary. The engine decides what to draw; the desktop's
`chartdraw.rs` draws it, small in the results column or large in the chart
panel, from the same code. Where nothing is drawn (phones, command line)
the summary is the text result.

In the editor, `Wraps::place` gives each visual line a vertical place:
a row with a chart is as tall as the chart (`ChartKind::rows`), so it never
covers the rows below. Click positions, the cursor band, scrolling and the
input method all go through those places.

## Importing tables

`table.rs` turns rows of cell text into sheet lines: a heading, a note on
what was left out, and one `name = [values]` line per column of numbers.
It splits CSV and tab-separated text (RFC 4180 quoting), finds the header
row, reads each column's decimal mark, and leaves out non-numeric columns
and rows with a missing number, so the lists stay paired.
`Engine::import_table` checks each name by assigning to it and reading it
back, so a heading such as `in` or `sum` becomes `col_in`. `xlsx.rs` reads
the first worksheet of a workbook: a minimal zip reader (stored and
deflated entries) and the shared strings, workbook and sheet XML, with
DTDs refused and every size bounded.

## Units

A unit (`units.rs`) has a 7-part dimension vector (length, mass, time,
temperature, data, angle, money) and a conversion:

- `Linear(factor)` for most units
- `Affine { factor, offset }` for temperatures
- `Currency(code)`, whose factor comes from exchange rates (the money base
  is USD)
- `Px` and `Em`, whose factors depend on the document's `ppi` and `em`

A compound `Unit` is a list of `(unit id, power)`. Multiplying adds the
powers, and two values are compatible when their dimension vectors are
equal. This lets `km/h`, `m²`, `USD/h` and `$/€` all work without special
cases.

SI and binary prefixes are generated when the registry is built. Unit
symbols are case-sensitive (`MB` and `mb` differ) and unit names are not
(`Kilometers` works).

Tokens, parameters and FLOP are counts: units with an all-zero dimension
vector, told apart by `UnitCtx::count_kind`. Two rules make rough estimates
read naturally. In a product or quotient (`UnitCtx::tidy`), counts of one
kind are put in one unit so they cancel (`tok/Mtok`), and a result with no
dimension becomes a plain number unless it is a single count (`tokens`).
Two units made only of counts are compatible only when they count the same
things (`UnitCtx::compatible`), so tokens and parameters never add.
When a value is shown (`UnitCtx::shown`), counts multiplied into a real
quantity fold into its number, so `params × bf16` shows as bytes while the
value keeps the parameters to cancel later. Converting a plain number to a
count unit divides by the unit's factor (`8.4e22 in EFLOP`), where any other
unit is simply attached (`5 in km`). The number formats (`bf16`, `int4`, …)
are built-in global values in bytes, which a sheet's own variables shadow.

Classification treats `B`/`T` before `params` or `tokens` as billions and
trillions. An unknown word stuck to an opening parenthesis becomes a call
(so `sigmoyd(0)` fails as an unknown function). A word stuck to a number
becomes `Item::Unknown`, an "unknown unit" error with a suggestion, only when
`Registry::near_miss` finds a unit one slip away (a changed letter, two
swapped, or one added or missing in longer words) and the word has four
letters or more. Everything else is ignored as before; a regression test
holds everyday notes to their earlier results. The check runs on every
keystroke, so names are indexed by length and by first and last letter (a
name one slip away shares one of them) and only a handful are compared.

Money per something (`USD/h`, `INR/Mtok`) is written with the currency's
sign, `$5/h`, and amounts under ten cents with three significant digits
(`format_money` in `value.rs`).

## Time and time zones

`time.rs` implements civil-date arithmetic using Howard Hinnant's
algorithms. `tz.rs` reads the system **TZif** files directly (v1 and v2+)
and evaluates the **POSIX TZ footer** for dates after the last transition,
which modern "slim" zoneinfo files rely on. The local zone comes from `TZ`,
then `/etc/localtime`, and on Windows from `GetTimeZoneInformation` through
a small FFI declaration.

City and abbreviation tables map names to IANA zones, each with a fallback
standard offset for systems that have no zoneinfo database. Tests use
`Engine::with_fixed_clock` with fixed-offset zones so they don't depend on
the machine running them.

## Currency rates

`currency.rs` stores rates as units per USD. Refreshing runs the system
`curl` binary instead of linking an HTTP and TLS stack. `curl` ships with
macOS, Windows 10 and later, and nearly every Linux distribution. A small
JSON reader (`json.rs`) parses the responses. Rates are cached as plain text
in `rates.txt`.

The desktop app refreshes rates when they are more than 12 hours old,
unless `online_rates = off` in app.conf (Settings › Exchange rates). The
CLI downloads them only with `--update-rates`.

## Desktop app

`reckon-app` is one GPUI view (`calc.rs`):

- A custom `Element` lays out and paints the whole document on one
  surface: highlighted text runs, the selection, the cursor, the band on
  the active line, and each result, right-aligned on the first visual line
  of its row. It implements `EntityInputHandler`, so IME composition, the
  character palette and dead keys work. Clicking a result copies it; each
  one has a hitbox for the pointing-hand cursor and a hover tint.
- Long lines wrap before the space kept for results. `Wraps` records how
  the document's lines ("rows") are cut into visual lines ("segments");
  GPUI's `LineWrapper` finds the break points from character widths, so no
  line has to be shaped to know the document's height. Lines too short to
  reach the edge skip even that. The result is kept until the text, the
  width or the text size changes. The element asks for a measured layout,
  because its height depends on its width. Up, Down, Home and End move by
  visual line.
- Every edit re-evaluates the whole document, which takes well under a
  millisecond for typical documents, and autosaves it.
- Exchange rates refresh on a background executor when stale: at start,
  and from the sheet-polling timer while the window stays open (it can be
  open for days). After a failed attempt the next one waits 30 minutes.
- On macOS the editor font is the system's monospaced interface font
  (family `.AppleSystemUIFontMonospaced`, which is SF Mono), asked for by
  name so that every weight is available. Loading `SFNSMono.ttf` directly
  yields a single face, and it is the Light one.

Keyboard shortcuts use `cmd` on macOS and `ctrl` elsewhere (see `main.rs`).

### Window, menus and settings

The window chrome is in `calc/chrome.rs`.

- **Toolbar.** A 38-point bar with the sidebar toggle, the sheet title, New
  Sheet and Settings. On macOS the window has a transparent title bar and
  the toolbar is drawn under the window buttons (`traffic_light_position`
  centres them in it), which is how native unified toolbars look. AppKit
  still moves the window when the title-bar strip is dragged; a
  double-click calls `titlebar_double_click`, which reads the user's
  "double-click a window's title bar to" setting. Windows and Linux keep
  the system title bar, so snapping and the caption buttons are the
  system's own.
- **Menus (macOS).** `app_menus` builds the standard set: the application
  menu (About, Settings…, Services, Hide, Hide Others, Show All, Quit),
  File, Edit, View, Window and Help. A menu named "Window" is registered as
  the app's windows menu, so macOS adds its tiling commands and the window
  list to it. The Edit items are tagged with `OsAction`, so they also work
  in system text fields such as the Open and Save dialogs. The menus are
  rebuilt when a label or tick changes (theme, Show/Hide Sidebar,
  Enter/Exit Full Screen). GPUI has no menu bar on Windows and Linux; the
  toolbar and the shortcuts cover the same commands there.
- **Shortcuts.** App and window shortcuts are bound without a key context,
  so they work wherever the focus is; editing shortcuts are bound in the
  `Calc` context and are off while Settings or the theme picker is open.
- **Text size.** `font_size` drives the editor's font size, the line height
  (1.93 × size, rounded, which is 28 at the default 14.5) and the width of
  the results column. The app's own chrome (toolbar, sidebar, status bar,
  panels) sets a fixed size and line height, so it does not scale.
- **Settings.** A panel inside the main window rather than a second window:
  it previews changes on the document behind it and behaves the same on
  every platform. The shortcut recorder uses `intercept_keystrokes`, which
  sees a keystroke before any key binding does, and `hotkey::rebind`
  registers the new shortcut before releasing the old one.
- **Window frame.** The size and position are saved in `app.conf` when they
  change (written with the next poll, on close and on quit). On launch
  `fit_frame` clamps the saved frame to the minimum size and the main
  display.
- **Icons.** Four SVGs drawn for Reckon, embedded with `include_str!` and
  served through GPUI's `AssetSource` (`assets.rs`).

### Touch keyboard (Windows)

Windows opens its touch keyboard by itself only for text fields that UI
Automation reports, and GPUI reports none. So a finger or pen tap on the
sheet or the sidebar search opens it (`touchkb.rs`). The mouse-down handler
asks Windows whether the message came from touch or pen
(`GetCurrentInputMessageSource`, or the touch signature in
`GetMessageExtraInfo`); mouse clicks are left alone. After the event, a
spawned task calls `InputPane::TryShow` through `IInputPaneInterop`
(Windows 11 and late Windows 10). Where that is missing it falls back to
the touch keyboard's own `ITipInvocation::Toggle`, starting `TabTip.exe`
if it is not running.

### Updates

`update.rs` asks GitHub's "latest release" API once a day (the time is kept
as `update_checked` in app.conf; `check_updates = off` stops it) and keeps
the result in a GPUI global, `Updates`, that the toolbar and Settings
observe. It fetches with `curl`, as the rates do: HTTPS only, and the
download must come from `https://github.com/`. Versions compare as numbers.

Installing:

- **macOS:** the disk image is downloaded, mounted read-only and its
  Reckon.app copied with `ditto` next to the running app, as
  `.Reckon-update.app`, so the swap is a rename on one disk.
  `codesign --verify --strict` must pass, or the copy is deleted. A `sh`
  script then waits for Reckon's process to exit, renames the old app
  aside, moves the new one in (putting the old back if that fails) and
  `open`s it. Reckon quits. A download made by `curl` carries no
  quarantine flag, so Gatekeeper does not stop the new app. Not offered for
  a bare binary, a translocated app or a read-only folder.
- **Windows:** only where the installer put Reckon (`unins000.exe` next to
  it). The new installer is started through `ShellExecuteW`, which shows
  the permission prompt for an all-users install, with `/SILENT
  /SUPPRESSMSGBOXES /NORESTART /CLOSEAPPLICATIONS /RELAUNCH=1` and
  `/CURRENTUSER` or `/ALLUSERS` to match the install. `reckon.iss` starts
  Reckon again, as the original user, when `/RELAUNCH=1` is given in silent
  mode. Reckon quits as the installer starts.
- **Linux:** the release page opens.

For testing, `RECKON_UPDATE_AS=0.5.0` makes the app check as that version.

## Sheets

`reckon_core::sheets` stores sheets as a folder of plain `.reckon` files,
and every app (desktop, iOS through `reckon_sheets_*` in the C interface,
Android through the same functions over JNI) uses it, so names, titles,
trash and listing behave the same everywhere.

- The folder listing is the only index: no database, nothing to corrupt or
  migrate, and any sync tool can carry the folder between devices.
- A sheet's title is its first line. Files are named after the title when
  created and renamed only when the user leaves the sheet (`tidy`), so sync
  tools do not see a stream of renames while someone types.
- Writes go to a temporary file that is renamed over the sheet, so a sync
  tool never uploads a half-written file.
- The apps poll the open sheet's modification time (every 1.5–2 s) and
  reload it when another device changed it; the folder's own modification
  time tells them when sheets were added, removed or renamed.
- Deleting moves a sheet into `.trash` inside the folder; Undo moves it back.
- Sample sheets (`crates/reckon-core/samples/`, listed in `SAMPLES`) are
  compiled into the engine, so all three apps get them from `prepare`
  without code of their own. `prepare` adds each one once per folder and
  records its id in a hidden `.samples` file there. The record is in the
  folder, not in app settings, so a deleted sample stays deleted and a
  synced folder gets one copy. A new sample is dated one second before
  the sheet that is about to open: the list is ordered by date, so it
  sits second, and it is never the newest sheet, which is what opens when
  no sheet is remembered. To ship another, add a file and a line to
  `SAMPLES`; a test checks that every line of every sample gives a result
  that fits the results column.

## Quick calc (desktop)

The quick box is the same editor view (`Calc`) in a one-line mode: no sheet,
no status bar, Enter copies the answer and closes the window, losing focus
closes it. It opens as a GPUI pop-up window, which on macOS is a
non-activating panel, so Reckon's main window does not jump in front of the
app you were using. When Reckon is hidden (⌘H), showing any of its windows
unhides the whole app, main window included; so the box is opened unshown,
set with `menubar::show_while_hidden` (`setCanHide: NO`), and then shown,
which leaves Reckon hidden.

The global shortcut is registered without extra crates (`hotkey.rs`):
Carbon's `RegisterEventHotKey` on macOS (no accessibility permission),
`RegisterHotKey` on a message-loop thread on Windows. Linux desktops do not
offer global shortcuts to apps, so `reckon-app --quick` signals the running
app over a Unix socket in the data folder; users bind that command in their
desktop's keyboard settings.

## Menu bar and floating window (macOS)

The floating window is a third kind of `Calc` (`Kind::Float`): a sheet with
no sidebar, opened as a GPUI pop-up window, which on macOS is a
non-activating panel that tiling window managers do not manage.
`menubar::keep_on_top` lowers it from the pop-up level to the floating
level and stops it hiding when Reckon is not active. It remembers its sheet
and frame as `float_sheet` and `float_window` in app.conf.

Both windows save on every edit. After saving, a window passes its text to
any other window showing the same sheet (`share_edit`, `take_shared`),
which moves its cursor with the text around the change (`map_offset`) and
records one undo step per run of the other window's edits. Polling the
file still catches edits from other devices. A sheet open in the other
window is not renamed to match its title when one window leaves it.

The menu bar icon (`menubar.rs`) is an `NSStatusItem` made through the
Objective-C runtime, since GPUI has none. Its menu is rebuilt from the
sheets folder each time it opens (`menuNeedsUpdate:`); a click goes down a
channel to the app, as the quick-calc shortcut does. On macOS closing the
main window no longer quits; the Dock icon or the menu brings it back.

Start at login (`login.rs`) writes a launch agent to
`~/Library/LaunchAgents/io.appliedsyntax.reckon.login.plist` that runs
`open -g -a Reckon.app --args --background`; turning it off deletes the file.
A launch agent works for an unsigned app, which `SMAppService` may not.
`--background` skips the main window, leaving the menu bar icon and the
quick-calc shortcut. Each start rewrites the agent if it is on, so it follows
the app if it moves.

## Themes

The twelve themes live in the engine (`reckon_core::themes`), so every app
draws the same colours from one table:

- Each theme has 23 colours (background, results column, text, result,
  the nine highlight classes, cursor, selection, rules, status bar, picker
  surfaces…) plus its finishing touches: a texture (`grid`, `ruled`,
  `scanlines` or none), a single or double divider, the weight of the text
  and of the results, and a bar or block cursor.
- The desktop app draws text and results on one surface. It does not use
  the results-column colour or the single divider; the two themes built
  around a ruled margin (Ledger, Delft) keep their double rule. The phone
  apps still use both.
- Tests in `themes.rs` check WCAG contrast for every theme: text at least
  7:1, results and highlights at least 4.5:1.
- The desktop app reads the table directly. The iOS and Android apps get it
  as JSON from `reckon_themes()`.
- `reckon_evaluate_highlighted()` returns each line's result plus its
  highlight spans, with offsets in UTF-16 units (what `NSString` and Java
  strings index by), so the mobile editors colour text the same way as the
  desktop one.

Each app draws the textures itself: GPUI quads on the desktop, a backdrop
view behind the `UITextView` on iOS, and `onDraw` on Android. The choice
(follow the system with a light and a dark theme, or one fixed theme) is
saved in `app.conf` on the desktop, in `UserDefaults` on iOS and in
`SharedPreferences` on Android.

## Untrusted input and limits

A sheets folder can be shared or synced, so another device or person may
write to it, and the open sheet is evaluated as soon as the app starts.
Anything in that folder, and anything a rate service sends, is treated as
untrusted.

- **Only regular files.** `sheets.rs` never reads or replaces a symbolic
  link or a device (`symlink_metadata`, checked again on the open file).
  A link named like a sheet could otherwise show the contents of any file
  the user can read, and a save would write through it.
- **Exclusive temporary files.** A save writes to a temporary file with an
  unpredictable name, opened with `create_new`, then renames it over the
  sheet. A predictable name could be pre-created as a link to another file.
- **Sizes.** Sheets over 4 MB are not opened or listed. The list reads only
  the first 4 KB of each sheet (title and preview).
- **File names.** A sheet name with a path separator or a leading dot is
  refused, including through the C interface.
- **Lines.** A line over 128 KB, or with more than 400 numbers, words and
  operators, is not evaluated. A plain number that is a whole value of a
  list (`[1.5, -2, 3]`), with its sign and comma, counts as nothing, since
  the parser reads list values in a loop; anything that nests (`[1 2 3]`
  multiplies, `[(1), (2)]`) still counts. The parser stops at 96 levels of nesting
  (parentheses, signs, powers). These bound the recursion depth: the
  deepest line allowed needs about 230 KB of stack in a release build,
  and the smallest main-thread stack Reckon runs on is 1 MB (iOS,
  Windows). `tests/hostile.rs` checks this on a 512 KB stack.
- **Plugin functions.** A line may make 10,000 user-function calls; the
  nesting limit of 32 alone would allow functions that call each other
  twice to do billions of evaluations.
- **Lists.** A list holds at most 10,000 numbers and is shared, not copied,
  when it is assigned or shown. The lists written in one document hold at
  most 100,000 numbers in total, because every line's result is kept while
  the sheet is open. A statistics function counts against the call budget
  above, one call for every 64 numbers it works through; Passing-Bablok
  counts the pairs, and takes at most 1,000 points (half a million pairs).
- **Imported files.** At most 50 MB, 10,000 rows and 200 columns. A
  workbook's parts are decompressed to at most 200 MB each.
- **Rates.** `curl` is restricted to HTTPS (also after redirects) and to a
  1 MB response. The JSON reader stops at 32 levels and 1 MB. Rates must be
  positive, finite numbers with alphanumeric codes, and the update time is
  never later than now, so bad data cannot stop later refreshes.
- **Settings.** Control characters are removed from values written to
  `app.conf`, so a value cannot add another setting on a new line.
- **Quick-calc socket.** When the data folder's path is too long for a
  socket, the socket goes in `$XDG_RUNTIME_DIR` or in a folder under the
  temp folder that is checked to be private to the user.
- **Builds.** CI build jobs have read-only access to the repository; only
  the release job can write. Actions are pinned to commits and cargo runs
  with `--locked`.

## Performance

- **Start-up.** The editor font is asked for by name. Listing every
  installed font to pick one took about 150 ms on macOS, half of the
  start-up time. The window is opened before the menu bar is built.
  `RECKON_DEBUG=1` prints a timeline of start-up stages.
- **Large sheets.** Only the lines in view (plus 30 rows either side, and
  the rows the cursor and selection ends are on) are shaped, and only the
  result rows in view become elements; spacers stand in for the rest. A
  3,000-line sheet redraws in about 6 ms; before, it took about 33 ms.
- **Idle.** Nothing in Reckon runs on a timer except the sheets poll every
  1.5 s (two `stat` calls; the folder is re-listed every 12 s, reading 4 KB
  per sheet). GPUI's display link runs while the window is visible, which
  accounts for the app's idle CPU use of under 1%.
- **Memory.** The undo history is capped at 500 steps and 8 MB.

## Dependency policy

The engine and CLI use only `std`. The app adds GPUI and, on macOS, the
`objc` and `raw-window-handle` crates that GPUI already builds on, for the
menu bar icon and the floating window. On Windows it adds the `windows`
crate (the version GPUI uses) and `raw-window-handle`, for the touch
keyboard and for starting the installer when updating.
Things that would normally pull in a crate are implemented in-tree instead:
JSON reading, TZif parsing, calendar math, HTTP (through `curl`) and
Windows time-zone lookup (one FFI call).
