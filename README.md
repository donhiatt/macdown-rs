# MacDown-rs

An open source Markdown editor for macOS, Windows and Linux, written in Rust.
It is a port of [MacDown](https://github.com/MacDownApp/macdown) (Objective-C,
macOS only) by Tzu-ping Chung, which in turn borrowed the idea from
[Mou](http://mouapp.com). Same idea: type Markdown on the left, see the
rendered page on the right.

![MacDown-rs showing three documents in tabs, with the live preview](assets/screenshot.png)

The editor and its UI are drawn with [egui](https://github.com/emilk/egui);
the live preview is a system webview ([wry](https://github.com/tauri-apps/wry)),
so MathJax, Mermaid, Graphviz and Prism keep working.

## Status

| Platform | State |
| --- | --- |
| macOS (Apple Silicon and Intel) | Built, packaged as a `.dmg`, and tested by hand. |
| Linux | Code paths exist (GTK, XWayland) but have **never been compiled**. |
| Windows | Code paths exist (WebView2) but have **never been compiled**. |

The CI workflow in `.github/workflows/ci.yml` has not run yet.

## Install (macOS)

Build the disk image (see below), open `dist/MacDown-rs-<version>.dmg`, and
drag **MacDown-rs** onto the **Applications** shortcut.

The app is ad-hoc signed, which is fine on the Mac that built it. On another
Mac, Gatekeeper will refuse it until you right-click ▸ Open; distributing it
widely needs a Developer ID signature and notarization.

Double-clicking a Markdown file in Finder and `x-macdown://open?url=file:///…&line=&column=`
links open in the app. The `macdown-rs` command inside the app bundle opens
files from a terminal:

    /Applications/MacDown-rs.app/Contents/MacOS/macdown-rs notes.md

## Features

- Live preview with scroll sync, word and character counts.
- Markdown rendered by [comrak](https://github.com/kivikakk/comrak), with output
  post-processed to match MacDown's (hoedown's) HTML; see `docs/parity.md`.
- Editor highlighting from Mou-style `.style` themes, auto-pairing, list
  continuation, indent and outdent, and the Format menu's toggles.
- Syntax highlighting in code blocks ([Prism](https://prismjs.com), loaded per language).
- MathJax, Mermaid, Graphviz, task lists, front matter, footnotes, tables.
- Export to HTML, copy HTML, print or save as PDF.
- Preferences window with MacDown's settings; translations for 20 languages
  (partial coverage).
- Tabs: files you open (File > Open, Open Recent, Finder, the command line)
  become tabs in one window; reopening an open file switches to its tab.
  *File > Open in New Window* opens one in its own window, and a preference
  makes that the default. Cmd+T, Cmd+W and Ctrl+Tab work as in a browser.
- View menu: make editor and preview text bigger (Cmd++), smaller
  (Cmd+Option+-) or normal size (Cmd+Option+0).
- Single instance: opening a file while the app runs hands it to that window.
- Open Recent (last 10), and a save prompt before closing, quitting or
  closing a tab with unsaved changes.

## Development

Requires a recent stable Rust toolchain.

    cargo run -p macdown-rs-app -- assets/demo.md   # run the editor
    cargo test --workspace
    cargo clippy --workspace --all-targets

On Linux you also need the webview and GTK development packages (see the
"Linux system libraries" step in the CI workflow). On Windows you need the
WebView2 runtime.

### Building the macOS app and dmg

    rustup target add aarch64-apple-darwin x86_64-apple-darwin
    tools/make_dmg.sh              # universal, about 2 minutes
    HOST_ONLY=1 tools/make_dmg.sh  # this Mac's architecture only

### Layout

| Path | What |
| --- | --- |
| `crates/macdown-core` | Rendering, themes, edit logic, preferences, i18n. No GUI dependencies. |
| `crates/macdown-rs-app` | The egui and wry application. |
| `crates/macdown-cli` | The `macdown-rs` command that launches the app. |
| `resources/` | Styles, editor themes, templates, MathJax and other bundled assets, Prism, fonts, translations. |
| `packaging/`, `tools/` | macOS bundle files and the dmg, locale and comparison scripts. |

## License

MIT; see `LICENSE` (MacDown's license). Licenses of bundled third-party
components are in `licenses/`.

The following editor themes and CSS files are extracted from Mou, courtesy of
Chen Luo: Mou Fresh Air, Mou Fresh Air+, Mou Night, Mou Night+, Mou Paper,
Mou Paper+, Tomorrow, Tomorrow Blue, Tomorrow+, Writer, Writer+, Clearness,
Clearness Dark, GitHub, GitHub2.

`assets/screenshot.png` is MacDown-rs; `assets/screenshot-original.png` is a
screenshot of the original macOS MacDown, not of this port.
