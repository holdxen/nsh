# Qt Quick backend

`nsh-platform-qtquick` runs NSH surfaces in existing Qt Quick applications or in a standalone `QQuickWindow`. It builds with the `qt` feature and a desktop Qt 6.5 or later installation discoverable by CXX-Qt. Ordinary workspace builds leave `qt` off.

```sh
cargo run -p nsh-platform-qtquick --features qt --example counter
```

Click either button to change the count. Resize the window to see NSH lay out the card and wrap the last label.

## A TSX app through the command line

The development host (`nsh-qtquick-host`) builds the program `nsh-platform-qtquick`, which the command line finds on `PATH` as the external target `qtquick` (`docs/dev/platforms.md`). Put `target/debug` on `PATH` and run:

```sh
nsh run examples/counter --target qtquick
```

It builds the app with `$NSH build` (the `nsh` that started it) into `.nsh/qtquick`, then loads that bundle into a Qt Quick window. `--trace` logs each commit.

### The hosts

Two crates run bundles the way the other platforms' hosts do:

- `crates/nsh-qtquick-host` is the development host. It builds one program, `nsh-platform-qtquick`, the name the command line finds on `PATH`; `nsh-platform-qtquick run <app>` (the external target's command line) builds with `nsh build` and runs it, `dev <app>` follows a dev server, `test <app>` forwards to `nsh test`, and `--bundle <path>` / `--dev-server <url>` run one directly, with `--trace` and `--window-size WxH`.
- `crates/nsh-qtquick-app` is the release runner: it reads `bundle.nshc` (or `bundle.js`) and `assets/` beside its own executable, which `nsh package` writes there. Its features are `js` (a TSX app; off, it links no QuickJS) and `svg`.

Both call `nsh_platform_qtquick::init_logging()` before loading an app, so startup errors and `--trace` timings go to stderr, and `set_ui_sets(vec![nsh_base::registry()])`, so an app's `nsh/base` imports resolve. Both build `nsh/base` with its editor, emoji picker, highlight, plot, rich editor and terminal parts, so an app importing `nsh/base/plot` (the gallery) resolves too. An embedding app with its own logger keeps it.

A TSX app's `<Window>` scenes open in independent `QQuickWindow`s. The standalone host window stays invisible for those apps, as on the other desktop hosts; a Rust root renders into the host window itself. Each app window has its own surface and reports its content size with `set_root_size`, so its root fills that window and follows resizes. `src/window.rs` applies titles, frame style, resizability, close policy, modal/transient parents, show/hide/focus, minimize/restore, modes, bounds and centering from `SetAttributes` and `WindowRequest`, and reports `WindowEvent::State`, `TitleBar`, `Closed` and `ClosePress` back to the app; all surfaces share the engine's mounted views, so one tree drives them. Closing a parent closes its children with cause `ParentClose`. A hidden title bar makes the window frameless and reports the area the app may draw in; Qt draws no native controls there. `TitleBarOptions.controls_offset` shifts the reserved area, `RequestAttention` bounces the Dock icon on macOS (a no-op elsewhere), and `set_dark` changes the appearance the app sees. The app-wide `appearance()` root setting now reaches the environment and follows system changes, as it does on GTK: Qt's process-wide `QStyleHints::colorScheme` is kept in sync so hosted controls and dialogs match. Per-window appearance overrides are still to come.

### Development and tests

`nsh dev <app> --target qtquick` starts a dev server with `$NSH dev <app> --server-only` and opens the app in a Qt window; edits to the app arrive as hot updates. `--dev-server ws://host:port/ws` connects to a server that is already running. The `dev` feature of `nsh-platform-qtquick` holds the client and applies bundles and patches on the Qt GUI thread; it is off in ordinary builds. `src/agent.rs` is a Qt-native test agent: `nsh test <app> --attach` against a running `nsh dev <app> --target qtquick` session drives the real Qt window (view bounds, pointer, typing, scrolling, screenshots), including views in the app's own windows. The agent posts each step to Qt's GUI thread and applies the engine's mount batches to its model before the step runs. `nsh test <app> --target qtquick` still forwards to `$NSH test` without `--target`: the external target does not run the CLI's test host, so that command runs headlessly and gives the same report as any other platform.

## Embedding

A Rust integration creates an `AppView` on the host's Qt GUI thread after `QGuiApplication` exists. The host passes a borrowed `QQuickItem *` through its FFI to `AppView::set_parent_item`, then calls `load(EngineConfig::new(root))` with a single-surface Rust root. In a QML layout, use an `Item` as the container. Its width and height drive the NSH viewport. `AppView` owns the child item and the app's engine. Keep it on the GUI thread and drop it before destroying `QGuiApplication`.

`load` replaces the current app. `stop` clears the app and leaves the surface ready to load again. Each `AppView` gets its own engine, mount tree, and host channel from its configuration. `run_app` creates a window and attaches the same `AppView` to its content item.

The native integration test creates two containers in one QML window, clicks each one with Qt Test, resizes one container, and replaces, stops and destroys the other. It also opens an app's `<Window>` scenes as separate windows, resizes and closes them, checks a modal child and a hidden title bar, and verifies the pixels drawn by Qt in each. Run it on a desktop with Qt Qml and Qt Test available:

```sh
cargo test -p nsh-platform-qtquick --features qt-test --test qtquick
```

## Surface

`src/app.rs` owns the engine and reports viewport, display scale, appearance, and frame requests from Qt. When a view stops, it joins the engine before discarding queued work and clearing its native items. `src/mount.rs` lowers each `MountBatch` to one ordered call, and `cpp/utils.cpp` applies the frames and stacking that NSH computed. The surface handles primary mouse presses in its own coordinates and forwards them to the engine asynchronously.

`cpp/nsh_decoration.cpp` draws plain solid fills with Qt's rectangle nodes and rounded fills and solid per-side borders as scene graph geometry. Each corner has its own radius. Borders draw over the view's contents and children. Qt's software scene graph draws the same outlines with its painter. Basic views apply opacity, visibility and rectangular clipping. The native test checks border colors, corners, style updates, stacking and clipped descendants.

Linear `backgroundImage` layers are resolved by the core (CSS's gradient line and stop positions, including repeating gradients) and painted by Qt in one gradient item behind the content. The rounded outline masks the composited layers once, so translucent stops meet a corner with the same coverage as a solid fill. Percent and length stops re-resolve when the view changes size; circle radial and conic layers are painted with Qt's matching gradient brushes. Elliptical radial layers are still left out, and repeated layers are not yet composited with the same wrap as CSS.

`cpp/nsh_transform.cpp` applies NSH's static transform matrices around the mounted origin. Resizing resolves relative origins against the new item size. A 3D transform projects the item onto the Qt Quick scene plane, preserving perspective in that projection. Input uses the inverse of the same Qt item mapping and follows transformed descendants outside their layout boxes through unclipped ancestors. The native test compares drawn pixels and input for translation, rotation, perspective, clipping, and transform removal.

`src/image.rs` decodes each view's source on the process's shared loader thread. Frames stored in `asset:/` files, `data:` URIs and the app's own memory are read through the app's access policy; remote images go through its disk cache. A decoded picture is kept in the core's image budget until the last view showing it lets go. `cpp/nsh_image_item.cpp` draws it in a scene graph texture where `cover`, `contain` or `stretch` put it, clipped by the view. The view reports `onLoad` with the picture's size. `objectPosition` and `scale-down` now place the picture through the core's fit calculation, including after a resize. The picture is masked to the view's rounded outline, including `cover`, by scaling the corner mask into the decoded pixels. An `ImageOptions.placeholder` source is decoded in parallel and shown until the real picture arrives (and when it fails), without reporting load events. Image animation remains for later.

Core canvases (`element::canvas` / `Painter`) replay into a QML `Canvas` parented to the mounted view: `src/canvas.rs` lowers each `Drawing` to a Context2D `onPaint` script covering transforms, paths, fills, strokes, rectangles, gradients, text and clipping. The surface keeps one `QQmlEngine` for these bindings and recreates the item when the drawing changes; the native test checks fills, a filled path and text. Animated numbers and paints are currently drawn as zero, and shadows, dashes, composite modes and `drawImage` are not translated yet. Shader views and `GpuView` renderers are not implemented: the backend reports shaders unavailable, so apps see `shaders_available()` as false rather than mounting views that draw nothing.

`src/scroll.rs` gives each scroll view the core's `ScrollState`, so offsets, content size, direction and clamping come from `nsh_core::scroll`. The mouse wheel over a view moves it by the core's own amount in the same frame; a notch past either end clamps there. The core's `ScrollBy`, `ScrollContent` and `ScrollConfig` mount items drive it too. Tab moves the scroll offset of each ancestor so the focused view comes into view, and pending child offsets are flushed to Qt after the batch and on frame requests. Touch dragging, momentum, snapping, indicators and list virtualization are not wired yet.

The Qt clipboard backs the app's `nsh/clipboard` calls; a test's own clipboard still overrides it. File/image picks use a QML `FileDialog`; filters, image re-encoding and size limits are not applied yet. Context menus from `DesktopCommand::PopupMenu` use a QML `Menu`, with a small QObject bridge forwarding choices to Rust. The tray uses `Qt.labs.platform`'s QML `SystemTrayIcon`; that module requires Qt Widgets and a `QApplication`, which the standalone runner now creates. Menu items and the icon click are forwarded through the same QObject bridge. `PerformMenuRole` now drives window actions (close, minimize, zoom, full screen), standard edit keys and a root-level menu event for About. `DesktopCommand::SetMenu` builds a native `QMenuBar` on macOS (the native test triggers its item and checks the app sees the selection); menu roles are forwarded to the same role handler, with standard key sequences. Windows and Linux still let the app draw its own menu bar, as the core expects. System notifications use `QSystemTrayIcon::showMessage`; the core sees `granted` where the platform has a tray, the show answer, and clicks reported as notification presses (including presses that arrived before the app listened). The default icon is used and custom sounds are not played yet; Qt exposes no permission prompt. The native test checks the answers and a simulated click. `src/keys.rs` gives a press to the view it lands on and that view the keyboard focus, reported to the core as `FOCUSED`, so `focus:` styles follow it. Keys reach the focused view's `onKeyDown` / `onKeyUp` with the DOM's spelling of the key and the modifiers held. Tab and Shift+Tab move between mounted focus stops (inputs and views that take presses or set `focusable`), wrapping inside the topmost open modal (or the root view otherwise); a view whose `captureKeys` claims Tab/Shift+Tab keeps the key instead. The native test checks both directions. `QInputMethodEvent` is wired: a committed string edits the input like typing, and a preedit string goes to `CompositionChange` and `EngineControl::input_composing` so the core measures it in place. The native test checks an IME commit. Replacement ranges and a full native candidate window are not handled yet. `MountItem::Input*`, native editing and the `ChangeText`, `SelectionChange`, `CaretMove`, `SubmitEditing`, `Focus` and `Blur` events are handled by `src/mount.rs` and `cpp/utils.cpp`; a JS value with an older edit count is dropped. An attached test's `app.type` drives the real Qt window. `Command::Focus`/`Blur`, `SelectAll` and `InsertText` are applied on the GUI thread after the batch that brought them, so a native focus callback cannot re-enter the mounter.

`src/text.rs` and `cpp/nsh_text_item.cpp` shape and wrap text with `QTextLayout` on the engine thread. A per-engine cache with an 8 MiB budget stores device-scaled glyph tiles keyed by the shaping font, glyph id, color and subpixel position. The final layout contains only positioned glyphs and shared tiles. `NshTextItem` uploads each distinct tile once for the current scene graph node, asks Qt to place eligible textures in its atlas, and draws at the content box's origin. The font and layout objects stay on the engine thread. A long text block can span more than one texture, with the size limit applied per glyph tile.

The native test checks a colored span, mixed scripts, fallback color emoji on macOS, and visible ink more than 4096 logical points from a text block's start. See [Platforms](platforms.md) for the engine and mount contracts.
