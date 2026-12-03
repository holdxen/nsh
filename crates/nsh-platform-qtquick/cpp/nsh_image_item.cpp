#include "nsh_image_item.h"

#include <QQuickWindow>
#include <QSGImageNode>
#include <QPainter>
#include <QPainterPath>
#include <algorithm>

void NshImageItem::setPicture(const ImagePixels *picture, std::size_t pictureKey, QRectF bounds) {
    const auto next = picture ? picture->image : QImage();
    if (next.cacheKey() != sourcePixels.cacheKey() || pictureKey != key) {
        key = pictureKey;
        sourcePixels = next;
    }
    if (auto *parent = parentItem())
        parentSize = parent->boundingRect().size();
    if (bounds != rect) {
        rect = bounds;
        setPosition(rect.topLeft());
        setSize(rect.size());
    }
    applyRadii();
    setVisible(!pixels.isNull() && !rect.isEmpty());
    update();
}

void NshImageItem::setRadii(const float *next) {
    bool differs = false;
    for (int i = 0; i < 4; ++i) {
        if (radii[i] != next[i]) {
            radii[i] = next[i];
            differs = true;
        }
    }
    if (differs) {
        applyRadii();
        update();
    }
}

void NshImageItem::applyRadii() {
    if (sourcePixels.isNull()) {
        pixels = QImage();
        changed = true;
        return;
    }
    const float radius = *std::max_element(std::begin(radii), std::end(radii));
    if (radius <= 0) {
        pixels = sourcePixels;
        changed = true;
        return;
    }
    pixels = sourcePixels.convertToFormat(QImage::Format_ARGB32);
    const qreal sx = rect.width() > 0 ? qreal(pixels.width()) / rect.width() : 1.0;
    const qreal sy = rect.height() > 0 ? qreal(pixels.height()) / rect.height() : 1.0;
    QImage alpha(pixels.size(), QImage::Format_Alpha8);
    alpha.fill(0);
    QPainter painter(&alpha);
    painter.setRenderHint(QPainter::Antialiasing);
    painter.setPen(Qt::NoPen);
    painter.setBrush(Qt::white);
    QPainterPath path;
    path.addRoundedRect(
        QRectF(-rect.x() * sx, -rect.y() * sy, parentSize.width() * sx, parentSize.height() * sy),
        radius * sx, radius * sy);
    painter.drawPath(path);
    painter.end();
    pixels.setAlphaChannel(alpha);
    changed = true;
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
