#!/usr/bin/env python3
"""Compare the release CLI with weasyprint on the same local input."""

import argparse
import json
import os
import re
import shutil
import statistics
import subprocess
import tempfile
import time
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]
NAME = "html-css-pdf-rs"
REFERENCE = "weasyprint"


def inputs(root):
    shutil.copyfile(REPO / "examples/invoice.html", root / "invoice.html")
    return {
        "html-css-pdf-rs": ["render", "invoice.html", "-o", "rust.pdf"],
        "weasyprint": ["invoice.html", "reference.pdf"],
    }


def check(root, outputs):
    documents = []
    for path in ["rust.pdf", "reference.pdf"]:
        info = subprocess.check_output(["pdfinfo", path], cwd=root, text=True)
        if not re.search(r"^Pages:\s+1\s*$", info, re.M):
            raise ValueError(f"{path} should have one page")
        size = re.search(r"^Page size:\s+([\d.]+) x ([\d.]+) pts", info, re.M)
        if not size or abs(float(size[1]) - 595.28) > 1 or abs(float(size[2]) - 841.89) > 1:
            raise ValueError(f"{path} should be A4")
        text = subprocess.check_output(["pdftotext", "-layout", path, "-"], cwd=root)
        documents.append(text.decode().split())
    if documents[0] != documents[1] or "€120" not in documents[0]:
        raise ValueError("Invoice text or total differs")
    return {"pages": 1, "size": "A4", "tokens": documents[0]}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=REPO / "target/release" / NAME)
    parser.add_argument("--out", type=Path, default=REPO / "target/benchmark")
    args = parser.parse_args()
    programs = {NAME: str(args.binary.resolve()), REFERENCE: REFERENCE}
    os.environ.update(LC_ALL="C.UTF-8", LANG="C.UTF-8")
    version = subprocess.check_output([REFERENCE, "--version"], text=True).splitlines()[0]
    timings = {name: [] for name in programs}
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        commands = inputs(root)
        for trial in range(11):
            outputs = {}
            order = list(programs) if trial % 2 == 0 else list(reversed(programs))
            for name in order:
                (root / commands[name][-1]).unlink(missing_ok=True)
                command = [programs[name], *commands[name]]
                start = time.perf_counter_ns()
                outputs[name] = subprocess.check_output(command, cwd=root)
                elapsed = time.perf_counter_ns() - start
                if trial:
                    timings[name].append(elapsed)
            checked = check(root, outputs)
    result = {
        "source": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=REPO, text=True).strip(),
        "reference": version, "args": commands, "verified": checked, "warmups": 1,
        "wall_ns": timings, "median_ms": {
            name: statistics.median(values) / 1e6 for name, values in timings.items()
        },
    }
    args.out.mkdir(parents=True, exist_ok=True)
    (args.out / "comparison.json").write_text(json.dumps(result, indent=2) + "\n")
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
