# ADR 0137. Kiri OCR command output

Status: accepted.

## Context

The Linux package installs `kiri-ocr`. That file was the pinned newbee-ocr
0.2.3 binary with a different name. Its stdout appended an MNN hardware line,
so `--format json` was not valid JSON. `--version` and `--help` identified
only the upstream tool. `list` showed the engine's downloadable catalog and
did not accept `--models-dir`, so it did not show the PP-OCRv6 small files
shipped in the package. The in-app recognizer already selected the JSON line
and was not failing. See [issue #236](https://github.com/yuxino/Kiri/issues/236).

## Decision

Keep the pinned upstream binary. On macOS and Linux install it beside the app
as `kiri-ocr-engine`, and run that binary from the app with the same arguments
as before. Windows continues to run `nbocr.exe` from the OCR resource directory.

`kiri-ocr` is Kiri's command wrapper:

- stdout is the recognition result for `text`, `json`, and `jsonl`
- MNN hardware diagnostics go to stderr
- `--version` and `--help` name Kiri and include the upstream engine version
- `list` reports the installed PP-OCRv6 small files, then the engine catalog
- `list` accepts `--models-dir`
- `recognize --det-model v6-small` uses those installed files when
  `--models-dir` is omitted

Without `--det-model`, the command still uses the engine's embedded PP-OCRv6
tiny model.

## Consequences

Running `kiri-ocr-engine` directly still shows the upstream name and can write
the hardware line to stdout. The public command is `kiri-ocr`.
