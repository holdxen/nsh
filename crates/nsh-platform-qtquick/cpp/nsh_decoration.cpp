#include "utils.h"

#include <QMatrix4x4>
#include <QPainter>
#include <QPolygonF>
#include <QQuickWindow>
#include <QSGRectangleNode>
#include <QSGRenderNode>
#include <QSGVertexColorMaterial>

#include <algorithm>
#include <array>
#include <cmath>
#include <iterator>
#include <utility>
#include <vector>

namespace {
// All corners and sides run clockwise, starting at the top left and top.
struct Shape {
    QRectF rect;
    std::array<QSizeF, 4> radii;

    void normalize() {
        const std::array<qreal, 4> sums = {
            radii[0].width() + radii[1].width(), radii[1].height() + radii[2].height(),
            radii[2].width() + radii[3].width(), radii[3].height() + radii[0].height(),
        };
        const std::array<qreal, 4> lengths = {rect.width(), rect.height(), rect.width(), rect.height()};
        qreal factor = 1;
        for (std::size_t i = 0; i < sums.size(); ++i) {
            if (sums[i] > 0)
                factor = qMin(factor, lengths[i] / sums[i]);
        }
        for (auto &radius : radii)
            radius *= factor;
    }

    Shape inset(const std::array<qreal, 4> &edges) const {
        const auto [top, right, bottom, left] = edges;
        Shape inner{rect.adjusted(left, top, -right, -bottom), radii};
        if (inner.rect.width() < 0) {
            const auto middle = rect.left() + rect.width() * left / (left + right);
            inner.rect.setLeft(middle);
            inner.rect.setRight(middle);
        }
        if (inner.rect.height() < 0) {
            const auto middle = rect.top() + rect.height() * top / (top + bottom);
            inner.rect.setTop(middle);
            inner.rect.setBottom(middle);
        }
        const std::array<qreal, 4> horizontal = {left, right, right, left};
        const std::array<qreal, 4> vertical = {top, top, bottom, bottom};
        for (std::size_t i = 0; i < inner.radii.size(); ++i) {
            auto &r = inner.radii[i];
            r = r.isEmpty() ? QSizeF(0, 0)
                            : QSizeF(qMax(0.0, r.width() - horizontal[i]), qMax(0.0, r.height() - vertical[i]));
            if (r.isEmpty())
                r = {0, 0};
        }
        inner.normalize();
        return inner;
    }
};

struct Outline {
    std::array<QPolygonF, 4> corners;

    Outline(const Shape &shape, const std::array<int, 4> &steps) {
        const auto &r = shape.radii;
        const auto &box = shape.rect;
        const std::array<QPointF, 4> centers = {
            box.topLeft() + QPointF(r[0].width(), r[0].height()),
            box.topRight() + QPointF(-r[1].width(), r[1].height()),
            box.bottomRight() - QPointF(r[2].width(), r[2].height()),
            box.bottomLeft() + QPointF(r[3].width(), -r[3].height()),
        };
        constexpr qreal quarterTurn = 1.5707963267948966;
        for (std::size_t corner = 0; corner < corners.size(); ++corner) {
            auto &points = corners[corner];
            const auto radius = r[corner];
            points.reserve(steps[corner] + 1);
            for (int i = 0; i <= steps[corner]; ++i) {
                const qreal angle = (corner + 2 + qreal(i) / steps[corner]) * quarterTurn;
                points.append(centers[corner] + QPointF(std::cos(angle) * radius.width(), std::sin(angle) * radius.height()));
            }
        }
    }

    QPolygonF polygon() const {
        QPolygonF result;
        for (const auto &corner : corners)
            result += corner;
        return result;
    }

    QPolygonF side(std::size_t index) const {
        const auto &start = corners[index];
        const auto &end = corners[(index + 1) % corners.size()];
        // Each edge owns half of the round join at either end.
        return start.sliced(start.size() / 2) + end.first(end.size() / 2 + 1);
    }
};

Shape outerShape(const QRectF &rect, const Decoration &style) {
    Shape shape{rect, {}};
    for (std::size_t i = 0; i < shape.radii.size(); ++i) {
        const qreal radius = qMax(0.0f, style.radii[i]);
        shape.radii[i] = QSizeF(radius, radius);
    }
    shape.normalize();
    return shape;
}

std::array<qreal, 4> widths(const Decoration &style) {
    std::array<qreal, 4> result;
    std::transform(std::begin(style.widths), std::end(style.widths), result.begin(),
                   [](float width) { return qMax(0.0f, width); });
    return result;
}

std::array<int, 4> subdivisions(const Shape &outer, qreal scale) {
    std::array<int, 4> result;
    std::transform(outer.radii.begin(), outer.radii.end(), result.begin(), [scale](QSizeF size) {
        return 2 * qBound(1, qCeil(std::sqrt(size.width() * scale)), 32);
    });
    return result;
}

using Vertex = QSGGeometry::ColoredPoint2D;

void vertex(std::vector<Vertex> &vertices, QPointF point, QRgb color) {
    Vertex v;
    v.set(point.x(), point.y(), qRed(color), qGreen(color), qBlue(color), qAlpha(color));
    vertices.push_back(v);
}

void fill(std::vector<Vertex> &vertices, const QPolygonF &polygon, QRgb color) {
    for (qsizetype i = 1; i + 1 < polygon.size(); ++i) {
        vertex(vertices, polygon.front(), color);
        vertex(vertices, polygon[i], color);
        vertex(vertices, polygon[i + 1], color);
    }
}

void strip(std::vector<Vertex> &vertices, const QPolygonF &a, const QPolygonF &b, QRgb from, QRgb to) {
    for (qsizetype i = 1; i < a.size(); ++i) {
        vertex(vertices, a[i - 1], from);
        vertex(vertices, a[i], from);
        vertex(vertices, b[i - 1], to);
        vertex(vertices, a[i], from);
        vertex(vertices, b[i], to);
        vertex(vertices, b[i - 1], to);
    }
}

QSGGeometryNode *mesh(QSGNode *previous, const std::vector<Vertex> &vertices) {
    auto *node = dynamic_cast<QSGGeometryNode *>(previous);
    if (!node || dynamic_cast<QSGRectangleNode *>(node)) {
        delete previous;
        node = new QSGGeometryNode;
        auto *geometry = new QSGGeometry(QSGGeometry::defaultAttributes_ColoredPoint2D(), 0);
        geometry->setDrawingMode(QSGGeometry::DrawTriangles);
        node->setGeometry(geometry);
        node->setFlag(QSGNode::OwnsGeometry);
        node->setMaterial(new QSGVertexColorMaterial);
        node->setFlag(QSGNode::OwnsMaterial);
    }
    auto *geometry = node->geometry();
    geometry->allocate(int(vertices.size()));
    std::copy(vertices.begin(), vertices.end(), geometry->vertexDataAsColoredPoint2D());
    node->markDirty(QSGNode::DirtyGeometry);
    return node;
}

// The software scene graph supplies a painter instead of executing custom
// geometry materials. Draw the same outlines with its clipping and opacity.
class SoftwareDecoration : public QSGRenderNode {
public:
    explicit SoftwareDecoration(QQuickWindow &window) : target(window) {}

    void updateShape(const QRectF &rect, const Decoration &style, bool border) {
        bounds = rect;
        const auto shape = outerShape(rect, style);
        const auto steps = subdivisions(shape, target.effectiveDevicePixelRatio());
        const Outline outer(shape, steps);
        if (border) {
            const auto edges = widths(style);
            const Outline inner(shape.inset(edges), steps);
            for (std::size_t i = 0; i < polygons.size(); ++i) {
                polygons[i].clear();
                colors[i] = nshColor(style.colors[i]);
                if (edges[i] <= 0 || !colors[i].alpha())
                    continue;
                polygons[i] = outer.side(i);
                const auto inside = inner.side(i);
                std::reverse_copy(inside.begin(), inside.end(), std::back_inserter(polygons[i]));
            }
        } else {
            polygons[0] = outer.polygon();
            colors[0] = nshColor(style.background);
        }
        markDirty(QSGNode::DirtyGeometry | QSGNode::DirtyMaterial);
    }

    RenderingFlags flags() const override { return BoundedRectRendering; }
    QRectF rect() const override { return bounds; }

    void render(const RenderState *state) override {
        auto *painter = static_cast<QPainter *>(target.rendererInterface()->getResource(&target, QSGRendererInterface::PainterResource));
        if (!painter)
            return;
        if (const auto *region = state->clipRegion())
            painter->setClipRegion(*region, Qt::IntersectClip);
        painter->setTransform(matrix()->toTransform());
        painter->setOpacity(inheritedOpacity());
        painter->setRenderHint(QPainter::Antialiasing);
        painter->setPen(Qt::NoPen);
        for (std::size_t i = 0; i < polygons.size(); ++i) {
            if (!polygons[i].isEmpty()) {
                painter->setBrush(colors[i]);
                painter->drawPolygon(polygons[i]);
            }
        }
    }

private:
    QQuickWindow &target;
    QRectF bounds;
    std::array<QPolygonF, 4> polygons;
    std::array<QColor, 4> colors;
};
}

class NshDecoration : public QQuickItem {
public:
    NshDecoration(QQuickItem *parent, bool border) : QQuickItem(parent), border(border) {
        setFlag(ItemHasContents);
        setZ(border ? 1 : -1);
        setSize(parent->size());
    }

    void setStyle(const Decoration &next) {
        const bool sameRadius = std::equal(std::begin(style.radii), std::end(style.radii), next.radii);
        const bool samePaint = border
            ? std::equal(std::begin(style.colors), std::end(style.colors), next.colors)
                && std::equal(std::begin(style.widths), std::end(style.widths), next.widths)
            : style.background == next.background;
        if (sameRadius && samePaint)
            return;
        style = next;
        update();
    }

protected:
    void geometryChange(const QRectF &geometry, const QRectF &oldGeometry) override {
        QQuickItem::geometryChange(geometry, oldGeometry);
        if (geometry.size() != oldGeometry.size())
            update();
    }

    void itemChange(ItemChange change, const ItemChangeData &data) override {
        QQuickItem::itemChange(change, data);
        if (change == ItemDevicePixelRatioHasChanged)
            update();
    }

    QSGNode *updatePaintNode(QSGNode *previous, UpdatePaintNodeData *) override {
        const auto rect = boundingRect();
        if (rect.isEmpty()) {
            delete previous;
            return nullptr;
        }
        if (!border && std::none_of(std::begin(style.radii), std::end(style.radii), [](float radius) { return radius > 0; })) {
            auto *node = dynamic_cast<QSGRectangleNode *>(previous);
            if (!node) {
                delete previous;
                node = window()->createRectangleNode();
            }
            node->setRect(rect);
            node->setColor(nshColor(style.background));
            return node;
        }
        if (window()->rendererInterface()->graphicsApi() == QSGRendererInterface::Software) {
            auto *node = dynamic_cast<SoftwareDecoration *>(previous);
            if (!node) {
                delete previous;
                node = new SoftwareDecoration(*window());
            }
            node->updateShape(rect, style, border);
            return node;
        }

        const auto shape = outerShape(rect, style);
        const qreal scale = window()->effectiveDevicePixelRatio();
        const auto steps = subdivisions(shape, scale);
        const qreal aa = 0.5 / scale;
        const Outline outer(shape, steps);
        const Outline fade(shape.inset({-aa, -aa, -aa, -aa}), steps);
        std::vector<Vertex> vertices;
        const int perimeter = steps[0] + steps[1] + steps[2] + steps[3] + 4;
        vertices.reserve(perimeter * (border ? 18 : 9));
        if (border) {
            const auto edges = widths(style);
            const auto padding = shape.inset(edges);
            const Outline inner(padding, steps);
            const Outline innerFade(padding.inset({aa, aa, aa, aa}), steps);
            for (std::size_t i = 0; i < edges.size(); ++i) {
                const QRgb color = qPremultiply(nshColor(style.colors[i]).rgba());
                if (edges[i] <= 0 || !qAlpha(color))
                    continue;
                const auto a = outer.side(i);
                const auto b = inner.side(i);
                strip(vertices, a, b, color, color);
                strip(vertices, a, fade.side(i), color, 0);
                if (!padding.rect.isEmpty())
                    strip(vertices, b, innerFade.side(i), color, 0);
            }
        } else {
            const QRgb color = qPremultiply(nshColor(style.background).rgba());
            const auto polygon = outer.polygon();
            fill(vertices, polygon, color);
            auto a = polygon;
            auto b = fade.polygon();
            a.append(a.front());
            b.append(b.front());
            strip(vertices, a, b, color, 0);
        }
        return mesh(previous, vertices);
    }

private:
    Decoration style{};
    const bool border;
};

NshItem::NshItem(std::uint32_t id) : id(id) {}

void NshItem::setDecoration(const Decoration &style) {
    bool hasBorder = false;
    for (int i = 0; i < 4; ++i) {
        if (style.widths[i] > 0 && (style.colors[i] & 0xff)) {
            hasBorder = true;
            break;
        }
    }
    auto set = [this, &style](NshDecoration *&layer, bool visible, bool over) {
        if (!visible) {
            delete std::exchange(layer, nullptr);
            return;
        }
        if (!layer)
            layer = new NshDecoration(this, over);
        layer->setStyle(style);
    };
    set(background, style.background & 0xff, false);
    set(border, hasBorder, true);
}

void NshItem::geometryChange(const QRectF &geometry, const QRectF &oldGeometry) {
    QQuickItem::geometryChange(geometry, oldGeometry);
    if (geometry.size() == oldGeometry.size())
        return;
    updateTransform();
    if (background)
        background->setSize(geometry.size());
    if (border)
        border->setSize(geometry.size());
}
