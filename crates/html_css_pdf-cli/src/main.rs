#![forbid(unsafe_code)]

use std::fs;
use std::io::{self, Read};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use html_css_pdf_core::{inspect_pdf, render_html_to_pdf, PageSize, RenderOptions};

#[derive(Debug, Parser)]
#[command(
    name = "html-css-pdf-rs",
    version,
    about = "Browser-free HTML/CSS Paged Media to PDF 1.7 rendering engine in pure Rust."
)]
struct Cli {
    /// Print target upstream compatibility info
    #[arg(long)]
    info: bool,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Render an HTML/CSS file (or stdin with `-`) to PDF 1.7
    Render {
        /// Path to input HTML file (or `-` to read from stdin)
        input: PathBuf,

        /// Output PDF path
        #[arg(short = 'o', long = "output")]
        output: PathBuf,

        /// Override page size (A4, Letter, Legal, A3, A5)
        #[arg(long = "page-size")]
        page_size: Option<String>,

        /// Force landscape orientation
        #[arg(long)]
        landscape: bool,

        /// Override uniform page margin (e.g. 15mm, 0.5in, 36pt)
        #[arg(long)]
        margin: Option<String>,

        /// Directory containing TrueType (.ttf) fonts to embed (searched before system font dirs)
        #[arg(long = "font-dir")]
        font_dir: Option<PathBuf>,
    },

    /// Inspect a PDF file's structure (version, MediaBox, pages, xref, vector/text ops)
    Inspect {
        /// Path to PDF file to inspect
        file: PathBuf,

        /// Emit JSON instead of human-readable text
        #[arg(long)]
        json: bool,
    },
}

fn build_options(
    page_size: Option<&str>,
    landscape: bool,
    margin: Option<&str>,
    font_dir: Option<PathBuf>,
    base_dir: Option<PathBuf>,
) -> Result<RenderOptions, String> {
    let mut opts = RenderOptions::default();

    if let Some(ps_str) = page_size {
        let ps = PageSize::parse(ps_str).ok_or_else(|| {
            format!("unsupported --page-size '{ps_str}' (expected A4, Letter, Legal, A3, or A5)")
        })?;
        let (w, h) = ps.dimensions_pt();
        opts.width_pt = w;
        opts.height_pt = h;
        opts.override_page_size = true;
    }

    if landscape {
        opts.landscape = true;
    }

    if let Some(m_str) = margin {
        let pt = RenderOptions::parse_margin_pt(m_str).map_err(|e| e.to_string())?;
        opts.margin_pt = [pt; 4];
        opts.override_margins = true;
    }

    opts.font_dir = font_dir;
    opts.base_dir = base_dir;

    Ok(opts)
}

fn run(cli: Cli) -> Result<(), String> {
    if cli.info {
        println!(
            "html-css-pdf-rs {} — pure-Rust HTML/CSS Paged Media -> PDF 1.7 engine (Chromium/Gotenberg & WeasyPrint compatible)",
            env!("CARGO_PKG_VERSION")
        );
        return Ok(());
    }

    match cli.command {
        Some(Command::Render {
            input,
            output,
            page_size,
            landscape,
            margin,
            font_dir,
        }) => {
            let (html, base_dir) = if input.as_os_str() == "-" {
                let mut buf = String::new();
                io::stdin()
                    .read_to_string(&mut buf)
                    .map_err(|e| format!("failed to read stdin: {e}"))?;
                (buf, None)
            } else {
                let h = fs::read_to_string(&input)
                    .map_err(|e| format!("failed to read {}: {e}", input.display()))?;
                let dir = input
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .map(PathBuf::from);
                (h, dir)
            };

            let opts = build_options(
                page_size.as_deref(),
                landscape,
                margin.as_deref(),
                font_dir,
                base_dir,
            )?;
            let art = render_html_to_pdf(&html, &opts).map_err(|e| e.to_string())?;

            if let Some(parent) = output.parent() {
                if !parent.as_os_str().is_empty() {
                    fs::create_dir_all(parent)
                        .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
                }
            }
            fs::write(&output, &art.bytes)
                .map_err(|e| format!("failed to write {}: {e}", output.display()))?;

            println!(
                "Rendered {} -> {} ({} page(s), {:.2}x{:.2} pt, {} bytes, {} vector ops)",
                input.display(),
                output.display(),
                art.page_count,
                art.page_width_pt,
                art.page_height_pt,
                art.bytes.len(),
                art.vector_op_count
            );
            Ok(())
        }
        Some(Command::Inspect { file, json }) => {
            let bytes =
                fs::read(&file).map_err(|e| format!("failed to read {}: {e}", file.display()))?;
            let info = inspect_pdf(&bytes).map_err(|e| e.to_string())?;
            if json {
                let text = serde_json::to_string_pretty(&info)
                    .map_err(|e| format!("failed to serialize json: {e}"))?;
                println!("{text}");
            } else {
                println!("File:       {}", file.display());
                println!("PDF:        %PDF-{}", info.version);
                println!("Size:       {} bytes", info.byte_len);
                println!("Pages:      {}", info.page_count);
                println!("xref / EOF: {} / {}", info.has_xref, info.has_eof);
                println!("Fonts:      {}", info.font_count);
                println!("Vector ops: {}", info.vector_op_count);
                println!("Text ops:   {}", info.text_op_count);
                for (i, mb) in info.media_boxes.iter().enumerate() {
                    println!(
                        "MediaBox[{}]: [{:.2} {:.2} {:.2} {:.2}] ({:.2} x {:.2} pt)",
                        i,
                        mb[0],
                        mb[1],
                        mb[2],
                        mb[3],
                        mb[2] - mb[0],
                        mb[3] - mb[1]
                    );
                }
            }
            Ok(())
        }
        None => {
            println!(
                "html-css-pdf-rs {} — use `render <in.html> -o <out.pdf>` or `inspect <file.pdf>` (pass `--help` for options).",
                env!("CARGO_PKG_VERSION")
            );
            Ok(())
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("error: {msg}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cli_render_options() {
        let opts = build_options(Some("Letter"), true, Some("15mm"), None, None);
        assert!(opts.is_ok());
        if let Ok(o) = opts {
            assert!((o.width_pt - 612.0).abs() < 0.01);
            assert!((o.height_pt - 792.0).abs() < 0.01);
            assert!(o.landscape);
            assert!(o.override_page_size);
            assert!(o.override_margins);
            assert!((o.margin_pt[0] - 42.5197).abs() < 0.05);
        }
    }

    #[test]
    fn rejects_invalid_page_size() {
        assert!(build_options(Some("TabloidExtra"), false, None, None, None).is_err());
        assert!(build_options(None, false, Some("bad"), None, None).is_err());
    }
}
