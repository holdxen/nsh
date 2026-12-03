//! Qt shapes text on the engine thread. Mount batches carry positioned
//! glyphs and shared immutable tiles to the scene graph.

use std::{
    ptr::NonNull,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
};

use nsh_core::{
    AttributedText, FamilyName, Points, Size, TextAlign, TextEngine, TextLayout, font_families,
};

use crate::bridge::{self, GlyphCache, Paragraph, PreparedText, TextMeasure, TextPaint, TextRun};

pub(crate) struct QtTextEngine {
    scale: Arc<AtomicU32>,
    cache: NonNull<GlyphCache>,
}

impl QtTextEngine {
    pub(crate) fn new(scale: Arc<AtomicU32>) -> Self {
        // SAFETY: This constructor creates a cache owned by this engine thread.
        let cache = unsafe { bridge::nsh_qt_new_glyph_cache() };
        Self {
            scale,
            cache: NonNull::new(cache).expect("Qt did not allocate a glyph cache"),
        }
    }
}

impl Drop for QtTextEngine {
    fn drop(&mut self) {
        // SAFETY: The engine owns the cache and drops it on the same thread.
        unsafe { bridge::nsh_qt_drop_glyph_cache(self.cache) };
    }
}

pub(crate) struct Prepared(NonNull<PreparedText>);

impl Prepared {
    fn measure(&self, width: Option<Points>) -> TextMeasure {
        // SAFETY: The text engine only reads and lays out the prepared text
        // on the thread that created it.
        unsafe { bridge::nsh_qt_measure_text(self.0, width.map_or(-1.0, |width| width.0)) }
    }
}

impl Drop for Prepared {
    fn drop(&mut self) {
        // SAFETY: This is the sole owner of the engine-thread layout.
        unsafe { bridge::nsh_qt_drop_text(self.0) };
    }
}

pub(crate) struct Paint(NonNull<TextPaint>);

// SAFETY: The layout contains immutable, shared Qt image tiles and positions.
// The Qt text and font engines stay on the typesetting thread.
unsafe impl Send for Paint {}
// SAFETY: The GUI only reads the immutable layout to retain a shared reference.
unsafe impl Sync for Paint {}

impl Paint {
    pub(crate) fn as_ptr(&self) -> *const TextPaint {
        self.0.as_ptr()
    }
}

impl Drop for Paint {
    fn drop(&mut self) {
        // SAFETY: This wrapper is the sole owner of the native paint record.
        unsafe { bridge::nsh_qt_drop_text_paint(self.0) };
    }
}

impl TextEngine for QtTextEngine {
    type Prepared = Prepared;

    fn prepare(&self, text: &AttributedText) -> Prepared {
        let families: Vec<_> = text
            .spans
            .iter()
            .map(|span| span.style.font_family.map(|family| family.name()))
            .collect();
        let runs: Vec<_> = text
            .spans
            .iter()
            .zip(&families)
            .map(|(span, family)| {
                let style = &span.style;
                let family = match family
                    .as_deref()
                    .and_then(|family| font_families(family).next())
                {
                    Some(FamilyName::Named(name)) => name,
                    Some(FamilyName::Serif) => "serif",
                    Some(FamilyName::Monospace) => "monospace",
                    _ => "",
                };
                TextRun {
                    family: family.into(),
                    start: span.start,
                    end: span.end,
                    color: style.color.0,
                    size: style.font_size.0,
                    spacing: style.letter_spacing.0,
                    line_height: text.paragraph_strut.as_ref().unwrap_or(style).line_height.0,
                    weight: style.font_weight,
                    italic: style.italic,
                }
            })
            .collect();
        let paragraph = Paragraph {
            text: text.text.as_str().into(),
            runs: runs.as_ptr(),
            run_count: runs.len(),
            max_lines: text.max_lines,
            alignment: match text.align {
                TextAlign::Auto => {
                    if text.rtl {
                        3
                    } else {
                        0
                    }
                }
                TextAlign::Left => 1,
                TextAlign::Center => 2,
                TextAlign::Right => 3,
                TextAlign::Justify => 4,
            },
            direction: match text.writing_direction {
                None => 0,
                Some(false) => 1,
                Some(true) => 2,
            },
            no_wrap: text.no_wrap,
        };
        // SAFETY: Qt copies the paragraph and the formats during this call.
        let prepared = unsafe { bridge::nsh_qt_prepare_text(&paragraph) };
        Prepared(NonNull::new(prepared).expect("Qt did not allocate a text layout"))
    }

    fn measure(&self, prepared: &Prepared, max_width: Option<Points>) -> Size<Points> {
        let measured = prepared.measure(max_width);
        Size::new(Points(measured.width), Points(measured.height))
    }

    fn first_baseline(&self, prepared: &Prepared, width: Points) -> Option<Points> {
        let measured = prepared.measure(Some(width));
        (measured.height > 0.0).then_some(Points(measured.baseline))
    }

    fn layout(&self, prepared: &Prepared, size: Size<Points>) -> TextLayout {
        // SAFETY: The prepared layout stays on this thread. Qt transfers
        // ownership of the immutable paint record to the returned wrapper.
        let paint = unsafe {
            bridge::nsh_qt_layout_text(
                prepared.0,
                self.cache,
                size.width.0,
                f32::from_bits(self.scale.load(Ordering::Relaxed)),
            )
        };
        TextLayout(Arc::new(Paint(
            NonNull::new(paint).expect("Qt did not allocate a paint record"),
        )))
    }
}
