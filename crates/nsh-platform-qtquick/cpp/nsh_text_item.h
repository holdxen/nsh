

#pragma once

#include <QQuickItem>


class NshTextItem: public QQuickItem {
    Q_OBJECT
    QML_ELEMENT

public:
    explicit NshTextItem(QQuickItem *parent);
    // 以下方法只允许在 Qt GUI 线程调用
    void setContent(QString text) {
        if (m_text == text)
            return;

        m_text = std::move(text);
        update();
    }

    void setTextFont(const QFont& font) {
        if (m_font == font)
            return;

        m_font = font;
        update();
    }

    void setTextColor(const QColor& color) {
        if (m_color == color)
            return;

        m_color = color;
        update();
    }

protected:
    // QQuickItem 尺寸变化时更新文字排版
    void geometryChange(
        const QRectF& newGeometry,
        const QRectF& oldGeometry
    ) override;

    // Qt Quick 在 Scene Graph 同步阶段调用
    QSGNode* updatePaintNode(
        QSGNode* oldNode,
        UpdatePaintNodeData*
    ) override;

private:
    QString m_text;
    QFont m_font;
    QColor m_color = QColor("#243746");

};