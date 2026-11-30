#[derive(Debug, Clone)]
pub(super) struct HyprlandMonitor {
    pub(super) name: String,
    pub(super) width: f64,
    pub(super) height: f64,
    pub(super) scale: f64,
    pub(super) x: f64,
    pub(super) y: f64,
}

pub(super) fn parse_hyprland_focused_monitor(input: &[u8]) -> Option<HyprlandMonitor> {
    let monitors: serde_json::Value = serde_json::from_slice(input).ok()?;
    let monitor = monitors
        .as_array()?
        .iter()
        .find(|monitor| monitor.get("focused").and_then(|value| value.as_bool()) == Some(true))?;
    let width = monitor
        .get("width")?
        .as_f64()
        .or_else(|| monitor.get("width")?.as_i64().map(|v| v as f64))?;
    let height = monitor
        .get("height")?
        .as_f64()
        .or_else(|| monitor.get("height")?.as_i64().map(|v| v as f64))?;
    // grim applies the output transform, while hyprctl reports panel dimensions.
    let swaps_dimensions = matches!(
        monitor.get("transform").and_then(serde_json::Value::as_u64),
        Some(1 | 3 | 5 | 7)
    );
    let (width, height) = if swaps_dimensions {
        (height, width)
    } else {
        (width, height)
    };
    Some(HyprlandMonitor {
        name: monitor.get("name")?.as_str()?.to_owned(),
        width,
        height,
        scale: monitor.get("scale")?.as_f64().unwrap_or(1.0).max(1.0),
        x: monitor
            .get("x")
            .and_then(|value| value.as_f64().or_else(|| value.as_i64().map(|v| v as f64)))
            .unwrap_or(0.0),
        y: monitor
            .get("y")
            .and_then(|value| value.as_f64().or_else(|| value.as_i64().map(|v| v as f64)))
            .unwrap_or(0.0),
    })
}

#[cfg(test)]
mod tests {
    use super::parse_hyprland_focused_monitor;

    #[test]
    fn dimensions_match_grim_for_every_transform() {
        let actual = (0..=7)
            .map(|transform| {
                let input = format!(
                    r#"[{{"name":"DP-1","width":1920,"height":1080,"scale":1,"x":0,"y":0,"transform":{transform},"focused":true}}]"#
                );
                let monitor = parse_hyprland_focused_monitor(input.as_bytes()).unwrap();
                (transform, monitor.width, monitor.height)
            })
            .collect::<Vec<_>>();
        let expected = (0..=7)
            .map(|transform| {
                let (width, height) = if transform % 2 == 0 {
                    (1920.0, 1080.0)
                } else {
                    (1080.0, 1920.0)
                };
                (transform, width, height)
            })
            .collect::<Vec<_>>();
        assert_eq!(actual, expected);
    }

    #[test]
    fn selects_the_focused_monitor() {
        let input = br#"[
            {"name":"HDMI-A-1","width":1280,"height":720,"scale":1,"focused":false},
            {"name":"DP-2","width":2560,"height":1440,"scale":2,"x":1920,"y":-180,"transform":0,"focused":true}
        ]"#;
        let monitor = parse_hyprland_focused_monitor(input).unwrap();
        assert_eq!(monitor.name, "DP-2");
        assert_eq!((monitor.width, monitor.height), (2560.0, 1440.0));
        assert_eq!((monitor.x, monitor.y, monitor.scale), (1920.0, -180.0, 2.0));
    }

    #[test]
    fn retains_required_field_and_focus_failures() {
        for input in [
            "not json",
            "{}",
            "[]",
            r#"[{"name":"DP-1","width":1920,"height":1080,"scale":1,"focused":false}]"#,
            r#"[{"width":1920,"height":1080,"scale":1,"focused":true}]"#,
            r#"[{"name":"DP-1","height":1080,"scale":1,"focused":true}]"#,
            r#"[{"name":"DP-1","width":1920,"scale":1,"focused":true}]"#,
            r#"[{"name":"DP-1","width":1920,"height":1080,"focused":true}]"#,
            r#"[{"name":"DP-1","width":"1920","height":1080,"scale":1,"focused":true}]"#,
        ] {
            assert!(
                parse_hyprland_focused_monitor(input.as_bytes()).is_none(),
                "unexpected monitor for {input}"
            );
        }
    }

    #[test]
    fn retains_scale_and_optional_field_fallbacks() {
        let input = br#"[{"name":"DP-1","width":1920,"height":1080,"scale":"invalid","x":null,"y":{},"focused":true}]"#;
        let monitor = parse_hyprland_focused_monitor(input).unwrap();
        assert_eq!((monitor.width, monitor.height), (1920.0, 1080.0));
        assert_eq!((monitor.x, monitor.y, monitor.scale), (0.0, 0.0, 1.0));

        let input = br#"[{"name":"DP-1","width":1920,"height":1080,"scale":0.5,"focused":true}]"#;
        assert_eq!(parse_hyprland_focused_monitor(input).unwrap().scale, 1.0);
    }

    #[test]
    fn missing_or_invalid_transform_retains_unrotated_dimensions() {
        for transform in ["", r#","transform":null"#, r#","transform":"1""#] {
            let input = format!(
                r#"[{{"name":"DP-1","width":1920,"height":1080,"scale":1,"focused":true{transform}}}]"#
            );
            let monitor = parse_hyprland_focused_monitor(input.as_bytes()).unwrap();
            assert_eq!((monitor.width, monitor.height), (1920.0, 1080.0));
        }
    }
}
