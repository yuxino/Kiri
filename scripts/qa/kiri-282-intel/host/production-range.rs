#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MediaByteRange {
    pub(crate) start: u64,
    pub(crate) end: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MediaRangeDecision {
    Full,
    Partial(MediaByteRange),
    Unsatisfiable,
}

pub(crate) fn parse_media_range(header: Option<&str>, total: u64) -> MediaRangeDecision {
    let Some(header) = header else {
        return MediaRangeDecision::Full;
    };
    let Some(value) = header.strip_prefix("bytes=") else {
        // Unknown range units are ignored, as required by HTTP range
        // semantics, so the caller serves the complete representation.
        return MediaRangeDecision::Full;
    };
    if value.contains(',') {
        // This protocol intentionally implements only one range. Ignore a
        // multi-range request instead of incorrectly claiming that no range
        // is satisfiable.
        return MediaRangeDecision::Full;
    }
    let Some((start, end)) = value.split_once('-') else {
        return MediaRangeDecision::Full;
    };
    if end.contains('-') {
        return MediaRangeDecision::Full;
    }

    let range = if start.is_empty() {
        let Ok(suffix_length) = end.parse::<u64>() else {
            return MediaRangeDecision::Full;
        };
        if suffix_length == 0 {
            return MediaRangeDecision::Unsatisfiable;
        }
        if total == 0 {
            return MediaRangeDecision::Unsatisfiable;
        }
        let bounded_length = suffix_length.min(total).min(MEDIA_RANGE_MAX_BYTES);
        MediaByteRange {
            // A suffix request always selects the end of the representation.
            // When bounding memory, move the start forward rather than
            // truncating the end and accidentally omitting the requested tail.
            start: total - bounded_length,
            end: total - 1,
        }
    } else {
        let Ok(start) = start.parse::<u64>() else {
            return MediaRangeDecision::Full;
        };
        if start >= total {
            return MediaRangeDecision::Unsatisfiable;
        }
        let end = if end.is_empty() {
            total - 1
        } else {
            let Ok(end) = end.parse::<u64>() else {
                return MediaRangeDecision::Full;
            };
            if end < start {
                return MediaRangeDecision::Full;
            }
            end.min(total - 1)
        };
        MediaByteRange { start, end }
    };

    MediaRangeDecision::Partial(MediaByteRange {
        start: range.start,
        end: range
            .end
            .min(range.start.saturating_add(MEDIA_RANGE_MAX_BYTES - 1)),
    })
}

/// Serves a media file, honoring one bounded `Range: bytes=start-end` request.
/// Ranged playback reads at most 1 MiB from disk instead of materializing the
/// complete recording before slicing it.
fn respond_media(
    request: &Request<Vec<u8>>,
    mut file: std::fs::File,
    content_type: &str,
) -> Option<Response<Vec<u8>>> {
    let total = file.metadata().ok()?.len();
    if request.method() == Method::HEAD {
        return Some(
            Response::builder()
                .status(StatusCode::OK)
                .header("Content-Type", content_type)
                .header("Content-Length", total.to_string())
                .header("Accept-Ranges", "bytes")
                .header("Access-Control-Allow-Origin", "*")
                .header("Cache-Control", "no-store")
                .body(Vec::new())
                .unwrap(),
        );
    }
    let range = parse_media_range(
        request
            .headers()
            .get("range")
            .and_then(|value| value.to_str().ok()),
        total,
    );

    // Tauri custom-protocol responses own an in-memory byte body. Never let a
    // missing or malformed Range turn a multi-gigabyte recording into one
    // allocation. WebView video players issue byte ranges; a client that does
    // not must retry with a valid single range instead of receiving the full
    // MP4 representation.
    if content_type.starts_with("video/") && matches!(range, MediaRangeDecision::Full) {
        return Some(range_not_satisfiable(total));
    }

    match range {
        MediaRangeDecision::Unsatisfiable => Some(range_not_satisfiable(total)),
        MediaRangeDecision::Partial(range) => {
            let length = range.end.checked_sub(range.start)?.checked_add(1)?;
            let capacity = usize::try_from(length).ok()?;
            let mut bytes = Vec::with_capacity(capacity);
            file.seek(SeekFrom::Start(range.start)).ok()?;
            file.take(length).read_to_end(&mut bytes).ok()?;
            if bytes.len() != capacity {
                return None;
            }
            Some(
                Response::builder()
                    .status(StatusCode::PARTIAL_CONTENT)
                    .header("Content-Type", content_type)
                    .header("Content-Length", bytes.len().to_string())
                    .header(
                        "Content-Range",
                        format!("bytes {}-{}/{total}", range.start, range.end),
                    )
                    .header("Accept-Ranges", "bytes")
                    .header("Access-Control-Allow-Origin", "*")
                    .header("Cache-Control", "no-store")
                    .body(bytes)
                    .unwrap(),
            )
        }
        MediaRangeDecision::Full => {
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes).ok()?;
            Some(
                Response::builder()
                    .status(StatusCode::OK)
                    .header("Content-Type", content_type)
                    .header("Content-Length", bytes.len().to_string())
                    .header("Accept-Ranges", "bytes")
                    .header("Access-Control-Allow-Origin", "*")
                    .header("Cache-Control", "no-store")
                    .body(bytes)
                    .unwrap(),
            )
        }
    }
}

fn range_not_satisfiable(total: u64) -> Response<Vec<u8>> {
    Response::builder()
        .status(StatusCode::RANGE_NOT_SATISFIABLE)
        .header("Content-Range", format!("bytes */{total}"))
        .header("Accept-Ranges", "bytes")
        .header("Access-Control-Allow-Origin", "*")
        .header("Cache-Control", "no-store")
        .body(Vec::new())
        .unwrap()
}

