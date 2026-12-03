#pragma once

#include <QObject>
#include <cstdint>
#include <QStringList>

#include <functional>

/// QML calls these slots from the menu and file dialog components created
/// by the backend. They forward the result to the surface's callbacks.
class NshQmlBridge : public QObject {
    Q_OBJECT
public:
    using Picked = std::function<void(std::uint32_t)>;
    using Files = std::function<void(const QStringList &)>;
    using Tray = std::function<void()>;

    NshQmlBridge(Picked picked, Files files, Tray tray, QObject *parent = nullptr);

    /// The engine owns the transient QML component; `finished` releases it.
    void setEngine(QObject *engine);

public slots:
    void picked(int id);
    void filesPicked(const QStringList &paths);
    void trayActivated(int reason);
    void finished();

private:
    Picked onPicked;
    Files onFiles;
    Tray onTray;
    QObject *engine = nullptr;
};
