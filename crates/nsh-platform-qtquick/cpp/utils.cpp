
#include "utils.h"

#include <QMetaObject>
#include <QGuiApplication>
#include <QQmlApplicationEngine>

#include <QDebug>

#include <QQuickItem>

#include "nsh_text_item.h"

#include "shared.h"


thread_local std::vector<QQuickItem *> nodes;


void postToMainThread(Function f, void *arg, Cleaner cleaner) {
    QMetaObject::invokeMethod(qGuiApp, [=] {
        f(arg);
        cleaner(f, arg);
    });
}

int run_app(AppOptions options) {
    QGuiApplication app(options.argc, options.argv);

    QQmlApplicationEngine engine;

    auto s = QString(R"(ApplicationWindow {
    width: %1
    height: %2
    visible: true
    title: "%3"
})").arg(QString::number(options.width), QString::number(options.height), QString(options.title));

    engine.loadData(s.toUtf8());

    return QGuiApplication::exec();
}

namespace {
bool set_node(std::uint32_t node_id, std::function<QQuickItem *()> create) {
    if (nodes.size() <= std::size_t(node_id)) {
        nodes.resize(node_id, nullptr);
    }
    if (nodes[node_id] != nullptr) {
        qCritical() << "Dulipl node id" << node_id;
        return false;
    }

    nodes[node_id] = create();

    return true;
}
}

extern "C" void create_text_node(std::uint32_t node_id) {
    QMetaObject::invokeMethod(qGuiApp, [=] {
        set_node(node_id, [=] {
            auto item = new NshTextItem(nullptr);
            return item;
        });
    });
}

void create_view_node(std::int32_t node_id) {
    QMetaObject::invokeMethod(qGuiApp, [=] {
        set_node(node_id, [=] {
            auto item = new QQuickItem(nullptr);
            return item;
        });
    });
}