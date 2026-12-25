//! STD-2.10 / STD-3.7: the bounds of standard input lines and file reads, at
//! small limits (the real ones are exercised by the CLI engine tests).

use ravum_lang_codegen::bounded_read::{rv_bounded_file, rv_bounded_line};

fn lines(input: &[u8], max: usize) -> Vec<Result<Option<String>, String>> {
    let mut input = input;
    let mut read = Vec::new();
    loop {
        let line = rv_bounded_line(&mut input, max);
        let end = !matches!(line, Ok(Some(_)));
        read.push(line);
        if end {
            return read;
        }
    }
}

#[test]
fn a_line_is_bounded_without_counting_its_newline() {
    let ok = |s: &str| Ok(Some(s.to_string()));
    assert_eq!(
        lines(b"abcd\nab\r\nz", 4),
        [ok("abcd"), ok("ab"), ok("z"), Ok(None)]
    );
    assert_eq!(lines(b"abcd", 4), [ok("abcd"), Ok(None)]);
    let long = Err("line longer than 4 bytes".to_string());
    assert_eq!(lines(b"abcde\n", 4), std::slice::from_ref(&long));
    assert_eq!(lines(b"abcde", 4), [long]);
    assert_eq!(
        lines(b"\xff\n", 4),
        [Err("stream did not contain valid UTF-8".to_string())]
    );
}

#[test]
fn a_file_is_bounded_by_what_is_read() {
    let path = std::env::temp_dir().join(format!("ravum-bounded-{}", std::process::id()));
    let name = path.to_str().unwrap();
    std::fs::write(&path, "abcd").unwrap();
    assert_eq!(rv_bounded_file(name, 4), Ok("abcd".to_string()));
    let large = Err("file larger than 3 bytes".to_string());
    assert_eq!(rv_bounded_file(name, 3), large);
    std::fs::write(&path, [0xff]).unwrap();
    assert_eq!(
        rv_bounded_file(name, 4),
        Err("stream did not contain valid UTF-8".to_string())
    );
    std::fs::remove_file(&path).unwrap();
    assert!(rv_bounded_file(name, 4).is_err());
    // A device declares no size: only the bounded read stops it.
    #[cfg(unix)]
    assert_eq!(rv_bounded_file("/dev/zero", 3), large);
}
