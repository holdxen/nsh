#include "utils.h"
#include "nsh_text_item.h"
#include "nsh_image_item.h"

#include <QKeyEvent>
#include <QInputMethodEvent>
#include <QInputMethod>
#include <QVariant>
#include <QCloseEvent>
#include <QBuffer>

#include <QGuiApplication>
#include <QClipboard>
#include <QMimeData>
#include <QAction>
#include <QMenu>
#include <QMenuBar>
#include <QKeySequence>
#include <QQmlComponent>
#include <QQmlContext>
#include <QQmlEngine>
#include <QApplication>
#include <QSystemTrayIcon>
#include <QIcon>
#include <QPixmap>
#include <QPointer>
#include <QQuickItem>
#include <QUrl>
#include "qml_bridge.h"
#include <QFontMetricsF>
#include <QMouseEvent>
#include <QWheelEvent>
#include <QQuickWindow>
#include <QStyleHints>
#include <QThread>
#include <QTimer>
#include <QTransform>
#ifdef Q_OS_MAC
#include <objc/message.h>
#include <objc/runtime.h>
#endif

#include <algorithm>
#include <cmath>
#include <cstring>
#include <limits>
#include <memory>
#include <optional>
#include <unordered_map>
#include <utility>
#include <vector>

QColor nshColor(std::uint32_t rgba) {
    return QColor::fromRgba((rgba >> 8) | (rgba << 24));
}

namespace {
// The tray that last showed a notification: native tests click it.
QPointer<QSystemTrayIcon> lastNotificationTray;

Hit hit(const NshItem &item, QPointF local) {
    return {item.id, float(local.x()), float(local.y()), float(item.width()), float(item.height())};
}

std::optional<QPointF> localPoint(const NshItem &item, QPointF scene) {
    const auto projection = item.itemTransform(nullptr, nullptr);
    bool invertible;
    const auto toLocal = projection.inverted(&invertible);
    if (!invertible)
        return std::nullopt;
    const auto local = toLocal.map(scene);
    const qreal w = projection.m13() * local.x() + projection.m23() * local.y() + projection.m33();
    if (w <= 0 || !std::isfinite(local.x()) || !std::isfinite(local.y()))
        return std::nullopt;
    return local;
}

// Follow the scene graph's sibling order, collecting the hit path leaf first.
bool hitItems(QQuickItem *parent, QPointF scene, std::vector<Hit> &hits) {
    const auto children = parent->childItems();
    for (auto it = children.crbegin(); it != children.crend(); ++it) {
        auto *item = dynamic_cast<NshItem *>(*it);
        if (!item || !item->isVisible() || item->pointerMode == 1)
            continue;
        const auto local = localPoint(*item, scene);
        const bool inside = local && item->contains(*local);
        if (item->clip() && !inside)
            continue;
        // NSH's overflow extent describes layout boxes, so it cannot
        // reject a branch with descendants painted outside those boxes.
        const bool insideBranch = inside || (local && item->overflow.contains(*local))
            || item->hasTransformedChildren();
        if (item->pointerMode != 3 && insideBranch && hitItems(item, scene, hits)) {
            if (local && item->pointerMode != 2)
                hits.push_back(hit(*item, *local));
            return true;
        }
        if (local && item->pointerMode != 2
            && (inside || item->boundingRect().marginsAdded(item->hitSlop).contains(*local))) {
            hits.push_back(hit(*item, *local));
            return true;
        }
    }
    return false;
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

// All surfaces of one app share the mounted views: a window of the app's
// own has its own surface (its own input, focus and scene graph), but the
// nodes are created and destroyed by the one engine.
struct NshItemTable {
    std::vector<std::unique_ptr<NshItem>> nodes;
    std::unordered_map<std::uint32_t, QQuickItem *> roots;

    QQuickItem *rootFor(std::uint32_t id) const {
        const auto it = roots.find(id);
        return it == roots.end() ? nullptr : it->second;
    }

    NshItem *nodeFor(std::uint32_t id) const {
        return id < nodes.size() ? nodes[id].get() : nullptr;
    }

    QQuickItem *parentFor(std::uint32_t id) const {
        if (auto *root = rootFor(id))
            return root;
        return id < nodes.size() ? nodes[id].get() : nullptr;
    }
};

class NshSurface : public QQuickItem {
public:
    NshSurface(std::uint32_t root, void *context, SurfaceCallbacks callbacks)
        : NshSurface(root, context, callbacks, std::make_shared<NshItemTable>()) {}

    NshSurface(std::uint32_t root, void *context, SurfaceCallbacks callbacks,
               std::shared_ptr<NshItemTable> shared)
        : context(context), table(std::move(shared)), root(root), callbacks(callbacks) {
        table->roots[root] = this;
        setAcceptedMouseButtons(Qt::LeftButton);
        setClip(true);
        connect(this, &QQuickItem::windowChanged, this, [this](QQuickWindow *next) {
            disconnect(frameConnection);
            if (pressed)
                finish(PointerPhase::Cancel, pressPosition);
            if (next) {
                frameConnection = connect(next, &QQuickWindow::afterAnimating, this, [this] {
                    if (std::exchange(framePending, false))
                        this->callbacks.frame(this->context);
                });
                if (framePending)
                    next->update();
            }
            reportMetrics();
        });
        connect(QGuiApplication::styleHints(), &QStyleHints::colorSchemeChanged, this,
                [this] { reportMetrics(); });
    }

    ~NshSurface() override {
        // QML canvases own bindings created in the shared engine's context.
        // Destroy them before the engine so their cleanup still has a context.
        const auto canvases =
            findChildren<QQuickItem *>(QStringLiteral("nsh-canvas-*"), Qt::FindChildrenRecursively);
        for (auto *canvas : canvases)
            delete canvas;
        canvasEngine.reset();
        appMenu.reset();
        notifications.tray.reset();
    }

    void setAppMenu(std::unique_ptr<QMenuBar> menu) { appMenu = std::move(menu); }

    QSystemTrayIcon *notificationTray() {
        if (!notifications.tray) {
            notifications.tray = std::make_unique<QSystemTrayIcon>(this);
            QPixmap icon(16, 16);
            icon.fill(QColor(0x19, 0x75, 0xd4));
            notifications.tray->setIcon(QIcon(icon));
            lastNotificationTray = notifications.tray.get();
            connect(notifications.tray.get(), &QSystemTrayIcon::messageClicked, this, [this] {
                if (!notifications.pressed || notifications.shownId.isEmpty())
                    return;
                const auto bytes = notifications.shownId.toUtf8();
                notifications.pressed(notifications.context,
                                      Bytes{reinterpret_cast<const std::uint8_t *>(bytes.constData()),
                                            std::size_t(bytes.size())});
            });
        }
        return notifications.tray.get();
    }

    struct Notifications {
        std::unique_ptr<QSystemTrayIcon> tray;
        QString shownId;
        void (*pressed)(void *, Bytes) = nullptr;
        void *context = nullptr;
    };

    QQmlEngine *qmlEngine() {
        if (!canvasEngine)
            canvasEngine = std::make_unique<QQmlEngine>();
        return canvasEngine.get();
    }

    Notifications &notificationState() { return notifications; }

    SurfaceMetrics metrics() const {
        return {float(width()), float(height()),
                window() ? float(window()->effectiveDevicePixelRatio()) : 1.0f,
                QGuiApplication::styleHints()->colorScheme() == Qt::ColorScheme::Dark};
    }

    void attach(QQuickItem *parent) {
        disconnect(parentWidth);
        disconnect(parentHeight);
        setParentItem(parent);
        if (!parent)
            return;
        // The window's content item may change size after this call (when it
        // shows), so both the signals and the next frame fit the surface.
        auto fit = [this, parent] {
            if (parent->width() > 0 && parent->height() > 0)
                setSize(parent->size());
        };
        parentWidth = connect(parent, &QQuickItem::widthChanged, this, fit);
        parentHeight = connect(parent, &QQuickItem::heightChanged, this, fit);
        fit();
        // The content item's size is its window's, which may settle a turn
        // later (the first show).
        QTimer::singleShot(0, this, fit);
    }

    void clear() {
        // Only our private dispatcher's queued calls are retired. Other
        // Qt events and host connections belong to the embedding app.
        QCoreApplication::removePostedEvents(dispatcher.get(), QEvent::MetaCall);
        framePending = false;
        pressed = 0;
        focused = nullptr;
        if (window() && window()->mouseGrabberItem() == this)
            ungrabMouse();
        // Native menus and the tray hold callbacks into the old session.
        clearTray();
        appMenu.reset();
        table->nodes.clear();
        // Canvases are children of the nodes just cleared; their bindings live
        // in this engine's context, so a later load gets a fresh engine.
        canvasEngine.reset();
        // The tray's click callback borrows the old session; drop it with the app.
        notifications.tray.reset();
        notifications.shownId.clear();
        notifications.pressed = nullptr;
        notifications.context = nullptr;
    }

    void requestFrame() {
        framePending = true;
        if (window())
            window()->update();
    }

    bool apply(const MountOp *ops, std::size_t count, const VisualStyle *styles, const Transform *transforms, Gradients gradients) {
        const auto previousPress = pressed;
        for (std::size_t i = 0; i < count; ++i)
            apply(ops[i], styles, transforms, gradients);
        if (pressed) {
            const auto *item = node(pressed);
            if (!item || !isAncestorOf(item) || !item->isVisible())
                pressed = 0;
        }
        return previousPress && !pressed;
    }

    void *const context;
    // A GUI task can close its own surface. Its queued functor keeps the
    // event receiver alive until the call returns to Qt.
    const std::shared_ptr<QObject> dispatcher = std::make_shared<QObject>();

protected:
    void geometryChange(const QRectF &geometry, const QRectF &oldGeometry) override {
        QQuickItem::geometryChange(geometry, oldGeometry);
        if (geometry.size() != oldGeometry.size())
            reportMetrics();
    }

    void itemChange(ItemChange change, const ItemChangeData &data) override {
        QQuickItem::itemChange(change, data);
        if (change == ItemDevicePixelRatioHasChanged)
            reportMetrics();
    }

    void mousePressEvent(QMouseEvent *event) override {
        event->setAccepted(press(event, 1));
    }

    void mouseDoubleClickEvent(QMouseEvent *event) override {
        event->setAccepted(press(event, 2));
    }

    void mouseReleaseEvent(QMouseEvent *event) override {
        if (event->button() == Qt::LeftButton && pressed) {
            finish(PointerPhase::Up, event->position());
            event->accept();
        } else {
            event->ignore();
        }
    }

    void keyPressEvent(QKeyEvent *event) override {
        sendKey(*this, event, 1);
        if (auto *input = dynamic_cast<NshInputItem *>(live(focused)))
            input->edit(*this, event->key(), event->text());
        event->accept();
    }

    void keyReleaseEvent(QKeyEvent *event) override {
        sendKey(*this, event, 2);
        event->accept();
    }

    void inputMethodEvent(QInputMethodEvent *event) override {
        if (auto *input = dynamic_cast<NshInputItem *>(live(focused))) {
            input->compose(*this, event->preeditString(), event->commitString());
            event->accept();
        } else {
            event->ignore();
        }
    }

    QVariant inputMethodQuery(Qt::InputMethodQuery query) const override {
        auto *input = dynamic_cast<NshInputItem *>(live(focused));
        switch (query) {
        case Qt::ImEnabled:
            return input != nullptr;
        case Qt::ImCursorRectangle:
            return input ? QVariant(input->cursorRect()) : QVariant();
        case Qt::ImMaximumTextLength:
            return input ? QVariant(input->maxLength()) : QVariant();
        default:
            return QQuickItem::inputMethodQuery(query);
        }
    }

    void wheelEvent(QWheelEvent *event) override {
        const auto pixels = event->pixelDelta();
        const auto angle = event->angleDelta();
        // Qt reports a notch as 120 units of an angle, `/ 2` its points
        // on the desktops (the pixel delta where the system gives one).
        const float dx = pixels.isNull() ? -angle.x() / 2.0f : -pixels.x();
        const float dy = pixels.isNull() ? -angle.y() / 2.0f : -pixels.y();
        event->setAccepted(injectScroll(event->position(), dx, dy));
    }

public:
    // Sends bytes as a DOM key to the focused view (`kind`: 1 down, 2 up).
    void injectKey(Bytes key, std::uint8_t kind) {
        if (focused)
            callbacks.key(context, this, focused->id, key, 0, false, kind);
    }

    // The innermost scroll view under `position` takes the delta, in points.
    bool injectScroll(QPointF position, float dx, float dy) {
        if (dx == 0 && dy == 0)
            return false;
        NshItem *under = nullptr;
        for (auto *child : childItems()) {
            if (auto *item = dynamic_cast<NshItem *>(child))
                if (auto *hit = item->under(mapToScene(position)))
                    under = hit;
        }
        NshItem *target = under;
        while (target && !target->scrolls)
            target = dynamic_cast<NshItem *>(target->parentItem());
        if (!target) {
            for (auto *item = dynamic_cast<NshItem *>(parentItem()); item;
                 item = dynamic_cast<NshItem *>(item->parentItem())) {
                if (item->scrolls) {
                    target = item;
                    break;
                }
            }
        }
        if (!target)
            return false;
        callbacks.wheel(context, this, target->id, dx, dy);
        return true;
    }

protected:
    void mouseUngrabEvent() override {
        if (pressed)
            finish(PointerPhase::Cancel, pressPosition);
    }

private:
    // A Qt key as the DOM names it (`KeyboardEvent.key`), for the engine.
    static const char *domKey(const QKeyEvent &event) {
        switch (event.key()) {
        case Qt::Key_Return: case Qt::Key_Enter: return "Enter";
        case Qt::Key_Escape: return "Escape";
        case Qt::Key_Tab: case Qt::Key_Backtab: return "Tab";
        case Qt::Key_Backspace: return "Backspace";
        case Qt::Key_Delete: return "Delete";
        case Qt::Key_Insert: return "Insert";
        case Qt::Key_Home: return "Home";
        case Qt::Key_End: return "End";
        case Qt::Key_PageUp: return "PageUp";
        case Qt::Key_PageDown: return "PageDown";
        case Qt::Key_Up: return "ArrowUp";
        case Qt::Key_Down: return "ArrowDown";
        case Qt::Key_Left: return "ArrowLeft";
        case Qt::Key_Right: return "ArrowRight";
        case Qt::Key_Space: return " ";
        default: break;
        }
        const auto text = event.text();
        return text.isEmpty() ? "Unidentified" : nullptr;
    }

    // Hands a key to the focused view, with `text` when it types a
    // character (the DOM's `key`).
    static void sendKey(NshSurface &surface, QKeyEvent *event, std::uint8_t kind) {
        if (!surface.focused)
            return;
        const auto *named = domKey(*event);
        const auto key = (named ? QString::fromLatin1(named) : event->text()).toUtf8();
        surface.callbacks.key(surface.context, &surface, surface.focused->id,
                               Bytes{reinterpret_cast<const std::uint8_t *>(key.constData()),
                                     std::size_t(key.size())},
                               modifiers(event->modifiers()), event->isAutoRepeat(), kind);
    }

    // The view with the keyboard focus (`nullptr`: none), reported to the
    // engine as `FOCUSED`.
    // Focus outlives a view's deletion in general; never cast a pointer the
    // shared node table no longer owns.
    NshItem *live(NshItem *item) const {
        if (!item)
            return nullptr;
        for (const auto &entry : table->nodes)
            if (entry.get() == item)
                return item;
        return nullptr;
    }

    void setFocusItem(NshItem *item) {
        if (focused == item)
            return;
        if (auto *old = dynamic_cast<NshInputItem *>(live(focused))) {
            if (callbacks.input_focus)
                callbacks.input_focus(context, this, old->id, false);
        }
        if (focused)
            focused->focused = false;
        focused = item;
        if (item)
            item->focused = true;
        if (auto *input = dynamic_cast<NshInputItem *>(item)) {
            if (callbacks.input_focus)
                callbacks.input_focus(context, this, input->id, true);
        }
        callbacks.focus(context, this, item ? item->id : 0);
    }

    void reportMetrics() {
        if (callbacks.window_metrics && window()) {
            const auto frame = window()->geometry();
            const float scale = window()->effectiveDevicePixelRatio();
            callbacks.window_metrics(context, root,
                                     {float(frame.x()), float(frame.y()),
                                      float(frame.width()), float(frame.height())},
                                     {0, 0, float(width()), float(height())}, scale,
                                     QGuiApplication::styleHints()->colorScheme()
                                         == Qt::ColorScheme::Dark,
                                     window()->isVisible(), window()->isActive(),
                                     window()->visibility() == QWindow::Minimized);
            return;
        }
        callbacks.metrics(context, metrics());
    }

public:
    NshItem *nodeFor(std::uint32_t id) { return node(id); }
    void setTrayBridge(QObject *bridge) { trayBridge = bridge; }
    void clearTray() {
        if (trayBridge)
            QMetaObject::invokeMethod(trayBridge, "finished");
        trayBridge = nullptr;
    }
    // A mount can delete or replace the item holding focus (or the press).
    // Drop our raw pointers before its owner frees it, or the next input
    // event would dynamic_cast a dangling pointer.
    void releasing(NshItem *item, std::uint32_t id) {
        if (!item)
            return;
        if (focused == item)
            setFocusItem(nullptr);
        if (pressed == id)
            pressed = 0;
    }

    void setFocusFor(std::uint32_t id) { setFocusItem(id ? node(id) : nullptr); }
    std::uint32_t focusedId() const { auto *item = live(focused); return item ? item->id : 0; }
    void reportMetricsNow() { reportMetrics(); }

    void inputChanged(NshInputItem *item, Bytes text, std::uint32_t count, std::uint32_t start,
                      std::uint32_t end, Rect caret, std::uint8_t reason) {
        if (callbacks.input_changed)
            callbacks.input_changed(context, this, item->id, text, count, start, end, caret, reason);
    }

    void inputSubmit(NshInputItem *item, Bytes text, std::uint32_t count) {
        if (callbacks.input_submit)
            callbacks.input_submit(context, this, item->id, text, count);
    }

    void inputSelectAll(std::uint32_t id) {
        if (auto *input = dynamic_cast<NshInputItem *>(node(id)))
            input->selectAll(*this);
    }

    void inputInsertText(std::uint32_t id, const QString &text) {
        if (auto *input = dynamic_cast<NshInputItem *>(node(id)))
            input->insert(*this, text);
    }

    void inputFocus(NshInputItem *item, bool focused) {
        if (callbacks.input_focus)
            callbacks.input_focus(context, this, item ? item->id : 0, focused);
        if (auto *method = QGuiApplication::inputMethod())
            method->update(Qt::ImEnabled | Qt::ImCursorRectangle);
    }

    void injectKeyWithModifiers(Bytes key, std::uint8_t modifiers, std::uint8_t kind) {
        if (!focused)
            return;
        callbacks.key(context, this, focused->id, key, modifiers, false, kind);
    }

    void inputComposing(NshInputItem *item, const QString &text) {
        if (!callbacks.input_composing)
            return;
        const QByteArray bytes = text.toUtf8();
        callbacks.input_composing(
            context, this, item->id,
            {reinterpret_cast<const std::uint8_t *>(bytes.constData()),
             std::size_t(bytes.size())});
    }

    void inputComposition(NshInputItem *item, bool composing, const QString &text) {
        if (!callbacks.input_composition)
            return;
        const QByteArray bytes = text.toUtf8();
        callbacks.input_composition(
            context, this, item->id, composing,
            {reinterpret_cast<const std::uint8_t *>(bytes.constData()),
             std::size_t(bytes.size())});
    }

    const std::shared_ptr<NshItemTable> table;

private:
    NshItem *node(std::uint32_t id) const {
        return id < table->nodes.size() ? table->nodes[id].get() : nullptr;
    }

    void detach(NshItem &item) {
        for (const auto *current = static_cast<QQuickItem *>(node(pressed)); current; current = current->parentItem()) {
            if (current == &item) {
                pressed = 0;
                break;
            }
        }
        item.reparentTo(nullptr);
    }

    void apply(const MountOp &op, const VisualStyle *styles, const Transform *transforms, Gradients gradients) {
        if (op.kind == MountKind::Input) {
            if (table->rootFor(op.id))
                return;
            if (op.id >= table->nodes.size())
                table->nodes.resize(std::size_t(op.id) + 1);
            // The Create op may already have made a plain view for this id.
            auto *old = node(op.id);
            auto *parent = old ? old->parentItem() : nullptr;
            const auto position = old ? old->position() : QPointF();
            const auto viewSize = old ? old->size() : QSizeF();
            const bool visible = !old || old->isVisible();
            const qreal opacity = old ? old->opacity() : 1.0;
            const bool clips = old && old->clip();
            releasing(old, op.id);
            table->nodes[op.id] = std::make_unique<NshInputItem>(op.id, op.flags, op.style);
            auto *input = static_cast<NshInputItem *>(table->nodes[op.id].get());
            if (parent)
                input->setParentItem(parent);
            input->setPosition(position);
            input->setSize(viewSize);
            input->setVisible(visible);
            input->setOpacity(opacity);
            input->setClip(clips);
            return;
        }
        if (op.kind == MountKind::View || op.kind == MountKind::Text) {
            // Images and scroll views are built like views; their kinds
            // only set their behaviour.
            if (table->rootFor(op.id) || node(op.id))
                return;
            if (op.id >= table->nodes.size())
                table->nodes.resize(std::size_t(op.id) + 1);
            if (op.kind == MountKind::Text)
                table->nodes[op.id] = std::make_unique<NshTextItem>(op.id);
            else
                table->nodes[op.id] = std::make_unique<NshItem>(op.id);
            return;
        }
        auto *item = node(op.id);
        if (!item)
            return;
        const auto &r = op.rect;
        switch (op.kind) {
        case MountKind::Insert: {
            QQuickItem *parent = table->parentFor(op.parent);
            if (!parent)
                break;
            item->reparentTo(parent);
            if (auto *before = node(op.before); before && before->parentItem() == parent) {
                item->stackBefore(before);
            } else {
                const auto children = parent->childItems();
                auto top = std::find_if(children.crbegin(), children.crend(), [](auto *child) {
                    return dynamic_cast<NshItem *>(child) != nullptr;
                });
                if (top != children.crend() && *top != item)
                    item->stackAfter(*top);
            }
            break;
        }
        case MountKind::Remove:
            detach(*item);
            break;
        case MountKind::Delete:
            releasing(item, op.id);
            detach(*item);
            table->nodes[op.id].reset();
            break;
        case MountKind::Frame:
            // A window root is sized by its own window, not by the layout.
            if (table->rootFor(op.id))
                break;
            item->setFrameOrigin(QPointF(r.x, r.y));
            item->setSize({r.width, r.height});
            break;
        case MountKind::Style: {
            const auto &style = styles[op.style];
            item->setDecoration(style.decoration);
            item->setTransform(style.transform ? transforms + style.transform - 1 : nullptr);
            item->setOpacity(op.opacity);
            item->setClip(op.flags & 1);
            item->setVisible(!(op.flags & 2));
            break;
        }
        case MountKind::Gradients:
            item->setGradients(op.before ? gradients.layers + op.style : nullptr, op.before, gradients.stops);
            break;
        case MountKind::Image:
            break;
        case MountKind::Input:
            break;
        case MountKind::Scroll:
            item->scrolls = true;
            item->setContentOffset(r.x, r.y);
            break;
        case MountKind::Content:
            if (auto *text = dynamic_cast<NshTextItem *>(item))
                text->setContent(op.paint, {r.x, r.y});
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
        if (event->button() != Qt::LeftButton)
            return false;
        pressPosition = event->position();
        hits.clear();
        hitItems(this, mapToScene(pressPosition), hits);
        pressed = callbacks.pointer(context, {
            PointerPhase::Down, modifiers(event->modifiers()), clicks,
            float(pressPosition.x()), float(pressPosition.y()), hits.data(), hits.size(),
        });
        if (pressed) {
            setFocusItem(node(pressed));
        } else {
            // Inputs need no press handler to take the keyboard focus.
            for (auto it = hits.rbegin(); it != hits.rend(); ++it) {
                auto *candidate = node(it->id);
                if (auto *input = dynamic_cast<NshInputItem *>(candidate)) {
                    setFocusItem(input);
                    break;
                }
            }
        }
        if (auto *input = dynamic_cast<NshInputItem *>(live(focused)))
            input->click(*this, input->mapFromItem(this, pressPosition));
        return pressed != 0;
    }

    void finish(PointerPhase phase, QPointF page) {
        const auto *item = node(std::exchange(pressed, 0));
        if (item && item->isVisible() && isAncestorOf(item)) {
            const auto local = localPoint(*item, mapToScene(page));
            if (local) {
                const auto target = hit(*item, *local);
                callbacks.pointer(context, {phase, 0, 0, float(page.x()), float(page.y()), &target, 1});
                return;
            }
        }
        callbacks.pointer(context, {PointerPhase::Cancel, 0, 0, float(page.x()), float(page.y()), nullptr, 0});
    }

    const std::uint32_t root;
    const SurfaceCallbacks callbacks;
    QMetaObject::Connection frameConnection, parentWidth, parentHeight;
    std::vector<Hit> hits;
    QPointF pressPosition;
    std::uint32_t pressed = 0;
    NshItem *focused = nullptr;
    bool framePending = false;
    QPointer<QObject> trayBridge;
    // Shared by the QML canvases of this surface, so their onPaint bindings
    // keep a live context for as long as the mounted views exist.
    std::unique_ptr<QQmlEngine> canvasEngine;
    // macOS's native application menu. Other desktops let the app draw its own.
    std::unique_ptr<QMenuBar> appMenu;
    Notifications notifications;
};

class NshQuickWindow : public QQuickWindow {
public:
    NshQuickWindow(void *context, std::uint32_t root, WindowClosed closed)
        : context(context), root(root), closed(closed) {}

    void *const context;
    const std::uint32_t root;
    const WindowClosed closed;
    bool closeAccepted = false;
    bool closable = true;
    bool closeOnPress = true;

protected:
    void closeEvent(QCloseEvent *event) override {
        const bool accept = std::exchange(closeAccepted, false) || (closable && closeOnPress);
        event->setAccepted(accept);
        // Reporting now would let the engine delete this window from inside
        // its own close event; post it to the next turn of the event loop.
        QTimer::singleShot(0, this, [this] {
            if (closed)
                closed(context, root, 0);
        });
    }
};

// One window of the app's own: its own top-level window and surface. The
// surface shares the primary surface's node table, so the engine still
// mounts one tree, while input, focus and textures stay with this window.
struct NshWindow {
    NshWindow(NshSurface *primary, std::uint32_t root, Bytes title, int width, int height,
              void *context, SurfaceCallbacks callbacks, WindowClosed closed)
        : window(new NshQuickWindow(context, root, closed)) {
        window->setTitle(QString::fromUtf8(reinterpret_cast<const char *>(title.data),
                                           int(title.len)));
        window->resize(width, height);
        surface = std::make_unique<NshSurface>(root, context, callbacks, primary->table);
        surface->attach(window->contentItem());
        // A move does not resize the content item, but changes the frame the
        // app sees; report it once the window settles on its new position.
        auto report = [this] { surface->reportMetricsNow(); };
        QObject::connect(window.get(), &QWindow::xChanged, surface.get(), report);
        QObject::connect(window.get(), &QWindow::yChanged, surface.get(), report);
        QObject::connect(window.get(), &QWindow::visibilityChanged, surface.get(), report);
        QObject::connect(window.get(), &QWindow::activeChanged, surface.get(), report);
        window->show();
    }

    ~NshWindow() {
        surface->attach(nullptr);
        surface.reset();
        window.reset();
    }

    std::unique_ptr<NshQuickWindow> window;
    std::unique_ptr<NshSurface> surface;
};

// Input flags from Rust: bit 0 editable, bit 1 secure, bit 2 multiline.
namespace {
constexpr std::uint8_t EDITABLE = 1;
constexpr std::uint8_t MULTILINE = 4;
} // namespace

NshInputItem::NshInputItem(std::uint32_t id, std::uint8_t flags, std::uint32_t maxLength)
    : NshItem(id) {
    configure(flags, maxLength);
}

void NshInputItem::configure(std::uint8_t flags, std::uint32_t maxLength) {
    this->flags = flags;
    this->maxLength_ = maxLength;
}

void NshInputItem::setValue(Bytes value, std::uint32_t count) {
    // A JS value built from an older edit is stale; the platform's text wins.
    if (count < this->count)
        return;
    text = QString::fromUtf8(reinterpret_cast<const char *>(value.data), int(value.len));
    this->count = count;
    if (caret > text.size() || anchor > text.size()) {
        caret = text.size();
        anchor = caret;
    }
}

void NshInputItem::setContent(Rect content) {
    this->content = content;
}

int NshInputItem::toUtf16(int index) const {
    // QString indexes UTF-16 code units, which is what the core expects.
    return index;
}

Rect NshInputItem::caretRect() const {
    const QFontMetricsF metrics(QGuiApplication::font());
    const float x = float(metrics.horizontalAdvance(text.left(caret)));
    return {content.x + x, content.y, 1.0f, float(metrics.height())};
}

void NshInputItem::report(NshSurface &surface, std::uint8_t reason) {
    const QByteArray bytes = text.toUtf8();
    surface.inputChanged(this,
                         {reinterpret_cast<const std::uint8_t *>(bytes.constData()),
                          std::size_t(bytes.size())},
                         count,
                         std::uint32_t(toUtf16(std::min(caret, anchor))),
                         std::uint32_t(toUtf16(std::max(caret, anchor))), caretRect(), reason);
}

QRectF NshInputItem::cursorRect() const {
    const Rect rect = caretRect();
    return QRectF(rect.x, rect.y, rect.width, rect.height);
}

void NshInputItem::selectAll(NshSurface &surface) {
    if (text.isEmpty())
        return;
    anchor = 0;
    caret = text.size();
    report(surface, 2);
}

void NshInputItem::insert(NshSurface &surface, const QString &value) {
    edit(surface, 0, value);
}

void NshInputItem::compose(NshSurface &surface, const QString &preedit, const QString &commit) {
    if (!commit.isEmpty())
        edit(surface, 0, commit);
    if (!preedit.isEmpty()) {
        surface.inputComposing(this, preedit);
        surface.inputComposition(this, true, preedit);
    } else {
        surface.inputComposing(this, QString());
        surface.inputComposition(this, false, QString());
    }
}

void NshInputItem::edit(NshSurface &surface, int key, const QString &insert) {
    if (key == Qt::Key_Tab || key == Qt::Key_Backtab)
        return;
    const bool editable = flags & EDITABLE;
    const int length = text.size();
    const int start = std::min(caret, anchor);
    const int end = std::max(caret, anchor);
    const qsizetype capacity = maxLength_ == 0
                                   ? std::numeric_limits<qsizetype>::max()
                                   : qsizetype(maxLength_) - (length - (end - start));
    bool changed = false;
    bool moved = false;

    switch (key) {
    case Qt::Key_Backspace:
        if (editable && start != end) {
            text.remove(start, end - start);
            caret = anchor = start;
            changed = true;
        } else if (editable && caret > 0) {
            text.remove(caret - 1, 1);
            caret = anchor = caret - 1;
            changed = true;
        }
        break;
    case Qt::Key_Delete:
        if (editable && start != end) {
            text.remove(start, end - start);
            caret = anchor = start;
            changed = true;
        } else if (editable && caret < length) {
            text.remove(caret, 1);
            changed = true;
        }
        break;
    case Qt::Key_Left:
        caret = anchor = std::max(0, caret - 1);
        moved = true;
        break;
    case Qt::Key_Right:
        caret = anchor = std::min(length, caret + 1);
        moved = true;
        break;
    case Qt::Key_Home:
        caret = anchor = 0;
        moved = true;
        break;
    case Qt::Key_End:
        caret = anchor = length;
        moved = true;
        break;
    case Qt::Key_Return:
    case Qt::Key_Enter:
        if (flags & MULTILINE) {
            if (editable && capacity > 0) {
                text.insert(caret, QStringLiteral("\n"));
                ++caret;
                anchor = caret;
                changed = true;
            }
        } else {
            const QByteArray bytes = text.toUtf8();
            surface.inputSubmit(this,
                                {reinterpret_cast<const std::uint8_t *>(bytes.constData()),
                                 std::size_t(bytes.size())}, count);
        }
        break;
    default:
        if (editable && !insert.isEmpty()) {
            const QString replacement = insert.left(qMax<qsizetype>(0, qMin(insert.size(), capacity)));
            if (!replacement.isEmpty()) {
                text.replace(start, end - start, replacement);
                caret = anchor = start + replacement.size();
                changed = true;
            }
        }
        break;
    }

    if (changed) {
        ++count;
        report(surface, 1);
    } else if (moved) {
        report(surface, 2);
    }
}

void NshInputItem::click(NshSurface &surface, QPointF local) {
    const QFontMetricsF metrics(QGuiApplication::font());
    const float x = float(local.x()) - content.x;
    int at = 0;
    float width = 0;
    while (at < text.size()) {
        const float next = width + float(metrics.horizontalAdvance(text.at(at)));
        if (next > x)
            break;
        width = next;
        ++at;
    }
    caret = anchor = at;
    report(surface, 2);
}

int nsh_qt_run(Bytes title, int width, int height, bool show, void *context,
               bool (*open)(void *, QQuickItem *), void (*close)(void *)) {
    if (QCoreApplication::instance())
        return -1;
    int argc = 1;
    char name[] = "nsh";
    char *argv[] = {name, nullptr};
    QApplication app(argc, argv);
    QQuickWindow window;
    window.setTitle(QString::fromUtf8(reinterpret_cast<const char *>(title.data), title.len));
    window.resize(width, height);
    const bool started = open(context, window.contentItem());
    if (started && show)
        window.show();
    const int result = started ? app.exec() : -2;
    close(context);
    return result;
}

NshSurface *nsh_qt_new(std::uint32_t root, void *context, SurfaceCallbacks callbacks) {
    auto *app = qobject_cast<QGuiApplication *>(QCoreApplication::instance());
    if (!app || app->thread() != QThread::currentThread())
        return nullptr;
    return new NshSurface(root, context, callbacks);
}

void nsh_qt_delete(NshSurface *surface) {
    surface->attach(nullptr);
    delete surface;
}

void nsh_qt_set_parent(NshSurface *surface, QQuickItem *parent) {
    surface->attach(parent);
}

NshWindow *nsh_qt_window_new(NshSurface *primary, std::uint32_t root, Bytes title, int width,
                             int height, void *context, SurfaceCallbacks callbacks,
                             WindowClosed closed) {
    if (!primary || !callbacks.window_metrics)
        return nullptr;
    return new NshWindow(primary, root, title, width, height, context, callbacks, closed);
}

void nsh_qt_window_delete(NshWindow *window) {
    delete window;
}

NshSurface *nsh_qt_window_surface(NshWindow *window) {
    return window ? window->surface.get() : nullptr;
}

void nsh_qt_window_set_title(NshWindow *window, Bytes title) {
    window->window->setTitle(QString::fromUtf8(reinterpret_cast<const char *>(title.data),
                                               int(title.len)));
}

void nsh_qt_window_set_visible(NshWindow *window, bool visible) {
    if (visible)
        window->window->show();
    else
        window->window->hide();
}

void nsh_qt_window_focus(NshWindow *window) {
    window->window->raise();
    window->window->requestActivate();
}

void nsh_qt_window_minimize(NshWindow *window, bool minimized) {
    window->window->setWindowState(minimized ? Qt::WindowMinimized : Qt::WindowNoState);
}

void nsh_qt_window_set_mode(NshWindow *window, std::uint8_t mode) {
    auto *qwindow = window->window.get();
    switch (mode) {
    case 1:
        qwindow->setWindowState(Qt::WindowMaximized);
        break;
    case 2:
        qwindow->setWindowState(Qt::WindowFullScreen);
        break;
    default:
        qwindow->setWindowState(Qt::WindowNoState);
        break;
    }
}

void nsh_qt_window_set_close_policy(NshWindow *window, bool closable, bool closeOnPress) {
    window->window->closable = closable;
    window->window->closeOnPress = closeOnPress;
}

void nsh_qt_window_close(NshWindow *window) {
    window->window->closeAccepted = true;
    window->window->close();
}

void nsh_qt_window_set_bounds(NshWindow *window, Rect frame) {
    window->window->setGeometry(int(frame.x), int(frame.y), int(frame.width), int(frame.height));
}

void nsh_qt_window_resize(NshWindow *window, int width, int height) {
    window->window->resize(width, height);
}

void nsh_qt_window_set_content_size(NshWindow *window, float width, float height) {
    auto *qwindow = window->window.get();
    const auto extra = qwindow->size() - qwindow->contentItem()->size().toSize();
    qwindow->resize(int(width) + extra.width(), int(height) + extra.height());
}

void nsh_qt_window_set_resizable(NshWindow *window, bool resizable) {
    auto flags = window->window->flags();
    if (resizable)
        flags |= Qt::WindowMaximizeButtonHint;
    else
        flags &= ~Qt::WindowMaximizeButtonHint;
    window->window->setFlags(flags);
}

void nsh_qt_window_set_transient(NshWindow *window, NshWindow *parent, bool modal) {
    window->window->setTransientParent(parent ? parent->window.get() : nullptr);
    window->window->setModality(modal ? Qt::WindowModal : Qt::NonModal);
}

void nsh_qt_window_set_frame(NshWindow *window, bool systemFrame) {
    auto flags = window->window->flags();
    if (systemFrame)
        flags &= ~Qt::FramelessWindowHint;
    else
        flags |= Qt::FramelessWindowHint;
    window->window->setFlags(flags);
}

void nsh_qt_window_center(NshWindow *window, int display) {
    const auto screens = QGuiApplication::screens();
    auto *screen = display >= 0 && display < screens.size() ? screens[display]
                                                            : QGuiApplication::primaryScreen();
    if (!screen)
        return;
    const auto area = screen->availableGeometry();
    const auto size = window->window->size();
    window->window->setGeometry(QRect(area.center() - QPoint(size.width() / 2, size.height() / 2),
                                      size));
}

bool nsh_qt_bounds(NshSurface *surface, std::uint32_t id, Rect *out,
                   const NshSurface **owner) {
    if (!surface || !out)
        return false;
    auto *item = surface->table->nodeFor(id);
    if (!item || !item->isVisible())
        return false;
    auto *owning = surface;
    for (auto *parent = item->parentItem(); parent; parent = parent->parentItem()) {
        if (auto *candidate = dynamic_cast<NshSurface *>(parent)) {
            owning = candidate;
            break;
        }
    }
    if (owner)
        *owner = owning;
    const auto rect = owning->mapRectFromItem(item, item->boundingRect());
    *out = {float(rect.x()), float(rect.y()), float(rect.width()), float(rect.height())};
    return true;
}

void nsh_qt_pointer(NshSurface *surface, std::uint8_t kind, float x, float y) {
    if (!surface || !surface->window())
        return;
    const QPointF local(x, y);
    const QPointF global = surface->mapToGlobal(local);
    const auto type = kind == 1 ? QEvent::MouseButtonPress
                      : kind == 2 ? QEvent::MouseMove
                      : kind == 3 ? QEvent::MouseButtonRelease
                                  : QEvent::MouseMove;
    const auto buttons = kind == 3 ? Qt::NoButton : Qt::LeftButton;
    QMouseEvent event(type, local, global, Qt::LeftButton, buttons, Qt::NoModifier);
    QCoreApplication::sendEvent(surface, &event);
}

void nsh_qt_key(NshSurface *surface, Bytes key, std::uint8_t kind) {
    if (surface)
        surface->injectKey(key, kind);
}

void nsh_qt_scroll(NshSurface *surface, float x, float y, float dx, float dy) {
    if (surface)
        surface->injectScroll(QPointF(x, y), dx, dy);
}

Bytes nsh_qt_screenshot(NshSurface *surface) {
    if (!surface || !surface->window())
        return {nullptr, 0};
    QByteArray bytes;
    QBuffer buffer(&bytes);
    buffer.open(QIODevice::WriteOnly);
    surface->window()->grabWindow().save(&buffer, "PNG");
    auto *copy = new std::uint8_t[std::size_t(bytes.size())];
    std::memcpy(copy, bytes.constData(), std::size_t(bytes.size()));
    return {copy, std::size_t(bytes.size())};
}

void nsh_qt_drop_bytes(const std::uint8_t *data) {
    delete[] data;
}

Bytes nsh_qt_clipboard_text() {
    auto *clipboard = QGuiApplication::clipboard();
    if (!clipboard)
        return {nullptr, 0};
    const QByteArray text = clipboard->text().toUtf8();
    if (text.isEmpty())
        return {nullptr, 0};
    auto *copy = new std::uint8_t[std::size_t(text.size())];
    std::memcpy(copy, text.constData(), std::size_t(text.size()));
    return {copy, std::size_t(text.size())};
}

void nsh_qt_pick_files(void *context, bool images, bool multiple,
                       void (*picked)(void *, Bytes)) {
    if (!picked)
        return;
    auto *engine = new QQmlEngine();
    auto *bridge = new NshQmlBridge(
        nullptr,
        [context, picked](const QStringList &paths) {
            QByteArray joined;
            for (const auto &path : paths) {
                joined.append(path.toUtf8());
                joined.append('\0');
            }
            auto *copy = new std::uint8_t[std::size_t(joined.size())];
            std::memcpy(copy, joined.constData(), std::size_t(joined.size()));
            picked(context, {copy, std::size_t(joined.size())});
        },
        nullptr, engine);
    bridge->setEngine(engine);
    engine->rootContext()->setContextProperty(QStringLiteral("nshBridge"), bridge);
    engine->rootContext()->setContextProperty(QStringLiteral("nshMultiple"), multiple);
    engine->rootContext()->setContextProperty(
        QStringLiteral("nshFilters"),
        images ? QStringList({QStringLiteral("Images (*.png *.jpg *.jpeg *.gif *.webp *.bmp)"),
                              QStringLiteral("All files (*)")})
               : QStringList({QStringLiteral("All files (*)")}));

    QQmlComponent component(engine);
    component.setData(R"(
        import QtQuick 6.0
        import QtQuick.Dialogs 6.0
        Item {
            FileDialog {
                id: dialog
                title: nshMultiple ? "Open files" : "Open file"
                fileMode: nshMultiple ? FileDialog.OpenFiles : FileDialog.OpenFile
                nameFilters: nshFilters
                onAccepted: {
                    nshBridge.filesPicked(dialog.files.map(function(file) { return file.toString(); }));
                    nshBridge.finished();
                }
                onRejected: nshBridge.finished()
                Component.onCompleted: open()
            }
        }
    )", QUrl());
    if (!component.create())
        qWarning() << component.errorString();
}

void nsh_qt_clipboard_set_text(Bytes text) {
    auto *clipboard = QGuiApplication::clipboard();
    if (!clipboard)
        return;
    if (!text.data || text.len == 0) {
        clipboard->clear();
        return;
    }
    clipboard->setText(QString::fromUtf8(reinterpret_cast<const char *>(text.data), int(text.len)));
}

namespace {
QString qmlText(const Bytes &bytes) {
    QString text = QString::fromUtf8(reinterpret_cast<const char *>(bytes.data), int(bytes.len));
    text.replace(u8'\\', QStringLiteral("\\\\"));
    text.replace(u8'"', QStringLiteral("\\\""));
    text.replace(u8'\n', QStringLiteral("\\n"));
    return text;
}
} // namespace

void nsh_qt_popup_menu(NshSurface *surface, const MenuItemWire *items, std::size_t count,
                       float x, float y, void (*selected)(void *, std::uint32_t)) {
    if (!surface || !surface->window() || count == 0 || !selected)
        return;
    const auto context = surface->context;
    auto *engine = new QQmlEngine();
    auto *bridge = new NshQmlBridge(
        [context, selected](std::uint32_t id) { selected(context, id); }, nullptr, nullptr,
        engine);
    bridge->setEngine(engine);
    engine->rootContext()->setContextProperty(QStringLiteral("nshBridge"), bridge);
    engine->rootContext()->setContextProperty(QStringLiteral("nshWindow"),
                                              surface->window()->contentItem());

    QString qml = QStringLiteral(
        "import QtQuick 6.0\nimport QtQuick.Controls 6.0\n"
        "Menu { id: menu\n");
    const auto emitItems = [&](auto &&self, std::int32_t owner) -> void {
        for (std::size_t i = 0; i < count; ++i) {
            const auto &item = items[i];
            if (item.parent != owner)
                continue;
            if (item.kind == 0) {
                qml += QStringLiteral("MenuSeparator {}\n");
                continue;
            }
            const QString label = qmlText(item.label);
            if (item.kind == 2) {
                qml += QStringLiteral("Menu { id: %1; title: \"%2\"; enabled: %3\n")
                           .arg(QStringLiteral("item%1").arg(i), label, item.flags & 1 ? QStringLiteral("true")
                                                            : QStringLiteral("false"));
                self(self, std::int32_t(i));
                qml += QStringLiteral("}\n");
                continue;
            }
            qml += QStringLiteral(
                       "MenuItem { text: \"%1\"; enabled: %2; checkable: %3; checked: %4; "
                       "onTriggered: { nshBridge.picked(%5); menu.close() } }\n")
                       .arg(label)
                       .arg(item.flags & 1 ? QStringLiteral("true") : QStringLiteral("false"))
                       .arg(item.flags & 2 ? QStringLiteral("true") : QStringLiteral("false"))
                       .arg(item.flags & 2 ? QStringLiteral("true") : QStringLiteral("false"))
                       .arg(item.id);
        }
    };
    emitItems(emitItems, -1);
    qml += QStringLiteral("onClosed: nshBridge.finished()\n"
                          "Component.onCompleted: menu.popup(nshWindow, %1, %2)\n}\n")
               .arg(QString::number(x))
               .arg(QString::number(y));

    QQmlComponent component(engine);
    component.setData(qml.toUtf8(), QUrl());
    if (!component.create())
        qWarning() << component.errorString();
}

void nsh_qt_set_tray(NshSurface *surface, void *context, Bytes icon, Bytes tooltip,
                     std::uint32_t click, const MenuItemWire *items, std::size_t count,
                     void (*clicked)(void *, std::uint32_t)) {
    if (!surface || !clicked)
        return;
    if (count == 0) {
        surface->clearTray();
        return;
    }
    auto *engine = new QQmlEngine();
    auto *bridge = new NshQmlBridge(
        nullptr, nullptr,
        [context, clicked, click] { clicked(context, click); }, engine);
    bridge->setEngine(engine);
    surface->setTrayBridge(bridge);
    engine->rootContext()->setContextProperty(QStringLiteral("nshBridge"), bridge);
    const auto iconText = QString::fromUtf8(reinterpret_cast<const char *>(icon.data), int(icon.len));
    const auto tooltipText =
        QString::fromUtf8(reinterpret_cast<const char *>(tooltip.data), int(tooltip.len));
    engine->rootContext()->setContextProperty(QStringLiteral("nshTrayIcon"), iconText);
    engine->rootContext()->setContextProperty(QStringLiteral("nshTrayTooltip"), tooltipText);

    QString qml = QStringLiteral(
        "import QtQuick 6.0\nimport Qt.labs.platform 1.1\n"
        "SystemTrayIcon { id: tray; visible: true; icon.source: nshTrayIcon; "
        "tooltip: nshTrayTooltip\n"
        "onActivated: function(reason) { nshBridge.trayActivated(reason) }\n"
        "menu: Menu {\n");
    for (std::size_t i = 0; i < count; ++i) {
        const auto &item = items[i];
        if (item.parent != -1)
            continue;
        if (item.kind == 0) {
            qml += QStringLiteral("MenuSeparator {}\n");
        } else if (item.kind == 1) {
            qml += QStringLiteral("MenuItem { text: \"%1\"; onTriggered: nshBridge.picked(%2) }\n")
                       .arg(qmlText(item.label))
                       .arg(item.id);
        } else {
            qml += QStringLiteral("Menu { title: \"%1\" }\n").arg(qmlText(item.label));
        }
    }
    qml += QStringLiteral("}\nComponent.onCompleted: show()\n}\n");

    QQmlComponent component(engine);
    component.setData(qml.toUtf8(), QUrl());
    if (!component.create())
        qWarning() << component.errorString();
}

void nsh_qt_set_app_menu(NshSurface *surface, void *context, const MenuItemWire *items,
                         std::size_t count,
                         void (*selected)(void *, std::uint32_t id, std::uint8_t role)) {
#ifdef Q_OS_MAC
    if (!surface || !selected || !qobject_cast<QApplication *>(QCoreApplication::instance()))
        return;
    if (count == 0) {
        surface->setAppMenu(nullptr);
        return;
    }
    auto bar = std::make_unique<QMenuBar>();
    bar->setNativeMenuBar(true);
    std::vector<QMenu *> byIndex(count, nullptr);
    for (std::size_t i = 0; i < count; ++i) {
        const auto &item = items[i];
        auto *parent = item.parent >= 0 && std::size_t(item.parent) < count
                           ? byIndex[std::size_t(item.parent)]
                           : nullptr;
        if (item.kind == 0) {
            if (parent)
                parent->addSeparator();
            continue;
        }
        const QString label = QString::fromUtf8(
            reinterpret_cast<const char *>(item.label.data), int(item.label.len));
        if (item.kind == 2) {
            auto *child = new QMenu(label, bar.get());
            child->setEnabled(item.flags & 1);
            if (parent)
                parent->addMenu(child);
            else
                bar->addMenu(child);
            byIndex[i] = child;
            continue;
        }
        auto *action = new QAction(label, bar.get());
        action->setEnabled(item.flags & 1);
        action->setCheckable(item.flags & 2);
        action->setChecked(item.flags & 2);
        switch (item.role) {
        case 5: action->setShortcut(QKeySequence::Quit); break;
        case 6: action->setShortcut(QKeySequence::Undo); break;
        case 7: action->setShortcut(QKeySequence::Redo); break;
        case 8: action->setShortcut(QKeySequence::Cut); break;
        case 9: action->setShortcut(QKeySequence::Copy); break;
        case 10: action->setShortcut(QKeySequence::Paste); break;
        case 11: action->setShortcut(QKeySequence::SelectAll); break;
        case 14: action->setShortcut(QKeySequence::FullScreen); break;
        case 15: action->setShortcut(QKeySequence::Close); break;
        default: break;
        }
        QObject::connect(action, &QAction::triggered, bar.get(),
                         [context, selected, id = item.id, role = item.role] {
                             selected(context, id, role);
                         });
        if (parent)
            parent->addAction(action);
        else
            bar->addAction(action);
    }
    bar->show();
    surface->setAppMenu(std::move(bar));
#else
    // Windows and Linux apps draw their own menu bar (nsh/base's MenuBar).
    Q_UNUSED(surface);
    Q_UNUSED(context);
    Q_UNUSED(items);
    Q_UNUSED(count);
    Q_UNUSED(selected);
#endif
}

void nsh_qt_notification_permission(void *context, std::uint32_t id, bool ask,
                                    void (*answered)(void *, std::uint32_t, Bytes)) {
    Q_UNUSED(ask); // Qt has no permission prompt; the tray reports availability.
    if (!answered)
        return;
    const char *name = QSystemTrayIcon::isSystemTrayAvailable() ? "granted" : "unavailable";
    answered(context, id,
             Bytes{reinterpret_cast<const std::uint8_t *>(name), std::strlen(name)});
}

void nsh_qt_show_notification(NshSurface *surface, void *context, std::uint32_t id, Bytes nid,
                              Bytes title, Bytes body, bool silent,
                              void (*answered)(void *, std::uint32_t, bool)) {
    if (!surface || !answered)
        return;
    auto toText = [](Bytes bytes) {
        return QString::fromUtf8(reinterpret_cast<const char *>(bytes.data), int(bytes.len));
    };
    const bool shown = QSystemTrayIcon::isSystemTrayAvailable();
    if (shown) {
        auto *tray = surface->notificationTray();
        tray->show();
        surface->notificationState().shownId = toText(nid);
        tray->showMessage(toText(title), toText(body),
                          silent ? QSystemTrayIcon::NoIcon : QSystemTrayIcon::Information, 5000);
    }
    answered(context, id, shown);
}

void nsh_qt_close_notification(NshSurface *surface, Bytes id) {
    if (!surface || !surface->notificationState().tray)
        return;
    const auto wanted = QString::fromUtf8(reinterpret_cast<const char *>(id.data), int(id.len));
    if (wanted.isEmpty() || wanted == surface->notificationState().shownId) {
        surface->notificationState().tray->hide();
        surface->notificationState().shownId.clear();
    }
}

void nsh_qt_close_all_notifications(NshSurface *surface) {
    if (!surface)
        return;
    if (surface->notificationState().tray)
        surface->notificationState().tray->hide();
    surface->notificationState().shownId.clear();
}

void nsh_qt_listen_notifications(NshSurface *surface, void *context,
                                 void (*pressed)(void *, Bytes)) {
    if (!surface)
        return;
    surface->notificationState().pressed = pressed;
    surface->notificationState().context = context;
}

void nsh_qt_set_badge(std::uint32_t count) {
    Q_UNUSED(count); // Qt has no cross-platform app badge.
}

// Native test hook: emulates the user clicking the last shown notification.
extern "C" bool nsh_qt_test_notification_click() {
    if (!lastNotificationTray)
        return false;
    lastNotificationTray->messageClicked();
    return true;
}

void nsh_qt_window_attention(NshWindow *window, bool critical) {
    (void)window;
#ifdef Q_OS_MAC
    // NSApplication's requestUserAttention: NSCriticalRequest is 0 and
    // NSInformationalRequest is 10; no Qt API covers this on macOS.
    id cls = reinterpret_cast<id>(objc_getClass("NSApplication"));
    id app = reinterpret_cast<id (*)(id, SEL)>(objc_msgSend)(
        cls, sel_registerName("sharedApplication"));
    if (app)
        reinterpret_cast<void (*)(id, SEL, int)>(objc_msgSend)(
            app, sel_registerName("requestUserAttention:"), critical ? 0 : 10);
#else
    Q_UNUSED(window);
    Q_UNUSED(critical);
#endif
}

SurfaceMetrics nsh_qt_metrics(const NshSurface *surface) {
    return surface->metrics();
}

void nsh_qt_clear(NshSurface *surface) {
    surface->clear();
}

void nsh_qt_set_canvas(NshSurface *surface, std::uint32_t id, Bytes script, float width,
                       float height) {
    if (!surface)
        return;
    auto *item = surface->nodeFor(id);
    if (!item)
        return;
    const QString name = QStringLiteral("nsh-canvas-%1").arg(id);
    if (auto *old = item->findChild<QQuickItem *>(name, Qt::FindDirectChildrenOnly))
        delete old;
    QByteArray qml = "import QtQuick 6.0\nCanvas { onPaint: {\n";
    qml.append(reinterpret_cast<const char *>(script.data), int(script.len));
    qml.append("\n} }\n");
    QQmlEngine *engine = surface->qmlEngine();
    QQmlComponent component(engine);
    component.setData(qml, QUrl());
    auto *canvas = qobject_cast<QQuickItem *>(component.create());
    if (!canvas) {
        qWarning() << component.errorString();
        return;
    }
    canvas->setObjectName(name);
    canvas->setParentItem(item);
    canvas->setSize(QSizeF(width, height));
    QMetaObject::invokeMethod(canvas, "requestPaint");
}

void nsh_qt_canvas_resize(NshSurface *surface, std::uint32_t id, float width, float height) {
    if (!surface)
        return;
    auto *item = surface->nodeFor(id);
    if (!item)
        return;
    const QString name = QStringLiteral("nsh-canvas-%1").arg(id);
    if (auto *canvas = item->findChild<QQuickItem *>(name, Qt::FindDirectChildrenOnly)) {
        canvas->setSize(QSizeF(width, height));
        QMetaObject::invokeMethod(canvas, "requestPaint");
    }
}

void nsh_qt_window_action(NshSurface *surface, std::uint8_t action) {
    if (!surface || !surface->window())
        return;
    auto *window = surface->window();
    switch (action) {
    case 0: window->close(); break;
    case 1: window->showMinimized(); break;
    case 2: window->hide(); break;
    case 3:
        window->setWindowState(window->windowState() & Qt::WindowMaximized
                                   ? Qt::WindowNoState
                                   : Qt::WindowMaximized);
        break;
    case 4:
        window->setWindowState(window->windowState() & Qt::WindowFullScreen
                                   ? Qt::WindowNoState
                                   : Qt::WindowFullScreen);
        break;
    default: break;
    }
}

void nsh_qt_key_with_modifiers(NshSurface *surface, Bytes key, std::uint8_t modifiers,
                               std::uint8_t kind) {
    if (!surface)
        return;
    surface->injectKeyWithModifiers(key, modifiers, kind);
}

void nsh_qt_set_focus(NshSurface *surface, std::uint32_t id) {
    if (surface)
        surface->setFocusFor(id);
}

std::uint32_t nsh_qt_focused(const NshSurface *surface) {
    return surface ? surface->focusedId() : 0;
}

void nsh_qt_input_value(NshSurface *surface, std::uint32_t id, Bytes text, std::uint32_t count) {
    auto *item = surface ? surface->nodeFor(id) : nullptr;
    if (auto *input = dynamic_cast<NshInputItem *>(item))
        input->setValue(text, count);
}

void nsh_qt_input_select_all(NshSurface *surface, std::uint32_t id) {
    if (surface)
        surface->inputSelectAll(id);
}

void nsh_qt_input_insert_text(NshSurface *surface, std::uint32_t id, Bytes text) {
    if (surface)
        surface->inputInsertText(
            id,
            QString::fromUtf8(reinterpret_cast<const char *>(text.data), int(text.len)));
}

void nsh_qt_input_content(NshSurface *surface, std::uint32_t id, Rect content) {
    auto *item = surface ? surface->nodeFor(id) : nullptr;
    if (auto *input = dynamic_cast<NshInputItem *>(item))
        input->setContent(content);
}

void nsh_qt_set_color_scheme(bool dark) {
#if QT_VERSION >= QT_VERSION_CHECK(6, 5, 0)
    QGuiApplication::styleHints()->setColorScheme(dark ? Qt::ColorScheme::Dark
                                                        : Qt::ColorScheme::Light);
#else
    Q_UNUSED(dark);
#endif
}

void post_to_main_thread(NshSurface *surface, void *task, void (*call)(void *, void *), void (*drop)(void *)) {
    auto owner = std::shared_ptr<void>(task, drop);
    auto dispatcher = surface->dispatcher;
    QMetaObject::invokeMethod(dispatcher.get(), [dispatcher, context = surface->context, call, owner = std::move(owner)] {
        call(context, owner.get());
    }, Qt::QueuedConnection);
}

bool nsh_qt_apply(NshSurface *surface, const MountOp *ops, std::size_t count, const VisualStyle *styles, const Transform *transforms, Gradients gradients) {
    return surface->apply(ops, count, styles, transforms, gradients);
}

void nsh_qt_request_frame(NshSurface *surface) {
    surface->requestFrame();
}

bool nsh_qt_image(NshSurface *surface, std::uint32_t id, ImageData pixels, Rect bounds) {
    auto *item = surface->nodeFor(id);
    if (!item)
        return false;
    if (!pixels.rgba || !pixels.width || !pixels.height)
        return false;
    ImagePixels picture{QImage(pixels.rgba, int(pixels.width), int(pixels.height),
                               int(pixels.stride), QImage::Format_RGBA8888)
                            .copy()};
    item->setPicture(&picture, id, QRectF(bounds.x, bounds.y, bounds.width, bounds.height));
    return true;
}
