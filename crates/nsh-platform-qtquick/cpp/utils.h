#pragma once

#include "shared.h"

#include <QQuickItem>
#include <QVector2D>
#include <QString>

class NshDecoration;
class NshImageItem;
class NshTransform;
class NshGradient;
class NshSurface;

QColor nshColor(std::uint32_t rgba);

struct ImagePixels;
class NshInputItem;

class NshItem : public QQuickItem {
public:
    explicit NshItem(std::uint32_t id);
    void setDecoration(const Decoration &style);
    void setGradients(const GradientLayer *layers, std::size_t count, const GradientStop *stops);
    void setPicture(const ImagePixels *picture, std::size_t key, QRectF bounds);
    // The view's corner radii, applied when the picture reaches the surface.
    void setRadii(const float *radii);
    // The content's offset: its children shift by (`dx`, `dy`).
    void setContentOffset(float dx, float dy);
    void setFrameOrigin(QPointF origin);
    void setTransform(const Transform *style);
    const float *cornerRadii() const { return decoration.radii; }
    void reparentTo(QQuickItem *parent);
    bool hasTransformedChildren() const;
    // The deepest item of this subtree under `scene` (this one when the
    // pointer is outside its children), ignoring hidden and untouchable
    // ones.
    NshItem *under(QPointF scene);
    // The keyboard focus is on it.
    bool focused = false;
    // It scrolls its content (`ScrollConfig`).
    bool scrolls = false;
    QVector2D contentOffset;
    // Its parent's content offset, for the frames its insert placed.
    QVector2D parentOffset() const;
    // Its frame origin, before its parent's content offset.
    QPointF frameOrigin;

    // Avoids RTTI on input events: a stale item pointer then only needs to
    // be live, not to have an intact vtable for dynamic_cast.
    virtual NshInputItem *asInput() { return nullptr; }

    const std::uint32_t id;
    std::uint8_t pointerMode = 0;
    QMarginsF hitSlop;
    QRectF overflow;

protected:
    void geometryChange(const QRectF &geometry, const QRectF &oldGeometry) override;

private:
    void countTransforms(std::size_t count, bool add);
    void updateTransform();

    NshTransform *transform = nullptr;
    std::size_t transformCount = 0;
    NshDecoration *background = nullptr;
    NshDecoration *border = nullptr;
    NshGradient *gradient = nullptr;
    NshImageItem *image = nullptr;
    Decoration decoration{};
    void updateBackground();
};

// An editable text input. The engine owns the displayed text (a normal Text
// mount item); this item owns the caret/selection and reports edits back.
class NshInputItem : public NshItem {
public:
    NshInputItem(std::uint32_t id, std::uint8_t flags, std::uint32_t maxLength);

    NshInputItem *asInput() override { return this; }

    void configure(std::uint8_t flags, std::uint32_t maxLength);
    // JS values based on an older edit count are stale and are dropped.
    void setValue(Bytes text, std::uint32_t count);
    void setContent(Rect content);
    void edit(NshSurface &surface, int key, const QString &text);
    void compose(NshSurface &surface, const QString &preedit, const QString &commit);
    void selectAll(NshSurface &surface);
    void insert(NshSurface &surface, const QString &text);
    void click(NshSurface &surface, QPointF local);
    QRectF cursorRect() const;
    std::uint32_t maxLength() const { return maxLength_; }

private:
    void report(NshSurface &surface, std::uint8_t reason);
    Rect caretRect() const;
    int toUtf16(int index) const;

    QString text;
    std::uint32_t count = 0;
    int caret = 0;
    int anchor = 0;
    Rect content{};
    std::uint8_t flags = 0;
    std::uint32_t maxLength_ = 0;
};
