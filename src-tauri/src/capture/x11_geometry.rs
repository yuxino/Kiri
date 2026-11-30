//! Physical RandR monitor selection and the logical overlay coordinates used
//! by the Linux X11 capture path.

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PhysicalMonitorBounds {
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) outputs: Vec<u32>,
}

impl PhysicalMonitorBounds {
    fn contains(&self, x: i32, y: i32) -> bool {
        if self.width == 0 || self.height == 0 || self.outputs.is_empty() {
            return false;
        }

        let x = i64::from(x);
        let y = i64::from(y);
        let left = i64::from(self.x);
        let top = i64::from(self.y);
        let right = left + i64::from(self.width);
        let bottom = top + i64::from(self.height);
        x >= left && x < right && y >= top && y < bottom
    }
}

/// Select the first active RandR monitor containing the raw root-pointer
/// coordinates. RandR ordering and half-open bounds match xcap's own choice
/// for overlapping monitors, while avoiding its additional DPI multiplication.
pub(crate) fn monitor_at_point(
    monitors: &[PhysicalMonitorBounds],
    x: i32,
    y: i32,
) -> Option<&PhysicalMonitorBounds> {
    monitors.iter().find(|monitor| monitor.contains(x, y))
}

/// Resolve an xcap output ID to one active physical RandR monitor. Ambiguous
/// output mappings fail closed instead of silently switching displays.
pub(crate) fn monitor_for_output(
    monitors: &[PhysicalMonitorBounds],
    output_id: u32,
) -> Result<Option<&PhysicalMonitorBounds>, &'static str> {
    let mut matching = monitors
        .iter()
        .filter(|monitor| monitor.outputs.contains(&output_id));
    let first = matching.next();
    if matching.next().is_some() {
        return Err("RandR maps the selected output to multiple monitors");
    }
    Ok(first)
}

pub(crate) fn logical_origin(physical: i32, scale: f64) -> f64 {
    f64::from(physical) / scale
}

pub(crate) fn logical_offset(physical: i32, origin: i32, scale: f64) -> f64 {
    (i64::from(physical) - i64::from(origin)) as f64 / scale
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor(x: i32, y: i32, width: u32, height: u32, outputs: &[u32]) -> PhysicalMonitorBounds {
        PhysicalMonitorBounds {
            x,
            y,
            width,
            height,
            outputs: outputs.to_vec(),
        }
    }

    #[test]
    fn selects_raw_physical_points_across_hidpi_bounds_and_seams() {
        let monitors = [
            monitor(0, 0, 1920, 1080, &[10]),
            monitor(1920, 0, 1920, 1080, &[11]),
            monitor(-1920, 0, 1920, 1080, &[12]),
        ];

        assert_eq!(monitor_at_point(&monitors, 1200, 400), Some(&monitors[0]));
        assert_eq!(monitor_at_point(&monitors, 1920, 400), Some(&monitors[1]));
        assert_eq!(monitor_at_point(&monitors, -1500, 200), Some(&monitors[2]));
        assert_eq!(monitor_at_point(&monitors, 3840, 400), None);
        assert_eq!(monitor_at_point(&monitors, 1920, 1080), None);
    }

    #[test]
    fn uses_fractional_scale_physical_seams_without_rounding() {
        let monitors = [
            monitor(0, 0, 1921, 1080, &[20]),
            monitor(1921, 0, 1920, 1080, &[21]),
        ];

        assert_eq!(monitor_at_point(&monitors, 1920, 300), Some(&monitors[0]));
        assert_eq!(monitor_at_point(&monitors, 1921, 300), Some(&monitors[1]));
    }

    #[test]
    fn ignores_empty_zero_sized_and_outputless_entries() {
        let monitors = [
            monitor(0, 0, 0, 1080, &[1]),
            monitor(0, 0, 1920, 0, &[2]),
            monitor(0, 0, 1920, 1080, &[]),
        ];
        assert_eq!(monitor_at_point(&monitors, 100, 100), None);
        assert_eq!(monitor_at_point(&[], 100, 100), None);
    }

    #[test]
    fn keeps_first_randr_entry_for_overlapping_monitors() {
        let monitors = [
            monitor(0, 0, 1920, 1080, &[30]),
            monitor(0, 0, 1920, 1080, &[31]),
        ];
        assert_eq!(monitor_at_point(&monitors, 400, 300), Some(&monitors[0]));
    }

    #[test]
    fn maps_output_ids_independently_of_xcap_enumeration_order() {
        let monitors = [
            monitor(1920, 0, 1920, 1080, &[41]),
            monitor(-1920, 0, 1920, 1080, &[42]),
            monitor(0, 0, 1920, 1080, &[40]),
        ];
        assert_eq!(monitor_for_output(&monitors, 40), Ok(Some(&monitors[2])));
        assert_eq!(monitor_for_output(&monitors, 99), Ok(None));
    }

    #[test]
    fn rejects_ambiguous_output_mapping() {
        let monitors = [
            monitor(0, 0, 1920, 1080, &[50]),
            monitor(1920, 0, 1920, 1080, &[50]),
        ];
        assert!(monitor_for_output(&monitors, 50).is_err());
    }

    #[test]
    fn converts_negative_secondary_origin_and_window_offset_once() {
        let scale = 2.0;
        assert_eq!(logical_origin(-1920, scale), -960.0);
        assert_eq!(logical_origin(120, scale), 60.0);
        assert_eq!(logical_offset(-1500, -1920, scale), 210.0);
        assert_eq!(logical_offset(320, 120, scale), 100.0);
    }
}
