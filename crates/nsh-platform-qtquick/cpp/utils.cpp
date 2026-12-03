#include "utils.h"
#include "nsh_text_item.h"

#include <QGuiApplication>
#include <QMouseEvent>
#include <QPainter>
#include <QQuickPaintedItem>
#include <QQuickWindow>
#include <QStyleHints>

#include <memory>
#include <utility>
#include <vector>

QColor nshColor(std::uint32_t rgba) {
    return QColor::fromRgba((rgba >> 8) | (rgba << 24));
}

class NshBackground : public QQuickPaintedItem {
public:
    explicit NshBackground(QQuickItem *parent) : QQuickPaintedItem(parent) {
        setZ(-1);
        setAntialiasing(true);
    }

    void paint(QPainter *painter) override {
        painter->setPen(Qt::NoPen);
        painter->setBrush(color);
        const QRectF bounds = boundingRect();
        const qreal r = qBound<qreal>(0, radius, qMin(bounds.width(), bounds.height()) / 2);
        painter->drawRoundedRect(bounds, r, r);
    }

    QColor color;
    float radius = 0;
};

NshItem::NshItem(std::uint32_t id) : id(id) {}

void NshItem::setBackground(QColor color, float radius) {
    if (color.alpha() == 0) {
        delete std::exchange(background, nullptr);
        return;
    }
    if (!background) {
        background = new NshBackground(this);
        background->setSize(size());
    }
    background->color = color;
    background->radius = radius;
    background->update();
}

void NshItem::geometryChange(const QRectF &geometry, const QRectF &oldGeometry) {
    QQuickItem::geometryChange(geometry, oldGeometry);
    if (background && geometry.size() != oldGeometry.size())
        background->setSize(geometry.size());
}

namespace {
Hit hit(const NshItem &item, QPointF page) {
    const auto local = item.mapFromScene(page);
    return {item.id, float(local.x()), float(local.y()), float(item.width()), float(item.height())};
}

// Follow the same sibling order as the scene graph. The item behind a hit is
// never an ancestor, and the internal background item is not an NSH node.
NshItem *hitItem(QQuickItem *parent, QPointF page) {
    const auto children = parent->childItems();
    for (auto it = children.crbegin(); it != children.crend(); ++it) {
        auto *item = dynamic_cast<NshItem *>(*it);
        if (!item || !item->isVisible() || item->pointerMode == 1)
            continue;
        const auto local = item->mapFromScene(page);
        const bool inside = item->contains(local);
        if (item->clip() && !inside)
            continue;
        if (item->pointerMode != 3 && (inside || item->overflow.contains(local))) {
            if (auto *child = hitItem(item, page))
                return child;
        }
        if (item->pointerMode != 2 && (inside || item->boundingRect().marginsAdded(item->hitSlop).contains(local)))
            return item;
    }
    return nullptr;
}

std::uint8_t modifiers(Qt::KeyboardModifiers value) {
    // Qt maps the Mac Command key to ControlModifier and Control to MetaModifier.
#ifdef Q_OS_MACOS
    const auto ctrl = Qt::MetaModifier;
    const auto cmd = Qt::ControlModifier;
#else
    const auto ctrl = Qt::ControlModifier;
    const auto cmd = Qt::MetaModifier;
#endif
    return (value.testFlag(Qt::ShiftModifier) ? 1 : 0)
         | (value.testFlag(ctrl) ? 2 : 0)
         | (value.testFlag(Qt::AltModifier) ? 4 : 0)
         | (value.testFlag(cmd) ? 8 : 0);
}
}

class NshWindow : public QQuickWindow {
public:
    NshWindow(std::uint32_t root, void *context, WindowCallbacks callbacks)
        : context(context), root(root), callbacks(callbacks) {
        connect(this, &QQuickWindow::afterAnimating, this, [this] {
            if (ready && std::exchange(framePending, false))
                this->callbacks.frame(this->context);
        });
    }

    bool start() {
        ready = callbacks.start(context, this, width(), height(), devicePixelRatio(),
                                QGuiApplication::styleHints()->colorScheme() == Qt::ColorScheme::Dark);
        return ready;
    }

    void stop() {
        ready = false;
        callbacks.stop(context);
    }

    void requestFrame() {
        framePending = true;
        update();
    }

    bool apply(const MountOp *ops, std::size_t count) {
        const auto previousPress = pressed;
        for (std::size_t i = 0; i < count; ++i)
            apply(ops[i]);
        if (pressed) {
            const auto *item = node(pressed);
            if (!item || item->window() != this || !item->isVisible())
                pressed = 0;
        }
        return previousPress && !pressed;
    }

    void *const context;

protected:
    void resizeEvent(QResizeEvent *event) override {
        QQuickWindow::resizeEvent(event);
        if (ready)
            callbacks.resize(context, width(), height());
    }

    void mousePressEvent(QMouseEvent *event) override {
        if (!press(event, 1))
            QQuickWindow::mousePressEvent(event);
    }

    void mouseDoubleClickEvent(QMouseEvent *event) override {
        if (!press(event, 2))
            QQuickWindow::mouseDoubleClickEvent(event);
    }

    void mouseReleaseEvent(QMouseEvent *event) override {
        if (event->button() == Qt::LeftButton && ready && pressed) {
            finish(PointerPhase::Up, event->position());
            event->accept();
        } else {
            QQuickWindow::mouseReleaseEvent(event);
        }
    }

    bool event(QEvent *event) override {
        if (ready && pressed && (event->type() == QEvent::UngrabMouse || event->type() == QEvent::WindowDeactivate))
            finish(PointerPhase::Cancel, pressPosition);
        return QQuickWindow::event(event);
    }

private:
    NshItem *node(std::uint32_t id) const {
        return id < nodes.size() ? nodes[id].get() : nullptr;
    }

    void detach(NshItem &item) {
        for (const auto *current = static_cast<QQuickItem *>(node(pressed)); current; current = current->parentItem()) {
            if (current == &item) {
                pressed = 0;
                break;
            }
        }
        item.setParentItem(nullptr);
    }

    void apply(const MountOp &op) {
        if (op.kind == MountKind::View || op.kind == MountKind::Text) {
            if (op.id == root || node(op.id))
                return;
            if (op.id >= nodes.size())
                nodes.resize(std::size_t(op.id) + 1);
            if (op.kind == MountKind::Text)
                nodes[op.id] = std::make_unique<NshTextItem>(op.id);
            else
                nodes[op.id] = std::make_unique<NshItem>(op.id);
            return;
        }
        auto *item = node(op.id);
        if (!item)
            return;
        const auto &r = op.rect;
        switch (op.kind) {
        case MountKind::Insert: {
            QQuickItem *parent = op.parent == root ? contentItem() : node(op.parent);
            if (!parent)
                break;
            item->setParentItem(parent);
            if (auto *before = node(op.before); before && before->parentItem() == parent) {
                item->stackBefore(before);
            } else {
                const auto children = parent->childItems();
                if (!children.empty() && children.last() != item)
                    item->stackAfter(children.last());
            }
            break;
        }
        case MountKind::Remove:
            detach(*item);
            break;
        case MountKind::Delete:
            detach(*item);
            nodes[op.id].reset();
            break;
        case MountKind::Frame:
            item->setPosition({r.x, r.y});
            item->setSize({r.width, r.height});
            break;
        case MountKind::Style:
            item->setBackground(nshColor(op.color), op.radius);
            item->setOpacity(op.opacity);
            item->setClip(op.flags & 1);
            item->setVisible(!(op.flags & 2));
            break;
        case MountKind::Content:
            if (auto *text = dynamic_cast<NshTextItem *>(item))
                text->setContent(op.image, {r.x, r.y});
            break;
        case MountKind::Pointer:
            item->pointerMode = op.flags;
            item->hitSlop = {r.x, r.y, r.width, r.height};
            break;
        case MountKind::Overflow:
            item->overflow = op.flags ? QRectF(r.x, r.y, r.width, r.height) : QRectF();
            break;
        case MountKind::View:
        case MountKind::Text:
            break;
        }
    }

    bool press(QMouseEvent *event, std::uint32_t clicks) {
        if (event->button() != Qt::LeftButton || !ready)
            return false;
        pressPosition = event->position();
        hits.clear();
        for (auto *item = hitItem(contentItem(), pressPosition); item;
             item = dynamic_cast<NshItem *>(item->parentItem())) {
            if (item->pointerMode != 2)
                hits.push_back(hit(*item, pressPosition));
        }
        pressed = callbacks.pointer(context, {
            PointerPhase::Down, modifiers(event->modifiers()), clicks,
            float(pressPosition.x()), float(pressPosition.y()), hits.data(), hits.size(),
        });
        if (pressed)
            event->accept();
        return pressed != 0;
    }

    void finish(PointerPhase phase, QPointF page) {
        const auto *item = node(std::exchange(pressed, 0));
        if (item && item->isVisible() && item->window() == this) {
            const auto target = hit(*item, page);
            callbacks.pointer(context, {phase, 0, 0, float(page.x()), float(page.y()), &target, 1});
        } else {
            callbacks.pointer(context, {PointerPhase::Cancel, 0, 0, float(page.x()), float(page.y()), nullptr, 0});
        }
    }

    const std::uint32_t root;
    const WindowCallbacks callbacks;
    std::vector<std::unique_ptr<NshItem>> nodes;
    std::vector<Hit> hits;
    QPointF pressPosition;
    std::uint32_t pressed = 0;
    bool ready = false;
    bool framePending = false;
};

int nsh_qt_run(Bytes title, int width, int height, std::uint32_t root, void *context,
               WindowCallbacks callbacks) {
    if (QCoreApplication::instance())
        return -1;
    int argc = 1;
    char name[] = "nsh";
    char *argv[] = {name, nullptr};
    QGuiApplication app(argc, argv);
    NshWindow window(root, context, callbacks);
    window.setTitle(QString::fromUtf8(reinterpret_cast<const char *>(title.data), title.len));
    window.resize(width, height);
    const bool started = window.start();
    if (started)
        window.show();
    const int result = started ? app.exec() : -2;
    window.stop();
    return result;
}

void post_to_main_thread(NshWindow *window, void *task, void (*call)(void *, void *), void (*drop)(void *)) {
    // Qt can discard pending calls when their window is destroyed.
    auto owner = std::shared_ptr<void>(task, drop);
    QMetaObject::invokeMethod(window, [window, call, owner = std::move(owner)] {
        call(window->context, owner.get());
    }, Qt::QueuedConnection);
}

bool nsh_qt_apply(NshWindow *window, const MountOp *ops, std::size_t count) {
    return window->apply(ops, count);
}

void nsh_qt_request_frame(NshWindow *window) {
    window->requestFrame();
}
