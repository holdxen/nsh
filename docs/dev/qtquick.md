# Qt Quick backend

`nsh-platform-qtquick` runs a single NSH surface in a `QQuickWindow`. It builds with the `qt` feature and a desktop Qt 6.5 or later installation discoverable by CXX-Qt. For example, with Homebrew Qt on macOS:

```sh
cargo run -p nsh-platform-qtquick --features qt --example counter
```

Click either button to change the count. Resize the window to see NSH lay out the card and wrap the last label. Ordinary workspace builds leave the `qt` feature off; the build script only invokes CXX-Qt when it is enabled.

## Surface

Call `run_app` on the process's main thread with window options and an `EngineConfig` for a single-surface root. The backend starts an `Engine` with the Qt window's logical content size and device pixel ratio. Qt reports resizes and hands display frame requests back to the engine. The window joins the engine before Qt destroys the target of its queued work.

`src/mount.rs` lowers each `MountBatch` to native operations. `cpp/utils.cpp` attaches the nodes to the window's `contentItem` and positions them using NSH's frames. Basic views draw solid backgrounds with a uniform corner radius and apply opacity, visibility and rectangular clipping. Primary mouse presses follow the mounted hit path and NSH's press rules; the GUI thread sends events without waiting for the engine.

`src/text.rs` and `cpp/nsh_text_item.cpp` shape and wrap text with `QTextLayout` on the engine thread. The layout carries a shared, device-scaled image to `NshTextItem`, which draws it at the content box's origin as a scene graph texture. Each text image covers up to 4096 device pixels per axis. This backend currently targets standalone single-window Rust roots; see [Platforms](platforms.md) for the engine and mount contracts.
