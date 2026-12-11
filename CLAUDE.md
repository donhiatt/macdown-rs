# MacDown-rs: notes for Claude

Rust port of the Objective-C MacDown Markdown editor (the original lives in
`~/src/macdown` and must not be modified). Cross-platform GUI: egui/eframe for
the editor and UI, a wry system webview for the live preview. See `README.md`
for the overview and `CONTRIBUTING.md` for conventions.

## Commands

    cargo run -p macdown-rs-app -- assets/demo.md
    cargo test --workspace            # app 29, cli 1, core 106, parity 2
    cargo clippy --workspace --all-targets   # must stay warning-free
    tools/make_dmg.sh                 # universal .app + .dmg in dist/ (~2 min)
    HOST_ONLY=1 tools/make_dmg.sh     # this machine's arch only

Smoke-testing the GUI: run the binary for about 5 seconds and check for panics.
Set `MACDOWN_NEW_INSTANCE=1` or the launch is forwarded to an already running
instance and exits at once, which looks like a crash. Only stop processes you
started.

## Layout

- `crates/macdown-core`: no GUI deps. `render` (comrak + `hoedown_compat`
  post-processing), `page` (handlebars template), `edit` (pure text edits),
  `theme`, `prefs`, `i18n`, `openreq`, `anchors`, `command`.
- `crates/macdown-rs-app`: `app.rs` (menus, dialogs, `Doc` tabs: `docs` + `active`,
  one shared preview that follows the active tab; "new window" = another process),
  `editor.rs` (egui TextEdit layouter), `preview.rs` + `preview.js` (wry
  webview, IPC reports), `scrollsync.rs`, `prefs_ui.rs`, `instance.rs`
  (single-instance socket), `macos_open.rs` (Finder opens, Cmd+Q).
- `crates/macdown-cli`: the `macdown-rs` launcher; finds `macdown-rs-app` beside
  itself (symlinks resolved) or on PATH.
- `resources/`: original styles, themes, templates, MathJax etc., plus vendored
  Prism, Hack Bold font, and `locales/*.json`.
- `tools/`: `make_dmg.sh`, `make_dmg_background.py`, `gen_locales.py`
  (sources in `tools/original-localization/`), `compare_html.py`,
  `github-style-generator/` (npm tool for the GitHub CSS).
- `docs/parity.md`: how HTML parity with MacDown 0.7.3 is measured and the known
  differences.

## Debugging

- `MACDOWN_LOG_REQUESTS=1`: logs preview protocol requests, IPC messages and
  `[app] open` lines.
- `MACDOWN_LANG=fr`: force a UI language.
- `MACDOWN_NEW_INSTANCE=1`: skip single-instance handling.

## Gotchas learned the hard way

- The Write tool turns ` ` escapes into literal line separators, which
  broke `preview.js` silently. Use `node --check crates/macdown-rs-app/src/preview.js`
  after editing it, and build that regex with `new RegExp(...)`.
- `requestAnimationFrame` is suspended when the window is hidden; `preview.js`
  uses `setTimeout`.
- macOS: Finder opens arrive as Apple Events, not argv. AppKit dispatches the
  launch-time open before `applicationDidFinishLaunching`, so the hook is an
  observer for `NSApplicationWillFinishLaunching` installed from `main`. With
  `CFBundleDocumentTypes` in Info.plist, AppKit shows a modal "can't open"
  alert unless the app delegate answers `application:openURLs:`.
- Cmd+Q calls `[NSApp terminate:]` and bypasses the window; the delegate's
  `applicationShouldTerminate:` refuses while the document is dirty.
- Linux webview needs X11 and `gtk::init`; the code hides `WAYLAND_DISPLAY` when
  `DISPLAY` is set and pumps GTK each frame. Never compiled.
- Golden HTML in `crates/macdown-core/tests/golden/` came from the real MacDown
  0.7.3 via AppleScript (`html of front document`). The AppleScript `POSIX file`
  reference must be built outside the `tell application` block.

## Conventions and preferences

- Naming: the product is **MacDown-rs**; the GUI binary is `macdown-rs-app`, the
  CLI is `macdown-rs`, the preferences folder is `MacDown-rs` (migrated once
  from `MacDown`). Locale JSON files were intentionally not renamed.
- Commit as each piece finishes. End commit messages with
  `Co-Authored-By: Claude Sonnet 5.5 <noreply@anthropic.com>`.
- Keep the user's email and project details out of any external request.
- Shell is bash 3.2 (macOS): no `timeout`, avoid heredocs inside `$(...)`; use
  Python or the file tools for complex edits.
- Don't take full-screen screenshots: they capture whatever else is open.

## State

Verified on macOS only (arm64 host; Intel slice ran under Rosetta). Not yet
verified: Linux and Windows builds, the CI workflow (never run; the remote is `origin`, github.com/donhiatt/macdown-rs, private),
`Packager.toml`, visual details I cannot see.

Open items:
- Linux and Windows builds, then run CI (user deferred these).
- Translations: about 28% of UI labels covered; the save prompt and "Exit" are
  English only; no Arabic catalog.
- Distribution: Developer ID signing and notarization (needs the user's Apple
  account). The icon is the original MacDown icon.
- `cargo fmt` has never been run on the code.
- The preview webview is hidden while the preferences window is open.
