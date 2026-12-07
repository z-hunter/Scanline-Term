# 7 · Testing and Validation

[← Development](./06-development.md) · [Index](./README.md) · [Troubleshooting →](./08-troubleshooting.md)

---

## Test Layout

### Frontend Tests (Vitest)

All frontend tests use **Vitest** with the **happy-dom** environment (configured in `vitest.config.ts`).

| Test File | Area | Coverage |
|-----------|------|----------|
| [`terminal-input.test.ts`](../src/terminal/terminal-input.test.ts) | VT key encoding | F1–F24 with modifiers; Ctrl+C, Ctrl+Alt+C; cursor keys with DECCKM; numpad application mode |
| [`win32-input.test.ts`](../src/win32-input.test.ts) | Win32 Input Mode | Modifier-only down/up; ContextMenu key; Ctrl+C; Enter; Backspace; ArrowUp; F1; virtual keys, scan codes, control state bitmask |
| [`terminal-mouse.test.ts`](../src/terminal/terminal-mouse.test.ts) | Mouse encoding | SGR clicks, releases, wheel with Ctrl modifier; X10 legacy encoding; mouse move without button |
| [`terminal-responses.test.ts`](../src/terminal-responses.test.ts) | xterm VT responses | Cursor position report (`\x1b[6n` → `\x1b[1;1R`) |
| [`terminal/TerminalSession.test.ts`](../src/terminal/TerminalSession.test.ts) | Tab routing | Session-scoped Tauri event routing and session ID propagation for input/resize |
| [`terminal/terminal-automation.test.ts`](../src/terminal/terminal-automation.test.ts) | Shared automation | Keyboard/mouse normalization, middle-button rejection, dispatcher routing |
| SVS package tests | Shared renderer | Maintained in the [SVS repository](https://github.com/z-hunter/Scanline-Virtual-Screen) |
| [`terminal/terminal-search.test.ts`](../src/terminal/terminal-search.test.ts) | Terminal buffer search | Normal-buffer scrollback, alternate viewport, smart-case, repeated matches and cyclic navigation |
| [`ai/CodexClient.test.ts`](../src/ai/CodexClient.test.ts) | Codex protocol client | Pending-request cleanup and paged visible-model catalog loading |
| [`ai/modelSelection.test.ts`](../src/ai/modelSelection.test.ts) | Model defaults | Luna/medium preference and server-default fallback |
| [`ui/AiPanel.test.tsx`](../src/ui/AiPanel.test.tsx) | AI composer | Signed-in submission, slash commands, model picker, typing state and scroll-follow behaviour |
| [`ai/chatMessages.test.ts`](../src/ai/chatMessages.test.ts) | AI message stream | Item-scoped delta accumulation and preservation of commentary before final output |
| [`crt/settings.test.ts`](../src/crt/settings.test.ts) | CRT settings | Persistence decay physics; default values; corrupt value rejection; physical resolution; malformed JSON survival; trail intensity range; color modes; bloom algorithms; color profiles (including legacy name migration); console font/size; CRT emulation toggle; brightness/contrast/desaturation |

Run: `npm test`

SVS has its own [test and release procedure](https://github.com/z-hunter/Scanline-Virtual-Screen/blob/main/docs/development.md). Scanline Term validates only its pinned integration: package update, profiles/mode fallback, terminal overlays, CRT on/off, resize, tab switching and disposal. See [Scanline Virtual Screen Integration](./12-scanline-virtual-screen.md).

The stage-1 manual matrix is intentionally scenario-based rather than screenshot-based: mock/source canvas, CRT on/off, all display modes, representative presets, PowerShell/CMD ANSI output, one TUI, multiple tabs, image overlays, legacy-load/new-save/reload, resize and repeated tab-switch/dispose cycles. It is run in `npm run dev` and `npm run tauri:dev`; no capture infrastructure is required.

### Rust Tests (`cargo test`)

| Test | Area | Coverage |
|------|------|----------|
| `limits_terminal_dimensions` | PTY validation | Valid size (80×30), invalid cols (0), invalid rows (151) |
| `validates_frontend_session_ids` | Terminal command boundary | UUID-shaped session IDs are accepted and malformed IDs are rejected |
| `parses_terminal_launch_arguments` / `routes_existing_local_documents_to_the_browser` / `treats_a_directory_as_shell_working_directory` / `rejects_a_missing_working_directory` | Launch parsing | Command arguments, local document, directory and invalid working-directory cases |
| `unrelated_process_has_no_child` | Process lookup | Nonexistent process returns no child |
| `bundled_conpty_streams_win32_input_request` | ConPTY integration | Spawns cmd.exe with bundled ConPTY, verifies `\x1b[?9001h` appears in output |
| `win32_input_mode_delivers_function_key` / `win32_input_mode_preserves_repeated_text_in_powershell_readline` | ConPTY + Win32 Input | Verifies F1 input and exact 3,400-character repeated text in interactive PowerShell |
| `mcp.rs` unit tests | MCP broker | Stable socket naming, response IDs and JSON bridge payload basics |

Run: `cd src-tauri && cargo test`

> **Note:** The Rust integration tests require Windows and spawn actual console processes. They will not pass in CI environments without a Windows runner. The `bundled_conpty_streams_win32_input_request` test has a 5-second timeout per read.

---

## Validation Checklists

### After Changes to Rust / Native Console Code

- [ ] `cargo test` passes
- [ ] `npm run tauri:dev` starts without errors
- [ ] Console session starts (cmd.exe prompt appears)
- [ ] Type a command (e.g., `dir`) — output appears correctly
- [ ] Terminal resize: drag window, verify grid updates, no artifacts
- [ ] Close and reopen — ConPTY session cleans up without orphaned processes

### After Changes to Codex Assistant

- [ ] `npm test`, `npm run lint`, `npm run build`, and `cd src-tauri && cargo test` pass
- [ ] `npm run tauri:dev`: with Codex missing or older than 0.152.1, the panel has a recoverable error
- [ ] The sign-in button opens the system browser and successful login changes the panel to `idle`
- [ ] Debug `initialize` shows an app-local `codexHome`, not `%USERPROFILE%\\.codex`
- [ ] A new `thread/start` reports the neutral app workspace and no external instruction source
- [ ] Ask the assistant to inspect the terminal, run a short text command and verify output is observed
- [ ] Verify text submission and Arrow/Escape/Ctrl+C actions in both ordinary and Win32 Input Mode terminal sessions
- [ ] Open two tabs, start conversations, switch tabs and verify each tool call reaches its own terminal
- [ ] Confirm a new tab shows Luna · medium when that account exposes it; otherwise it shows the returned server default
- [ ] Change model and effort in one tab, then verify the next `turn/start` in Debug console contains those fields while another tab retains its own selection
- [ ] Verify `/model`, `/effort`, `/status` and `/help` remain local UI actions until a normal message is sent
- [ ] Send a request, scroll the chat upward while the assistant streams, and confirm later output does not pull the reader back to the bottom
- [ ] Confirm a turn in one tab shows typing and Stop only in that tab; switch tabs and verify the other chat remains idle

### After Changes to Keyboard Input

- [ ] `npm test` — `terminal-input.test.ts` and `win32-input.test.ts` pass
- [ ] In `tauri:dev`: type regular text, verify echoed correctly
- [ ] Ctrl+C interrupts a running command (e.g., `ping -t localhost`)
- [ ] Ctrl+L or `cls` clears screen
- [ ] Arrow keys navigate (cmd.exe history, or in a TUI app)
- [ ] Function keys work in a console app (e.g., FAR Manager F1–F10)
- [ ] Tab completion works in cmd/PowerShell
- [ ] Left-Alt+Enter, Right-Alt+Enter, and Alt+NumpadEnter toggle fullscreen and send no input to the terminal
- [ ] Menu+S toggles settings panel
- [ ] Menu+A toggles AI assistant panel
- [ ] Menu+' toggles keyboard focus between terminal and AI assistant
- [ ] Terminal text cursor stops blinking (and remains solid) when canvas loses keyboard focus
- [ ] Menu+V pastes from clipboard
- [ ] Menu+C enters copy mode (verify visual feedback)
- [ ] Menu+/ opens the search overlay without sending `/` to the terminal
- [ ] Menu+Shift+/ opens `Find back`; Enter/`n` move upward and `N` reverses direction
- [ ] Search input updates matches immediately, highlights all visible results, and shows the active/total counter
- [ ] Search covers normal-buffer scrollback; alternate-buffer search stays on the current screen
- [ ] Enter and `n` advance through cyclic matches, `N` moves backward, and `Esc` closes search and restores terminal input
- [ ] Enter returns focus to the terminal canvas; repeating Menu+/ or Menu+Shift+/ focuses the search field again
- [ ] In a Win32 Input Mode console application, press and release Menu alone; verify it receives the Context Menu / Apps key, then verify Menu+S and Menu+arrow remain application shortcuts
- [ ] Menu+N creates a new tab; Menu+1…9 selects the matching numbered tab
- [ ] Numpad keys work in application keypad mode (if applicable)
- [ ] `Menu+B` opens the home dashboard and creates `%APPDATA%\\com.zhunter.scanlineterm\\home.json` with the default links
- [ ] On the home dashboard, `F` shows hints over links, buttons, inputs, and editor controls; typing a hint activates it and `Esc` closes the mode
- [ ] While hints are active, a custom link shortcut (for example `g`) selects the matching hint instead of opening its normal-mode link
- [ ] `F5` on the home dashboard does not reload the application; `F6` and `O` focus the search field
- [ ] Use hints to enter Edit mode, add/rename/delete a category or link, complete the prompt dialogs with the keyboard, and verify the JSON file changes
- [ ] Reload the home dashboard and verify saved changes persist; malformed JSON shows an error and `Use default` restores a valid configuration
- [ ] Open a page from home and verify its browser tab adopts the page theme/background color with readable text; navigate to another page in the same native tab and verify the color updates again
- [ ] With one terminal tab and one native browser tab, use only `Menu+←` / `Menu+→` (or `Menu+<` / `Menu+>`) to switch browser → terminal; immediately type text and verify it reaches the terminal without a mouse click
- [ ] In a native browser tab, open a `target="_blank"` link (for example Gmail `Sign in`) and verify that its destination loads in the current tab
- [ ] Switch terminal → browser with the same shortcut; verify the browser does not open a context menu from the carried-over Menu key, then press Menu by itself and verify its normal browser context menu still opens
- [ ] After browser → terminal while keeping Menu held, release and press Menu before issuing the next Menu shortcut; this is the supported native-WebView boundary behavior
- [ ] With a browser tab present but a terminal tab active, minimize/restore the app and Alt+Tab away and back; immediately type in the terminal without clicking

### After Changes to Sessions Gallery

- [ ] `npm test` — `ui/TabGallery.test.tsx` and `terminal/useTerminal.test.ts` pass
- [ ] In `tauri:dev`, open from `Menu+Backspace`, blank tab-strip/workspace space, the outer monitor frame, and the physical-window gutter; terminal content and controls do not open it
- [ ] Verify `Enter`, Space, card click, and `1`…`9`/`0` open the expected card; Escape, repeated `Menu+Backspace`, and the overlay background return to the original tab
- [ ] Verify arrows/`hjkl`, `Tab`/`Shift+Tab`, `Menu+N`, and `Menu+B`; test one tab, browser placeholders, 10+ tabs, bezel on/off, and fullscreen

### After Changes to Mouse Input

- [ ] `npm test` — `terminal-mouse.test.ts` passes
- [ ] In a mouse-aware app (e.g., `less`, FAR Manager): click, drag, scroll — events received correctly
- [ ] Wheel scrolls terminal scrollback in normal mode (not in alternate screen)
- [ ] Long output preserves 10,000 scrollback lines; wheel and Menu+PageUp/PageDown/Menu+J/K show the border scrollbar with correct thumb size and position
- [ ] With smooth scrollback enabled, a slow scrollbar-thumb drag animates while a fast drag moves immediately; the thumb remains visible during drag and fades after two seconds
- [ ] Scrollbar stays hidden for ordinary output, alternate-screen applications, mouse-tracking wheel input, browser tabs, and tabs without history
- [ ] Copy mode: Menu+C → click+drag → text selected → text copied to clipboard
- [ ] Middle button click starts selection
- [ ] In normal scrollback, hold Ctrl and middle-click a valid HTTP(S) URL: the entire URL stays highlighted only while Ctrl is held and the pointer remains over it; release the middle button to open a new browser tab without moving the viewport to the bottom
- [ ] Mouse coordinates match expected cells (verify in a TUI app that shows cursor position)

### After Changes to MCP Terminal Mode

- [ ] Unless the user requests otherwise, test with `npm run tauri:dev` and confirm the title is `Scanline Term  [dev]`
- [ ] Enable MCP terminal mode; the dev sidecar `src-tauri\target\debug\scanline-term-mcp.exe --pipe scanline-term-mcp-dev` completes `initialize`, `tools/list`, and `ping` over stdio
- [ ] Create test tabs with MCP `create_terminal`; do not use tab-bar mouse clicks unless specifically testing mouse behavior
- [ ] Create two owned sessions and verify `list_terminals`, screen/style snapshots, opt-in plain scrollback, keyboard and primary/secondary/wheel TUI input
- [ ] Verify middle-button input is rejected/reserved and disabled application mouse tracking returns an error
- [ ] Verify resize and close affect only the connection's opaque handles
- [ ] Connect a second sidecar/client and confirm it cannot use the first owner's handles
- [ ] Disconnect the sidecar and verify all of its tabs close; the built-in AI panel remains unavailable on MCP tabs
- [ ] Disable MCP while a sidecar is connected and verify pending calls fail, streams stop, and owned tabs close without creating a replacement when browser tabs remain
- [ ] Verify MCP frame glow is blue and active built-in Codex control is green

### After Changes to Context Menus / Native WebView2 Layering

- [ ] Right-click `+` in a terminal tab opens the native popup above the tab strip
- [ ] Right-click `+` in a browser tab opens the complete native popup above the page
- [ ] Right-click the terminal canvas opens the same native popup
- [ ] `New Terminal tab`, `New Browser tab`, and every configured shell item invoke the expected action
- [ ] `Escape` or clicking outside closes the native popup; the browser's default context menu does not appear

### After Changes to Clipboard

- [ ] Menu+V pastes text from clipboard into terminal
- [ ] Menu+C → drag-select → release copies text to clipboard (verify with Ctrl+V in another app)
- [ ] Browser `onPaste` on canvas works (Ctrl+V in browser preview mode)
- [ ] Large clipboard content doesn't freeze the terminal

### After Changes to Resizing / Fonts

- [ ] Window resize updates terminal grid dimensions (visible in settings panel header)
- [ ] Console buffer size matches displayed `cols × rows`
- [ ] Font change in settings → grid recalculates → no cut-off characters
- [ ] Font size change → proportional grid change
- [ ] All virtual resolutions (QVGA → XGA) produce correct grid sizes
- [ ] Physical resolution tracks window size
- [ ] No crash or corruption when rapidly resizing

### After Changes to Rendering / Shaders

- [ ] `npm test` passes (no regressions in settings validation)
- [ ] CRT filter renders correctly with default settings
- [ ] Toggle CRT Emulation off → clean terminal image
- [ ] Toggle CRT Emulation on → full CRT effects visible
- [ ] Each CRT control knob produces visible effect
- [ ] Persistence: enable trail, type rapidly, verify afterglow appears and decays
- [ ] Bloom: increase bloom, verify bright areas glow (test both soft and spiral algorithms)
- [ ] Glow: increase screen glow, verify diffuse light overlay
- [ ] HV breathing: starts immediately after the first terminal frame and reacts to brighter output
- [ ] Imperfect signal: increase strength, verify subtle flicker, jitter and non-uniform rolling waves; set to 0 and verify no shader work for it
- [ ] Hum-bar: increase strength, verify a glowing top-to-bottom band with no line tearing
- [ ] Channel switch roll: switch terminal tabs; old source rolls first, new source joins after a short delay, and phosphor afterglow crosses the transition; disable it and verify instant switching
- [ ] Color modes: switch through Color/B&W/Green/Amber/Blue
- [ ] Bezel: toggle bezel glow, toggle monitor frame
- [ ] Anti-moiré: at a non-integer scale, test on/off with CRT both on and off and with both pixel-smoothing states; verify pass-through changes without WebGL errors
- [ ] No WebGL errors in DevTools console
- [ ] Performance: 60fps maintained with default settings (check FPS counter)

### After Changes to Color Profiles

- [ ] SVS color-profile tests pass for the pinned dependency
- [ ] `npm test` — `crt/settings.test.ts` passes (profile validation)
- [ ] In `tauri:dev`: switch profiles → colors update immediately
- [ ] ANSI 16-color test: verify each color index maps correctly
- [ ] 256-color test: verify extended colors (if profile defines only 16, verify xterm cube fallback)
- [ ] RGB color: verify direct RGB and legacy remapping
- [ ] Background color matches profile
- [ ] Cursor color matches profile (or foreground if no cursor color defined)

---

## Automated vs Manual Testing

| Area | Automated | Manual Verification Needed |
|------|-----------|---------------------------|
| VT key encoding | ✅ Vitest | FAR Manager function keys, SSH session |
| Win32 Input Mode encoding | ✅ Vitest + Cargo | PowerShell `ReadKey`, cmd.exe F-key menus |
| Mouse encoding | ✅ Vitest | FAR Manager mouse clicks, `less` scroll |
| Color profiles | ✅ SVS Vitest + Scanline Term settings tests | Visual color accuracy comparison |
| Settings validation | ✅ Vitest | — |
| Persistence decay | ✅ Vitest | Visual trail quality |
| ConPTY session | ✅ Cargo (basic) | Full session lifecycle, edge cases |
| PTY size limits | ✅ Cargo | — |
| CRT rendering | ❌ | Visual inspection required |
| Font enumeration | ❌ | Check font list in settings panel |
| Clipboard | ❌ | Manual paste/copy verification |
| Resize + font sizing | ❌ | Visual verification at multiple sizes |
| Performance | ❌ | FPS counter, profiling tools |
| Window lifecycle | ❌ | Open/close/fullscreen/minimize/restore |
| Codex login, model selection and dynamic terminal tools | ✅ Vitest (protocol/UI defaults) | Browser login, catalog availability, isolation, tool routing and terminal observation |

---

*[Next: Troubleshooting →](./08-troubleshooting.md)*
