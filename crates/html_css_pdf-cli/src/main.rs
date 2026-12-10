#![forbid(unsafe_code)]

mod server;

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use clap::{Parser, Subcommand};
use html_css_pdf_core::{
    encrypt_pdf_document, inspect_pdf, merge_and_stamp_pdfs, merge_pdfs_with_encryption,
    render_html_to_pdf, seal_pdf_document, split_pdf_with_encryption, validate_pdfa3,
    validate_pdfua, verify_pdf_seal, Attachment, BatesOptions, BatesPosition, FacturXConfig,
    FacturXProfile, FileAccess, FontCache, PageSize, PdfEncryption, PdfSealOptions,
    PdfStampOptions, RenderOptions, WatermarkOptions,
};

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
#[allow(clippy::large_enum_variant)]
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

        /// Embed a file attachment into the PDF (/Names /EmbeddedFiles + /AF, repeatable)
        #[arg(long = "attach")]
        attach: Vec<PathBuf>,

        /// MIME type for each --attach file (e.g. application/xml, text/csv; inferred if omitted)
        #[arg(long = "attach-mime")]
        attach_mime: Vec<String>,

        /// Emit ISO 19005-3 PDF/A-3b compliant output (XMP Metadata, sRGB ICC OutputIntent, /MarkInfo, /ID, 100% embedded fonts)
        #[arg(long = "pdfa3")]
        pdfa3: bool,

        /// Embed a Factur-X / ZUGFeRD Cross-Industry Invoice XML file into an ISO 19005-3 PDF/A-3b e-invoice (implies --pdfa3)
        #[arg(long = "facturx-xml")]
        facturx_xml: Option<PathBuf>,

        /// Factur-X / ZUGFeRD conformance profile: MINIMUM, BASIC WL, BASIC, EN16931, or EXTENDED (default: EN16931)
        #[arg(long = "facturx-profile")]
        facturx_profile: Option<String>,

        /// Generate hierarchical PDF /Outlines bookmarks from <h1>-<h3> headings (default: true; pass --bookmarks=false or --no-bookmarks to disable)
        #[arg(
            long = "bookmarks",
            default_value_t = true,
            num_args = 0..=1,
            default_missing_value = "true",
            action = clap::ArgAction::Set
        )]
        bookmarks: bool,

        /// Disable auto-generated PDF /Outlines bookmarks
        #[arg(long = "no-bookmarks", conflicts_with = "bookmarks")]
        no_bookmarks: bool,

        /// Local filesystem access policy for external resources: unrestricted, base-dir, or deny
        #[arg(long = "file-access")]
        file_access: Option<String>,

        /// Emit interactive ISO 32000-1 PDF /AcroForm fillable fields for HTML form controls
        #[arg(long = "interactive-forms")]
        interactive_forms: bool,

        /// Encrypt output PDF with a user password required to open/view (ISO 32000-1 128-bit RC4)
        #[arg(long = "user-password")]
        user_password: Option<String>,

        /// Encrypt output PDF with an owner password granting full unrestricted access
        #[arg(long = "owner-password")]
        owner_password: Option<String>,

        /// Restrict printing in the encrypted PDF permission flags
        #[arg(long = "no-print")]
        no_print: bool,

        /// Restrict copying/extracting text and graphics in the encrypted PDF permission flags
        #[arg(long = "no-copy")]
        no_copy: bool,

        /// Emit ISO 14289-1 (PDF/UA-1) accessible tagged PDF structure (/StructTreeRoot, /MarkInfo, /Lang, /ViewerPreferences, XMP pdfuaid:part=1)
        #[arg(long = "pdfua", alias = "tagged")]
        pdfua: bool,

        /// Embed an ISO 32000-1 SHA-256 /ByteRange tamper-evident integrity seal
        #[arg(long = "seal")]
        seal: bool,

        /// Signer/issuer name recorded in the integrity seal (/Name)
        #[arg(long = "seal-signer")]
        seal_signer: Option<String>,

        /// Reason recorded in the integrity seal (/Reason)
        #[arg(long = "seal-reason")]
        seal_reason: Option<String>,

        /// Optional rotated diagonal watermark text stamped over rendered pages
        #[arg(long = "watermark")]
        watermark: Option<String>,

        /// Diagonal watermark rotation angle in degrees (default: 45)
        #[arg(long = "angle", default_value_t = 45.0, allow_hyphen_values = true)]
        angle: f64,

        /// Watermark alpha opacity 0.0..=1.0 emitted via PDF /ExtGState (default: 0.15)
        #[arg(long = "opacity", default_value_t = 0.15)]
        opacity: f64,

        /// Watermark CSS color (e.g. "#dc2626"; default: "#dc2626")
        #[arg(long = "watermark-color", default_value = "#dc2626")]
        watermark_color: String,

        /// Optional sequential legal Bates prefix (e.g. "EXH-")
        #[arg(long = "bates-prefix")]
        bates_prefix: Option<String>,

        /// Starting Bates sequence number (default: 1)
        #[arg(long = "bates-start", default_value_t = 1)]
        bates_start: u64,

        /// Zero-padded Bates digit width (default: 6 -> 000001)
        #[arg(long = "bates-digits", default_value_t = 6)]
        bates_digits: usize,

        /// Bates stamp corner/edge placement (bottom-right, bottom-left, bottom-center, top-right, top-left, top-center)
        #[arg(long = "bates-position", default_value = "bottom-right")]
        bates_position: String,
    },

    /// Start a Gotenberg-compatible HTTP PDF microservice reusing an in-memory FontCache
    Serve {
        /// Bind host address
        #[arg(long, default_value = "127.0.0.1")]
        host: String,

        /// Bind TCP port
        #[arg(long, default_value_t = 3000)]
        port: u16,

        /// Optional TrueType (.ttf) font directory searched before system font dirs
        #[arg(long = "font-dir")]
        font_dir: Option<PathBuf>,
    },

    /// Merge multiple PDF files into a single multi-page PDF 1.7 document
    Merge {
        /// Input PDF files to merge in order
        #[arg(required = true)]
        inputs: Vec<PathBuf>,

        /// Output merged PDF path
        #[arg(short = 'o', long = "output")]
        output: PathBuf,

        /// Encrypt merged PDF with a user password required to open/view
        #[arg(long = "user-password")]
        user_password: Option<String>,

        /// Encrypt merged PDF with an owner password granting full unrestricted access
        #[arg(long = "owner-password")]
        owner_password: Option<String>,

        /// Restrict printing in the encrypted merged PDF permission flags
        #[arg(long = "no-print")]
        no_print: bool,

        /// Restrict copying/extracting text and graphics in the encrypted merged PDF permission flags
        #[arg(long = "no-copy")]
        no_copy: bool,
    },

    /// Extract selected 1-based page ranges (e.g. `1-2,4`) from a PDF into a new PDF 1.7 document
    Split {
        /// Input PDF file to split
        input: PathBuf,

        /// 1-based page range specification (e.g. `1-2,4`, `3-`, `-2`, `all`)
        #[arg(short = 'r', long = "ranges")]
        ranges: String,

        /// Output split PDF path
        #[arg(short = 'o', long = "output")]
        output: PathBuf,

        /// Encrypt split PDF with a user password required to open/view
        #[arg(long = "user-password")]
        user_password: Option<String>,

        /// Encrypt split PDF with an owner password granting full unrestricted access
        #[arg(long = "owner-password")]
        owner_password: Option<String>,

        /// Restrict printing in the encrypted split PDF permission flags
        #[arg(long = "no-print")]
        no_print: bool,

        /// Restrict copying/extracting text and graphics in the encrypted split PDF permission flags
        #[arg(long = "no-copy")]
        no_copy: bool,
    },

    /// Encrypt an existing PDF file with ISO 32000-1 128-bit RC4 password protection
    Encrypt {
        /// Input PDF file to encrypt
        input: PathBuf,

        /// Output encrypted PDF path
        #[arg(short = 'o', long = "output")]
        output: PathBuf,

        /// User password required to open/view the PDF
        #[arg(long = "user-password")]
        user_password: Option<String>,

        /// Owner password granting full unrestricted access
        #[arg(long = "owner-password")]
        owner_password: Option<String>,

        /// Restrict printing in the encrypted PDF permission flags
        #[arg(long = "no-print")]
        no_print: bool,

        /// Restrict copying/extracting text and graphics in the encrypted PDF permission flags
        #[arg(long = "no-copy")]
        no_copy: bool,
    },

    /// Structural ISO 19005-3 PDF/A-3b & Factur-X / ZUGFeRD preflight validator
    #[command(name = "validate-pdfa")]
    ValidatePdfa {
        /// Path to PDF file to validate
        file: PathBuf,

        /// Emit JSON preflight report instead of human-readable text
        #[arg(long)]
        json: bool,

        /// Require a valid embedded Factur-X / ZUGFeRD CII XML e-invoice payload
        #[arg(long = "require-facturx")]
        require_facturx: bool,
    },

    /// Structural ISO 14289-1 (PDF/UA-1) accessibility preflight validator
    #[command(name = "validate-pdfua")]
    ValidatePdfua {
        /// Path to PDF file to validate
        file: PathBuf,

        /// Emit JSON preflight report instead of human-readable text
        #[arg(long)]
        json: bool,
    },

    /// Embed a deterministic ISO 32000-1 SHA-256 /ByteRange tamper-evident integrity seal into a PDF
    Seal {
        /// Input PDF file to seal
        input: PathBuf,

        /// Output sealed PDF path
        #[arg(short = 'o', long = "output")]
        output: PathBuf,

        /// Signer/issuer name written to /Name
        #[arg(long = "signer")]
        signer: Option<String>,

        /// Purpose written to /Reason
        #[arg(long = "reason")]
        reason: Option<String>,

        /// Optional location written to /Location
        #[arg(long = "location")]
        location: Option<String>,
    },

    /// Verify an ISO 32000-1 SHA-256 /ByteRange tamper-evident PDF integrity seal
    #[command(name = "verify-seal")]
    VerifySeal {
        /// Path to PDF file to verify
        file: PathBuf,

        /// Emit JSON verification report instead of human-readable text
        #[arg(long)]
        json: bool,
    },

    /// Stamp one or more PDFs with a rotated diagonal watermark (/ExtGState opacity) and/or sequential legal Bates numbering
    Stamp {
        /// Input PDF file(s) to stamp (multiple PDFs are merged in order before continuous Bates stamping)
        #[arg(required = true)]
        inputs: Vec<PathBuf>,

        /// Output stamped PDF path
        #[arg(short = 'o', long = "output")]
        output: PathBuf,

        /// Diagonal watermark text (e.g. "CONFIDENTIAL")
        #[arg(long = "watermark")]
        watermark: Option<String>,

        /// Counter-clockwise watermark rotation angle in degrees (default: 45)
        #[arg(long = "angle", default_value_t = 45.0, allow_hyphen_values = true)]
        angle: f64,

        /// Watermark alpha opacity 0.0..=1.0 via PDF /ExtGState /ca /CA (default: 0.15)
        #[arg(long = "opacity", default_value_t = 0.15)]
        opacity: f64,

        /// Watermark CSS color (default: "#dc2626")
        #[arg(long = "color", default_value = "#dc2626")]
        color: String,

        /// Optional explicit watermark font size in pt (auto-scales to page diagonal when omitted)
        #[arg(long = "watermark-size")]
        watermark_size: Option<f64>,

        /// Place watermark behind existing page content instead of overlaying on top
        #[arg(long = "underlay")]
        underlay: bool,

        /// Sequential legal Bates prefix (e.g. "EXH-")
        #[arg(long = "bates-prefix")]
        bates_prefix: Option<String>,

        /// Optional sequential legal Bates suffix
        #[arg(long = "bates-suffix", default_value = "")]
        bates_suffix: String,

        /// Starting Bates sequence number (enables Bates numbering if explicitly provided)
        #[arg(long = "bates-start")]
        bates_start: Option<u64>,

        /// Zero-padded Bates digit width (1..=16, default: 6 -> 000001)
        #[arg(long = "bates-digits", default_value_t = 6)]
        bates_digits: usize,

        /// Bates placement: bottom-right, bottom-left, bottom-center, top-right, top-left, top-center
        #[arg(
            long = "position",
            alias = "bates-position",
            default_value = "bottom-right"
        )]
        position: String,

        /// Bates font size in pt (default: 9.5)
        #[arg(long = "bates-size", default_value_t = 9.5)]
        bates_size: f64,

        /// Bates edge margin inset in pt (default: 18)
        #[arg(long = "bates-margin", default_value_t = 18.0)]
        bates_margin: f64,

        /// Bates CSS color (default: "#111827")
        #[arg(long = "bates-color", default_value = "#111827")]
        bates_color: String,

        /// Bates opacity 0.0..=1.0 (default: 1.0)
        #[arg(long = "bates-opacity", default_value_t = 1.0)]
        bates_opacity: f64,

        /// Optional 1-based page range filter (e.g. "1-3,5")
        #[arg(long = "pages")]
        pages: Option<String>,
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

fn infer_mime_type(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("xml") => "application/xml",
        Some("csv") => "text/csv",
        Some("json") => "application/json",
        Some("txt") => "text/plain",
        Some("pdf") => "application/pdf",
        _ => "application/octet-stream",
    }
}

fn load_attachments(paths: &[PathBuf], mimes: &[String]) -> Result<Vec<Attachment>, String> {
    let mut out = Vec::with_capacity(paths.len());
    for (idx, path) in paths.iter().enumerate() {
        let data = fs::read(path)
            .map_err(|e| format!("failed to read attachment {}: {e}", path.display()))?;
        let filename = path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("invalid attachment filename: {}", path.display()))?
            .to_string();
        let mime_type = mimes
            .get(idx)
            .filter(|m| !m.trim().is_empty())
            .cloned()
            .unwrap_or_else(|| infer_mime_type(path).to_string());
        out.push(Attachment {
            filename,
            mime_type,
            description: None,
            data,
            relationship: None,
        });
    }
    Ok(out)
}

fn build_encryption(
    user_password: Option<String>,
    owner_password: Option<String>,
    no_print: bool,
    no_copy: bool,
) -> Option<PdfEncryption> {
    if user_password.is_none() && owner_password.is_none() && !no_print && !no_copy {
        return None;
    }
    Some(PdfEncryption {
        user_password: user_password.unwrap_or_default(),
        owner_password,
        allow_print: !no_print,
        allow_copy: !no_copy,
    })
}

fn load_facturx(
    xml_path: Option<&Path>,
    profile_str: Option<&str>,
) -> Result<Option<FacturXConfig>, String> {
    let profile_opt = match profile_str {
        Some(raw) => Some(FacturXProfile::parse(raw).ok_or_else(|| {
            format!(
                "unsupported --facturx-profile '{raw}' (expected MINIMUM, BASIC WL, BASIC, EN16931, or EXTENDED)"
            )
        })?),
        None => None,
    };
    let Some(path) = xml_path else {
        if profile_opt.is_some() {
            return Err("--facturx-profile requires --facturx-xml <file>".to_string());
        }
        return Ok(None);
    };
    let xml_bytes = fs::read(path)
        .map_err(|e| format!("failed to read Factur-X XML {}: {e}", path.display()))?;
    let profile = profile_opt
        .or_else(|| {
            std::str::from_utf8(&xml_bytes)
                .ok()
                .and_then(FacturXProfile::detect_from_xml)
        })
        .unwrap_or(FacturXProfile::En16931);
    let cfg = FacturXConfig::new(xml_bytes, profile);
    cfg.validate().map_err(|e| e.to_string())?;
    Ok(Some(cfg))
}

#[allow(clippy::too_many_arguments)]
fn build_options(
    page_size: Option<&str>,
    landscape: bool,
    margin: Option<&str>,
    font_dir: Option<PathBuf>,
    base_dir: Option<PathBuf>,
    attachments: Vec<Attachment>,
    pdfa3: bool,
    bookmarks: bool,
    file_access: Option<&str>,
    interactive_forms: bool,
    encryption: Option<PdfEncryption>,
    facturx: Option<FacturXConfig>,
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

    if let Some(fa_str) = file_access {
        opts.file_access = FileAccess::parse(fa_str).ok_or_else(|| {
            format!(
                "unsupported --file-access '{fa_str}' (expected unrestricted, base-dir, or deny)"
            )
        })?;
    }

    opts.font_dir = font_dir;
    opts.base_dir = base_dir;
    opts.attachments = attachments;
    opts.pdfa3 = pdfa3 || facturx.is_some();
    opts.bookmarks = bookmarks;
    opts.interactive_forms = interactive_forms;
    opts.encryption = encryption;
    opts.facturx = facturx;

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
            attach,
            attach_mime,
            pdfa3,
            facturx_xml,
            facturx_profile,
            bookmarks,
            no_bookmarks,
            file_access,
            interactive_forms,
            user_password,
            owner_password,
            no_print,
            no_copy,
            pdfua,
            seal,
            seal_signer,
            seal_reason,
            watermark,
            angle,
            opacity,
            watermark_color,
            bates_prefix,
            bates_start,
            bates_digits,
            bates_position,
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

            let attachments = load_attachments(&attach, &attach_mime)?;
            let facturx = load_facturx(facturx_xml.as_deref(), facturx_profile.as_deref())?;
            let encryption = build_encryption(user_password, owner_password, no_print, no_copy);
            let mut opts = build_options(
                page_size.as_deref(),
                landscape,
                margin.as_deref(),
                font_dir,
                base_dir,
                attachments,
                pdfa3,
                bookmarks && !no_bookmarks,
                file_access.as_deref(),
                interactive_forms,
                encryption,
                facturx,
            )?;
            opts.pdfua = pdfua;
            if seal || seal_signer.is_some() || seal_reason.is_some() {
                let mut s = PdfSealOptions::default();
                if let Some(signer) = seal_signer.filter(|v| !v.trim().is_empty()) {
                    s.signer = signer;
                }
                if let Some(reason) = seal_reason.filter(|v| !v.trim().is_empty()) {
                    s.reason = reason;
                }
                opts.seal = Some(s);
            }
            let wm_opt = watermark
                .filter(|v| !v.trim().is_empty())
                .map(|text| WatermarkOptions {
                    text,
                    angle_deg: angle,
                    opacity,
                    color: watermark_color,
                    font_size_pt: None,
                    underlay: false,
                });
            let bates_opt = if let Some(prefix) = bates_prefix {
                let pos = BatesPosition::parse(&bates_position).ok_or_else(|| {
                    format!(
                        "invalid --bates-position '{bates_position}' (expected bottom-right, bottom-left, bottom-center, top-right, top-left, or top-center)"
                    )
                })?;
                Some(BatesOptions {
                    prefix,
                    start: bates_start,
                    digits: bates_digits,
                    position: pos,
                    ..BatesOptions::default()
                })
            } else {
                None
            };
            if wm_opt.is_some() || bates_opt.is_some() {
                opts.stamp = Some(PdfStampOptions {
                    watermark: wm_opt,
                    bates: bates_opt,
                    pages: None,
                });
            }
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
        Some(Command::Serve {
            host,
            port,
            font_dir,
        }) => {
            let cache = match font_dir {
                Some(dir) => Arc::new(FontCache::with_font_dir(&dir)),
                None => Arc::new(FontCache::new()),
            };
            let warmup = Arc::clone(&cache);
            let bind_addr = format!("{host}:{port}");
            let handle = server::start_server(&bind_addr, cache)
                .map_err(|e| format!("failed to bind {bind_addr}: {e}"))?;
            std::thread::spawn(move || {
                warmup.preload_common();
            });
            println!(
                "html-css-pdf-rs {} listening on http://{} (GET /health, POST /render, POST /forms/chromium/convert/html, POST /forms/chromium/convert/markdown, POST /forms/pdfengines/merge, POST /forms/pdfengines/split, POST /forms/pdfengines/encrypt, POST /forms/pdfengines/stamp)",
                env!("CARGO_PKG_VERSION"),
                handle.local_addr()
            );
            handle.wait();
            Ok(())
        }
        Some(Command::Merge {
            inputs,
            output,
            user_password,
            owner_password,
            no_print,
            no_copy,
        }) => {
            let mut buffers: Vec<Vec<u8>> = Vec::with_capacity(inputs.len());
            for path in &inputs {
                let data = fs::read(path)
                    .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
                buffers.push(data);
            }
            let slices: Vec<&[u8]> = buffers.iter().map(Vec::as_slice).collect();
            let enc = build_encryption(user_password, owner_password, no_print, no_copy);
            let art =
                merge_pdfs_with_encryption(&slices, enc.as_ref()).map_err(|e| e.to_string())?;
            if let Some(parent) = output.parent() {
                if !parent.as_os_str().is_empty() {
                    fs::create_dir_all(parent)
                        .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
                }
            }
            fs::write(&output, &art.bytes)
                .map_err(|e| format!("failed to write {}: {e}", output.display()))?;
            println!(
                "Merged {} PDF(s) -> {} ({} page(s), {} bytes)",
                inputs.len(),
                output.display(),
                art.page_count,
                art.bytes.len()
            );
            Ok(())
        }
        Some(Command::Split {
            input,
            ranges,
            output,
            user_password,
            owner_password,
            no_print,
            no_copy,
        }) => {
            let data =
                fs::read(&input).map_err(|e| format!("failed to read {}: {e}", input.display()))?;
            let enc = build_encryption(user_password, owner_password, no_print, no_copy);
            let art = split_pdf_with_encryption(&data, &ranges, enc.as_ref())
                .map_err(|e| e.to_string())?;
            if let Some(parent) = output.parent() {
                if !parent.as_os_str().is_empty() {
                    fs::create_dir_all(parent)
                        .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
                }
            }
            fs::write(&output, &art.bytes)
                .map_err(|e| format!("failed to write {}: {e}", output.display()))?;
            println!(
                "Split {} (ranges '{}') -> {} ({} page(s), {} bytes)",
                input.display(),
                ranges,
                output.display(),
                art.page_count,
                art.bytes.len()
            );
            Ok(())
        }
        Some(Command::Encrypt {
            input,
            output,
            user_password,
            owner_password,
            no_print,
            no_copy,
        }) => {
            let Some(enc) = build_encryption(user_password, owner_password, no_print, no_copy)
            else {
                return Err(
                    "encrypt requires at least one of --user-password, --owner-password, --no-print, or --no-copy"
                        .to_string(),
                );
            };
            let data =
                fs::read(&input).map_err(|e| format!("failed to read {}: {e}", input.display()))?;
            let art = encrypt_pdf_document(&data, &enc).map_err(|e| e.to_string())?;
            if let Some(parent) = output.parent() {
                if !parent.as_os_str().is_empty() {
                    fs::create_dir_all(parent)
                        .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
                }
            }
            fs::write(&output, &art.bytes)
                .map_err(|e| format!("failed to write {}: {e}", output.display()))?;
            println!(
                "Encrypted {} -> {} ({} page(s), {} bytes)",
                input.display(),
                output.display(),
                art.page_count,
                art.bytes.len()
            );
            Ok(())
        }
        Some(Command::ValidatePdfa {
            file,
            json,
            require_facturx,
        }) => {
            let bytes =
                fs::read(&file).map_err(|e| format!("failed to read {}: {e}", file.display()))?;
            let mut report = validate_pdfa3(&bytes);
            if require_facturx && !report.is_facturx {
                report.valid = false;
                if !report.errors.iter().any(|e| e.contains("facturx.")) {
                    report.errors.push(
                        "[facturx.required] PDF is not a Factur-X / ZUGFeRD hybrid e-invoice"
                            .to_string(),
                    );
                }
            }
            if json {
                let text = serde_json::to_string_pretty(&report)
                    .map_err(|e| format!("failed to serialize json: {e}"))?;
                println!("{text}");
            } else {
                println!("File:       {}", file.display());
                println!(
                    "Verdict:    {}",
                    if report.valid { "VALID" } else { "INVALID" }
                );
                println!("PDF/A-3b:   {}", report.is_pdfa3b);
                println!("Factur-X:   {}", report.is_facturx);
                if let Some(ref prof) = report.facturx_profile {
                    println!("Profile:    {}", prof.xmp_conformance_level());
                }
                if let Some(ref fname) = report.embedded_filename {
                    println!("XML File:   {fname}");
                }
                if let Some(ref md5) = report.checksum_md5 {
                    println!("XML MD5:    {md5}");
                }
                if let Some(ref id) = report.invoice_id {
                    println!(
                        "Invoice:    {id} (date={}, total={} {})",
                        report.issue_date.as_deref().unwrap_or("?"),
                        report.grand_total.as_deref().unwrap_or("?"),
                        report.currency.as_deref().unwrap_or("?")
                    );
                }
                for chk in &report.checks {
                    println!(
                        "  [{}] {} — {}",
                        if chk.passed { "PASS" } else { "FAIL" },
                        chk.id,
                        chk.detail
                    );
                }
                for warn in &report.warnings {
                    println!("  [WARN] {warn}");
                }
            }
            if report.valid {
                Ok(())
            } else {
                Err(format!(
                    "PDF/A-3b validation failed with {} error(s)",
                    report.errors.len()
                ))
            }
        }
        Some(Command::ValidatePdfua { file, json }) => {
            let bytes =
                fs::read(&file).map_err(|e| format!("failed to read {}: {e}", file.display()))?;
            let report = validate_pdfua(&bytes);
            if json {
                let text = serde_json::to_string_pretty(&report)
                    .map_err(|e| format!("failed to serialize json: {e}"))?;
                println!("{text}");
            } else {
                println!("File:       {}", file.display());
                println!(
                    "Verdict:    {}",
                    if report.valid { "VALID" } else { "INVALID" }
                );
                println!("PDF/UA-1:   {}", report.is_pdfua1);
                println!("Marked:     {}", report.marked);
                println!(
                    "Lang:       {}",
                    report.lang.as_deref().unwrap_or("<missing>")
                );
                println!(
                    "DocTitle:   {} (display={})",
                    report.title.as_deref().unwrap_or("<missing>"),
                    report.display_doc_title
                );
                println!(
                    "StructTree: {} ({} element(s), {} figure(s), {} missing /Alt)",
                    report.has_struct_tree,
                    report.struct_elem_count,
                    report.figure_count,
                    report.figures_missing_alt
                );
                for chk in &report.checks {
                    let tag = if chk.passed {
                        "PASS"
                    } else if chk.severity == "warning" {
                        "WARN"
                    } else {
                        "FAIL"
                    };
                    println!("  [{tag}] {} — {}", chk.id, chk.detail);
                }
            }
            if report.valid {
                Ok(())
            } else {
                Err(format!(
                    "PDF/UA-1 validation failed with {} error(s)",
                    report.errors.len()
                ))
            }
        }
        Some(Command::Seal {
            input,
            output,
            signer,
            reason,
            location,
        }) => {
            let data =
                fs::read(&input).map_err(|e| format!("failed to read {}: {e}", input.display()))?;
            let mut sopts = PdfSealOptions::default();
            if let Some(s) = signer.filter(|v| !v.trim().is_empty()) {
                sopts.signer = s;
            }
            if let Some(r) = reason.filter(|v| !v.trim().is_empty()) {
                sopts.reason = r;
            }
            sopts.location = location.filter(|v| !v.trim().is_empty());
            let art = seal_pdf_document(&data, &sopts).map_err(|e| e.to_string())?;
            if let Some(parent) = output.parent() {
                if !parent.as_os_str().is_empty() {
                    fs::create_dir_all(parent)
                        .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
                }
            }
            fs::write(&output, &art.bytes)
                .map_err(|e| format!("failed to write {}: {e}", output.display()))?;
            let rep = verify_pdf_seal(&art.bytes);
            println!(
                "Sealed {} -> {} ({} page(s), {} bytes, SHA-256={})",
                input.display(),
                output.display(),
                art.page_count,
                art.bytes.len(),
                rep.computed_sha256.as_deref().unwrap_or("?")
            );
            Ok(())
        }
        Some(Command::VerifySeal { file, json }) => {
            let bytes =
                fs::read(&file).map_err(|e| format!("failed to read {}: {e}", file.display()))?;
            let report = verify_pdf_seal(&bytes);
            if json {
                let text = serde_json::to_string_pretty(&report)
                    .map_err(|e| format!("failed to serialize json: {e}"))?;
                println!("{text}");
            } else {
                println!("File:       {}", file.display());
                println!(
                    "Verdict:    {}",
                    if report.valid {
                        "INTACT (VALID)"
                    } else if report.tampered {
                        "TAMPERED (INVALID)"
                    } else {
                        "UNSEALED (INVALID)"
                    }
                );
                if let Some(ref signer) = report.signer {
                    println!("Signer:     {signer}");
                }
                if let Some(ref reason) = report.reason {
                    println!("Reason:     {reason}");
                }
                if let Some(br) = report.byte_range {
                    println!(
                        "ByteRange:  [{}, {}, {}, {}] ({}/{} bytes covered)",
                        br[0], br[1], br[2], br[3], report.covered_bytes, report.file_size_bytes
                    );
                }
                if let Some(ref exp) = report.expected_sha256 {
                    println!("Expected:   {exp}");
                }
                if let Some(ref got) = report.computed_sha256 {
                    println!("Computed:   {got}");
                }
                for err in &report.errors {
                    println!("  [FAIL] {err}");
                }
            }
            if report.valid {
                Ok(())
            } else {
                Err(format!(
                    "PDF integrity seal verification failed: {}",
                    report.errors.join("; ")
                ))
            }
        }
        Some(Command::Stamp {
            inputs,
            output,
            watermark,
            angle,
            opacity,
            color,
            watermark_size,
            underlay,
            bates_prefix,
            bates_suffix,
            bates_start,
            bates_digits,
            position,
            bates_size,
            bates_margin,
            bates_color,
            bates_opacity,
            pages,
        }) => {
            let wm_opt = watermark
                .filter(|v| !v.trim().is_empty())
                .map(|text| WatermarkOptions {
                    text,
                    angle_deg: angle,
                    opacity,
                    color,
                    font_size_pt: watermark_size,
                    underlay,
                });
            let enable_bates =
                bates_prefix.is_some() || !bates_suffix.is_empty() || bates_start.is_some();
            let bates_opt = if enable_bates {
                let pos = BatesPosition::parse(&position).ok_or_else(|| {
                    format!(
                        "invalid --position '{position}' (expected bottom-right, bottom-left, bottom-center, top-right, top-left, or top-center)"
                    )
                })?;
                Some(BatesOptions {
                    prefix: bates_prefix.unwrap_or_default(),
                    suffix: bates_suffix,
                    start: bates_start.unwrap_or(1),
                    digits: bates_digits,
                    position: pos,
                    font_size_pt: bates_size,
                    margin_pt: bates_margin,
                    color: bates_color,
                    opacity: bates_opacity,
                })
            } else {
                None
            };
            let stamp_opts = PdfStampOptions {
                watermark: wm_opt,
                bates: bates_opt,
                pages,
            };
            if stamp_opts.is_empty() {
                return Err(
                    "stamp requires at least --watermark <TEXT> or --bates-prefix / --bates-start"
                        .to_string(),
                );
            }
            let mut buffers: Vec<Vec<u8>> = Vec::with_capacity(inputs.len());
            for path in &inputs {
                let data = fs::read(path)
                    .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
                buffers.push(data);
            }
            let slices: Vec<&[u8]> = buffers.iter().map(Vec::as_slice).collect();
            let art =
                merge_and_stamp_pdfs(&slices, &stamp_opts, None).map_err(|e| e.to_string())?;
            if let Some(parent) = output.parent() {
                if !parent.as_os_str().is_empty() {
                    fs::create_dir_all(parent)
                        .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
                }
            }
            fs::write(&output, &art.bytes)
                .map_err(|e| format!("failed to write {}: {e}", output.display()))?;
            println!(
                "Stamped {} PDF(s) -> {} ({} page(s), {} bytes)",
                inputs.len(),
                output.display(),
                art.page_count,
                art.bytes.len()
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
                println!(
                    "Links:      {} ({} internal)",
                    info.link_count, info.internal_link_count
                );
                println!(
                    "Outlines:   {} (present={})",
                    info.outline_count, info.has_outlines
                );
                println!(
                    "AcroForm:   {} field(s) (present={})",
                    info.form_field_count, info.has_acroform
                );
                println!("Attached:   {}", info.attachment_count);
                println!("Encrypted:  {}", info.is_encrypted);
                println!(
                    "PDF/A-3b:   xmp={} icc={} id={} unembedded_fonts={}",
                    info.has_xmp_metadata,
                    info.has_output_intent,
                    info.has_trailer_id,
                    info.unembedded_font_count
                );
                if info.has_facturx {
                    println!(
                        "Factur-X:   yes (profile={})",
                        info.facturx_profile.as_deref().unwrap_or("EN 16931")
                    );
                }
                if info.is_tagged || info.has_struct_tree {
                    println!(
                        "PDF/UA-1:   tagged={} struct_tree={} xmp={} lang={}",
                        info.is_tagged,
                        info.has_struct_tree,
                        info.has_pdfua_xmp,
                        info.doc_lang.as_deref().unwrap_or("-")
                    );
                }
                if info.has_integrity_seal {
                    println!("Sealed:     yes (ISO 32000 SHA-256 /ByteRange)");
                }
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
                "html-css-pdf-rs {} — use `render <in.html> -o <out.pdf>`, `serve --port 3000`, or `inspect <file.pdf>` (pass `--help` for options).",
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
        let opts = build_options(
            Some("Letter"),
            true,
            Some("15mm"),
            None,
            None,
            Vec::new(),
            true,
            false,
            Some("base-dir"),
            true,
            None,
            None,
        );
        assert!(opts.is_ok());
        if let Ok(o) = opts {
            assert!((o.width_pt - 612.0).abs() < 0.01);
            assert!((o.height_pt - 792.0).abs() < 0.01);
            assert!(o.landscape);
            assert!(o.override_page_size);
            assert!(o.override_margins);
            assert!(o.pdfa3);
            assert!(!o.bookmarks);
            assert!(o.interactive_forms);
            assert_eq!(o.file_access, FileAccess::BaseDirOnly);
            assert!((o.margin_pt[0] - 42.5197).abs() < 0.05);
        }
    }

    #[test]
    fn rejects_invalid_page_size() {
        assert!(build_options(
            Some("TabloidExtra"),
            false,
            None,
            None,
            None,
            Vec::new(),
            false,
            true,
            None,
            false,
            None,
            None,
        )
        .is_err());
        assert!(build_options(
            None,
            false,
            Some("bad"),
            None,
            None,
            Vec::new(),
            false,
            true,
            None,
            false,
            None,
            None,
        )
        .is_err());
        assert!(build_options(
            None,
            false,
            None,
            None,
            None,
            Vec::new(),
            false,
            true,
            Some("bogus"),
            false,
            None,
            None,
        )
        .is_err());
    }
}
