#pragma once

#include "utils.h"

#include <QImage>
#include <QQuickItem>

// A decoded picture's pixels, borrowed for the call that sets it.
struct ImagePixels {
    QImage image;
};

// The picture of an image view, drawn where the fit put it.
class NshImageItem : public QQuickItem {
public:
    explicit NshImageItem(QQuickItem *parent) : QQuickItem(parent) {
        setFlag(ItemHasContents);
        setZ(-2);
    }

    // `picture`'s pixels, its key (a different picture, or the same one
    // reloaded), and its rectangle in the view.
    void setPicture(const ImagePixels *picture, std::size_t key, QRectF bounds);
    void setRadii(const float *radii);

protected:
    QSGNode *updatePaintNode(QSGNode *oldNode, UpdatePaintNodeData *) override;

private:
    void applyRadii();

    QImage pixels;
    QImage sourcePixels;
    QSizeF parentSize;
    float radii[4] = {0, 0, 0, 0};
    std::size_t key = 0;
    QRectF rect;
    bool changed = false;
};
