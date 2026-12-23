use std::fmt::Display;
use std::io::{stderr, stdout, ErrorKind, Write};
use std::sync::OnceLock;

static CUT_SHORT: OnceLock<String> = OnceLock::new();

macro_rules! say {
    ($($text:tt)*) => {
        $crate::console::show(format_args!("{}\n", format_args!($($text)*)))
    };
}

pub(crate) use say;

pub fn show(text: impl Display) {
    let mut reader = stdout().lock();
    if let Err(e) = write!(reader, "{text}").and_then(|()| reader.flush()) {
        if e.kind() != ErrorKind::BrokenPipe {
            let _first_reason_stays = CUT_SHORT.set(e.to_string());
        }
    }
}

pub fn cut_short() -> Option<&'static str> {
    CUT_SHORT.get().map(String::as_str)
}

pub fn complain(text: impl Display) {
    let _reader_may_have_left = writeln!(stderr().lock(), "{text}");
}
