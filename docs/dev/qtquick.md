# Qt Quick backend

`nsh-platform-qtquick` runs NSH surfaces in existing Qt Quick applications or in a standalone `QQuickWindow`. It builds with the `qt` feature and a desktop Qt 6.5 or later installation discoverable by CXX-Qt. Ordinary workspace builds leave `qt` off.

```sh
cargo run -p nsh-platform-qtquick --features qt --example counter
```

Click either button to change the count. Resize the window to see NSH lay out the card and wrap the last label.

## Embedding

A Rust integration creates an `AppView` on the host's Qt GUI thread after `QGuiApplication` exists. The host passes a borrowed `QQuickItem *` through its FFI to `AppView::set_parent_item`, then calls `load(EngineConfig::new(root))` with a single-surface Rust root. In a QML layout, use an `Item` as the container. Its width and height drive the NSH viewport. `AppView` owns the child item and the app's engine. Keep it on the GUI thread and drop it before destroying `QGuiApplication`.

`load` replaces the current app. `stop` clears the app and leaves the surface ready to load again. Each `AppView` gets its own engine, mount tree, and host channel from its configuration. `run_app` creates a window and attaches the same `AppView` to its content item.

The native integration test creates two containers in one QML window, clicks each one with Qt Test, resizes one container, and replaces, stops and destroys the other. It checks the pixels drawn by Qt. Run it on a desktop with Qt Qml and Qt Test available:

```sh
cargo test -p nsh-platform-qtquick --features qt-test --test qtquick
```

## Surface

`src/app.rs` owns the engine and reports viewport, display scale, appearance, and frame requests from Qt. When a view stops, it joins the engine before discarding queued work and clearing its native items. `src/mount.rs` lowers each `MountBatch` to one ordered call, and `cpp/utils.cpp` applies the frames and stacking that NSH computed. Basic views draw solid backgrounds with a uniform corner radius and apply opacity, visibility and rectangular clipping. The surface handles primary mouse presses in its own coordinates and forwards them to the engine asynchronously.

`src/text.rs` and `cpp/nsh_text_item.cpp` shape and wrap text with `QTextLayout` on the engine thread. The layout carries a shared, device-scaled image to `NshTextItem`, which draws it at the content box's origin as a scene graph texture. Each text image covers up to 4096 device pixels per axis. See [Platforms](platforms.md) for the engine and mount contracts.

A macOS Qt 6.11 prototype drew individual glyphs from one shared texture with public Qt APIs. The worker took positioned glyphs from `QTextLine::glyphRuns()` and used `QPainter::drawGlyphRun()` on individual tiles. The scene graph used their source and destination rectangles in `QSGImageNode`s. The probe covered Latin, Chinese, Arabic and color emoji from fallback fonts. Integrating this path needs a bounded glyph cache, scale-aware bearings and coverage on the other desktop backends.
