#pragma once

#include "shared.h"

#include <QQuickItem>
#include <QVector2D>

class NshDecoration;
class NshImageItem;
class NshTransform;
class NshGradient;

QColor nshColor(std::uint32_t rgba);

struct ImagePixels;

class NshItem : public QQuickItem {
public:
    explicit NshItem(std::uint32_t id);
    void setDecoration(const Decoration &style);
    void setGradients(const GradientLayer *layers, std::size_t count, const GradientStop *stops);
    void setPicture(const ImagePixels *picture, std::size_t key, QRectF bounds);
    // The content's offset: its children shift by (`dx`, `dy`).
    void setContentOffset(float dx, float dy);
    void setFrameOrigin(QPointF origin);
    void setTransform(const Transform *style);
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
