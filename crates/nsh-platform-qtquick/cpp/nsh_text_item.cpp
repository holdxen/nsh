

#include "nsh_text_item.h"

#include <QSGTextNode>

NshTextItem::NshTextItem(QQuickItem *parent) : QQuickItem(parent) {
    setFlag(ItemHasContents, true);
}

// QQuickItem 尺寸变化时更新文字排版
void NshTextItem::geometryChange(const QRectF &newGeometry,
                                 const QRectF &oldGeometry) {
  QQuickItem::geometryChange(newGeometry, oldGeometry);
    update();
}

// Qt Quick 在 Scene Graph 同步阶段调用
QSGNode *NshTextItem::updatePaintNode(QSGNode *oldNode, UpdatePaintNodeData *) {
  auto *node = static_cast<QSGTextNode *>(oldNode);

  // 首次渲染时创建 QSGTextNode
  if (!node) {
    if (!window())
      return nullptr;

    node = window()->createTextNode();
    if (!node)
      return nullptr;
  }

  // 清理旧文本的渲染节点
  node->clear();
  node->setColor(m_color);
  node->setRenderType(QSGTextNode::QtRendering);

  if (m_text.isEmpty() || width() <= 0)
    return node;

  // 在渲染线程内创建 QTextLayout
  QTextLayout layout(m_text, m_font);

  QTextOption option;
  option.setWrapMode(QTextOption::WrapAtWordBoundaryOrAnywhere);
  layout.setTextOption(option);

  // 执行文字布局
  layout.beginLayout();

  qreal y = 0;

  while (true) {
    QTextLine line = layout.createLine();

    if (!line.isValid())
      break;

    // 使用 NSH / Taffy 计算的宽度
    line.setLineWidth(width());

    line.setPosition(QPointF(0, y));
    y += line.height();
  }

  layout.endLayout();

  // 将排版结果转换成 Scene Graph 内容
  node->addTextLayout(QPointF(0, 0), &layout);

  return node;
}