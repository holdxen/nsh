#pragma once

#include "utils.h"

#include <memory>

struct PositionedText;

class NshTextItem : public NshItem {
public:
    using NshItem::NshItem;
    void setContent(const TextPaint *content, QPointF origin);

protected:
    QSGNode *updatePaintNode(QSGNode *oldNode, UpdatePaintNodeData *) override;

private:
    std::shared_ptr<const PositionedText> text;
    QPointF offset;
};
