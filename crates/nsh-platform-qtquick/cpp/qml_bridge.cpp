#include "qml_bridge.h"

NshQmlBridge::NshQmlBridge(Picked picked, Files files, QObject *parent)
    : QObject(parent), onPicked(std::move(picked)), onFiles(std::move(files)) {}

void NshQmlBridge::setEngine(QObject *engine) {
    this->engine = engine;
}

void NshQmlBridge::picked(int id) {
    if (onPicked && id > 0)
        onPicked(std::uint32_t(id));
}

void NshQmlBridge::filesPicked(const QStringList &paths) {
    if (onFiles)
        onFiles(paths);
}

void NshQmlBridge::finished() {
    if (engine)
        engine->deleteLater();
    deleteLater();
}
