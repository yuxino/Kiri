#[derive(Debug, Clone, PartialEq, Eq)]
struct ProtocolRoute {
    route: String,
    path: String,
}

fn is_protocol_route(route: &str) -> bool {
    matches!(
        route,
        "capture" | "thumbnail" | "annotation-source" | "asset" | "media"
    )
}

fn strict_percent_decode(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if index + 2 >= bytes.len()
                || !bytes[index + 1].is_ascii_hexdigit()
                || !bytes[index + 2].is_ascii_hexdigit()
            {
                return None;
            }
            index += 3;
        } else {
            index += 1;
        }
    }
    percent_encoding::percent_decode_str(value)
        .decode_utf8()
        .ok()
        .map(|decoded| decoded.into_owned())
}

fn protocol_route(host: Option<&str>, encoded_path: &str) -> Option<ProtocolRoute> {
    let host = host.unwrap_or("");
    let encoded_path = encoded_path.strip_prefix('/')?;
    if encoded_path.starts_with('/') {
        return None;
    }
    let decoded_path = strict_percent_decode(encoded_path)?;
    let (route, path) = if host == "localhost" {
        decoded_path.split_once('/')?
    } else {
        (host, decoded_path.as_str())
    };
    if !is_protocol_route(route)
        || path.is_empty()
        || path
            .split('/')
            .any(|segment| segment.is_empty() || segment == "." || segment == "..")
        || path.contains(['\\', '?', '#'])
    {
        return None;
    }
    Some(ProtocolRoute {
        route: route.to_string(),
        path: path.to_string(),
    })
}

