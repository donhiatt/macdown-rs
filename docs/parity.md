# Parity with MacDown 0.7.3

MacDown's HTML comes from hoedown; this port uses comrak (CommonMark/GFM).
Output is compared against the real app.

## Getting reference HTML

With MacDown installed, its AppleScript dictionary exposes the rendered body:

```applescript
on run argv
	set f to POSIX file (item 1 of argv)
	tell application "MacDown"
		open f
		delay 3
		set h to html of front document
		close front document saving no
	end tell
	return h
end run
```

Run it with `osascript get.applescript /path/to/doc.md`. (Build the file
reference outside the `tell` block, as above; inside it, AppleScript resolves
`POSIX file` in the app's context and can fail with error -1728.)

The result depends on MacDown's preferences; the stored references used
first-launch defaults (tables, fenced code, footnotes, intra-word emphasis).
Compare with `cargo run -p macdown-core --example render -- doc.md` and
`tools/compare_html.py reference.html ours.html`.

`crates/macdown-core/tests/parity.rs` checks that `assets/demo.md` matches
exactly (ignoring blank lines) and that `resources/help.md` doesn't drift
further from the reference.

## Matched on purpose

- `<br>`, `<hr>`, `<img ...>` without the XHTML slash.
- Table alignment as `style="text-align: ..."`.
- Tabs in code blocks expand to 4-column stops.

## Known differences (not fixed)

| Area | MacDown | This port | Impact |
| --- | --- | --- | --- |
| Apostrophes | `&#39;` in text | `'` | none |
| Trailing double spaces | kept inside `<p>` | dropped | none |
| Loose list items | `<li><p>..</p></li>` | newlines around `<p>` | none |
| `***x***` | `<strong><em>` | `<em><strong>` | same look |
| List marker change (`*` then `-`) | one list | two lists | visible: spacing |
| Code span edge spaces | trimmed | CommonMark rule | rare |
| Footnotes | `div.footnotes`, `fn1` / `fnref1` ids | `section.footnotes`, named ids | links work; styles keyed on hoedown classes won't match |
| Math block indentation | keeps leading spaces | trims | none |
