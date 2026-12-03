#include <QGuiApplication>
#include <QQmlComponent>
#include <QQmlEngine>
#include <QQuickItem>
#include <QQuickWindow>

// Enable the QWindow overloads in Qt Test's headers in this Cargo build.
#define QT_GUI_LIB
#include <QtTest/qtestmouse.h>

#include <memory>

extern "C" bool nsh_qt_test_host(void *context, bool (*test)(void *, QQuickWindow *, QQuickItem *, QQuickItem *)) {
    int argc = 1;
    char name[] = "nsh-qtquick-test";
    char *argv[] = {name, nullptr};
    QGuiApplication app(argc, argv);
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

extern "C" void nsh_qt_test_click(QQuickWindow *window, int x, int y) {
    QTest::mouseClick(window, Qt::LeftButton, Qt::NoModifier, QPoint(x, y));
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
