# Markview

Markview is a Rust desktop editor for Markdown and interactive HTML. It uses Microsoft Edge WebView2 on Windows and GTK3 with WebKitGTK on Linux, including Fedora with Hyprland. Write Markdown, switch to a rendered preview, and follow local links without losing unsaved edits.

## Install on Windows 10 or 11 (x64)

Extract the whole Windows ZIP, then open PowerShell in the extracted folder. Run the installer from there. The same command works in a source checkout.

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\install.ps1
```

The ZIP contains the Windows executable, its matching WebView2 loader, preview assets and a private Node.js runtime. Setup downloads the [Microsoft WebView2 Runtime](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/distribution) if needed. If WebView2 is already installed, you can also double-click `markview.exe` directly from the extracted folder.

In a source checkout, the script also checks for Rust 1.88+, Cargo, Microsoft C++ Build Tools and the Windows SDK. It installs missing tools and downloads a private Node.js 24 runtime for preview. Allow internet access and approve Windows prompts for the build tools. If Windows requests a reboot, restart and repeat the command. The source build uses the x64 MSVC Rust target. The prebuilt ZIP requires no compiler.

The installer adds Desktop and Start menu shortcuts and puts `%LOCALAPPDATA%\Markview\bin` on your user PATH. Close Markview before an update. Use the same installer to update. The PowerShell commands below check requirements, uninstall while keeping preferences, or uninstall and remove preferences and WebView2 data.

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\install.ps1 -Check
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\uninstall.ps1
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\uninstall.ps1 -Purge
```

Preferences live in `%LOCALAPPDATA%\Markview\settings.json`. Uninstalling keeps shared runtimes, developer tools and documents. Windows preview links can open common Office, PDF, text, image and media files in their associated applications. Links to executable files, scripts and shortcuts are blocked.

## Install on Linux

Run this command from the checkout as your regular user, even on a machine that has never had Rust installed.

```bash
./install.sh
```

The installer checks for Rust and Cargo 1.88+, a C compiler and linker, pkg-config, GTK3, WebKitGTK 4.1, libsoup 3, Node.js 18+, fontconfig, and desktop utilities. It installs missing packages through DNF on Fedora, APT on Debian/Ubuntu, or pacman on Arch. Use a current release with these packages available. Automatic system package setup requires a writable system and `sudo` or `doas`. On other distributions, use `./install.sh --check` to identify missing tools.

The first installation needs an internet connection. You may see a password prompt for system packages. The script uses the distribution's Rust packages on Fedora and Arch. On Debian/Ubuntu or when an existing compiler is too old, it can install a minimal stable toolchain through [rustup](https://rust-lang.org/tools/install/) under your account. Cargo downloads the dependencies pinned in `Cargo.lock`. The script builds Markview as your user and checks the binary and preview engine before installing.

The installer places the executable and assets in `~/.local/bin/markview-app`, creates a `~/.local/bin/markview` symlink, and adds a desktop entry. It respects `XDG_BIN_HOME` and `XDG_DATA_HOME`. Rerun the installer after updating the checkout and restart Markview.

| Command | Effect |
| --- | --- |
| `./install.sh --check` | Report missing or outdated dependencies without installing anything |
| `./install.sh --deps-only` | Set up dependencies for development without installing the app |
| `./install.sh` | Set up dependencies and install or update Markview |
| `./uninstall.sh` | Remove Markview and its launchers while keeping preferences |
| `./uninstall.sh --purge` | Also remove Markview's settings file |

## Run

Launch Markview from the applications menu or use the terminal. On Linux, make sure `~/.local/bin` is on your PATH.

```bash
markview notes.md
markview --preview notes.md
markview page.html
markview --basic notes.md
```

To try the Linux checkout without installing it, run `./markview notes.md`. The launcher uses Cargo to build and run the release. Enhanced Markdown preview requires Node.js. The basic Markdown renderer runs entirely in Rust.

## Editing and preview

Use **Write** and **Preview** or press **Ctrl+E** to switch views. The sun or moon button toggles the theme. Press **Ctrl+Shift+B** to show or hide the sidebar. Narrow windows open it as a drawer. In Write, the outline lists Markdown headings that start with # and skips fenced code. In Preview, it uses rendered headings. Both list up to 500 headings.

Press **Ctrl+K** to search commands and headings. Use the arrow keys and Enter to choose a result, or Esc to close. The thin line above Markdown preview tracks your reading position.

In **Write**, click the down arrow beside a multiline SVG, HTML tag, comment or inline code span to collapse it. Click the right arrow to expand it. Each line has one arrow for its outermost opening tag or span. Fenced code examples stay open. Folding leaves the document unchanged. Copy, Save and Preview include the full source, and Find expands hidden matches. Reopening a file starts with everything expanded.

In a blank Markdown document, start typing or choose **Study notes**, **Checklist**, or **Meeting notes**. Each template inserts editable Markdown, selects the title, and can be undone in one step.

The formatting row inserts Markdown for headings, bold, italics, inline code, links, lists and quotes. Type / at the start of a line for more blocks. Each toolbar edit can be undone with Ctrl+Z.

Select a word or sentence in the source editor, click **Text color**, then choose a shade or enter a hex code and click **Apply**. Markview inserts a standard HTML span. Select the same text inside the span to recolor it or choose **Remove color**. Ctrl+Z undoes the change.

Enhanced Markdown preview uses the bundled Crossnote engine from Markdown Preview Enhanced 0.8.40. It supports math, Mermaid, Graphviz, tables, footnotes, TOCs, and relative imports. It does not run Markdown code chunks or document scripts. HTML preview starts with scripts disabled. **Enable scripts** runs trusted HTML for the current preview only. This grants access to local scripts and JSON under the document folder. Disable scripts before following links or using shortcuts from inside the frame. Returning to source resets trust. The toolbar remains available.

For trusted HTML visualizers, click **Enable scripts** to activate controls and Tailwind styling. Markview substitutes a bundled copy of [Tailwind Play CDN 3.4.17](https://cdn.tailwindcss.com/3.4.17) for plain script tags loading `https://cdn.tailwindcss.com` or its 3.4.17 URL. The original HTML stays unchanged. Remote fonts use local fallbacks. The runtime and MIT license are in `markview-files/vendor/tailwind/`.

Preview resources are restricted to local media, styles and fonts in the document tree and bundled assets. Remote media and browser network requests to other sites are blocked. Text imports must stay under the current document folder. Ordinary links can still point outside that folder. Basic Markdown displays embedded HTML as text except for the simple color spans generated by the editor.

The document limit is 5 MiB including the original line ending format and UTF-8 BOM. Oversized edits are rejected. The preview output and individual preview assets have a 32 MiB limit.

## Local file links

Clicking a local `.docx`, PDF, spreadsheet, or other unsupported file opens it in the system's default application. Relative paths, absolute paths, and `file:///` links are supported, including filenames with spaces. Missing files leave the current preview visible and show an error.

Linked Markdown (`.md`, `.markdown`, `.mdown`, `.mkd`) and HTML (`.html`, `.htm`) files open inside Markview in read-only mode. The **←** and **→** buttons, or **Alt+Left** / **Alt+Right**, navigate between documents. Back restores the original editable document and any unsaved text; following a new link clears the forward branch. Use **Open…** to open a linked file for editing. Closing or opening a different document still checks for unsaved work in navigation history.

## Shortcuts

On Linux, use the buttons beside **Write / Preview** to minimize, maximize or restore, and close the window. Double-click the filename or empty toolbar space to maximize or restore. Windows uses its native title bar.

| Shortcut | Action |
| --- | --- |
| Ctrl+E | Switch source / preview |
| Alt+Left / Alt+Right | Back / Forward through linked documents |
| Ctrl+Shift+L | Switch light / dark theme |
| Ctrl+Space | Completion suggestions |
| Alt+Enter | Spelling quick fix |
| Ctrl+, | Settings |
| Ctrl+N / Ctrl+O | New / Open |
| Ctrl+S / Ctrl+Shift+S | Save / Save as |
| Ctrl+F | Find |
| F3 / Shift+F3 | Next / previous match |
| F11 | Enter or exit full screen on Linux |
| Ctrl+Z / Ctrl+Shift+Z | Undo / redo |
| Ctrl+Q | Close, with unsaved-change handling |

## Uninstall on Linux

Run `./uninstall.sh` as the user who installed Markview. Preferences remain in `$XDG_CONFIG_HOME/Markview/settings.json` (normally `~/.config/Markview/settings.json`) unless you pass `--purge`. Both modes keep your documents, checkout, Rust toolchains, Cargo caches, and shared packages.

## Development

The Cargo project lives at the repository root. Rust handles document operations, syntax highlighting, fold detection, outline generation, Markdown preprocessing and preview preparation. WebKitGTK or WebView2 displays the editor and handles input. The bundled Crossnote engine runs through a Node.js adapter.

```bash
./tests/installer.sh
cargo build --release --locked
cargo test --locked --all-targets
cargo test --locked -- tests::browser::desktop --ignored --nocapture
```

On Windows, use `cargo test --locked --all-targets` with Node.js on PATH. The shell installer and WebKitGTK tests target Linux. The installer test simulates first-time package setup without contacting a package repository. Rust tests use temporary documents and leave your preferences untouched. Server tests require loopback access. The last command runs the desktop checks in a graphical session. Add `--offline` before the argument separator once Cargo has cached the dependencies.

For a portable Linux installation, keep the compiled `markview` executable beside `markview-files/`. Normal builds use the included engine. To reproduce it from a local Markdown Preview Enhanced 0.8.40 extension, run `cargo run --locked --example vendor_crossnote -- PATH_TO_EXTENSION`.

## License and credits

Markview is released under the [MIT license](LICENSE) and was developed with AI assistance. See the [Crossnote notice](markview-files/vendor/crossnote/NOTICE.md) and [Tailwind license](markview-files/vendor/tailwind/LICENSE) for bundled components.
