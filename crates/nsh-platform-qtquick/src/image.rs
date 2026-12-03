//! Image decoding on the process's shared loader, and what one view shows.

use std::sync::{Arc, LazyLock};

use nsh_core::{
    EventKind, EventPayload, ImageData, ImageSource, NodeId, ResizeMode,
    geometry::{DevicePixels, Points, Size},
    image::{
        Decoded, Frames, Images, Lease, Natural, Request, Want,
        loader::{Context, Priority, Ticket},
    },
};

/// Straight (not premultiplied) RGBA pixels.
pub(crate) struct Pixels {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) rgba: Vec<u8>,
}

/// A decoded picture, shared by the views that show it.
#[derive(Clone)]
pub(crate) struct Picture(Arc<Pixels>);

impl Picture {
    pub(crate) fn pixels(&self) -> &Pixels {
        &self.0
    }
}

fn images() -> &'static Images<Picture> {
    static IMAGES: LazyLock<Images<Picture>> = LazyLock::new(|| {
        Images::new(
            nsh_core::image::budget(),
            |bytes: &ImageData, target: &nsh_core::image::Target| {
                let (picture, natural) = decode(bytes, target)?;
                let cost = picture.pixels().rgba.len();
                Ok((picture, natural, cost))
            },
        )
    });
    &IMAGES
}

/// Decodes `bytes` at `target` (any thread): a decoder's own pixels, an
/// SVG through the shared rasterizer, other formats with the `image` crate.
pub(crate) fn decode(
    bytes: &ImageData,
    target: &nsh_core::image::Target,
) -> Result<(Picture, Natural), String> {
    if let Some((width, height, rgba)) = bytes.rgba() {
        if rgba.len() != width as usize * height as usize * 4 {
            return Err("RGBA of the wrong size".into());
        }
        return Ok((
            Picture(Arc::new(Pixels {
                width,
                height,
                rgba: rgba.to_vec(),
            })),
            Natural::Pixels(width, height),
        ));
    }
    #[cfg(feature = "svg")]
    if nsh_core::svg::sniff(bytes) {
        let raster =
            nsh_core::svg::rasterize(bytes, target.longest.max(1)).map_err(|e| e.to_string())?;
        return Ok((
            Picture(Arc::new(Pixels {
                width: raster.width,
                height: raster.height,
                rgba: straight(&raster.pixels),
            })),
            Natural::Vector(raster.size),
        ));
    }
    let image = image::load_from_memory(bytes).map_err(|e| e.to_string())?;
    let (width, height) = (image.width(), image.height());
    let longest = target.longest;
    let image = if longest > 0 && longest < width.max(height) {
        let scale = f64::from(longest) / f64::from(width.max(height));
        let side = |n: u32| ((f64::from(n) * scale).round() as u32).max(1);
        image.thumbnail(side(width), side(height))
    } else {
        image
    };
    let image = image.into_rgba8();
    let (w, h) = image.dimensions();
    Ok((
        Picture(Arc::new(Pixels {
            width: w,
            height: h,
            rgba: image.into_raw(),
        })),
        Natural::Pixels(width, height),
    ))
}

/// The SVG rasterizer's premultiplied RGBA to straight.
#[cfg(feature = "svg")]
fn straight(rgba: &[u8]) -> Vec<u8> {
    let mut out = rgba.to_vec();
    for pixel in out.as_chunks_mut::<4>().0 {
        let a = u32::from(pixel[3]);
        if a != 0 && a != 255 {
            for c in &mut pixel[..3] {
                *c = (u32::from(*c) * 255 / a).min(255) as u8;
            }
        }
    }
    out
}

/// A load's result, as the GUI thread gets it.
pub(crate) struct Loaded {
    pub(crate) id: NodeId,
    pub(crate) generation: u64,
    pub(crate) placeholder: bool,
    pub(crate) result: Result<(Picture, Lease), String>,
}

/// What one image view shows.
#[derive(Default)]
pub(crate) struct ImageState {
    source: Option<ImageSource>,
    placeholder: Option<ImageSource>,
    mode: ResizeMode,
    position: nsh_core::ObjectPosition,
    size: Size<Points>,
    scale: f32,
    generation: u64,
    placeholder_generation: u64,
    pub(crate) events: nsh_core::EventMask,
    pub(crate) id: NodeId,
    pub(crate) ticket: Option<Ticket>,
    pub(crate) placeholder_ticket: Option<Ticket>,
    picture: Option<Picture>,
    placeholder_picture: Option<Picture>,
    lease: Option<Lease>,
    placeholder_lease: Option<Lease>,
}

impl ImageState {
    pub(crate) fn has_source(&self) -> bool {
        self.source.is_some()
    }

    /// The view's source or fit changed: the picture loads again, unless
    /// only its place or size did.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn mount(
        &mut self,
        id: NodeId,
        source: Option<ImageSource>,
        placeholder: Option<ImageSource>,
        mode: ResizeMode,
        position: nsh_core::ObjectPosition,
        size: Size<Points>,
        scale: f32,
    ) {
        if source != self.source || mode != self.mode {
            self.picture = None;
            self.lease = None;
            self.generation += 1;
        }
        if placeholder != self.placeholder {
            self.placeholder_picture = None;
            self.placeholder_lease = None;
            self.placeholder_generation += 1;
        }
        self.source = source;
        self.placeholder = placeholder;
        self.mode = mode;
        self.position = position;
        self.id = id;
        self.size = size;
        self.scale = scale;
    }

    /// The frame or display scale changed: the next request decodes for
    /// the new size.
    pub(crate) fn resize(&mut self, size: Size<Points>, scale: f32) {
        if self.size == size && self.scale == scale {
            return;
        }
        self.size = size;
        self.scale = scale;
        self.generation += 1;
        self.placeholder_generation += 1;
        self.ticket = None;
        self.placeholder_ticket = None;
    }

    /// The picture shown and where the fit puts it in the view.
    pub(crate) fn shown(&self) -> Option<(Picture, nsh_core::geometry::Bounds<Points>)> {
        let picture = self
            .picture
            .clone()
            .or_else(|| self.placeholder_picture.clone())?;
        let natural = match picture_natural(&picture) {
            Natural::Pixels(w, h) => Size::new(Points(w as f32), Points(h as f32)),
            Natural::Vector(points) => points,
        };
        let bounds = self.mode.fit(natural, self.size, self.position);
        Some((picture, bounds))
    }

    /// The placeholder's request, shown until the real picture arrives.
    pub(crate) fn placeholder_request(&self, context: &Context) -> Option<(Request, u64)> {
        let source = self.placeholder.as_ref()?;
        Some((
            self.request_for(source, context)?,
            self.placeholder_generation,
        ))
    }

    /// The image's request at its size, once per mount and size.
    pub(crate) fn request(&self, context: &Context) -> Option<(Request, u64)> {
        let source = self.source.as_ref()?;
        Some((self.request_for(source, context)?, self.generation))
    }

    fn request_for(&self, source: &ImageSource, context: &Context) -> Option<Request> {
        let Some(location) = context.locate(source) else {
            log::warn!("image source cannot be loaded: {}", source.uri);
            return None;
        };
        Some(Request {
            location,
            context: context.clone(),
            declared: source.size,
            want: Want {
                size: self.size,
                scale: self.scale,
                mode: self.mode,
            },
            frames: Frames::All,
            priority: Priority::Visible,
            progress: None,
        })
    }

    /// The shown picture's own size, for `onLoad`.
    pub(crate) fn natural(&self) -> Natural {
        self.picture
            .as_ref()
            .map_or(Natural::Pixels(0, 0), picture_natural)
    }

    /// Takes the picture, unless the view was remounted or resized since
    /// it was asked for.
    pub(crate) fn accept(&mut self, generation: u64, picture: Picture, lease: Lease) -> bool {
        if generation != self.generation {
            return false;
        }
        self.picture = Some(picture);
        self.lease = Some(lease);
        true
    }

    pub(crate) fn accept_placeholder(
        &mut self,
        generation: u64,
        picture: Picture,
        lease: Lease,
    ) -> bool {
        if generation != self.placeholder_generation {
            return false;
        }
        self.placeholder_picture = Some(picture);
        self.placeholder_lease = Some(lease);
        true
    }

    /// The events a load reports when its picture is shown.
    pub(crate) fn report(&self, result: Result<Natural, &str>) -> Vec<(EventKind, EventPayload)> {
        let events = self.events;
        let mut out = Vec::new();
        match result {
            Ok(natural) if events.contains(EventKind::Load) => {
                out.push((EventKind::Load, EventPayload::Image(reported_size(natural))))
            }
            Err(message) if events.contains(EventKind::Error) => out.push((
                EventKind::Error,
                EventPayload::Error {
                    message: message.to_owned(),
                },
            )),
            _ => {}
        }
        out
    }
}

fn picture_natural(picture: &Picture) -> Natural {
    Natural::Pixels(picture.pixels().width, picture.pixels().height)
}

/// The size `onLoad` and `Image.getSize` report: pixels, or an SVG's own
/// size in points.
fn reported_size(natural: Natural) -> Size<DevicePixels> {
    let (w, h) = match natural {
        Natural::Pixels(w, h) => (w as f32, h as f32),
        Natural::Vector(points) => (points.width.0, points.height.0),
    };
    Size::new(
        DevicePixels(w.round() as i32),
        DevicePixels(h.round() as i32),
    )
}

/// Starts a load; its result goes to `done` on a loader thread.
pub(crate) fn start(
    request: Request,
    done: impl FnOnce(Result<(Picture, Lease), String>) + Send + 'static,
) -> Ticket {
    images().load(
        request,
        Box::new(move |result: Result<(Decoded<Picture>, Lease), String>| {
            done(result.map(|(decoded, lease)| (decoded.value, lease)))
        }),
    )
}
