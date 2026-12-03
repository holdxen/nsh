#include "nsh_text_item.h"

#include <QPainter>
#include <QQuickWindow>
#include <QSGImageNode>
#include <QTextLayout>

#include <cmath>
#include <limits>
#include <memory>

namespace {
QString string(Bytes bytes) {
    return QString::fromUtf8(reinterpret_cast<const char *>(bytes.data), bytes.len);
}

QFont font(const TextRun &run) {
    QFont font;
    if (run.family.len)
        font.setFamily(string(run.family));
    font.setPixelSize(qMax(1, qRound(run.size)));
    font.setWeight(QFont::Weight(qBound<std::uint16_t>(1, run.weight, 1000)));
    font.setItalic(run.italic);
    if (run.spacing)
        font.setLetterSpacing(QFont::AbsoluteSpacing, run.spacing);
    return font;
}
}

struct PreparedText {
    explicit PreparedText(const Paragraph &paragraph)
        : layout(string(paragraph.text).replace(QChar(u'\n'), QChar::LineSeparator)),
          maxLines(paragraph.maxLines) {
        QTextOption option;
        option.setWrapMode(paragraph.noWrap ? QTextOption::NoWrap : QTextOption::WrapAtWordBoundaryOrAnywhere);
        switch (paragraph.alignment) {
        case 1: option.setAlignment(Qt::AlignLeft | Qt::AlignAbsolute); break;
        case 2: option.setAlignment(Qt::AlignHCenter); break;
        case 3: option.setAlignment(Qt::AlignRight | Qt::AlignAbsolute); break;
        case 4: option.setAlignment(Qt::AlignJustify); break;
        default: break;
        }
        if (paragraph.direction)
            option.setTextDirection(paragraph.direction == 2 ? Qt::RightToLeft : Qt::LeftToRight);
        layout.setTextOption(option);
        layout.setCacheEnabled(true);
        if (paragraph.runCount) {
            layout.setFont(font(paragraph.runs[0]));
            lineHeight = paragraph.runs[0].lineHeight;
        }
        QList<QTextLayout::FormatRange> formats;
        formats.reserve(paragraph.runCount);
        for (std::size_t i = 0; i < paragraph.runCount; ++i) {
            const auto &run = paragraph.runs[i];
            const int start = int(qMin<qsizetype>(run.start, layout.text().size()));
            const int end = int(qMin<qsizetype>(run.end, layout.text().size()));
            QTextCharFormat format;
            format.setFont(font(run));
            format.setForeground(nshColor(run.color));
            formats.append({start, end - start, format});
        }
        layout.setFormats(formats);
    }

    TextMeasure lines(float width) {
        if (width == lastWidth)
            return measured;
        lastWidth = width;
        measured = {};
        ink = {};
        const qreal limit = width < 0 ? 10000000 : qBound<qreal>(0, width, 10000000);
        layout.beginLayout();
        qreal y = 0;
        for (std::uint32_t i = 0; !maxLines || i < maxLines; ++i) {
            auto line = layout.createLine();
            if (!line.isValid())
                break;
            line.setLineWidth(limit);
            const qreal height = lineHeight > 0 ? lineHeight : line.height();
            const qreal top = y + (height - line.height()) / 2;
            line.setPosition({0, top});
            if (!i)
                measured.baseline = float(top + line.ascent());
            y += height;
            measured.width = qMax(measured.width, float(line.naturalTextWidth()));
            ink = ink.united(line.naturalTextRect());
        }
        layout.endLayout();
        measured.height = float(y);
        return measured;
    }

    QTextLayout layout;
    const std::uint32_t maxLines;
    float lineHeight = 0;
    float lastWidth = std::numeric_limits<float>::quiet_NaN();
    TextMeasure measured{};
    QRectF ink;
};

PreparedText *nsh_qt_prepare_text(const Paragraph &paragraph) {
    return new PreparedText(paragraph);
}

void nsh_qt_drop_text(PreparedText *prepared) {
    delete prepared;
}

TextMeasure nsh_qt_measure_text(PreparedText *prepared, float width) {
    return prepared->lines(width);
}

TextImage *nsh_qt_layout_text(PreparedText *prepared, float width, float scale) {
    auto result = std::make_unique<TextImage>();
    prepared->lines(width);
    if (!prepared->ink.isEmpty()) {
        // Keep the font engine on the typesetting thread. The scene graph
        // only reads the finished pixels, including glyph overhangs.
        const auto bounds = prepared->ink.adjusted(-2, -2, 2, 2);
        const QPoint origin(qFloor(bounds.left() * scale), qFloor(bounds.top() * scale));
        const auto right = qCeil(bounds.right() * scale);
        const auto bottom = qCeil(bounds.bottom() * scale);
        // Bound the storage of one scene graph texture.
        const QSize size(qMin(4096, right - origin.x()), qMin(4096, bottom - origin.y()));
        result->pixels = QImage(size, QImage::Format_ARGB32_Premultiplied);
        if (!result->pixels.isNull()) {
            result->origin = QPointF(origin) / scale;
            result->pixels.setDevicePixelRatio(scale);
            result->pixels.fill(Qt::transparent);
            QPainter painter(&result->pixels);
            painter.setRenderHint(QPainter::TextAntialiasing);
            prepared->layout.draw(&painter, -result->origin);
        }
    }
    return result.release();
}

void nsh_qt_drop_text_image(TextImage *image) {
    delete image;
}

void NshTextItem::setContent(const TextImage *content, QPointF origin) {
    const auto next = content ? content->pixels : QImage();
    changed |= next.cacheKey() != image.cacheKey();
    image = next;
    offset = origin + (content ? content->origin : QPointF());
    setFlag(ItemHasContents, !image.isNull());
    update();
}

QSGNode *NshTextItem::updatePaintNode(QSGNode *oldNode, UpdatePaintNodeData *) {
    auto *node = static_cast<QSGImageNode *>(oldNode);
    if (changed || !node) {
        delete node;
        changed = false;
        if (image.isNull())
            return nullptr;
        auto *texture = window()->createTextureFromImage(image);
        if (!texture)
            return nullptr;
        node = window()->createImageNode();
        node->setOwnsTexture(true);
        node->setTexture(texture);
        node->setFiltering(QSGTexture::Linear);
    }
    node->setRect(QRectF(offset, image.deviceIndependentSize()));
    return node;
}
