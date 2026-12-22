use serde_json::Value;
use std::{
    fs,
    io::{Cursor, Read, Seek},
    process::Command,
};

const SOURCE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../sdocx-cli/tests/fixtures/marker2-scale.sdocx"
);

fn manifest(input: impl Read + Seek) -> Value {
    let mut zip = zip::ZipArchive::new(input).unwrap();
    serde_json::from_reader(zip.by_name("manifest.json").unwrap()).unwrap()
}

#[test]
fn editable_marker_and_safe_publication() {
    let dir = tempfile::tempdir().unwrap();
    let input = dir.path().join("заметка.sdocx");
    fs::copy(SOURCE, &input).unwrap();
    let output = input.with_extension("xnote");
    let run = |options: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_sdocx2xnote"))
            .arg(&input)
            .args(options)
            .output()
            .unwrap()
            .status
            .success()
    };
    assert!(run(&["--pages", "1"]));
    let m = manifest(fs::File::open(&output).unwrap());
    assert_eq!(m["format"], "xnote");
    assert_eq!(m["version"], 1);
    let page = &m["pages"][0];
    assert_eq!(page["width"], 1080);
    assert_eq!(page["items"].as_array().unwrap().len(), 2);
    let s = &page["items"][0];
    assert_eq!(s["kind"], "stroke");
    assert_eq!(s["tool"], "highlighter");
    assert_eq!(s["config"]["rgba"], serde_json::json!([36, 160, 216, 255]));
    assert_eq!(s["config"]["highlighter_alpha"], 128. / 255.);
    assert_eq!(s["samples"][0].as_array().unwrap().len(), 3);

    fs::write(&output, b"keep").unwrap();
    assert!(!run(&[]));
    assert!(!run(&["--force", "--strict"]));
    assert!(!run(&["--force", "--pages", "2"]));
    assert!(!run(&["--force", "-o", input.to_str().unwrap()]));
    assert_eq!(fs::read(&output).unwrap(), b"keep");
    assert!(run(&["--force"]));
    assert_eq!(manifest(fs::File::open(&output).unwrap()), m);
    assert_eq!(fs::read(input).unwrap(), fs::read(SOURCE).unwrap());
}

#[test]
fn single_point_and_blank_page() {
    let mut doc = sdocx::parse(SOURCE).unwrap();
    let page = &mut doc.pages[0];
    let mut dot = page.strokes().next().unwrap().clone();
    dot.points.truncate(1);
    dot.pressures.clear();
    page.objects = vec![dot.into()];
    let mut blank = page.clone();
    blank.objects.clear();
    let mut out = Cursor::new(Vec::new());
    let report = sdocx2xnote::write(&mut out, &doc.metadata, [(1, &*page), (2, &blank)]).unwrap();
    assert_eq!(report.strokes, 1);
    let m = manifest(out);
    assert_eq!(m["pages"][0]["items"][0]["samples"][0][2], 1.);
    assert_eq!(m["pages"][1]["items"], serde_json::json!([]));
}

#[test]
fn image_asset_uses_generated_path_and_original_bytes() {
    let mut doc = sdocx::parse(SOURCE).unwrap();
    let data = include_bytes!("../../sdocx/tests/assets/crop-quadrants.png");
    doc.metadata.media_assets = vec![sdocx::MediaAsset {
        name: "../unsafe.png".into(),
        archive_id: None,
        mime_type: "image/png".into(),
        data: data.to_vec(),
    }];
    let page = &mut doc.pages[0];
    page.objects = vec![
        sdocx::PageElement::Image {
            bbox: sdocx::BoundingBox {
                x_min: 5.,
                y_min: 10.,
                x_max: 25.,
                y_max: 40.,
            },
            media_index: 0,
        }
        .into(),
    ];
    let mut out = Cursor::new(Vec::new());
    sdocx2xnote::write(&mut out, &doc.metadata, [(1, &*page)]).unwrap();
    let m = manifest(&mut out);
    let image = &m["pages"][0]["items"][0];
    assert_eq!(image["asset"], "assets/image-000.png");
    assert_eq!(image["rect"], serde_json::json!([5., 10., 20., 30.]));
    let mut zip = zip::ZipArchive::new(out).unwrap();
    let mut bytes = vec![];
    zip.by_name(image["asset"].as_str().unwrap())
        .unwrap()
        .read_to_end(&mut bytes)
        .unwrap();
    assert_eq!(bytes, data);
}

#[test]
fn shared_paper_is_editable_and_only_differences_override_it() {
    let mut doc = sdocx::parse(SOURCE).unwrap();
    doc.metadata.default_page_dimensions = Some((2036, 1440));
    doc.metadata.orientation = Some(1);
    let mut lines = doc.pages.remove(0);
    lines.background = Default::default();
    lines.background_color = Some(sdocx::Color {
        r: 252,
        g: 252,
        b: 252,
    });
    let template = |id| {
        Some(sdocx::PageTemplate {
            id,
            source: sdocx::PageTemplateSource::BuiltIn,
        })
    };
    lines.template = template(1);
    let mut grid = lines.clone();
    grid.template = template(4);
    let mut wide = lines.clone();
    wide.template = template(2);
    let mut dots = lines.clone();
    dots.template = template(9);
    dots.background_color = Some(sdocx::Color { r: 1, g: 2, b: 3 });
    let mut plain = lines.clone();
    plain.template = None;
    let mut out = Cursor::new(Vec::new());
    let pages = [&grid, &lines, &lines, &wide, &dots, &plain];
    sdocx2xnote::write(
        &mut out,
        &doc.metadata,
        pages.into_iter().enumerate().map(|(i, p)| (i + 1, p)),
    )
    .unwrap();
    let m = manifest(out);
    assert_eq!(m["style"]["pattern"], "lines");
    assert_eq!(
        m["style"]["page_color"],
        serde_json::json!([252, 252, 252, 255])
    );
    assert!((m["style"]["spacing"].as_f64().unwrap() - 64.8).abs() < 0.001);
    let p = &m["pages"];
    assert_eq!(p[0]["style"]["pattern"], "grid");
    assert_eq!(p[0]["style"]["spacing"], m["style"]["spacing"]);
    assert!(p[0]["style"].get("page_color").is_none());
    assert!(p[1].get("style").is_none() && p[2].get("style").is_none());
    assert!(p[3]["style"].get("pattern").is_none());
    assert!((p[3]["style"]["spacing"].as_f64().unwrap() - 91.8).abs() < 0.001);
    assert_eq!(p[4]["style"]["pattern"], "dots");
    assert_eq!(
        p[4]["style"]["page_color"],
        serde_json::json!([1, 2, 3, 255])
    );
    assert_eq!(p[5]["style"], serde_json::json!({"pattern":"none"}));
}
