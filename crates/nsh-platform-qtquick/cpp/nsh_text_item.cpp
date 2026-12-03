#include "nsh_text_item.h"

#include <QCache>
#include <QGlyphRun>
#include <QPainter>
#include <QRawFont>
#include <QQuickWindow>
#include <QSGImageNode>
#include <QTextLayout>

#include <algorithm>
#include <cmath>
#include <limits>
#include <unordered_map>
#include <vector>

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
        colors.reserve(paragraph.runCount);
        for (std::size_t i = 0; i < paragraph.runCount; ++i) {
            const auto &run = paragraph.runs[i];
            const int start = int(qMin<qsizetype>(run.start, layout.text().size()));
            const int end = int(qMin<qsizetype>(run.end, layout.text().size()));
            QTextCharFormat format;
            format.setFont(font(run));
            format.setForeground(nshColor(run.color));
            formats.append({start, end - start, format});
            colors.push_back({start, run.color});
        }
        layout.setFormats(formats);
    }

    TextMeasure lines(float width) {
        if (width == lastWidth)
            return measured;
        lastWidth = width;
        measured = {};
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
        }
        layout.endLayout();
        measured.height = float(y);
        return measured;
    }

    std::uint32_t colorAt(qsizetype index) const {
        auto end = std::upper_bound(colors.begin(), colors.end(), index,
            [](qsizetype offset, const ColorRun &run) { return offset < run.start; });
        return end == colors.begin() ? 0x000000ff : std::prev(end)->color;
    }

    struct ColorRun {
        qsizetype start;
        std::uint32_t color;
    };
    QTextLayout layout;
    std::vector<ColorRun> colors;
    const std::uint32_t maxLines;
    float lineHeight = 0;
    float lastWidth = std::numeric_limits<float>::quiet_NaN();
    TextMeasure measured{};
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

namespace {
// Quarter-pixel phases preserve fractional positioning on a device pixel
// grid while bounding the number of variants of a glyph.
constexpr int phases = 4;
constexpr qsizetype glyphBudget = 8 * 1024 * 1024;
constexpr int maxTileEdge = 4096;

struct GlyphKey {
    QRawFont font;
    quint32 glyph;
    std::uint32_t color;
    unsigned phase;
    float scale;

    bool operator==(const GlyphKey &other) const {
        return glyph == other.glyph && color == other.color && phase == other.phase
            && scale == other.scale && font == other.font;
    }
};

size_t qHash(const GlyphKey &key, size_t seed) {
    return qHashMulti(seed, key.font, key.glyph, key.color, key.phase, key.scale);
}

struct GlyphTile {
    QImage pixels;
    QPoint origin;
};

std::shared_ptr<const GlyphTile> rasterize(const GlyphKey &key, const QRawFont &font) {
    const QPointF phase(qreal(key.phase % phases) / phases, qreal(key.phase / phases) / phases);
    const QRectF ink = font.boundingRect(key.glyph);
    if (ink.isEmpty())
        return {};
    // A pixel of space for filtering and one for hinted extents outside
    // the unhinted bounds returned by Qt.
    const QRect bounds = ink.translated(phase).adjusted(-2, -2, 2, 2).toAlignedRect();
    auto tile = std::make_shared<GlyphTile>();
    tile->pixels = QImage(bounds.size().boundedTo({maxTileEdge, maxTileEdge}), QImage::Format_ARGB32_Premultiplied);
    if (tile->pixels.isNull())
        return {};
    tile->origin = bounds.topLeft();
    tile->pixels.fill(Qt::transparent);
    QPainter painter(&tile->pixels);
    painter.setRenderHint(QPainter::TextAntialiasing);
    auto color = nshColor(key.color);
    painter.setOpacity(color.alphaF());
    color.setAlpha(255);
    painter.setPen(color);
    // Drawing one existing glyph preserves Qt's color emoji as well as
    // monochrome outlines. The font never leaves the typesetting thread.
    QGlyphRun run;
    run.setRawFont(font);
    run.setRawData(&key.glyph, &phase, 1);
    painter.drawGlyphRun(-QPointF(tile->origin), run);
    return tile;
}

struct PositionedGlyph {
    std::shared_ptr<const GlyphTile> tile;
    QRectF rect;
};
}

struct GlyphCache {
    std::shared_ptr<const GlyphTile> get(const GlyphKey &key, QRawFont &scaledFont) {
        if (const auto *entry = tiles.object(key))
            return *entry;
        // setPixelSize clones the font engine. Keep the shaping font in
        // the key so other layouts can find the same glyph at this scale.
        if (!scaledFont.isValid()) {
            scaledFont = key.font;
            scaledFont.setPixelSize(key.font.pixelSize() * key.scale);
        }
        auto tile = rasterize(key, scaledFont);
        // Charge empty glyphs and retain a bound on the number of cache entries.
        const auto cost = 128 + (tile ? tile->pixels.sizeInBytes() : 0);
        if (cost <= glyphBudget)
            tiles.insert(key, new std::shared_ptr<const GlyphTile>(tile), cost);
        return tile;
    }

    QCache<GlyphKey, std::shared_ptr<const GlyphTile>> tiles{glyphBudget};
};

struct PositionedText {
    std::vector<PositionedGlyph> glyphs;
};

struct TextPaint {
    std::shared_ptr<const PositionedText> text;
};

GlyphCache *nsh_qt_new_glyph_cache() {
    return new GlyphCache;
}

void nsh_qt_drop_glyph_cache(GlyphCache *cache) {
    delete cache;
}

TextPaint *nsh_qt_layout_text(PreparedText *prepared, GlyphCache *cache, float width, float scale) {
    prepared->lines(width);
    auto text = std::make_shared<PositionedText>();
    const auto flags = QTextLayout::RetrieveGlyphIndexes | QTextLayout::RetrieveGlyphPositions
        | QTextLayout::RetrieveStringIndexes;
    for (const auto &run : prepared->layout.glyphRuns(-1, -1, flags)) {
        const auto font = run.rawFont();
        if (!font.isValid())
            continue;
        QRawFont scaledFont;
        const auto ids = run.glyphIndexes();
        const auto positions = run.positions();
        const auto indexes = run.stringIndexes();
        for (qsizetype i = 0; i < ids.size(); ++i) {
            const auto color = prepared->colorAt(indexes.value(i));
            if (!(color & 0xff))
                continue;
            const QPointF position = positions[i] * scale;
            const QPoint anchor(qFloor(position.x()), qFloor(position.y()));
            const QPointF fraction = (position - anchor) * phases;
            const int dx = qRound(fraction.x());
            const int dy = qRound(fraction.y());
            const unsigned phase = (dy % phases) * phases + dx % phases;
            auto tile = cache->get({font, ids[i], color, phase, scale}, scaledFont);
            if (!tile)
                continue;
            const QPointF origin = anchor + QPoint(dx / phases, dy / phases) + tile->origin;
            const QRectF rect(origin / scale, QSizeF(tile->pixels.size()) / scale);
            text->glyphs.push_back({std::move(tile), rect});
        }
    }
    return new TextPaint{std::move(text)};
}

void nsh_qt_drop_text_paint(TextPaint *paint) {
    delete paint;
}

namespace {
class TextNode : public QSGTransformNode {
public:
    ~TextNode() override {
        clearGlyphs();
    }

    void setText(const std::shared_ptr<const PositionedText> &next, QQuickWindow &window) {
        if (next == text)
            return;
        clearGlyphs();
        decltype(textures) previous;
        previous.swap(textures);
        for (const auto &glyph : next->glyphs) {
            const auto &pixels = glyph.tile->pixels;
            const auto key = pixels.cacheKey();
            auto [entry, inserted] = textures.try_emplace(key);
            if (inserted) {
                if (auto old = previous.extract(key); old)
                    entry->second = std::move(old.mapped());
                else
                    entry->second.reset(window.createTextureFromImage(pixels, QQuickWindow::TextureCanUseAtlas));
            }
            if (!entry->second)
                continue;
            auto *node = window.createImageNode();
            node->setTexture(entry->second.get());
            node->setRect(glyph.rect);
            node->setFiltering(QSGTexture::Linear);
            appendChildNode(node);
        }
        text = next;
    }

private:
    void clearGlyphs() {
        // Child nodes borrow these textures and must be destroyed first.
        while (auto *child = firstChild()) {
            removeChildNode(child);
            delete child;
        }
    }

    std::shared_ptr<const PositionedText> text;
    std::unordered_map<qint64, std::unique_ptr<QSGTexture>> textures;
};
}

void NshTextItem::setContent(const TextPaint *content, QPointF origin) {
    const auto next = content ? content->text : nullptr;
    if (text == next && offset == origin)
        return;
    text = next;
    offset = origin;
    setFlag(ItemHasContents, text && !text->glyphs.empty());
    update();
}

QSGNode *NshTextItem::updatePaintNode(QSGNode *oldNode, UpdatePaintNodeData *) {
    auto *node = static_cast<TextNode *>(oldNode);
    if (!text || text->glyphs.empty()) {
        delete node;
        return nullptr;
    }
    if (!node)
        node = new TextNode;
    node->setText(text, *window());
    QMatrix4x4 matrix;
    matrix.translate(offset.x(), offset.y());
    node->setMatrix(matrix);
    return node;
}
