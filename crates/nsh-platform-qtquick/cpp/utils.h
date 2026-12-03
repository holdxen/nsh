#pragma once

#include "shared.h"

#include <QQuickItem>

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
    void setTransform(const Transform *style);
    void reparentTo(QQuickItem *parent);
    bool hasTransformedChildren() const;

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
