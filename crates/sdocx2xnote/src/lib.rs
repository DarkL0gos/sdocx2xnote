//! XNote v1 export. Keep the samples borrowed until the ZIP writer consumes them.
use sdocx::{Color, DocumentMetadata, PageElement, PageObjectContent as Content, Stroke};
use serde::{Serialize, Serializer};
mod style;
use std::{
    collections::BTreeMap,
    io::{Seek, Write},
};
use style::Style;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

#[derive(Default)]
pub struct Report {
    pub strokes: usize,
    pub images: usize,
    pub texts: usize,
    pub issues: BTreeMap<(usize, &'static str), usize>,
}

impl Report {
    fn warn(&mut self, page: usize, message: &'static str) {
        *self.issues.entry((page, message)).or_default() += 1;
    }
}

#[derive(Serialize)]
struct Manifest<'a> {
    format: &'static str,
    version: u8,
    dpi: u16,
    has_pdf: bool,
    bookmarks: [(); 0],
    pages: Vec<Page<'a>>,
    style: Style,
}

#[derive(Serialize)]
struct Page<'a> {
    width: u32,
    height: u32,
    pdf_page: Option<u32>,
    items: Vec<Item<'a>>,
    #[serde(skip_serializing_if = "Style::is_empty")]
    style: Style,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Item<'a> {
    Stroke {
        tool: &'static str,
        config: Config,
        samples: Samples<'a>,
    },
    Image {
        asset: String,
        rect: [f64; 4],
        src_w: usize,
        src_h: usize,
        angle: f64,
    },
    Text {
        pos: [f64; 2],
        width: f64,
        text: &'a str,
        rgba: [u8; 4],
        point_size: f32,
    },
}

#[derive(Serialize)]
struct Config {
    base_width: f32,
    pressure_enabled: bool,
    pressure_min_factor: f64,
    direction_strength: f64,
    rgba: [u8; 4],
    #[serde(skip_serializing_if = "Option::is_none")]
    highlighter_alpha: Option<f64>,
}

struct Samples<'a>(&'a Stroke);
impl Serialize for Samples<'_> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_seq(self.0.points.iter().enumerate().map(|(i, p)| {
            let pressure = self
                .0
                .pressures
                .get(i)
                .copied()
                .filter(|v| v.is_finite())
                .unwrap_or(1.0);
            [p.x, p.y, pressure.clamp(0., 1.)]
        }))
    }
}

fn rgba(color: Option<Color>, alpha: u8) -> [u8; 4] {
    let Color { r, g, b } = color.unwrap_or(Color { r: 0, g: 0, b: 0 });
    [r, g, b, alpha]
}

fn stroke<'a>(s: &'a Stroke, n: usize, r: &mut Report) -> Option<Item<'a>> {
    if s.points.is_empty()
        || s.points
            .iter()
            .any(|p| !p.x.is_finite() || !p.y.is_finite())
    {
        r.warn(n, "skipped invalid stroke");
        return None;
    }
    let render = s.rendering.as_ref();
    let name = render
        .and_then(|v| v.pen_name.as_deref())
        .and_then(|v| v.rsplit('.').next());
    let tool = match name {
        Some("Marker4" | "Marker2" | "Marker") => "highlighter",
        Some("FountainPen") => "calligraphy",
        Some("InkPen2" | "InkPen" | "DefaultPen") => "pen",
        _ => {
            r.warn(n, "unknown brush mapped to pen");
            "pen"
        }
    };
    let marker = tool == "highlighter";
    let alpha = render
        .and_then(|v| v.style.color_argb)
        .map(|c| (c >> 24) as u8)
        .unwrap_or(if marker { 89 } else { 255 });
    let pressure = s.pressures.len() == s.points.len() && s.pressures.iter().all(|v| v.is_finite());
    if !s.pressures.is_empty() && !pressure {
        r.warn(n, "invalid pressure channel, using constant width");
    }
    let width = if s.pen_width.is_finite() && s.pen_width > 0. {
        s.pen_width
    } else {
        r.warn(n, "missing pen width, using 2 px");
        2.
    };
    r.strokes += 1;
    Some(Item::Stroke {
        tool,
        samples: Samples(s),
        config: Config {
            base_width: width,
            pressure_enabled: pressure && !marker,
            pressure_min_factor: 0.35,
            direction_strength: if tool == "calligraphy" { 0.6 } else { 0. },
            rgba: rgba(s.color, if marker { 255 } else { alpha }),
            highlighter_alpha: marker.then_some(f64::from(alpha) / 255.),
        },
    })
}

struct Asset<'a> {
    name: String,
    data: &'a [u8],
}

fn element<'a>(
    e: &'a PageElement,
    n: usize,
    page_width: u32,
    metadata: &'a DocumentMetadata,
    assets: &mut Vec<Asset<'a>>,
    r: &mut Report,
) -> Option<Item<'a>> {
    let (b, index, angle) = match e {
        PageElement::TextBox(t) => {
            r.warn(
                n,
                "text exported with approximate layout and plain formatting",
            );
            let b = t.bbox;
            let width = b.x_max - b.x_min;
            if !b.x_min.is_finite() || !b.y_min.is_finite() || !width.is_finite() {
                r.warn(n, "skipped invalid text geometry");
                return None;
            }
            r.texts += 1;
            return Some(Item::Text {
                pos: [b.x_min, b.y_min],
                width: if width > 0. { width } else { page_width.into() },
                text: &t.text,
                rgba: rgba(t.color, 255),
                point_size: t
                    .font_size
                    .filter(|v| v.is_finite() && *v > 0.)
                    .unwrap_or(12.),
            });
        }
        PageElement::PlacedImage(i) | PageElement::FormulaImage(i) => {
            if i.crop_rect.is_some()
                || i.fill_effect_transparency != 0.
                || i.nine_patch.is_some()
                || i.border_media_id.is_some()
            {
                r.warn(n, "image crop or effects omitted");
            }
            (
                i.bbox,
                i.media_index,
                i.rotation_degrees.unwrap_or_default().to_radians(),
            )
        }
        PageElement::Image { bbox, media_index } => (*bbox, Some(*media_index), 0.),
        _ => {
            r.warn(n, "skipped unsupported page element");
            return None;
        }
    };
    let Some(media) = index.and_then(|i| metadata.media_assets.get(i)) else {
        r.warn(n, "missing image");
        return None;
    };
    let ext = match media.mime_type.as_str() {
        "image/jpeg" => "jpg",
        "image/png" => "png",
        _ => {
            r.warn(n, "skipped unsupported image format");
            return None;
        }
    };
    let Ok(size) = imagesize::blob_size(&media.data) else {
        r.warn(n, "invalid image");
        return None;
    };
    let rect = [b.x_min, b.y_min, b.x_max - b.x_min, b.y_max - b.y_min];
    if !angle.is_finite() || !rect.iter().all(|x| x.is_finite()) || rect[2] <= 0. || rect[3] <= 0. {
        r.warn(n, "skipped invalid image geometry");
        return None;
    }
    let asset = format!("assets/image-{:03}.{ext}", assets.len());
    assets.push(Asset {
        name: asset.clone(),
        data: &media.data,
    });
    r.images += 1;
    Some(Item::Image {
        asset,
        rect,
        src_w: size.width,
        src_h: size.height,
        angle,
    })
}

/// Write selected visible pages, paired with their one-based source numbers.
pub fn write<'a, W: Write + Seek>(
    out: W,
    metadata: &'a DocumentMetadata,
    pages: impl IntoIterator<Item = (usize, &'a sdocx::Page)>,
) -> Result<Report, Box<dyn std::error::Error>> {
    let mut r = Report::default();
    let mut assets = Vec::new();
    let mut manifest = Manifest {
        format: "xnote",
        version: 1,
        dpi: 150,
        has_pdf: false,
        bookmarks: [],
        pages: vec![],
        style: Style::default(),
    };
    let mut had_content = false;
    for (n, p) in pages {
        if p.width == 0 || p.height == 0 {
            return Err(format!("page {n}: invalid dimensions").into());
        }
        let style = Style::from_page(p, metadata, n, &mut r);
        let mut items = Vec::new();
        for object in p.composed_objects() {
            let mut content = &object.content;
            while let Content::Descendant(inner) = content {
                content = inner;
            }
            if matches!(content, Content::Container(_))
                || matches!(content, Content::Element(PageElement::TextBox(t)) if t.text.trim().is_empty())
            {
                continue;
            }
            had_content = true;
            let item = match content {
                Content::Stroke(s) => stroke(s, n, &mut r),
                Content::Element(e) => element(e, n, p.width, metadata, &mut assets, &mut r),
                _ => {
                    r.warn(n, "unsupported object");
                    continue;
                }
            };
            items.extend(item);
        }
        manifest.pages.push(Page {
            width: p.width,
            height: p.height,
            pdf_page: None,
            items,
            style,
        });
    }
    if manifest.pages.is_empty() {
        return Err("no pages selected".into());
    }
    if r.strokes + r.images + r.texts == 0 && had_content {
        return Err("no supported content left after conversion".into());
    }
    manifest.style = style::inherit_common_style(&mut manifest.pages);
    let mut zip = ZipWriter::new(out);
    zip.start_file(
        "manifest.json",
        SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
    )?;
    // Avoid a deflater call per JSON token on multi-million-sample notes.
    let mut buffer = std::io::BufWriter::with_capacity(64 * 1024, &mut zip);
    serde_json::to_writer(&mut buffer, &manifest)?;
    buffer.flush()?;
    drop(buffer);
    for asset in assets {
        zip.start_file(
            asset.name,
            SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
        )?;
        zip.write_all(asset.data)?;
    }
    zip.finish()?;
    Ok(r)
}
