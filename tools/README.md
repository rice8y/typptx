# Development tools

Run commands from the repository root. Python tools require Python 3.11+.

## PowerPoint output checks

`check_powerpoint.py` checks PPTX structure against a fixture manifest and writes a JSON report.
Optional inputs check text layout in PDFs and table content after saving or editing in PowerPoint.

```sh
cargo run -- tests/fixtures/powerpoint/text-layout.typ --strict -o build/powerpoint-checks/input.pptx
python tools/check_powerpoint.py \
  --manifest tests/fixtures/powerpoint/text-layout.json \
  --pptx build/powerpoint-checks/input.pptx \
  --output build/powerpoint-checks/report.json
```

For PDF checks, install `tools/powerpoint-check-requirements.txt` with pip and add `--pdf PATH`.
Export the PDF locally from desktop PowerPoint; on macOS, select **Best for printing**.
The [example manifest](../tests/fixtures/powerpoint/text-layout.json) defines the objects, regions, and edits to check.

Omitted optional inputs produce `skipped` checks; `--require-office` requires complete Office evidence.
See `python tools/check_powerpoint.py --help` for saved/edited-file and baseline options.
Package checks do not validate rendering or animation playback.

## PowerPoint save and edit checks

`powerpoint_roundtrip.ps1` uses desktop PowerPoint to export PDFs, save and reopen a copy, and apply the manifest's table-cell edits.
Requires an interactive Windows desktop with PowerPoint and the required fonts installed.
Close PowerPoint first and choose an output directory that does not already exist.

```powershell
tools/powerpoint_roundtrip.ps1 -Presentation build/powerpoint-checks/input.pptx `
  -Manifest tests/fixtures/powerpoint/text-layout.json `
  -OutputDirectory build/office-run
```

The output directory contains the saved/edited PPTX files, PDFs, and `office-evidence.json` for `check_powerpoint.py`.

## Release packaging

`release.py` validates release versions, packages binaries with license notices, and generates SHA-256 checksums.
Replace `vX.Y.Z` with the version in `Cargo.toml` and `Cargo.lock`.
After building with `cargo build --release --locked`, package the binary for its target platform:

```sh
python tools/release.py check vX.Y.Z
python tools/release.py package vX.Y.Z \
  --platform macos-arm64 --binary target/release/typptx
```

Use `python tools/release.py package --help` to see supported platforms. Archives default to `build/release/`.
Once that directory contains the source ZIP and all four platform ZIPs, generate `SHA256SUMS`:

```sh
python tools/release.py checksums vX.Y.Z
```

The [release workflow](../.github/workflows/release.yml) assembles the full set of archives.

## Tests

Run the Python tool tests:

```sh
python -m unittest discover -s tools -p 'test_*.py'
```
