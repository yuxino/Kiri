{
    if route == "media" {
        #[cfg(target_os = "macos")]
        if let Some(query) = uri.query() {
            // Never let a retired or malformed version fall back to opening
            // today's asset under a URL cached for a previous recording.
            return query.strip_prefix("v=").and_then(|version| {
                crate::preview_commands::range(&state, _viewer, &path, version, |file, mime| {
                    respond_media(request, file, mime)
                })
            }).unwrap_or_else(not_found);
        }
}
not_found()
}
