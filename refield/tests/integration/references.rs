//! Fields with `ref`, which store a reference to the field of the source.

use refield::{Refield, refield};

struct Tls {
    cert: String,
    key: String,
}

struct Raw {
    host: String,
    tags: Vec<String>,
    port: u16,
    tls: Tls,
}

fn raw() -> Raw {
    Raw {
        host: "host".into(),
        tags: vec!["a".into(), "b".into()],
        port: 80,
        tls: Tls {
            cert: "cert".into(),
            key: "secret".into(),
        },
    }
}

/// The struct has `ref`, and two of its fields have `ref = false`.
#[derive(Refield)]
#[refield(ref)]
struct Partly<'a> {
    host: &'a str,
    #[refield(ref = false)]
    tags: &'a mut Vec<String>,
    #[refield(ref = false)]
    port: u16,
}

#[test]
fn a_field_takes_back_what_is_said_for_all() {
    struct Raw<'a> {
        host: String,
        tags: &'a mut Vec<String>,
        port: u16,
    }

    let mut tags = Vec::new();
    let raw = Raw {
        host: "host".into(),
        tags: &mut tags,
        port: 80,
    };
    let partly = refield!(Partly { ..raw });
    partly.tags.push(partly.host.into());
    assert_eq!(partly.port, 80);
    assert_eq!(raw.host, "host");
    assert_eq!(tags, ["host"]);
}

#[derive(Refield, Debug, PartialEq, Eq)]
struct View<'a> {
    #[refield(ref)]
    host: &'a str,
    #[refield(ref)]
    tags: &'a [String],
    port: u16,
    key: &'a str,
}

#[test]
fn a_view_borrows_from_the_source() {
    fn view(raw: &Raw) -> View<'_> {
        refield!(View {
            key: &raw.tls.key,
            ..raw
        })
    }

    let raw = raw();
    let borrowed = view(&raw);
    assert!(std::ptr::eq(borrowed.host, raw.host.as_str()));
    assert!(std::ptr::eq(borrowed.tags, raw.tags.as_slice()));
    assert_eq!((borrowed.port, borrowed.key), (80, "secret"));

    // The view borrows only some fields, so another one can be moved out.
    let cert = raw.tls.cert;
    let borrowed = refield!(View { key: "", ..raw });
    assert_eq!((borrowed.host, &*cert), ("host", "cert"));
}

// No field can be moved out of a struct that implements `Drop`, but fields can be borrowed.
struct Guarded {
    name: String,
}

impl Drop for Guarded {
    fn drop(&mut self) {
        self.name.clear();
    }
}

#[derive(Refield, Debug, PartialEq, Eq)]
struct Named<'a> {
    #[refield(ref)]
    name: &'a str,
}

#[test]
fn a_source_with_a_destructor_can_be_borrowed() {
    let guarded = Guarded {
        name: "guarded".into(),
    };
    assert_eq!(refield!(Named { ..guarded }).name, "guarded");
}

struct Frame {
    head: u8,
    body: [u8; 3],
}

#[derive(Refield)]
struct FrameView<'a> {
    head: u8,
    #[refield(ref)]
    body: &'a [u8],
}

const fn frame_view(frame: &Frame) -> FrameView<'_> {
    refield!(FrameView { ..frame })
}

static FRAME: Frame = Frame {
    head: 1,
    body: [2, 3, 4],
};
static FRAME_VIEW: FrameView<'static> = frame_view(&FRAME);

#[test]
fn views_can_be_built_in_const_contexts() {
    assert_eq!((FRAME_VIEW.head, FRAME_VIEW.body), (1, &[2, 3, 4][..]));
}
