#include "nsh_image_item.h"

#include <QQuickWindow>
#include <QSGImageNode>

void NshImageItem::setPicture(const ImagePixels *picture, std::size_t pictureKey, QRectF bounds) {
    const auto next = picture ? picture->image : QImage();
    if (next.cacheKey() != pixels.cacheKey() || pictureKey != key) {
        changed = true;
        key = pictureKey;
        pixels = next;
    }
    if (bounds != rect) {
        rect = bounds;
        setPosition(rect.topLeft());
        setSize(rect.size());
        update();
    }
    setVisible(!pixels.isNull() && !rect.isEmpty());
    update();
}

QSGNode *NshImageItem::updatePaintNode(QSGNode *oldNode, UpdatePaintNodeData *) {
    if (pixels.isNull() || rect.isEmpty()) {
        delete oldNode;
        return nullptr;
    }
    auto *node = static_cast<QSGImageNode *>(oldNode);
    if (changed || !node) {
        delete node;
        changed = false;
        auto *texture =
            window()->createTextureFromImage(pixels, QQuickWindow::TextureHasAlphaChannel);
        if (!texture)
            return nullptr;
        node = window()->createImageNode();
        node->setOwnsTexture(true);
        node->setTexture(texture);
        node->setFiltering(QSGTexture::Linear);
    }
    node->setRect(QRectF(QPointF(0, 0), rect.size()));
    return node;
}
