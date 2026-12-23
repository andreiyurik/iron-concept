use iron_config::yaml::{line_col, parse};

fn read(src: &str) -> Result<(), (usize, usize, String, String)> {
    let (root, problems) = parse(src);
    match problems.first() {
        None => {
            assert!(root.is_some(), "{src:?}");
            Ok(())
        }
        Some(p) => {
            assert!(p.syntax && root.is_none(), "{src:?}: {problems:?}");
            let (line, col) = line_col(src, p.span.start);
            Err((line, col, p.message.clone(), p.hint.clone().unwrap_or_default()))
        }
    }
}

#[test]
fn req_cfg_005_a_misplaced_entry_is_an_error_where_it_stands_with_a_way_out() {
    let cases = [
        (
            "plc:\n  host: 10.0.0.1\n    order: DCBA\n",
            (3, 5),
            "`order` is indented by 4",
            "Indent `order` by 2 spaces. To put it inside `host`",
        ),
        ("plc:\n  host: 10.0.0.1\n order: DCBA\n", (3, 2), "`order` is indented by 1", "by 0 spaces, or by 2 to put it inside `plc`"),
        ("a:\n  - p: 1\n   - q: 1\n", (3, 4), "indented by 3 spaces, and the items before it by 2", "same column"),
        ("a:\n  - p: 1\n      q: 1\n", (3, 7), "`q` is indented by 6", "Indent `q` by 4 spaces"),
        ("a: b: c\n", (1, 5), "second colon", "double quotes: \"b: c\""),
        ("a:\n  x: \"b\" y: 1\n", (2, 10), "after the closing quote", "new line"),
        ("a:\n  r: [0, 1] 2\n", (2, 13), "`2` does not belong here", "Remove it"),
        ("a:\n  x: { t: 1 }}\n", (2, 14), "`}` does not belong here", "Remove it"),
        ("a:\n  x: {t: 1, u:{ v: 2 } }\n", (2, 15), "needs a space", "Write `u: {`"),
        ("a:\n  x: [b, ,c]\n", (2, 9), "nothing between two commas", "Remove one comma"),
        ("a:\n  x: { - b: 1 }\n", (2, 8), "cannot start with `-`", "quotes"),
        ("a:\r  x: 1\r  y: 2\r", (1, 3), "a line ends with a lone carriage return (CR)", "Save the file with LF or CRLF line ends"),
        ("# note\ra: 1\nb: 2\n", (1, 7), "a line ends with a lone carriage return (CR)", "Save the file with LF or CRLF line ends"),
        ("a:\n  x: one\n  two\n", (3, 3), "neither a `name: value` nor a part of the line above", "indent the line"),
        ("a:\n  x: @b\n", (2, 6), "cannot start with `@`", "\"@b\""),
    ];
    for (src, at, message, hint) in cases {
        let (line, col, said, hinted) = read(src).expect_err(src);
        assert_eq!((line, col), at, "{src:?}: {said} | {hinted}");
        assert!(said.contains(message) && hinted.contains(hint), "{src:?}: {said} | {hinted}");
    }
}

#[test]
fn req_cfg_005_every_well_formed_layout_is_read() {
    let sources = [
        "a:\n    x: 1\n    y:\n     z: 2\nb:\n  c: 3\n",
        "a:\n- 1\n- 2\nb:\n  - p: 1\n    q: 2\n  -\n    p: 3\n",
        "# first\na: # after a key\n  # alone\n  x: 1 # after a value\n    # deeper\n\n  y: { t: 1, u: [1, 2], }\n",
        "a:\n  x: one\n    two\n  y: \"one\n    two\"\n",
        "a:\r\n  x: 1\r\n  y: \"q\"\r\n",
        "\u{feff}a:\n  x: 1\n  y: 2\n",
        "---\na: 1\n...\n",
        "\u{feff}# written on Windows\r\na: 1\r\n",
        "\u{feff}# only a comment above\n\n# and one more\na:\n  x: 1\n",
        "--- # start\na: 1\n... # end\n",
        "\u{feff}# was: { x: &old 'it, *y }\na: 1\n",
        "a:\n  url: modbus://plc/holding/0?x=1#y\n  time: 10:30\n  text: it's [fine] here, isn't it\n  quoted: 'it''s \"fine\"'\n",
        "a:\n  x:\n  y: {}\n  z: []\n  \"k\": \"\\\"\"\n",
    ];
    for src in sources {
        assert_eq!(read(src), Ok(()), "{src:?}");
    }
    for src in ["\u{feff}# only a comment\r\n", "\u{feff}", "# only a comment\n"] {
        let (_, problems) = parse(src);
        assert!(problems.is_empty(), "{src:?}: {problems:?}");
    }
}
