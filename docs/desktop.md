# Desktop and windows

## Phone, tablet, and desktop layouts

On a first visit, **3단계 둘러보기** lets you try the server, session and program controls on examples. This does not run commands or start a tool. **기능 찾기** explains each screen and offers to open it. To skip the invitation on this device, press **건너뛰기**. Reopen the guide from **설정 → 사용 안내** or from the desktop menu bar. Opening Papers or Pages can start their helper programs, as explained before the button to open each screen.

To start a terminal, open **터미널** in the Dock (or **세션** in a menu), choose **새 세션** and give it a name. Leave **시작 폴더** empty for the server home directory, or type an existing absolute path on the server. If you have a session, the last active folder is suggested.

On screens narrower than 600 px, each screen fills the display with the navigation bar along the bottom.

![Four labdeck screens on a phone: the list of tmux sessions, a conversation with Claude Code about a training run that stopped, the terminal of the same session with a row of keys under it, and the server screen with its meters.](images/phone.png)

On an iPhone or iPad, you can add labdeck to the home screen: open labdeck in Safari, tap Share, then Add to Home Screen. It then launches full screen without Safari's address bar.

On screens 600 px wide or more (tablets, unfolded phones, laptops, desktops), labdeck uses a desktop layout with a top menu bar, movable windows, and a Dock. To show one screen at a time instead, choose Basic (기본) under Layout (화면 구성) in Settings (설정); the navigation menu then sits on the side at 900 px or wider and along the bottom on narrower screens.

## Appearance

All appearance settings are saved per device in Settings (설정):

- App theme: follow device, light, dark, night, warm, or the owl pair (올빼미 밤 for a dim room, 올빼미 낮 for a bright one).
- Terminal theme: match app, or any of the same themes.
- Design (디자인): labdeck's default look or Mac-like (Mac 그대로), which uses system fonts (SF and SF Mono), tighter corners, plain greys, and a black terminal with iTerm-like colours.
- Wallpaper (배경화면): choose a built-in wallpaper or upload your own image.

## Windows

- Every screen opens in a window that initially fills the desktop area. Links to a session, file, or paper bring that window to the front.
- Drag a window by its title bar to move it (on touch screens, dragging the edge above the title bar moves it too) and drag any edge or corner to resize it.
- The three window buttons at the top left close, minimise, and fill. Double-clicking the title bar also fills.
- Dragging a window to the left or right edge snaps it to that half, to a corner snaps it to a quarter, and to the top edge snaps it to the full area (or the upper half when another window occupies the lower half). A preview shows the snap region before you release.
- Adjacent windows share a resizable divider; drag the border between them to resize both at once.
- Each window keeps its own position, so terminals, files, and papers can stay open side by side.
- Window layout and contents are saved on the server for your account, so switching devices resumes where you left off.
- A filled window hides its title bar. Rest the pointer at the top edge, or on a touch screen tap or pull down the handle there, to bring it back. The pin at the right end of the bar keeps it: it then stays above the contents of every filled window on this device, until you press the pin again.

### Windows you cannot see

A window that is minimised, on another desktop, or wholly covered by others stops being drawn, and its screen stops asking the server for updates. It keeps its contents, scroll position and typed text, and is up to date again when you see it. A notice still appears when an agent in it starts waiting.

A terminal unseen for 5 seconds frees its graphics memory. One that is minimised or on another desktop also disconnects after 30 seconds. It reconnects when shown, with up to the last [2,000 lines](terminals.md#tabs-and-input) of scrollback.

## Dock

- Set the Dock to the bottom, left, or right edge via Dock position (Dock 위치) in Settings. Automatic (자동) places it at the bottom, or on the left on landscape touch screens.
- The Dock hides off-screen and slides out over windows when the mouse reaches that edge. Click or tap `labdeck` at the left end of the menu bar to pin it open or let it auto-hide again; pin state is stored per device.
- Clicking an icon opens a new window of that application; a dot underneath indicates an open window. Hover or right-click an icon to list its windows. On touch screens, the first tap lists open windows and the next opens a new window.

## Menu bar and keyboard shortcuts

From left to right, the menu bar holds: the Window (창) menu, desktops, server load, AI subscription usage, all windows, search, full screen, and the clock.

- The Window menu closes, minimises, or fills the front window, opens another window of the active app, lists all windows, and adds, renames, removes, or moves windows between desktops.
- Desktops appear as buttons in the menu bar (double-click to rename), with a `+` button to add one.
- All windows opens an overview of the current desktop's windows below a strip of all desktops (like Mission Control). Click a window to focus it, or drag it onto a desktop or `+` to move it.
- Full screen expands labdeck to the whole browser screen, keeping Escape inside the terminal where the browser permits.
- Search finds applications, open windows, tmux sessions, papers, and open review documents (labelled HTML or TeX so documents sharing a name stay distinct).
- The server and AI items display the highest current numbers; their menus show the remaining metrics and open the Server screen.

Keyboard shortcuts use Control + Alt (leaving Command + number for browser tabs):

| Shortcut | Action |
|---|---|
| `Ctrl+Alt+N` | New window |
| `Ctrl+Alt+W` | Close front window |
| `Ctrl+Alt+M` | Minimise front window |
| `Ctrl+Alt+F` | Fill front window |
| `Ctrl+Alt+Left` / `Ctrl+Alt+Right` | Snap front window to left or right half |
| `Ctrl+Alt+Up` | Show all windows |
| `Ctrl+Alt+K` | Open search |
| `Ctrl+Alt+1` .. `9` | Switch to desktop by number |
| `Ctrl+Alt+Shift+Left` / `Ctrl+Alt+Shift+Right` | Move the current desktop left or right |
