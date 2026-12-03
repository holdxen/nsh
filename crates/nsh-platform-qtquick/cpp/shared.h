#pragma once

#include <cstddef>
#include <cstdint>

class NshSurface;

struct NshWindow;
class QQuickItem;
struct GlyphCache;
struct PreparedText;
struct TextPaint;

struct ImageData {
    const std::uint8_t *rgba;
    std::uint32_t width, height, stride;
};

// The wire types mirror bridge.rs. All slices are borrowed for the call.
struct Bytes {
    const std::uint8_t *data;
    std::size_t len;
};

// Flat menu tree: `parent` is the index of the owning submenu, -1 at the
// top level. `kind` is 0 separator, 1 action, 2 submenu; `flags` has bit
// 0 enabled and bit 1 checked. `role` is a MenuRole index + 1 (0: none).
struct MenuItemWire {
    std::uint8_t kind;
    std::uint8_t flags;
    std::uint8_t role;
    std::uint8_t reserved;
    std::int32_t parent;
    std::uint32_t id;
    Bytes label;
};

struct Rect {
    float x, y, width, height;
};

enum class MountKind : std::uint8_t {
    View, Text, Insert, Remove, Delete, Frame, Style, Content, Pointer, Overflow, Gradients, Image, Scroll, Input,
};

struct Decoration {
    std::uint32_t background;
    float radii[4], widths[4];
    std::uint32_t colors[4];
};

struct Transform {
    float matrix[16];
    float origin[3];
    std::uint8_t relativeOrigin;
};

struct VisualStyle {
    Decoration decoration;
    // Zero clears the transform; otherwise this is its batch index plus one.
    std::uint32_t transform;
};

struct MountOp {
    MountKind kind;
    std::uint8_t flags;
    std::uint32_t id, parent, before, style;
    Rect rect;
    float opacity;
    const TextPaint *paint;
};

// `kind`: 0 linear, 1 radial, 2 conic. Linear uses (x1,y1)-(x2,y2);
// radial uses start/end centers and radii; conic uses (x1,y1) and x2 degrees.
struct GradientLayer {
    float x1, y1, x2, y2;
    float r0, r1;
    std::uint8_t kind;
    std::uint32_t firstStop, stopCount;
};

struct GradientStop {
    float position;
    std::uint32_t color;
};

struct Gradients {
    const GradientLayer *layers;
    const GradientStop *stops;
};

struct Hit {
    std::uint32_t id;
    float x, y, width, height;
};

enum class PointerPhase : std::uint8_t { Down, Up, Cancel };

struct PointerEvent {
    PointerPhase phase;
    std::uint8_t modifiers;
    std::uint32_t clicks;
    float x, y;
    const Hit *hits;
    std::size_t hitCount;
};

struct SurfaceMetrics {
    float width, height, scale;
    bool dark;
};

struct SurfaceCallbacks {
    void (*metrics)(void *, SurfaceMetrics);
    void (*frame)(void *);
    std::uint32_t (*pointer)(void *, const PointerEvent &);
    // A scroll view scrolls by (`dx`, `dy`) points, positive towards the
    // start.
    void (*wheel)(void *, NshSurface *, std::uint32_t id, float dx, float dy);
    // The focused view changed: `id` is focused (0: none).
    void (*focus)(void *, NshSurface *, std::uint32_t id);
    // A key went down or up on the focused view (`kind`: 1 down, 2 up).
    void (*key)(void *, NshSurface *, std::uint32_t id, Bytes key, std::uint8_t modifiers,
                bool repeat, std::uint8_t kind);
    // Set on a window of the app's own: its frame and content bounds in
    // points, its scale and appearance. Null on the main surface, whose
    // `metrics` reports the surface instead.
    void (*window_metrics)(void *, std::uint32_t root, Rect frame, Rect content, float scale,
                           bool dark, bool visible, bool focused, bool minimized);
    // An input's text changed. `count` grows with every user edit; JS values
    // based on an older count are stale. `start`/`end` are UTF-16 offsets.
    // `reason`: 1 = the text changed, 2 = only the caret/selection moved.
    void (*input_changed)(void *, NshSurface *, std::uint32_t id, Bytes text, std::uint32_t count,
                          std::uint32_t start, std::uint32_t end, Rect caret, std::uint8_t reason);
    void (*input_submit)(void *, NshSurface *, std::uint32_t id, Bytes text, std::uint32_t count);
    void (*input_focus)(void *, NshSurface *, std::uint32_t id, bool focused);
    // An IME's composition: the text being composed (empty once it ends).
    void (*input_composing)(void *, NshSurface *, std::uint32_t id, Bytes text);
    void (*input_composition)(void *, NshSurface *, std::uint32_t id, bool composing, Bytes text);
};

// The user asked to close an app window (`reason` matches CloseReason as a
// u8). Called after Qt accepted or refused the close, never during the close
// event, so the window's root can be removed safely.
using WindowClosed = void (*)(void *, std::uint32_t root, std::uint8_t reason);

struct TextRun {
    Bytes family;
    std::uint32_t start, end, color;
    float size, spacing, lineHeight;
    std::uint16_t weight;
    bool italic;
};

struct Paragraph {
    Bytes text;
    const TextRun *runs;
    std::size_t runCount;
    std::uint32_t maxLines;
    std::uint8_t alignment, direction;
    bool noWrap;
};

struct TextMeasure {
    float width, height, baseline;
};

extern "C" {
int nsh_qt_run(Bytes title, int width, int height, bool show, void *context,
               bool (*open)(void *, QQuickItem *), void (*close)(void *));
NshSurface *nsh_qt_new(std::uint32_t root, void *context, SurfaceCallbacks callbacks);
void nsh_qt_delete(NshSurface *);
void nsh_qt_set_parent(NshSurface *, QQuickItem *);
// An app window owns a heap `QQuickWindow` and a surface sharing the primary
// surface's node table. All calls are on the Qt GUI thread.
NshWindow *nsh_qt_window_new(NshSurface *primary, std::uint32_t root, Bytes title, int width,
                             int height, void *context, SurfaceCallbacks callbacks,
                             WindowClosed closed);
void nsh_qt_window_delete(NshWindow *);
NshSurface *nsh_qt_window_surface(NshWindow *);
void nsh_qt_window_set_title(NshWindow *, Bytes title);
void nsh_qt_window_set_visible(NshWindow *, bool visible);
void nsh_qt_window_focus(NshWindow *);
void nsh_qt_window_minimize(NshWindow *, bool minimized);
// `mode`: 0 normal, 1 maximized, 2 full screen (WindowMode's discriminants).
void nsh_qt_window_set_mode(NshWindow *, std::uint8_t mode);
void nsh_qt_window_close(NshWindow *);
void nsh_qt_window_set_close_policy(NshWindow *, bool closable, bool close_on_press);
void nsh_qt_window_set_bounds(NshWindow *, Rect frame);
void nsh_qt_window_resize(NshWindow *, int width, int height);
void nsh_qt_window_set_content_size(NshWindow *, float width, float height);
void nsh_qt_window_set_resizable(NshWindow *, bool resizable);
void nsh_qt_window_set_transient(NshWindow *, NshWindow *parent, bool modal);
void nsh_qt_window_set_frame(NshWindow *, bool systemFrame);
// `display` indexes QGuiApplication::screens(); negative is the primary one.
void nsh_qt_window_center(NshWindow *, int display);
void nsh_qt_window_attention(NshWindow *, bool critical);

// Test-agent hooks. Bounds are a mounted view's unclipped box in surface
// coordinates; pointer kinds are 1 down, 2 move, 3 up, 4 cancel. Key kinds
// are 1 down, 2 up. The screenshot is an owned PNG buffer, freed with
// `nsh_qt_drop_bytes`.
bool nsh_qt_bounds(NshSurface *, std::uint32_t id, Rect *bounds, const NshSurface **owner);
void nsh_qt_pointer(NshSurface *, std::uint8_t kind, float x, float y);
void nsh_qt_key(NshSurface *, Bytes key, std::uint8_t kind);
void nsh_qt_scroll(NshSurface *, float x, float y, float dx, float dy);
Bytes nsh_qt_screenshot(NshSurface *);
void nsh_qt_drop_bytes(const std::uint8_t *data);
Bytes nsh_qt_clipboard_text();
void nsh_qt_clipboard_set_text(Bytes text);
// Paths chosen in a native file dialog, separated by NUL bytes.
void nsh_qt_pick_files(void *context, bool images, bool multiple,
                       void (*picked)(void *, Bytes));
void nsh_qt_popup_menu(NshSurface *surface, const MenuItemWire *items, std::size_t count,
                       float x, float y, void (*selected)(void *, std::uint32_t));
void nsh_qt_set_tray(NshSurface *surface, void *context, Bytes icon, Bytes tooltip,
                     std::uint32_t click, const MenuItemWire *items, std::size_t count,
                     void (*clicked)(void *, std::uint32_t));
// The application's menu bar; macOS shows a native one, where the app draws
// its own on the other desktops. `selected` receives the action's id (0 for
// a standard role) and its role (0 when it has none).
void nsh_qt_set_app_menu(NshSurface *surface, void *context, const MenuItemWire *items,
                         std::size_t count,
                         void (*selected)(void *, std::uint32_t id, std::uint8_t role));

// System notifications through the platform's tray icon. `answered` reports
// a permission's name or whether a notification was shown; `pressed` reports
// the id of a notification the user clicked.
void nsh_qt_notification_permission(void *context, std::uint32_t id, bool ask,
                                    void (*answered)(void *, std::uint32_t, Bytes));
void nsh_qt_show_notification(NshSurface *surface, void *context, std::uint32_t id, Bytes nid,
                              Bytes title, Bytes body, bool silent,
                              void (*answered)(void *, std::uint32_t, bool));
void nsh_qt_close_notification(NshSurface *surface, Bytes id);
void nsh_qt_close_all_notifications(NshSurface *surface);
void nsh_qt_listen_notifications(NshSurface *surface, void *context,
                                 void (*pressed)(void *, Bytes));
void nsh_qt_set_badge(std::uint32_t count);

SurfaceMetrics nsh_qt_metrics(const NshSurface *);
void nsh_qt_clear(NshSurface *);
void nsh_qt_set_focus(NshSurface *, std::uint32_t id);
void nsh_qt_set_canvas(NshSurface *, std::uint32_t id, Bytes script, float width, float height);
void nsh_qt_canvas_resize(NshSurface *, std::uint32_t id, float width, float height);
void nsh_qt_window_action(NshSurface *, std::uint8_t action);
void nsh_qt_key_with_modifiers(NshSurface *, Bytes key, std::uint8_t modifiers, std::uint8_t kind);
std::uint32_t nsh_qt_focused(const NshSurface *);
void nsh_qt_input_value(NshSurface *, std::uint32_t id, Bytes text, std::uint32_t count);
void nsh_qt_input_content(NshSurface *, std::uint32_t id, Rect content);
void nsh_qt_input_select_all(NshSurface *, std::uint32_t id);
void nsh_qt_input_insert_text(NshSurface *, std::uint32_t id, Bytes text);
// GTK sets Gtk::Settings from the app's appearance; Qt's equivalent is the
// process-wide style hint, so hosted controls and dialogs match the app.
void nsh_qt_set_color_scheme(bool dark);
void post_to_main_thread(NshSurface *, void *task, void (*call)(void *, void *), void (*drop)(void *));
bool nsh_qt_apply(NshSurface *, const MountOp *, std::size_t, const VisualStyle *, const Transform *, Gradients);
void nsh_qt_request_frame(NshSurface *);
bool nsh_qt_image(NshSurface *, std::uint32_t id, ImageData pixels, Rect bounds);
PreparedText *nsh_qt_prepare_text(const Paragraph &);
void nsh_qt_drop_text(PreparedText *);
TextMeasure nsh_qt_measure_text(PreparedText *, float width);
GlyphCache *nsh_qt_new_glyph_cache();
void nsh_qt_drop_glyph_cache(GlyphCache *);
TextPaint *nsh_qt_layout_text(PreparedText *, GlyphCache *, float width, float scale);
void nsh_qt_drop_text_paint(TextPaint *);
}
