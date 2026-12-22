use super::{Page, Report, rgba};
use sdocx::{DocumentMetadata, DocumentOrientation, PageTemplateSource};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Default, Serialize, PartialEq)]
pub(super) struct Style {
    #[serde(skip_serializing_if = "Option::is_none")]
    page_color: Option<[u8; 4]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pattern: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    spacing: Option<f64>,
}

impl Style {
    pub(super) fn is_empty(&self) -> bool {
        self == &Self::default()
    }

    pub(super) fn from_page(
        page: &sdocx::Page,
        metadata: &DocumentMetadata,
        number: usize,
        report: &mut Report,
    ) -> Self {
        let mut style = Self {
            page_color: page.background_color.map(|c| rgba(Some(c), 255)),
            pattern: Some("none"),
            spacing: None,
        };
        let Some(template) = page.template else {
            return style;
        };
        let id = template.id;
        let background = &page.background;
        if template.source != PageTemplateSource::BuiltIn
            || !(1..=9).contains(&id)
            || background.rotation.unwrap_or(0) != 0
            || background
                .template_uri
                .as_ref()
                .is_some_and(|s| !s.is_empty())
            || background.image_id.is_some_and(|i| i != u32::MAX)
        {
            report.warn(number, "unsupported background template omitted");
            return style;
        }
        style.pattern = Some(match id {
            1..=3 => "lines",
            4..=6 => {
                report.warn(
                    number,
                    "assuming square grid and estimated spacing for template 4–6",
                );
                "grid"
            }
            _ => "dots",
        });
        // Samsung uses the document's default short axis, even on resized pages.
        // Match model/page_background.rs for lines and the vertical pitch of dots.
        let (w, h) = metadata
            .default_page_dimensions
            .unwrap_or((page.width, page.height));
        let axis = match metadata.orientation() {
            Some(DocumentOrientation::Landscape) => h,
            Some(DocumentOrientation::Portrait) => w,
            _ => w.min(h),
        };
        let size = [12., 17., 28.][((id - 1) % 3) as usize];
        let pitch = size * 1.35 * f64::from(axis) / 360.;
        if !(16.0..=200.0).contains(&pitch) {
            report.warn(number, "ruling spacing clamped to XNotes range");
        }
        style.spacing = Some(pitch.clamp(16., 200.));
        style
    }
}

// Most frequent value, breaking ties in favour of the first selected page.
fn common<T: Copy + Ord>(values: impl Iterator<Item = T>) -> Option<T> {
    let mut counts = BTreeMap::new();
    for (i, value) in values.enumerate() {
        let entry = counts
            .entry(value)
            .or_insert((0usize, std::cmp::Reverse(i)));
        entry.0 += 1;
    }
    counts
        .into_iter()
        .max_by_key(|(_, rank)| *rank)
        .map(|(value, _)| value)
}

pub(super) fn inherit_common_style(pages: &mut [Page<'_>]) -> Style {
    // XNotes resolves each field independently. A page override masks subsequent
    // "all pages" edits, even when it equals the document's current value.
    let page_color = common(pages.iter().filter_map(|p| p.style.page_color));
    let pattern = common(pages.iter().filter_map(|p| p.style.pattern));
    let spacing = common(
        pages
            .iter()
            .filter(|p| p.style.pattern == pattern)
            .filter_map(|p| p.style.spacing.map(f64::to_bits)),
    )
    .map(f64::from_bits);
    for page in pages {
        let s = &mut page.style;
        if s.page_color == page_color {
            s.page_color = None;
        }
        // A different pattern cannot borrow the document's spacing.
        if s.pattern == pattern {
            s.pattern = None;
            if s.spacing == spacing {
                s.spacing = None;
            }
        }
    }
    Style {
        page_color,
        pattern,
        spacing,
    }
}
