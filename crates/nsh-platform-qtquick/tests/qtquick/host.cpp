#include <QGuiApplication>
#include <QApplication>
#include <QMenuBar>
#include <QMenu>
#include <QAction>
#include <QQmlComponent>
#include <QQmlEngine>
#include <QUrl>
#include <QQuickItem>
#include <QQuickWindow>
#include <QWheelEvent>
#include <QKeyEvent>
#include <QInputMethodEvent>

#include "../../cpp/shared.h"

// Enable the QWindow overloads in Qt Test's headers in this Cargo build.
#define QT_GUI_LIB
#include <QtTest/qtestmouse.h>

#include <memory>

extern "C" bool nsh_qt_test_host(void *context, bool (*test)(void *, QQuickWindow *, QQuickItem *, QQuickItem *)) {
    int argc = 1;
    char name[] = "nsh-qtquick-test";
    char *argv[] = {name, nullptr};
    // QMenuBar's native menu on macOS needs QApplication, as Qt.labs.platform does.
    QApplication app(argc, argv);
    QQmlEngine engine;
    QQmlComponent component(&engine);
    component.setData(R"(
        import QtQuick
        Rectangle {
            color: "#101010"
            Item { objectName: "left"; x: 16; y: 12; width: 120; height: 80 }
            Item { objectName: "right"; x: 156; y: 12; width: 120; height: 80 }
        }
    )", QUrl());
    if (!QTest::qWaitFor([&] { return !component.isLoading(); }, 5000))
        return false;
    std::unique_ptr<QObject> root(component.create());
    auto *item = qobject_cast<QQuickItem *>(root.get());
    if (!item) {
        qWarning() << component.errors();
        return false;
    }
    QQuickWindow window;
    window.setTitle("NSH Qt Quick embedding test");
    window.resize(300, 110);
    item->setParentItem(window.contentItem());
    item->setSize(window.size());
    auto *left = item->findChild<QQuickItem *>("left");
    auto *right = item->findChild<QQuickItem *>("right");
    Q_ASSERT(left && right);
    window.show();
    return QTest::qWaitForWindowExposed(&window, 5000) && test(context, &window, left, right);
}

// The window of the app's own opened by `<Window>`; the host's QML window
// has its own title, so it is not returned here.
extern "C" QQuickWindow *nsh_qt_test_app_window(int index) {
    QQuickWindow *found = nullptr;
    (void)QTest::qWaitFor([&] {
        int seen = 0;
        for (auto *candidate : QGuiApplication::topLevelWindows()) {
            auto *window = qobject_cast<QQuickWindow *>(candidate);
            if (window && window->title() != QStringLiteral("NSH Qt Quick embedding test")
                && seen++ == index) {
                found = window;
                return true;
            }
        }
        return false;
    }, 5000);
    return found;
}

extern "C" void nsh_qt_test_window_resize(QQuickWindow *window, int width, int height) {
    window->resize(width, height);
}

extern "C" void nsh_qt_test_window_close(QQuickWindow *window) {
    window->close();
}

extern "C" bool nsh_qt_test_window_visible(QQuickWindow *window) {
    bool hidden = false;
    (void)QTest::qWaitFor([&] {
        hidden = !window->isVisible();
        return hidden;
    }, 5000);
    return !hidden;
}

extern "C" bool nsh_qt_test_window_frameless(QQuickWindow *window) {
    return window->flags().testFlag(Qt::FramelessWindowHint);
}

extern "C" QQuickWindow *nsh_qt_test_window_transient(QQuickWindow *window) {
    return qobject_cast<QQuickWindow *>(window->transientParent());
}

extern "C" bool nsh_qt_test_window_modal(QQuickWindow *window) {
    return window->modality() != Qt::NonModal;
}

extern "C" void nsh_qt_test_click(QQuickWindow *window, int x, int y) {
    QTest::mouseClick(window, Qt::LeftButton, Qt::NoModifier, QPoint(x, y));
}

// Triggers the menu-bar action titled `title`; reports whether it was found.
extern "C" bool nsh_qt_test_menu_action(const char *title) {
    const auto wanted = QString::fromUtf8(title);
    for (auto *widget : QApplication::topLevelWidgets()) {
        auto *bar = qobject_cast<QMenuBar *>(widget);
        if (!bar)
            continue;
        for (auto *top : bar->actions()) {
            if (!top->menu())
                continue;
            for (auto *action : top->menu()->actions()) {
                if (action->text() != wanted)
                    continue;
                action->trigger();
                return true;
            }
        }
    }
    return false;
}

extern "C" bool nsh_qt_test_color(QQuickWindow *window, int x, int y, QRgb rgb) {
    auto actual = QColor();
    const auto expected = QColor::fromRgb(rgb);
    const bool matched = QTest::qWaitFor([&] {
        const auto image = window->grabWindow();
        const QPoint pixel(x * image.devicePixelRatio(), y * image.devicePixelRatio());
        if (!image.valid(pixel))
            return false;
        actual = image.pixelColor(pixel);
        return actual == expected;
    }, 3000);
    if (!matched)
        qWarning() << "Pixel" << QPoint(x, y) << "expected" << expected.name() << "got" << actual.name();
    return matched;
}

extern "C" void nsh_qt_test_resize(QQuickItem *parent, int width, int height) {
    parent->setSize(QSizeF(width, height));
}

extern "C" void nsh_qt_test_move(QQuickItem *item, int x) {
    item->setX(x);
}

extern "C" bool nsh_qt_test_near(QQuickWindow *window, int x, int y, QRgb color, unsigned tolerance) {
    const bool matched = QTest::qWaitFor([&] {
        const auto image = window->grabWindow();
        const auto scale = image.devicePixelRatio();
        const QPoint pixel(x * scale, y * scale);
        if (!image.valid(pixel))
            return false;
        const auto actual = image.pixelColor(pixel);
        return std::abs(actual.red() - qRed(color)) <= int(tolerance)
            && std::abs(actual.green() - qGreen(color)) <= int(tolerance)
            && std::abs(actual.blue() - qBlue(color)) <= int(tolerance);
    }, 1500);
    if (!matched) {
        const auto actual = window->grabWindow().pixelColor(QPoint(x, y) * window->devicePixelRatio());
        qWarning() << "Pixel" << QPoint(x, y) << "expected near" << QColor::fromRgb(color).name()
                   << "got" << actual.name();
    }
    return matched;
}

extern "C" bool nsh_qt_test_ink(QQuickWindow *window, int x, int y, int w, int h, QRgb color) {
    const bool matched = QTest::qWaitFor([&] {
        const auto image = window->grabWindow();
        const auto scale = image.devicePixelRatio();
        const auto region = QRect(x * scale, y * scale, w * scale, h * scale).intersected(image.rect());
        int pixels = 0;
        for (int py = region.top(); py <= region.bottom(); ++py) {
            for (int px = region.left(); px <= region.right(); ++px) {
                const auto pixel = image.pixel(px, py);
                const bool match = color == 0xffffffff
                    ? qAbs(qRed(pixel) - qBlue(pixel)) > 30
                    : (pixel & 0xffffff) == color;
                if (match && ++pixels >= 20)
                    return true;
            }
        }
        return false;
    }, 1500);
    if (!matched)
        qWarning() << "Missing text ink in" << QRect(x, y, w, h) << "for" << Qt::hex << color;
    return matched;
}

// The NSH surface's item is its container's child: send the notch there,
// as a window would once it found the item under the pointer.
extern "C" void nsh_qt_test_wheel(QQuickItem *container, int x, int y, int angleX, int angleY) {
    const auto children = container->childItems();
    if (children.isEmpty())
        return;
    auto *surface = children.first();
    const auto local = surface->mapFromScene(QPointF(x, y));
    const auto global = QPointF(local.x() + x, local.y() + y);
    QWheelEvent event(local, global, QPoint(), QPoint(angleX, angleY), Qt::NoButton,
                      Qt::NoModifier, Qt::NoScrollPhase, false);
    QCoreApplication::sendEvent(surface, &event);
}

// Sends the key to the surface's focused item as the window would.
extern "C" void nsh_qt_test_wait() {
    QTest::qWait(80);
}

extern "C" void nsh_qt_test_compose(QQuickItem *container, const char *preedit, const char *commit) {
    const auto children = container->childItems();
    if (children.isEmpty())
        return;
    QList<QInputMethodEvent::Attribute> attributes;
    QInputMethodEvent event(QString::fromUtf8(preedit), attributes);
    event.setCommitString(QString::fromUtf8(commit));
    QCoreApplication::sendEvent(children.first(), &event);
}

extern "C" std::uint32_t nsh_qt_test_focused(QQuickItem *container) {
    const auto children = container->childItems();
    if (children.isEmpty())
        return 0;
    return nsh_qt_focused(reinterpret_cast<NshSurface *>(children.first()));
}

extern "C" void nsh_qt_test_key(QQuickItem *container, int key, const char *text, int modifiers) {
    const auto children = container->childItems();
    if (children.isEmpty())
        return;
    auto *surface = children.first();
    QKeyEvent press(QEvent::KeyPress, key, Qt::KeyboardModifier(modifiers), QString::fromUtf8(text));
    QCoreApplication::sendEvent(surface, &press);
    QKeyEvent release(QEvent::KeyRelease, key, Qt::KeyboardModifier(modifiers), QString::fromUtf8(text));
    QCoreApplication::sendEvent(surface, &release);
}
