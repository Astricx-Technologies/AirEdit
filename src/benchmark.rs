use crate::{large, search};
use std::{io, path::PathBuf, sync::atomic::AtomicBool, time::Instant};

#[cfg(test)]
#[test]
fn stdin_is_bounded_and_normalizes_newlines() {
    assert_eq!(
        crate::read_stdin("हैलो\r\nمرحبًا🙂".as_bytes()).unwrap(),
        "हैलो\nمرحبًا🙂"
    );
    assert!(crate::read_stdin(&b"a\0b"[..]).is_err());
    assert!(crate::read_stdin(&b"\xff"[..]).is_err());
    assert!(crate::read_stdin(std::io::repeat(b'x')).is_err());
}

pub fn run(paths: &[PathBuf]) -> io::Result<()> {
    let pattern =
        search::pattern("tail-marker", search::Options::default()).expect("benchmark query");
    println!("file\tfile_bytes\tloaded_text_bytes\topen_ms\tsearch_ms\tmatches");
    for path in paths {
        let length = path.metadata()?.len();
        let start = Instant::now();
        let document = large::open(path, None)?;
        let open = start.elapsed();
        let search_start = Instant::now();
        let (loaded, matches) = match document {
            large::DocumentData::Text(file) => (
                file.text.len(),
                search::matches(&pattern, &file.text).len() as u64,
            ),
            large::DocumentData::Large(file) => (
                file.text.len(),
                large::scan(
                    &file.path,
                    &file.stamp,
                    &pattern,
                    &AtomicBool::new(false),
                    0,
                    |_| {},
                )?
                .total,
            ),
        };
        println!(
            "{}\t{length}\t{loaded}\t{:.2}\t{:.2}\t{matches}",
            path.file_name().unwrap_or_default().to_string_lossy(),
            open.as_secs_f64() * 1000.,
            search_start.elapsed().as_secs_f64() * 1000.,
        );
    }
    Ok(())
}
