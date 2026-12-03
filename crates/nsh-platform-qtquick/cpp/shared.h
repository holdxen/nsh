#pragma once

#include <cstddef>
#include <cstdint>

class NshWindow;
struct PreparedText;
struct TextImage;

// The wire types mirror bridge.rs. All slices are borrowed for the call.
struct Bytes {
    const std::uint8_t *data;
    std::size_t len;
};

struct Rect {
    float x, y, width, height;
};

enum class MountKind : std::uint8_t {
    View, Text, Insert, Remove, Delete, Frame, Style, Content, Pointer, Overflow,
};

struct MountOp {
    MountKind kind;
    std::uint8_t flags;
    std::uint32_t id, parent, before, color;
    Rect rect;
    float radius, opacity;
    const TextImage *image;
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

struct WindowCallbacks {
    bool (*start)(void *, NshWindow *, float, float, float, bool);
    void (*stop)(void *);
    void (*resize)(void *, float, float);
    void (*frame)(void *);
    std::uint32_t (*pointer)(void *, const PointerEvent &);
};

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
int nsh_qt_run(Bytes title, int width, int height, std::uint32_t root,
               void *context, WindowCallbacks callbacks);
void post_to_main_thread(NshWindow *, void *task, void (*call)(void *, void *), void (*drop)(void *));
bool nsh_qt_apply(NshWindow *, const MountOp *, std::size_t);
void nsh_qt_request_frame(NshWindow *);
PreparedText *nsh_qt_prepare_text(const Paragraph &);
void nsh_qt_drop_text(PreparedText *);
TextMeasure nsh_qt_measure_text(PreparedText *, float width);
TextImage *nsh_qt_layout_text(PreparedText *, float width, float scale);
void nsh_qt_drop_text_image(TextImage *);
}
