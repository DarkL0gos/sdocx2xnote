use clap::Parser;
use std::path::PathBuf;

#[derive(Parser)]
#[command(version, about = "Convert Samsung Notes to editable XNotes documents")]
struct Cli {
    input: PathBuf,
    /// Destination (defaults to the input with extension .xnote)
    #[arg(short, long)]
    output: Option<PathBuf>,
    /// Visible pages, starting at 1 (e.g. 1,3-5)
    #[arg(long)]
    pages: Option<String>,
    /// Reject parser warnings and reported conversion losses
    #[arg(long)]
    strict: bool,
    /// Replace an existing output
    #[arg(long)]
    force: bool,
}

fn run(cli: Cli) -> Result<(), Box<dyn std::error::Error>> {
    let output = cli
        .output
        .unwrap_or_else(|| cli.input.with_extension("xnote"));
    if output.try_exists()? {
        if output.canonicalize()? == cli.input.canonicalize()? {
            return Err("output would overwrite input".into());
        }
        if !cli.force {
            return Err(format!("{} already exists (use --force)", output.display()).into());
        }
    }
    let parsed = sdocx::parse_detailed(&cli.input)?;
    for d in &parsed.report.diagnostics {
        eprintln!("warning [{:?}]: {}", d.code, d.message);
    }
    let warnings = parsed.report.diagnostics.len();
    let doc = parsed.into_document();
    let layout = sdocx::layout_document(&doc);
    let indices = match cli.pages {
        Some(s) => sdocx::parse_page_selection(&s, layout.pages.len())?,
        None => (0..layout.pages.len()).collect(),
    };
    let pages = indices.iter().map(|&i| (i + 1, &layout.pages[i].page));
    let mut tmp = tempfile::NamedTempFile::new_in(output.parent().unwrap())?;
    let report = sdocx2xnote::write(tmp.as_file_mut(), &doc.metadata, pages)?;
    for ((page, issue), count) in &report.issues {
        eprintln!("warning: page {page}: {issue} ({count})");
    }
    if cli.strict && (warnings > 0 || !report.issues.is_empty()) {
        return Err("strict conversion rejected warnings".into());
    }
    if cli.force {
        tmp.persist(&output)?;
    } else {
        tmp.persist_noclobber(&output)?;
    }
    eprintln!(
        "{}: {} pages, {} strokes, {} images, {} text boxes",
        output.display(),
        indices.len(),
        report.strokes,
        report.images,
        report.texts
    );
    Ok(())
}

fn main() -> std::process::ExitCode {
    match run(Cli::parse()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}
