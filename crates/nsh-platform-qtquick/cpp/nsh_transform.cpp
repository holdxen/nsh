#include "utils.h"

#include <QMatrix4x4>
#include <QTransform>

#include <utility>

class NshTransform : public QQuickTransform {
public:
    explicit NshTransform(NshItem *item) : QQuickTransform(item) {
        appendToItem(item);
    }

    void set(const Transform &style, QSizeF size) {
        // NSH's shared matrix uses row vectors, Qt uses column vectors.
        base = QMatrix4x4(style.matrix).transposed();
        origin = QVector3D(style.origin[0], style.origin[1], style.origin[2]);
        relativeOrigin = style.relativeOrigin;
        resize(size);
    }

    void resize(QSizeF size) {
        auto pivot = origin;
        if (relativeOrigin & 1)
            pivot.setX(pivot.x() * size.width());
        if (relativeOrigin & 2)
            pivot.setY(pivot.y() * size.height());
        QMatrix4x4 next;
        next.translate(pivot);
        next *= base;
        next.translate(-pivot);
        // Qt Quick composites item planes in 2D. Keep x, y and w from
        // NSH's perspective projection, dropping its depth before the
        // scene graph's orthographic projection clips the tilted plane.
        QMatrix4x4 projected(next.toTransform());
        projected.optimize();
        if (projected != matrix) {
            matrix = projected;
            update();
        }
    }

    void applyTo(QMatrix4x4 *target) const override {
        *target *= matrix;
    }

private:
    QMatrix4x4 base, matrix;
    QVector3D origin;
    std::uint8_t relativeOrigin = 0;
};

void NshItem::setTransform(const Transform *style) {
    if (!style) {
        if (transform) {
            countTransforms(1, false);
            delete std::exchange(transform, nullptr);
        }
        return;
    }
    if (!transform) {
        transform = new NshTransform(this);
        countTransforms(1, true);
    }
    transform->set(*style, size());
}

void NshItem::updateTransform() {
    if (transform)
        transform->resize(size());
}

void NshItem::reparentTo(QQuickItem *parent) {
    if (parent == parentItem())
        return;
    if (transformCount) {
        if (auto *old = dynamic_cast<NshItem *>(parentItem()))
            old->countTransforms(transformCount, false);
        if (auto *next = dynamic_cast<NshItem *>(parent))
            next->countTransforms(transformCount, true);
    }
    setParentItem(parent);
}

void NshItem::countTransforms(std::size_t count, bool add) {
    for (auto *item = this; item; item = dynamic_cast<NshItem *>(item->parentItem())) {
        if (add)
            item->transformCount += count;
        else
            item->transformCount -= count;
    }
}

bool NshItem::hasTransformedChildren() const {
    return transformCount > (transform ? 1u : 0u);
}
