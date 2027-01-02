# Changelog

Notable Ekphos changes are summarized here. The in-app “What’s new” dialog shows the entry that matches the installed version.

## [Unreleased]

### Summary

- Fixed copying selected text in Unix tmux sessions without a native clipboard. This requires `set-clipboard on` in tmux and a terminal that accepts OSC 52 clipboard writes.

## [0.70.20] - 2026-12-12

### Announcement

Happy holidays! There's an easter egg in the welcome dialog :) Turn it off with `easter_egg = false`.

## [0.70.10] - 2026-12-12

### Summary

- Added 15 official themes: Tokyo Night (night, Storm, day), Nord, One Dark, Rosé Pine (main, Moon, Dawn), Everforest (dark, light), Solarized (dark, light), Monokai, and GitHub (dark, light).

## [0.70.0] - 2026-12-12

### Summary

- Added password encryption for notes and folders using Argon2id and XChaCha20-Poly1305. Press `Ctrl+E` (or run `:encrypt` / `:decrypt`) to encrypt or decrypt a note or folder in place, `Ctrl+L` (or `:lock`) to lock unlocked notes, and `Ctrl+Shift+E` (or `:passwd`) to change passwords. Locked notes stay excluded from search, tasks, and graph until unlocked, and `auto_lock_minutes` can lock them automatically after inactivity. You can also encrypt or decrypt files from the CLI with `--encrypt` and `--decrypt`.
- Added a centered loading screen with a running note count and `Esc` to cancel while opening a directory.
- Refined `style = "flat"` spacing and contrast across panels, dialogs, the sidebar, and the status bar, including darker content surfaces on bundled themes.

## [0.60.50] - 2026-12-11

### Summary

- Ekphos now opens without waiting for the vault scan. Notes load in the background, and the status bar shows a spinner and a running note count until the sidebar fills in. Switching back to the terminal also refreshes notes in the background instead of freezing.
- Fixed stale pieces of images, equations, and diagrams staying on screen after scrolling or switching notes.
- Added a blank row above the status bar when `style = "flat"`.

## [0.60.40] - 2026-12-11

### Summary

- Added tree lines to the sidebar and outline that show which folder each note is in and where each folder ends. Turn them off with `show_tree_lines = false`.
- Fixed `ekphos <path>` saving that folder as `notes_dir`, which made a later `ekphos` with no path open it. `Ctrl+Shift+R` also no longer switches away from a folder opened by path.

## [0.60.30] - 2026-12-11

### Summary

- Added `theme = "auto"`, which uses `theme_dark` or `theme_light` depending on whether the terminal background is dark or light. Ekphos checks at startup and when the config is reloaded (`Ctrl+Shift+R`). The pair defaults to `ekphos-dawn` and `catppuccin-latte`, and in auto mode the theme selector (`Ctrl+T`) sets the theme for the current mode.
- Fixed a "Wayland clipboard init failed" message that was drawn over the screen on the first copy or paste when Ekphos falls back to the X11 clipboard, as on WSL.
- Fixed empty rows below long links in preview. Prose lines and tasks now reserve exactly the rows they draw, so a link's hidden URL no longer adds height.

## [0.60.20] - 2026-10-06

### Summary

- Code blocks now pick a syntax theme that matches the UI theme: light themes get a light palette and dark themes a dark one, choosing the highest-contrast option against the theme's code background. `syntax_theme` now defaults to `auto`.
- Added a Syntax row to the theme selector (`Ctrl+T`). Press `s` or `S` to cycle through the syntax themes with live preview. The choice is saved per UI theme, and cycling back to Auto clears it.
- Theme files can declare their own `syntax_theme`, and an unknown syntax theme name now shows an error instead of silently falling back.

## [0.60.10] - 2026-10-03

### Summary

- Added Catppuccin (Mocha, Macchiato, Frappé, Latte) and the full Gruvbox family (dark, dark soft, light hard, light, light soft) as official themes.

## [0.60.0] - 2026-10-01

### Summary

- Aligned LaTeX rendering with Obsidian: display equations inside list items, `$$` delimiters that share a line with the equation, `$$...$$` inside prose, unnumbered `align`, `equation`, and `gather`, note-wide `\newcommand` macros, and common MathJax commands such as `\label`, `\eqref`, `\DeclareMathOperator`, `multline`, and `eqnarray`.
- Rendered every equation at one consistent scale, so `\displaystyle` and other tall expressions appear larger than plain inline math and line up with the surrounding text.
- Added Mermaid diagrams. Fenced `mermaid` blocks render inline in the note's theme colors, and `Enter`, `Space`, or a click opens a full-screen viewer with zoom, pan, fit, actual size, light and dark looks, diagram-to-diagram navigation, and shortcuts to edit or copy the source. Diagrams that fail to render show the parse error and their source.
- Added Obsidian callouts. `> [!type] Title` blocks render with a colored bar, icon, and title for every built-in type and alias, and `+`/`-` callouts fold with `Space`, `za`, or a click.
- Added pasting images from the clipboard. Screenshots and copied image files are saved to a configurable `attachments_dir` and linked into the note.
- Fixed `cargo install ekphos` failing on Windows. Windows builds now use the system allocator instead of jemalloc.

## [0.50.20] - 2026-09-20

### Summary

- Added in-app creation for Markdown notes, JSON Canvas files, and Obsidian Bases through the New Document dialog.
- Made Canvas visually authorable with pointer and keyboard context menus, text/file/link/group creation, vault file search, duplication, card deletion, and empty-space double-click creation.
- Added a collapsible Canvas shortcut legend and dedicated, remappable Canvas navigation, zoom, and history keys so global panel focus, history, zen mode, and task view keep their original behavior.
- Expanded LaTeX rendering with `\(...\)` and `\[...\]` delimiters, working `\displaystyle` overrides, and configurable inline equation height.

## [0.50.10] - 2026-09-14

### Announcement

Ekphos is now part of nostacks, a software lab founded by Ekphos’s creator. Ekphos also has a Discord community where you can report bugs, request features, discuss ideas, or just hang out: https://discord.gg/XBDstnqXVb

### Summary

- Added Base and Canvas views, task management, heading folding, and frontmatter templates.
- Added Standard editing, flat interface styling, remappable keybindings, and an in-app “What’s new” dialog.
- Added graphical LaTeX rendering and expanded Markdown presentation.
- Reduced memory and compile costs while improving indexing, images, graphs, clipboard support, and links.

## [0.25.10] - 2026-06-03

### Summary

- Added Wayland clipboard support.
- Fixed graphics-protocol detection before terminal output is redirected.

## [0.25.0] - 2026-05-30

### Summary

- Added daily journals, theme selection, adjustable panels, and internal Markdown links.
- Improved tables, search highlighting, image sizing, and editor reliability.

## [0.20.10] - 2026-02-06

### Summary

- Improved terminal compatibility and packaging across supported platforms.

[Unreleased]: https://github.com/nostacks/ekphos/compare/v0.70.20...HEAD
[0.70.20]: https://github.com/nostacks/ekphos/releases/tag/v0.70.20
[0.70.10]: https://github.com/nostacks/ekphos/releases/tag/v0.70.10
[0.70.0]: https://github.com/nostacks/ekphos/releases/tag/v0.70.0
[0.60.50]: https://github.com/nostacks/ekphos/releases/tag/v0.60.50
[0.60.40]: https://github.com/nostacks/ekphos/releases/tag/v0.60.40
[0.60.30]: https://github.com/nostacks/ekphos/releases/tag/v0.60.30
[0.60.20]: https://github.com/nostacks/ekphos/releases/tag/v0.60.20
[0.60.10]: https://github.com/nostacks/ekphos/releases/tag/v0.60.10
[0.60.0]: https://github.com/nostacks/ekphos/releases/tag/v0.60.0
[0.50.20]: https://github.com/nostacks/ekphos/releases/tag/v0.50.20
[0.50.10]: https://github.com/nostacks/ekphos/releases/tag/v0.50.10
[0.25.10]: https://github.com/nostacks/ekphos/releases/tag/v0.25.10
[0.25.0]: https://github.com/nostacks/ekphos/releases/tag/v0.25.0
[0.20.10]: https://github.com/nostacks/ekphos/releases/tag/v0.20.10
