    # html-css-pdf-rs

    > **Independent clean-room Rust reimplementation targeting compatibility with Chromium/Gotenberg & WeasyPrint (HTML/CSS Paged Media -> PDF).**
    > Not affiliated with or endorsed by the upstream project or trademark holders.

    Browser-free HTML/CSS Paged Media to PDF rendering engine in pure Rust.
    **Why:** SaaS backends run 500 MB-1 GB Chromium/Gotenberg containers or slow Python WeasyPrint workers just to render invoices and reports to PDF.

    ---

    ## Copy-Paste Prompt to Accelerate Development (Claude Code / Codex / Gemini CLI / Antigravity / Cursor)

    Paste this prompt directly into your coding agent after cloning the repo to implement the next highest-impact feature and prove 100% parity automatically:

    ```text
    Clone and work on https://github.com/louismarie/html-css-pdf-rs.

    1. Read AGENTS.md, PARITY.md, and parity/manifest.json first.
    2. Run `./scripts/verify-parity.sh` to see the current parity score, failing/unimplemented cases, and stability checks.
    3. Pick the highest-priority unimplemented parity category from PARITY.md (or add real edge-case fixtures recorded from the upstream oracle: `chromium --headless --print-to-pdf=out.pdf input.html`).
    4. Implement the missing behavior in pure, idiomatic Rust inside `crates/html_css_pdf-core` and wire it into `crates/html_css_pdf-cli`:
       - Zero `unsafe` code, zero `.unwrap()`/`.expect()` in library code, deterministic outputs.
       - Add unit tests, proptest fuzz/property tests, and differential parity cases proving exact behavioral equivalence.
    5. Run `./scripts/verify-parity.sh` (which runs `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, the differential parity harness, and updates `PARITY.md`).
    6. Do not mark the task done until every gate passes with zero regressions. Open a PR with the before/after PARITY.md diff and benchmark numbers (`./scripts/bench.sh`).
    ```

    ---

    ## Parity & Stability Verification Harness

    Every feature in this repository is gated by a **differential parity harness** (`crates/html_css_pdf-parity`) and **property-based stability tests** (`proptest`):

    - **Oracle:** Headless Chromium / Gotenberg Docker oracle + `pdftoppm` rasterization + pixel/SSIM diff + PDF structure/text/dimension verification
    - **Modes:**
      - `cargo run -p html_css_pdf-parity -- verify` — runs the Rust engine against all recorded fixtures & invariants, regenerates `PARITY.md` and `parity/parity-report.json`.
      - `cargo run -p html_css_pdf-parity -- verify --live-oracle` — runs both the upstream oracle and the Rust binary side-by-side and diffs outputs/side-effects directly.
      - `./scripts/verify-parity.sh` — full local & CI quality gate (`fmt`, `clippy -D warnings`, unit tests, `proptest` fuzzing, parity harness).
      - `./scripts/bench.sh` — reproducible latency and peak-RSS comparison against upstream.

    ### Parity Matrix Targets

    - [ ] HTML5 parsing + CSS selector cascade, specificity, inheritance, and computed style resolution
- [ ] CSS Paged Media (`@page`, size A4/Letter, margins, landscape/portrait, running headers/footers, page counters, `break-inside: avoid`)
- [ ] Layout parity: Block, Inline, Flexbox, Table (repeating `thead`), CSS Grid, absolute/relative positioning
- [ ] Typography & assets: system/embedded TTF/OTF/WOFF2 fonts, UTF-8/accents, inline SVG, PNG/JPEG images
- [ ] PDF output validity: PDF 1.7/2.0 structure, MediaBox dimensions in pt, selectable text extraction, links, metadata
- [ ] Visual parity gate: rasterized SSIM >= 0.98 against Chromium/Gotenberg reference renders on invoice/report corpus

    See [PARITY.md](./PARITY.md) for the live auto-generated scoreboard.

    ## Workspace Layout

    ```text
    html-css-pdf-rs/
    ├── crates/
    │   ├── html_css_pdf-core/     # Pure Rust engine + unit tests + proptest fuzzing
    │   ├── html_css_pdf-cli/      # Drop-in CLI binary (`html-css-pdf-rs`)
    │   └── html_css_pdf-parity/   # Differential oracle runner, normalizers, PARITY.md generator
    ├── parity/
    │   ├── manifest.json          # Fixture registry, categories, tolerances
    │   └── fixtures/              # Real inputs & golden oracle outputs
    ├── scripts/
    │   ├── verify-parity.sh       # Complete verification gate (used by CI & agents)
    │   └── bench.sh               # Upstream vs Rust performance & RSS benchmark
    ├── AGENTS.md                  # Rules & workflow for AI coding agents
    ├── PARITY.md                  # Auto-generated parity scoreboard
    └── .github/workflows/ci.yml   # Automated CI gate
    ```

    ## Quickstart

    ```bash
    cargo test --workspace
    ./scripts/verify-parity.sh
    ```

    ## License

    [MIT](./LICENSE)
