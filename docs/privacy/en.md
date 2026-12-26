# Privacy

Kiri is local-first. Screenshots, recordings, annotations, OCR results, and the
capture library stay on the device unless the user exports them or explicitly
sends an OCR selection or a Text History source image to a configured remote
provider. Kiri has no account system, analytics, advertising, or telemetry.

## Library storage

Kiri keeps one managed library in the operating-system application-data
location by default. Settings can copy it to another local directory or
external disk and switch to that copy; the previous copy is retained. The
selected location contains the library index, captures, and editable screenshot
and video projects.

If a completed recording cannot be imported into the active library, Kiri
keeps it in a local recovery area until a later import succeeds.

## Editable screenshot projects

**Copy without saving** puts the finished image on the system clipboard.
Kiri skips the library, editable project and OCR index for that capture.
Your operating system or a clipboard manager may keep a copy.

For annotated screenshots saved to the library, Kiri keeps the
shareable flattened screenshot together with a clean source image and a small
annotation document. The clean source can still contain pixels hidden by
mosaic, text backgrounds, or shapes in the flattened result. These project
files stay in Kiri's active library, are never uploaded by the editing feature,
and remain recoverable when the screenshot is moved to Trash.
They are removed when that screenshot is permanently deleted. Older flattened
screenshots do not contain reconstructable annotation data; starting a new edit
uses the current flattened image as its source.

## Editable video projects

Video edits save automatically as a local project alongside the original clip.
Projects contain cut points, speed settings, timed effects, annotation text and
embedded image stickers. They do not overwrite the original video, which can
still contain information hidden by masks in an exported copy. Projects are
never uploaded by the editing feature. They move with the managed library,
remain recoverable in Trash, and are removed when their source asset is
permanently deleted. Exported MP4 copies are separate flattened videos.

## Local media processing

Kiri records, merges paused segments, generates video thumbnails, and converts
MP4 files to GIF with operating-system media frameworks. macOS uses
AVFoundation and ImageIO; Windows uses Media Foundation and Windows imaging
components; Linux uses system-installed GStreamer plugins. Kiri does not
download or execute FFmpeg or another third-party media binary. Screenshots,
recordings, filenames, library metadata, credentials, and media bytes remain on
the device during these operations.

Linux video playback uses a temporary HTTP endpoint bound only to
`127.0.0.1`, with a random port and a random token renewed on each application
start. This lets WebKitGTK play local library videos without an external server.
It serves only those video bytes to the local player, exposes no general file or
application API, and stops when Kiri exits. It does not send media or metadata to
another device or website.

## Keystroke display

Keystroke display starts off for every recording. While a recording with this option on is
running, Kiri listens for key presses and shows the pressed key combination in
an on-screen overlay inside the recording region. The overlay is part of the
recording, so the keys you press appear in the saved video. Kiri's own pause
and stop shortcuts are not shown. Key labels are formatted in memory for the
overlay only: they are never written to the library, logs, or configuration,
and never sent over the network. The key monitor is removed when the recording
ends or is cancelled. On macOS this needs the Input Monitoring permission.

## Update checks when opening Kiri

On macOS and installed Windows builds, opening the main panel checks for
updates. Successful checks are cached for six hours in the running app; failed
checks may retry on another panel activation after five minutes. There is no
periodic background timer. Settings also offers **Check for Updates**.
Kiri requests the fixed public
`github.com/yuxino/kiri/releases/latest/download/latest.json` manifest over
HTTPS. If a newer release exists, Kiri displays its version and release notes.
It does not download anything until the user clicks **Download Update**, and it
does not install anything until the user clicks **Install Update**. If a
download is interrupted, a bounded application cache retains the partial package
so the user can explicitly choose **Resume Download** (including after
restarting Kiri); obsolete or invalid-signature cached data is discarded. The
official Tauri updater verifies the downloaded archive against Kiri's embedded
public key before the interface enables installation. macOS restarts only after a
further explicit click; on Windows, the installer closes Kiri and completes the
update. A fixed Releases-page link is shown only as recovery after a failure.

Update requests contain the installed platform and version but no captures,
recordings, filenames, library metadata, OCR data, credentials, telemetry, or
account identifier.

## Local OCR

Local OCR uses Baidu PP-OCRv6 small, bundled with Kiri on macOS, Windows and
Linux. Screen selections and saved screenshots are processed on the device.
The platform recognizer can retry locally if the model is unavailable or
returns no text. Local OCR requires no account, API key or network connection.

## Text History

Successful nonempty OCR results are saved in the active local library with a
copy of the recognized image. Text and source pixels stay together through
library moves and recoverable Trash. Permanently deleting the record removes
both. Recognizing a saved screenshot uses its saved flattened pixels, not its
unannotated editing source or unsaved edits. Its text record owns a separate
snapshot, so deleting the original screenshot does not delete this history.
Local recognition of saved screenshots continues if its result dialog is closed.
If history cannot be saved, Kiri keeps the result visible for copying and
reports the save failure. Recognize Again uses the record’s source image.
A remote engine receives that PNG only after you confirm the send.

## Screenshot text search

The optional screenshot text search setting is off by default. It uses the
bundled offline model on newly saved screenshots and stores recognized text with the
screenshot in the local library index. That text stays with the screenshot
when the library is moved and through recoverable Trash. Turning off the
setting stops new indexing. Previously indexed text remains searchable.

## Optional remote OCR

Users may save multiple Alibaba Cloud, OpenAI, or image-capable OpenAI Chat
Completions-compatible OCR profiles. Merely creating or selecting a profile
does not send data. Before every remote request, Kiri shows the profile,
destination origin, model, and selected image dimensions and size. Only
activating a visible Send or Retry action sends that selected PNG together with
a short text-recognition instruction and the configured model name.

In the capture overlay, Return uses local OCR for that image. After a failed
remote request, another send requires explicit approval. Each request uses
only the image described in the confirmation. The capture library, other
screen regions, and previous OCR results stay local.

The chosen provider processes the request under its own terms and retention
policy. Custom profiles send data to the origin shown in Kiri's confirmation
card; users should only configure endpoints they trust.

Remote profiles accept valid HTTP or HTTPS base URLs on public or private
networks. Loopback and RFC 1918 private IPv4 endpoints connect directly without
using a system proxy; other endpoints follow the system proxy configuration.
Plain HTTP does not encrypt the API key, selected image, or recognized text in
transit. Use HTTP only with a trusted endpoint on a trusted network; HTTPS is
recommended elsewhere.

## Credentials and configuration

API keys are entered inside Kiri and stored in macOS Keychain, Windows
Credential Manager, or the Linux Secret Service. Kiri's profile JSON stores only non-secret metadata such
as a profile name, base URL, and model. API keys are not returned to the UI,
written to logs or plaintext configuration, or loaded from environment
variables.

Deleting a profile removes its associated system credential. Users can return
to fully local operation at any time by selecting Local OCR and deleting remote
profiles.
