#![forbid(unsafe_code)]

use loom_compiler::{Options, libraries::Libraries};
use loom_render::{
    Frame, Kind, TableRange,
    list::{Error, TextLine},
    page_text::{TextPlace, requested},
    runtime::Align,
    text::{PlacedLine, Session, SpanRun, Utf16Cursor, Value, content, for_each_run},
};
use loom_runtime::{binary::DecodeProfile, document::decode, model::Trust};

fn run(location: u32, length: u32) -> SpanRun {
    SpanRun {
        location,
        length,
        attributes: Value::Record(location),
        attribute_bytes: 0,
    }
}

#[test]
fn runtime_utf16_runs_keep_utf8_cluster_boundaries() {
    let text = "é🙂e\u{301}";
    let mut parts = Vec::new();
    for_each_run(text, &[run(0, 1), run(1, 2), run(3, 2)], |bytes, value| {
        parts.push((bytes, value));
        Ok(())
    })
    .unwrap();
    assert_eq!(
        parts,
        [
            (TableRange { start: 0, count: 2 }, Value::Record(0)),
            (TableRange { start: 2, count: 4 }, Value::Record(1)),
            (TableRange { start: 6, count: 3 }, Value::Record(3)),
        ]
    );
    for runs in [
        vec![run(0, 2), run(2, 3)],
        vec![run(0, 1), run(3, 2)],
        vec![run(0, 3)],
    ] {
        assert_eq!(for_each_run(text, &runs, |_, _| Ok(())), Err(Error::Index));
    }
    for_each_run(text, &[], |bytes, attrs| {
        assert_eq!(bytes.count, text.len() as u32);
        assert_eq!(attrs, Value::Null);
        Ok(())
    })
    .unwrap();
}

#[test]
fn utf16_cursor_rounds_down_inside_surrogates_and_rewinds() {
    for source in ["", "a\0b\n", "é🙂e\u{301}", "中👩🏽‍💻🇬🇧\r\nשלום\n"] {
        let units: Vec<_> = source.encode_utf16().collect();
        let mut cursor = Utf16Cursor::new(source);
        for at in (0..=units.len()).chain((0..=units.len()).rev()) {
            let prefix = String::from_utf16(&units[..at])
                .unwrap_or_else(|_| String::from_utf16(&units[..at - 1]).unwrap());
            assert_eq!(cursor.byte(at), prefix.len(), "{source:?} at {at}");
        }
        assert_eq!(cursor.byte(usize::MAX), source.len());
        assert_eq!(cursor.byte(0), 0);
    }
}

#[test]
fn runtime_line_origins_use_double_precision_until_placement() {
    let line = PlacedLine {
        line: 3,
        x: 100000001.25,
        baseline: 17.125,
    };
    let placed = TextLine::placed(9, line, [-100000000., 9.25]).unwrap();
    assert_eq!(
        (placed.block, placed.line, placed.x, placed.baseline),
        (9, 3, 1.25, 26.375)
    );
}

#[test]
fn a_guarded_text_is_measured_from_its_own_page() {
    let libraries = Libraries::standard();
    let options = Options {
        trust: loom_compiler::Trust::App,
        prelude: None,
        libraries: &libraries,
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    let reads_its_page = |guard: &str| {
        let source = format!(r#"VStack {{ Text("a **b** c").markdown(){guard} }}"#);
        let bytes = loom_compiler::compile(&source, &options).unwrap().document.encoded().unwrap();
        let session = Session::open(decode(&bytes, DecodeProfile::Bundled).unwrap(), Trust::App).unwrap();
        let at = session.instances().iter().position(|item| item.kind == Kind::Text as u8).unwrap();
        let (props, values) = (session.instances()[at].properties.slice(session.properties()).unwrap(), session.values());
        let (text, spans) = content(values, Kind::Text, props).unwrap();
        let Some(Value::String(words)) = props.iter().map(|p| p.value).find(|value| matches!(value, Value::String(_))) else { panic!() };
        let place = TextPlace {
            inner: Frame::default(),
            color: [0.; 4],
            suffix: None,
            hint: false,
            alignment: Align::Start,
            natural: false,
            indents_from_right: false,
            uncovered: 0.,
            marked: None,
            reveal: None,
        };
        requested(&session, at as u32, props, text, spans, place, |request| {
            request.span_values.string(words).is_ok_and(|read| std::ptr::eq(read, values.string(words).unwrap()))
        })
    };
    assert_eq!([reads_its_page(""), reads_its_page(".preventsCapture()")], [Ok(false), Ok(true)]);
}
