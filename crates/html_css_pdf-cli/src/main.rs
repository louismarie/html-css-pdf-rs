#![forbid(unsafe_code)]

use clap::Parser;

#[derive(Debug, Parser)]
#[command(
    name = "html-css-pdf-rs",
    version,
    about = "Browser-free HTML/CSS Paged Media to PDF rendering engine in pure Rust."
)]
struct Cli {
    /// Print target upstream compatibility info
    #[arg(long)]
    info: bool,
}

fn main() {
    let cli = Cli::parse();
    if cli.info {
        println!("html-css-pdf-rs targeting compatibility with Chromium/Gotenberg & WeasyPrint (HTML/CSS Paged Media -> PDF)");
    } else {
        println!("html-css-pdf-rs v0.1.0 — run `cargo run -p html_css_pdf-parity -- verify` for the differential parity harness.");
    }
}
