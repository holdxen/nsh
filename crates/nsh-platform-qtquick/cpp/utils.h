#pragma once

#include "shared.h"

#include <QQuickItem>

class NshDecoration;

QColor nshColor(std::uint32_t rgba);

class NshItem : public QQuickItem {
public:
    explicit NshItem(std::uint32_t id);
    void setDecoration(const Decoration &style);

    const std::uint32_t id;
    std::uint8_t pointerMode = 0;
    QMarginsF hitSlop;
    QRectF overflow;

protected:
    void geometryChange(const QRectF &geometry, const QRectF &oldGeometry) override;

private:
    NshDecoration *background = nullptr;
    NshDecoration *border = nullptr;
};
