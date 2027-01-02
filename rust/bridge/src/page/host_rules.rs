use super::{
    frame::Writer,
    input::{integer, list, number, text},
};
use loom_runtime::session::Input;
use std::collections::HashMap;

const DECIMAL_BASES: [u32; 77] = [
    0x0030, 0x0660, 0x06F0, 0x07C0, 0x0966, 0x09E6, 0x0A66, 0x0AE6, 0x0B66, 0x0BE6, 0x0C66, 0x0CE6,
    0x0D66, 0x0DE6, 0x0E50, 0x0ED0, 0x0F20, 0x1040, 0x1090, 0x17E0, 0x1810, 0x1946, 0x19D0, 0x1A80,
    0x1A90, 0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620, 0xA8D0, 0xA900, 0xA9D0, 0xA9F0, 0xAA50, 0xABF0,
    0xFF10, 0x104A0, 0x10D30, 0x10D40, 0x11066, 0x110F0, 0x11136, 0x111D0, 0x112F0, 0x11450, 0x114D0,
    0x11650, 0x116C0, 0x116D0, 0x116DA, 0x11730, 0x118E0, 0x11950, 0x11BF0, 0x11C50, 0x11D50, 0x11DA0,
    0x11DE0, 0x11F50, 0x16130, 0x16A60, 0x16AC0, 0x16B50, 0x16D70, 0x1CCF0, 0x1D7CE, 0x1D7D8, 0x1D7E2,
    0x1D7EC, 0x1D7F6, 0x1E140, 0x1E2F0, 0x1E4F0, 0x1E5F1, 0x1E950, 0x1FBF0,
];

fn decimal_digit(ch: char) -> Option<u8> {
    let code = u32::from(ch);
    let idx = DECIMAL_BASES.partition_point(|&base| base <= code);
    let base = *DECIMAL_BASES.get(idx.checked_sub(1)?)?;
    let offset = code - base;
    (offset < 10).then_some(offset as u8)
}

fn decimal_digits(value: &str) -> Vec<u8> {
    loom_strings::characters(value)
        .filter_map(|cluster| {
            let mut chars = cluster.chars();
            let ch = chars.next()?;
            chars.next().is_none().then(|| decimal_digit(ch)).flatten()
        })
        .collect()
}

fn clamp_side(value: f64, least: f64, most: f64) -> f64 {
    value.min(most).max(least)
}

fn settled_window_frame(
    min_w: f64,
    min_h: f64,
    max_w: f64,
    max_h: f64,
    ratio_w: f64,
    ratio_h: f64,
    frame: [f64; 4],
    start: Option<[f64; 4]>,
) -> [f64; 4] {
    let (fx, fy, fw, fh) = (frame[0], frame[1], frame[2], frame[3]);
    let (sw, sh) = if ratio_w > 0.0 && ratio_h > 0.0 {
        let ratio = ratio_w / ratio_h;
        let within = |v: f64, least: f64, most: f64| v > least - 0.5 && v < most + 0.5;
        let rounded = (fw / ratio - fh).abs().min((fh * ratio - fw).abs()) <= 1.0;
        if rounded && within(fw, min_w, max_w) && within(fh, min_h, max_h) {
            (fw, fh)
        } else {
            let follows_width = match start {
                Some([_, _, s_w, s_h]) => (fw - s_w).abs() >= (fh - s_h).abs() * ratio,
                None => fw <= fh * ratio,
            };
            let width = clamp_side(
                if follows_width { fw } else { fh * ratio },
                min_w.max(min_h * ratio),
                max_w.min(max_h * ratio),
            );
            (width.round(), (width / ratio).round())
        }
    } else {
        (clamp_side(fw, min_w, max_w), clamp_side(fh, min_h, max_h))
    };
    let [sx, sy, stw, sth] = start.unwrap_or(frame);
    let leads = |first: f64, last: f64| first.abs() - last.abs() > 0.1;
    let holds_right = leads(fx - sx, (fx + fw) - (sx + stw));
    let holds_bottom = leads(fy - sy, (fy + fh) - (sy + sth));
    [
        if holds_right { fx + fw - sw } else { fx },
        if holds_bottom { fy + fh - sh } else { fy },
        sw,
        sh,
    ]
}

fn standardize_share(path: &str) -> Option<String> {
    if !path.starts_with("//") {
        return None;
    }
    let mut parts = Vec::new();
    for part in path.split('/').filter(|part| !part.is_empty() && *part != ".") {
        if part != ".." {
            parts.push(part);
        } else if parts.len() > 2 {
            parts.pop();
        }
    }
    Some(format!("//{}", parts.join("/")))
}

fn resolve_share(path: &str, target: &str, network: &str) -> String {
    let prefix = format!("{network}/");
    if target.starts_with(&prefix) && !path.starts_with(&prefix) {
        return format!("/{}", &target[network.len()..]);
    }
    if target.starts_with('/') {
        path.to_owned()
    } else {
        target.to_owned()
    }
}

fn spoken_headings<'a>(
    labels: &[&'a str],
    candidates: &[(usize, i64, &'a str)],
) -> Vec<(i64, String)> {
    let mut uses: HashMap<&'a str, usize> = HashMap::new();
    for &label in labels {
        if !label.is_empty() {
            *uses.entry(label).or_insert(0) += 1;
        }
    }
    let mut out = Vec::new();
    for &(index, control, title) in candidates {
        let Some(&label) = labels.get(index) else { continue };
        if uses.get(label).copied().unwrap_or(0) > 1 && !title.is_empty() {
            let heading = if title == title.to_uppercase() {
                loom_strings::capitalized(title).into_owned()
            } else {
                title.to_owned()
            };
            out.push((control, heading));
        }
    }
    out
}

fn node_covers(node: &[Input<'_>]) -> Option<Option<bool>> {
    let [
        Input::Bool(hidden),
        opacity,
        corner_radius,
        Input::Bool(has_corners),
        Input::Bool(has_mask),
        rotation,
        scale,
        bg_alpha,
        material,
        ..,
    ] = *node
    else {
        return None;
    };
    if hidden
        || number(opacity)? < 1.0
        || number(corner_radius)? > 0.0
        || has_corners
        || has_mask
        || number(rotation)? != 0.0
        || number(scale)? != 1.0
    {
        return Some(None);
    }
    if number(bg_alpha)? >= 1.0 {
        return Some(Some(true));
    }
    if matches!(material, Input::Text("ultraDark")) {
        return Some(Some(true));
    }
    Some(Some(false))
}

fn rect_contains(outer: [f64; 4], inner: [f64; 4]) -> bool {
    if outer[2] < 0.0 || outer[3] < 0.0 || inner[2] < 0.0 || inner[3] < 0.0 {
        return false;
    }
    inner[0] >= outer[0]
        && inner[1] >= outer[1]
        && inner[0] + inner[2] <= outer[0] + outer[2]
        && inner[1] + inner[3] <= outer[1] + outer[3]
}

fn tree_hides(area: [f64; 4], node: Input<'_>) -> Option<bool> {
    if area[2] <= 0.0 || area[3] <= 0.0 {
        return Some(false);
    }
    let items = list(node)?;
    if items.len() != 14 {
        return None;
    }
    let Some(covers) = node_covers(items)? else {
        return Some(false);
    };
    let frame = [
        number(items[9])? - 0.5,
        number(items[10])? - 0.5,
        number(items[11])? + 1.0,
        number(items[12])? + 1.0,
    ];
    if !rect_contains(frame, area) {
        return Some(false);
    }
    if covers {
        return Some(true);
    }
    for &child in list(items[13])? {
        if tree_hides(area, child)? {
            return Some(true);
        }
    }
    Some(false)
}

pub(super) fn dispatch(args: &[Input<'_>]) -> Option<Vec<u8>> {
    let mut w = Writer(Vec::new());
    match *args {
        [
            Input::Text("windowLimits"),
            min_w,
            min_h,
            max_w,
            max_h,
            ratio_w,
            ratio_h,
            fx,
            fy,
            fw,
            fh,
            ref rest @ ..,
        ] => {
            let start = match *rest {
                [Input::Null] => None,
                [sx, sy, sw, sh] => Some([number(sx)?, number(sy)?, number(sw)?, number(sh)?]),
                _ => return None,
            };
            let settled = settled_window_frame(
                number(min_w)?,
                number(min_h)?,
                number(max_w)?,
                number(max_h)?,
                number(ratio_w)?,
                number(ratio_h)?,
                [number(fx)?, number(fy)?, number(fw)?, number(fh)?],
                start,
            );
            w.floats(&settled)?;
        }
        [Input::Text("windowsShare"), Input::Text("standardize"), Input::Text(path)] => {
            match standardize_share(path) {
                Some(result) => {
                    w.byte(1)?;
                    w.string(&result)?;
                }
                None => w.byte(0)?,
            }
        }
        [
            Input::Text("windowsShare"),
            Input::Text("resolve"),
            Input::Text(path),
            Input::Text(target),
            Input::Text(network),
        ] => {
            w.string(&resolve_share(path, target, network))?;
        }
        [Input::Text("codeCells"), count, width, height] => {
            let count: i64 = integer(count)?;
            let n = count as f64;
            let total = n * 40.0 + (n - 1.0).max(0.0) * 8.0 + 20.0;
            let ox = ((number(width)? - total) / 2.0).round() + 10.0;
            let oy = ((number(height)? - 40.0) / 2.0).round();
            w.floats(&[ox, oy])?;
        }
        [Input::Text("codeCellAt"), count, ox, oy, px, py] => {
            let count: i64 = integer(count)?;
            let (ox, oy, px, py) = (number(ox)?, number(oy)?, number(px)?, number(py)?);
            let found = if count > 0 && py >= oy && py < oy + 40.0 {
                (0..count).find(|&i| {
                    let x0 = ox + (i as f64) * 48.0;
                    px >= x0 && px < x0 + 40.0
                })
            } else {
                None
            };
            match found {
                Some(index) => {
                    w.byte(1)?;
                    w.u32(index as u32)?;
                }
                None => w.byte(0)?,
            }
        }
        [Input::Text("codeDigits"), Input::Text(value)] => {
            let digits = decimal_digits(value);
            w.count(digits.len())?;
            w.put(&digits)?;
        }
        [Input::Text("codeSanitize"), Input::Text(value), limit] => {
            let limit = integer::<i64>(limit)?.max(0) as usize;
            let clean: String = decimal_digits(value)
                .into_iter()
                .take(limit)
                .map(|d| (b'0' + d) as char)
                .collect();
            w.string(&clean)?;
        }
        [
            Input::Text("spokenHeadings"),
            Input::List(raw_labels),
            Input::List(raw_candidates),
        ] => {
            let labels: Option<Vec<&str>> = raw_labels.iter().copied().map(text).collect();
            let labels = labels?;
            let mut candidates = Vec::with_capacity(raw_candidates.len());
            for &entry in raw_candidates {
                let &[idx, control, title] = list(entry)? else { return None };
                candidates.push((integer::<usize>(idx)?, integer::<i64>(control)?, text(title)?));
            }
            let headings = spoken_headings(&labels, &candidates);
            w.count(headings.len())?;
            for (control, heading) in headings {
                w.u64(control as u64)?;
                w.string(&heading)?;
            }
        }
        [Input::Text("windowCoverNode"), ref rest @ ..] => {
            match node_covers(rest)? {
                None => w.byte(0)?,
                Some(false) => w.byte(1)?,
                Some(true) => w.byte(2)?,
            }
        }
        [Input::Text("windowCover"), ax, ay, aw, ah, root] => {
            let hides = tree_hides([number(ax)?, number(ay)?, number(aw)?, number(ah)?], root)?;
            w.byte(u8::from(hides))?;
        }
        _ => return None,
    }
    Some(w.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settle(
        min: [f64; 2],
        max: [f64; 2],
        ratio: [f64; 2],
        frame: [f64; 4],
        start: Option<[f64; 4]>,
    ) -> [f64; 4] {
        let mut args = vec![
            Input::Text("windowLimits"),
            Input::Double(min[0]),
            Input::Double(min[1]),
            Input::Double(max[0]),
            Input::Double(max[1]),
            Input::Double(ratio[0]),
            Input::Double(ratio[1]),
            Input::Double(frame[0]),
            Input::Double(frame[1]),
            Input::Double(frame[2]),
            Input::Double(frame[3]),
        ];
        match start {
            None => args.push(Input::Null),
            Some(s) => args.extend(s.map(Input::Double)),
        }
        let out = dispatch(&args).unwrap();
        let nums: Vec<f64> = out.chunks_exact(8).map(|c| f64::from_le_bytes(c.try_into().unwrap())).collect();
        [nums[0], nums[1], nums[2], nums[3]]
    }

    #[test]
    fn window_limits_each_side_stays_between_its_limits() {
        let start = Some([100.0, 50.0, 300.0, 200.0]);
        let inf = [f64::INFINITY, f64::INFINITY];
        for frame in [[0.0, 0.0, 5000.0, 1.0], [100.0, 50.0, 1.0, 4000.0]] {
            assert_eq!(settle([0.0, 0.0], inf, [0.0, 0.0], frame, start), frame);
        }
        for (given, expected) in [
            ([100.0, 50.0, 120.0, 1200.0], [100.0, 50.0, 250.0, 900.0]),
            ([100.0, 50.0, 1200.0, 90.0], [100.0, 50.0, 1000.0, 200.0]),
            ([100.0, 50.0, 300.0, 200.0], [100.0, 50.0, 300.0, 200.0]),
        ] {
            assert_eq!(settle([250.0, 200.0], [1000.0, 900.0], [0.0, 0.0], given, start), expected);
        }
    }

    #[test]
    fn window_limits_unpulled_edge_stays_and_proportions_follow_dominant_side() {
        let start = Some([100.0, 50.0, 300.0, 200.0]);
        let inf = [f64::INFINITY, f64::INFINITY];
        for (given, expected) in [
            ([300.0, 50.0, 100.0, 200.0], [150.0, 50.0, 250.0, 200.0]),
            ([100.0, 200.0, 300.0, 50.0], [100.0, 100.0, 300.0, 150.0]),
            ([20.0, 90.0, 100.0, 50.0], [20.0, 90.0, 250.0, 150.0]),
        ] {
            assert_eq!(settle([250.0, 150.0], inf, [0.0, 0.0], given, start), expected);
        }
        let s16 = Some([0.0, 0.0, 320.0, 180.0]);
        for (given, expected) in [
            ([0.0, 0.0, 640.0, 180.0], [0.0, 0.0, 640.0, 360.0]),
            ([0.0, 0.0, 320.0, 90.0], [0.0, 0.0, 160.0, 90.0]),
            ([0.0, 0.0, 640.0, 200.0], [0.0, 0.0, 640.0, 360.0]),
        ] {
            assert_eq!(settle([0.0, 0.0], inf, [16.0, 9.0], given, s16), expected);
        }
        let s2 = Some([0.0, 0.0, 300.0, 150.0]);
        for (given, expected) in [
            ([0.0, 0.0, 700.0, 200.0], [0.0, 0.0, 400.0, 200.0]),
            ([0.0, 0.0, 60.0, 100.0], [0.0, 0.0, 200.0, 100.0]),
        ] {
            assert_eq!(settle([100.0, 100.0], [400.0, 400.0], [2.0, 1.0], given, s2), expected);
        }
    }

    #[test]
    fn window_limits_opposite_corner_scales_rounding_bounds_and_idempotence() {
        let inf = [f64::INFINITY, f64::INFINITY];
        for scale in [1.0f32, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0] {
            let side = |pixels: i32| f64::from(pixels as f32 / scale);
            for place in (101..900).step_by(37) {
                let start = [side(place), side(place + 13), side(640), side(360)];
                let (right, bottom) = (place + 640, place + 373);
                for (dx, dy) in [(-80, -3), (-7, -60), (90, 11), (33, 70), (-200, -190), (1, -90), (-1, 90)] {
                    let (left, top) = (place + dx, place + 13 + dy);
                    let pulled = settle([160.0, 90.0], [1280.0, 1280.0], [16.0, 9.0], [side(left), side(top), side(right - left), side(bottom - top)], Some(start));
                    assert!(((pulled[0] + pulled[2]) - (start[0] + start[2])).abs() <= 0.01);
                    assert!(((pulled[1] + pulled[3]) - (start[1] + start[3])).abs() <= 0.01);
                    let other = settle([160.0, 90.0], [1280.0, 1280.0], [16.0, 9.0], [start[0], start[1], side(640 + dx), side(360 + dy)], Some(start));
                    assert_eq!([other[0], other[1]], [start[0], start[1]]);
                }
            }
        }
        for (given, expected) in [
            ([960.0, 0.0, 960.0, 1040.0], [960.0, 0.0, 960.0, 540.0]),
            ([0.0, 520.0, 1920.0, 520.0], [0.0, 520.0, 924.0, 520.0]),
            ([5.0, 5.0, 100.0, 700.0], [5.0, 5.0, 160.0, 90.0]),
        ] {
            assert_eq!(settle([160.0, 90.0], inf, [16.0, 9.0], given, None), expected);
        }
        let ratio = 16.0 / 9.0;
        let start = [100.0, 50.0, 300.0, 200.0];
        for width in 162..=1280 {
            let height = (f64::from(width) / ratio).floor();
            for (w, h) in [(f64::from(width), height), ((height * ratio).floor(), height)] {
                if w >= 160.0 && h >= 90.0 {
                    let frame = [100.0, 50.0, w, h];
                    assert_eq!(settle([160.0, 90.0], inf, [16.0, 9.0], frame, None), frame);
                    assert_eq!(settle([160.0, 90.0], inf, [16.0, 9.0], frame, Some(start)), frame);
                }
            }
        }
        for s in [None, Some([0.0, 0.0, 300.0, 200.0])] {
            for (w, h) in [(160.0, 89.0), (159.0, 90.0), (159.0, 89.0)] {
                assert_eq!(settle([160.0, 90.0], [480.0, 480.0], [16.0, 9.0], [0.0, 0.0, w, h], s), [0.0, 0.0, 160.0, 90.0]);
            }
        }
        assert_eq!(settle([160.0, 90.0], [480.0, 480.0], [16.0, 9.0], [0.0, 0.0, 481.0, 270.0], None), [0.0, 0.0, 480.0, 270.0]);
        let s320 = Some([0.0, 0.0, 320.0, 180.0]);
        for width in 100..=700 {
            let once = settle([0.0, 0.0], inf, [16.0, 9.0], [0.0, 0.0, f64::from(width), 180.0], s320);
            assert_eq!(settle([0.0, 0.0], inf, [16.0, 9.0], once, s320), once);
            assert_eq!(settle([0.0, 0.0], inf, [16.0, 9.0], once, Some(once)), once);
        }
    }

    #[test]
    fn windows_share_standardizes_dots_and_resolves_server_paths() {
        for (path, expected) in [
            ("//server/share/Loom/pages/../parts.loom", "//server/share/Loom/parts.loom"),
            ("//server/share/./Loom//parts.loom", "//server/share/Loom/parts.loom"),
            ("//server/share/Loom/../../../parts.loom", "//server/share/parts.loom"),
            ("//wsl.localhost/Ubuntu/home/ada/a.loom", "//wsl.localhost/Ubuntu/home/ada/a.loom"),
        ] {
            assert_eq!(standardize_share(path).as_deref(), Some(expected));
        }
        for path in ["C:/Loom/../a.loom", "/Loom/a.loom", "a.loom", ""] {
            assert_eq!(standardize_share(path), None);
        }
        for (path, target, expected) in [
            ("//server/share/a.loom", "C:/work/UNC/server/share/a.loom", "//server/share/a.loom"),
            ("Z:/a.loom", "C:/work/UNC/server/share/a.loom", "//server/share/a.loom"),
            ("//server/share/new.loom", "/server/share/new.loom", "//server/share/new.loom"),
            ("C:/link/a.loom", "C:/Loom/a.loom", "C:/Loom/a.loom"),
            ("C:/work/UNC/Loom/a.loom", "C:/work/UNC/Loom/a.loom", "C:/work/UNC/Loom/a.loom"),
        ] {
            assert_eq!(resolve_share(path, target, "C:/work/UNC"), expected);
        }
    }

    #[test]
    fn code_entry_cells_center_hit_test_and_filter_decimal_digits() {
        let origin = dispatch(&[Input::Text("codeCells"), Input::Int(5), Input::Double(300.0), Input::Double(61.0)]).unwrap();
        let ox = f64::from_le_bytes(origin[0..8].try_into().unwrap());
        let oy = f64::from_le_bytes(origin[8..16].try_into().unwrap());
        assert_eq!((ox, oy), (34.0, 11.0));
        assert_eq!(ox + 4.0 * 48.0, 226.0);
        let one = dispatch(&[Input::Text("codeCells"), Input::Int(1), Input::Double(60.0), Input::Double(40.0)]).unwrap();
        assert_eq!(f64::from_le_bytes(one[0..8].try_into().unwrap()), 10.0);
        assert_eq!(f64::from_le_bytes(one[8..16].try_into().unwrap()), 0.0);
        let hit = |count, x0, y0, px, py| -> Option<u32> {
            let out = dispatch(&[Input::Text("codeCellAt"), Input::Int(count), Input::Double(x0), Input::Double(y0), Input::Double(px), Input::Double(py)]).unwrap();
            (out[0] == 1).then(|| u32::from_le_bytes(out[1..5].try_into().unwrap()))
        };
        assert_eq!(hit(5, ox, oy, 34.0, 11.0), Some(0));
        assert_eq!(hit(5, ox, oy, 74.0, 11.0), None);
        assert_eq!(hit(5, ox, oy, 265.0, 50.0), Some(4));
        assert_eq!(hit(5, ox, oy, 34.0, 51.0), None);
        assert_eq!(hit(0, 10.0, 0.0, 30.0, 20.0), None);
        assert_eq!(decimal_digits("+7 (9٣)-x"), vec![7, 9, 3]);
        assert_eq!(decimal_digits("十1百2万3"), vec![1, 2, 3]);
        assert_eq!(decimal_digits("⑩Ⅻ²①4"), vec![4]);
        assert_eq!(decimal_digits("１٢۳४5"), vec![1, 2, 3, 4, 5]);
        let sanitized = dispatch(&[Input::Text("codeSanitize"), Input::Text("a1b2c3d4e5"), Input::Int(4)]).unwrap();
        assert_eq!(&sanitized[4..], b"1234");
    }

    #[test]
    fn spoken_headings_pair_repeated_controls_and_title_case_capitals() {
        assert_eq!(
            spoken_headings(&["Edit", "Edit", "Done"], &[(0, 1, "Sound"), (1, 3, "Photos"), (2, 5, "Finish")]),
            vec![(1, "Sound".into()), (3, "Photos".into())]
        );
        assert_eq!(spoken_headings(&["Edit", "Edit"], &[(0, 1, "Sound")]), vec![(1, "Sound".into())]);
        assert_eq!(spoken_headings(&["Edit", "Edit", "Edit"], &[(0, 1, "Sound")]), vec![(1, "Sound".into())]);
        assert_eq!(spoken_headings(&["Edit", "Edit"], &[]), vec![]);
        assert_eq!(
            spoken_headings(&["Edit", "Edit", "Edit"], &[(0, 1, "SOUND AND HAPTICS"), (1, 3, "macOS 15"), (2, 5, "2")]),
            vec![(1, "Sound And Haptics".into()), (3, "macOS 15".into()), (5, "2".into())]
        );
        assert_eq!(spoken_headings(&["", ""], &[(0, 1, "Sound"), (1, 3, "Photos")]), vec![]);
        assert_eq!(spoken_headings(&["Edit", "Edit", "Edit"], &[(0, 1, ""), (2, 5, "Photos")]), vec![(5, "Photos".into())]);
    }

    #[test]
    fn window_cover_only_hides_when_opaque_unclipped_and_covering_area() {
        let area = [0.0, 0.0, 300.0, 200.0];
        fn leaf<'a>(hidden: bool, opacity: f64, radius: f64, rot: f64, scale: f64, bg_alpha: f64, mat: &'a str, frame: [f64; 4]) -> Vec<Input<'a>> {
            vec![
                Input::Bool(hidden), Input::Double(opacity), Input::Double(radius),
                Input::Bool(false), Input::Bool(false), Input::Double(rot), Input::Double(scale),
                Input::Double(bg_alpha), Input::Text(mat),
                Input::Double(frame[0]), Input::Double(frame[1]), Input::Double(frame[2]), Input::Double(frame[3]),
                Input::List(&[]),
            ]
        }
        for (bg_alpha, mat) in [(1.0, ""), (0.0, "ultraDark")] {
            let solid = leaf(false, 1.0, 0.0, 0.0, 1.0, bg_alpha, mat, area);
            assert_eq!(tree_hides(area, Input::List(&solid)), Some(true));
            let child = [Input::List(&solid)];
            let wrap = [
                Input::Bool(false), Input::Double(1.0), Input::Double(0.0), Input::Bool(false), Input::Bool(false),
                Input::Double(0.0), Input::Double(1.0), Input::Double(0.0), Input::Text(""),
                Input::Double(0.0), Input::Double(0.0), Input::Double(300.0), Input::Double(200.0), Input::List(&child),
            ];
            assert_eq!(tree_hides(area, Input::List(&wrap)), Some(true));
            for (h, op, rad, rot, sc) in [
                (false, 0.99, 0.0, 0.0, 1.0),
                (false, 1.0, 20.0, 0.0, 1.0),
                (true, 1.0, 0.0, 0.0, 1.0),
                (false, 1.0, 0.0, 0.0, 0.9),
                (false, 1.0, 0.0, 3.0, 1.0),
            ] {
                let open = leaf(h, op, rad, rot, sc, bg_alpha, mat, area);
                assert_eq!(tree_hides(area, Input::List(&open)), Some(false));
                let wrap_open = [
                    Input::Bool(h), Input::Double(op), Input::Double(rad), Input::Bool(false), Input::Bool(false),
                    Input::Double(rot), Input::Double(sc), Input::Double(0.0), Input::Text(""),
                    Input::Double(0.0), Input::Double(0.0), Input::Double(300.0), Input::Double(200.0), Input::List(&child),
                ];
                assert_eq!(tree_hides(area, Input::List(&wrap_open)), Some(false));
            }
            let half = leaf(false, 1.0, 0.0, 0.0, 1.0, bg_alpha, mat, [0.0, 0.0, 300.0, 100.0]);
            assert_eq!(tree_hides(area, Input::List(&half)), Some(false));
        }
        for (bg_alpha, mat) in [(0.0, ""), (0.5, ""), (0.0, "window"), (0.0, "light"), (0.0, "dark")] {
            let open = leaf(false, 1.0, 0.0, 0.0, 1.0, bg_alpha, mat, area);
            assert_eq!(tree_hides(area, Input::List(&open)), Some(false));
        }
    }
}
