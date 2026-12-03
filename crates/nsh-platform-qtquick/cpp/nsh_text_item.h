#pragma once

#include "utils.h"

#include <QImage>

struct TextImage {
    QImage pixels;
    QPointF origin;
};

class NshTextItem : public NshItem {
public:
    using NshItem::NshItem;
    void setContent(const TextImage *content, QPointF origin);

protected:
    QSGNode *updatePaintNode(QSGNode *oldNode, UpdatePaintNodeData *) override;

private:
    QImage image;
    QPointF offset;
    bool changed = false;
};
