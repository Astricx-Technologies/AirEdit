//! Prepare disk-only tabs while the toolkit and the editor font start up.
//! Workers own no widgets. Each result is revalidated before use.
use super::{Draft, MAX_TABS};
use crate::files::{self, DiskStamp, Encoding};
use crate::large::{self, DocumentData};
use std::{path::Path, sync::Mutex, thread};

// Native large reads become the actual edit buffer. Bound the smaller or
// fallback reads separately because they need a copy when attached.
const COPY_LIMIT: u64 = 16 << 20;
const _: () = assert!(files::RESTORE_PREPARE_AT * MAX_TABS as u64 <= COPY_LIMIT);

struct Job<'a> {
    path: &'a Path,
    stamp: DiskStamp,
    encoding: Encoding,
    reservation: u64,
    page: Option<u64>,
    slot: &'a mut Option<DocumentData>,
}

impl Job<'_> {
    fn read(self) {
        *self.slot = match self.page {
            Some(index) => large::open_page(self.path, &self.stamp, index)
                .ok()
                .map(DocumentData::Large),
            None => files::load_for_restore(self.path, self.encoding, self.stamp.len())
                .ok()
                .filter(|file| file.stamp == self.stamp)
                .map(|file| DocumentData::Text(file.with_original())),
        };
    }
}

// Reserve for UTF-8 output, including expansion of single-byte input.
// The second limit bounds copying into widgets for buffers too small to adopt.
fn reservation(encoding: Encoding, size: u64) -> (u64, u64) {
    let bytes = match encoding {
        Encoding::Utf8 | Encoding::Utf8Bom => size,
        Encoding::Utf16Le | Encoding::Utf16Be => size.div_ceil(2).saturating_mul(3),
        Encoding::Latin1 => size.saturating_mul(2),
        Encoding::ShiftJis | Encoding::Windows1252 => size.saturating_mul(3),
    };
    let copy = if !cfg!(indexed_binding) {
        bytes
    } else if matches!(encoding, Encoding::Utf8 | Encoding::Utf8Bom) {
        if size < files::RESTORE_PREPARE_AT {
            size
        } else {
            0
        }
    } else {
        bytes.min(files::TRANSCODE_PREPARE_AT)
    };
    (bytes, copy)
}

fn plan<T>(tabs: &mut [Draft<T>], budget: u64) -> Vec<Job<'_>> {
    let mut budget = budget.min(files::MAX_EDIT_BYTES);
    let mut copy_budget = COPY_LIMIT;
    let mut jobs = Vec::new();
    for tab in tabs.iter_mut().take(MAX_TABS) {
        if budget == 0 {
            break;
        }
        let encoding = tab.format.encoding;
        if tab.text.is_some() {
            continue;
        }
        let Some(path) = tab.path.as_deref() else {
            continue;
        };
        let Ok(Some(stamp)) = DiskStamp::read(path) else {
            continue;
        };
        let (reservation, copy) = if tab.large_page.is_some() {
            large::page_reservation(stamp.len())
        } else {
            reservation(encoding, stamp.len())
        };
        if reservation > budget || copy > copy_budget {
            continue;
        }
        copy_budget -= copy;
        budget -= reservation;
        jobs.push(Job {
            path,
            stamp,
            encoding,
            reservation,
            page: tab.large_page,
            slot: &mut tab.preloaded,
        });
    }
    jobs
}

pub(super) fn run<T, R>(tabs: &mut [Draft<T>], budget: u64, prepare: impl FnOnce() -> R) -> R {
    let mut jobs = plan(tabs, budget);
    // Count the bounded read, not the file's total length. A handful of
    // multi-gigabyte log paths should not start extra reader threads.
    let bytes: u64 = jobs
        .iter()
        .map(|job| {
            if job.page.is_some() {
                job.stamp.len().min(large::MAX_PAGE_READ)
            } else {
                job.stamp.len()
            }
        })
        .sum();
    if bytes < COPY_LIMIT {
        let prepared = prepare();
        for job in jobs {
            job.read();
        }
        return prepared;
    }
    // Start long reads first, retaining one result slot per original tab.
    jobs.sort_unstable_by_key(|job| job.reservation);
    let helpers = if bytes < 48 << 20 { 1 } else { 2 };
    let helpers = helpers
        .min(jobs.len())
        .min(thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(1)));
    let queue = Mutex::new(jobs);
    let drain = || loop {
        let next = queue.lock().unwrap().pop();
        let Some(job) = next else { break };
        job.read();
    };
    thread::scope(|scope| {
        for _ in 0..helpers {
            // If the OS declines a thread, the session reader drains its work.
            let _ = thread::Builder::new()
                .name("file-restore".into())
                .spawn_scoped(scope, drain);
        }
        let prepared = prepare();
        drain();
        prepared
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn disk_tab(path: &Path) -> Draft {
        serde_json::from_value(serde_json::json!({
            "name":"events", "path":path, "cursor":0,
            "format":{"encoding":"Utf8","line_ending":"CrLf","mixed":false}
        }))
        .unwrap()
    }

    #[test]
    fn pages_share_the_copy_limit_and_never_read_unsaved_tabs() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("telemetry.log");
        fs::File::create(&path).unwrap().set_len(64 << 20).unwrap();
        let mut tabs: Vec<_> = (0..MAX_TABS)
            .map(|index| {
                let mut tab = disk_tab(&path);
                tab.large_page = Some(index as u64);
                tab
            })
            .collect();
        tabs[0].text = Some("my unsaved work".into());
        let (cost, copy) = large::page_reservation(u64::MAX);
        assert!(plan(&mut tabs, cost - 1).is_empty());
        let jobs = plan(&mut tabs, cost * 2);
        assert_eq!(jobs.len(), 2);
        assert_eq!((jobs[0].page, jobs[1].page), (Some(1), Some(2)));
        let jobs = plan(&mut tabs, files::MAX_EDIT_BYTES);
        assert_eq!(jobs.len(), (COPY_LIMIT / copy) as usize);
        assert!(jobs.iter().map(|j| j.reservation).sum::<u64>() <= files::MAX_EDIT_BYTES);
    }

    #[test]
    fn page_recovery_checks_index_and_revalidates_rotated_or_missing_logs() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("events.log");
        fs::write(
            &path,
            "x".repeat(large::PAGE_BYTES as usize) + "private page\r\n",
        )
        .unwrap();
        let mut tabs = [0, 1, 1, 1, 1].map(|page| {
            let mut tab = disk_tab(&path);
            tab.large_page = Some(page);
            tab
        });
        tabs[4].text = Some("pending edits".into());
        run(&mut tabs, files::MAX_EDIT_BYTES, || ());
        assert!(tabs[4].preloaded.is_none());
        let checkpoint = serde_json::to_string(&tabs).unwrap();
        assert!(!checkpoint.contains("private page"));
        assert!(checkpoint.contains("pending edits"));
        let Some(DocumentData::Large(opened)) = &tabs[1].preloaded else {
            panic!("Expected preloaded page")
        };
        let bytes = opened.text.as_ptr();
        let recovered = tabs[1].reopen_page(&path, 1).unwrap();
        assert_eq!(recovered.text.as_ptr(), bytes);
        assert_eq!(recovered.text, "private page\n");
        let changed_index = tabs[0].reopen_page(&path, 1).unwrap();
        assert_eq!(changed_index.text, recovered.text);
        fs::write(&path, "rotated\r\n").unwrap();
        let rotated = tabs[2].reopen_page(&path, 1).unwrap();
        assert_eq!(rotated.page.index, 0);
        assert_eq!(rotated.text, "rotated\n");
        fs::remove_file(&path).unwrap();
        assert!(tabs[3].reopen_page(&path, 1).is_err());
    }

    #[test]
    fn transcode_budget_includes_utf8_expansion_and_skips_oversized_tabs() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("data");
        fs::write(&path, [65; 10]).unwrap();
        let mut tabs = [
            Encoding::Windows1252,
            Encoding::ShiftJis,
            Encoding::Latin1,
            Encoding::Utf16Le,
            Encoding::Utf16Be,
            Encoding::Utf8Bom,
        ]
        .map(|encoding| {
            let mut tab = disk_tab(&path);
            tab.format.set_encoding(encoding);
            tab
        });
        let planned: Vec<_> = plan(&mut tabs, 75)
            .iter()
            .map(|j| (j.encoding, j.reservation))
            .collect();
        assert_eq!(
            planned,
            [
                (Encoding::Windows1252, 30),
                (Encoding::ShiftJis, 30),
                (Encoding::Utf16Le, 15)
            ]
        );
        assert_eq!(reservation(Encoding::Utf16Be, 3).0, 6);
        assert_eq!(reservation(Encoding::Latin1, u64::MAX).0, u64::MAX);
    }

    #[test]
    fn preloaded_decoded_text_is_revalidated_and_invalid_files_do_not_replace_edits() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().canonicalize().unwrap();
        let path = folder.join("records");
        let bad = folder.join("bad");
        fs::write(&path, [0xe9, 0x00, b'\r', 0, b'\n', 0].repeat(180_000)).unwrap();
        fs::write(&bad, [0xff, 0xfe, 0xd8]).unwrap();
        let mut tabs = [disk_tab(&path), disk_tab(&bad)];
        for tab in &mut tabs {
            tab.format.set_encoding(Encoding::Utf16Le);
        }
        run(&mut tabs, files::MAX_EDIT_BYTES, || ());
        let Some(DocumentData::Text(file)) = &tabs[0].preloaded else {
            panic!("Expected text")
        };
        assert!(file.format.utf16_no_bom);
        assert_eq!(file.text.as_str(), "é\n".repeat(180_000));
        assert_eq!(file.original.as_ref().unwrap().as_str(), file.text.as_str());
        #[cfg(indexed_binding)]
        assert!(matches!(file.text, files::Text::Prepared(_)));
        assert!(tabs[1].preloaded.is_none());
        assert!(tabs[1].reopen(&bad).is_err());
        fs::write(&path, b"\xff\xfeA\0").unwrap();
        let changed = tabs[0].reopen(&path).unwrap();
        assert_eq!(changed.text.as_str(), "A");
        assert!(!changed.format.utf16_no_bom);
    }

    #[test]
    fn restored_utf8_files_keep_their_content_on_both_sides_of_the_native_threshold() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().canonicalize().unwrap().join("content");
        let threshold = files::RESTORE_PREPARE_AT as usize;
        for size in [threshold - 1, threshold, threshold + 1] {
            for encoding in [Encoding::Utf8, Encoding::Utf8Bom] {
                let mut source = "\u{feff}東京\r\nहिन्दी\n".as_bytes().to_vec();
                source.resize(size, b'x');
                fs::write(&path, &source).unwrap();
                let (text, format) = files::decode(source, Some(encoding)).unwrap();
                let mut tabs = [disk_tab(&path)];
                tabs[0].format.set_encoding(encoding);
                run(&mut tabs, size as u64, || ());
                let Some(DocumentData::Text(file)) = &tabs[0].preloaded else {
                    panic!("Missing preloaded file")
                };
                #[cfg(indexed_binding)]
                assert_eq!(
                    matches!(file.text, files::Text::Prepared(_)),
                    size >= threshold
                );
                assert_eq!(file.format, format);
                assert_eq!(file.text.as_str(), text);
                assert_eq!(file.original.as_ref().unwrap().as_str(), text);
                // The already prepared file cannot override a more recent save.
                fs::write(&path, "new\r\n").unwrap();
                assert_eq!(tabs[0].reopen(&path).unwrap().text.as_str(), "new\n");
            }
        }
    }

    #[test]
    fn native_preparation_never_replaces_a_draft_or_accepts_bad_utf8() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().canonicalize().unwrap().join("content");
        let mut content = vec![b'a'; files::RESTORE_PREPARE_AT as usize];
        let mut tabs = [disk_tab(&path), disk_tab(&path)];
        tabs[1].text = Some("My edits".into());
        for byte in [0, 0xff, b'b'] {
            content[1024] = byte;
            fs::write(&path, &content).unwrap();
            run(&mut tabs, files::MAX_EDIT_BYTES, || ());
            assert_eq!(tabs[0].preloaded.is_some(), byte == b'b');
            assert!(tabs[1].preloaded.is_none());
            assert_eq!(tabs[1].text.as_deref(), Some("My edits"));
        }
    }

    #[test]
    fn small_tabs_beyond_the_first_32_share_one_copy_limit() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("data");
        let f = fs::File::create(&path).unwrap();
        let mut tabs: Vec<_> = (0..=MAX_TABS).map(|_| disk_tab(&path)).collect();
        f.set_len(256 << 10).unwrap();
        let expected = if cfg!(indexed_binding) { MAX_TABS } else { 64 };
        assert_eq!(plan(&mut tabs, files::MAX_EDIT_BYTES).len(), expected);
        // Latin-1 can expand to twice its input size. The copy budget
        // remains shared even when UTF-8 allocations are adoptable.
        for tab in &mut tabs {
            tab.format.set_encoding(Encoding::Latin1);
        }
        assert_eq!(plan(&mut tabs, files::MAX_EDIT_BYTES).len(), 32);
        f.set_len(1).unwrap();
        assert_eq!(plan(&mut tabs, files::MAX_EDIT_BYTES).len(), MAX_TABS);
    }

    #[cfg(indexed_binding)]
    #[test]
    fn native_reservations_skip_oversized_files_and_share_a_single_budget() {
        let root = tempfile::tempdir().unwrap();
        let mut tabs: Vec<_> = [129_u64, 64, 65, 63, 8, 1, 2]
            .into_iter()
            .map(|mib| {
                let path = root.path().join(mib.to_string());
                fs::File::create(&path).unwrap().set_len(mib << 20).unwrap();
                disk_tab(&path)
            })
            .collect();
        let sizes: Vec<_> = plan(&mut tabs, u64::MAX)
            .iter()
            .map(|job| job.stamp.len() >> 20)
            .collect();
        assert_eq!(sizes, [64, 63, 1]);
    }

    #[test]
    fn late_edits_and_failed_preloads_leave_the_regular_reopen_path_intact() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().canonicalize().unwrap();
        let path = dir.join("growing");
        let other = dir.join("other");
        let invalid = dir.join("invalid");
        fs::write(&path, "old").unwrap();
        fs::write(&other, "next\r\n").unwrap();
        fs::write(&invalid, [0xff]).unwrap();
        let mut tabs = [
            disk_tab(&path),
            disk_tab(&other),
            disk_tab(&invalid),
            disk_tab(&dir),
        ];
        let returned = run(&mut tabs, 10, || {
            fs::write(&path, "changed while loading").unwrap();
            12
        });
        assert_eq!(returned, 12);
        assert!(tabs[0].preloaded.is_none());
        let Some(DocumentData::Text(file)) = &tabs[1].preloaded else {
            panic!("Expected text")
        };
        assert_eq!(file.text.as_str(), "next\n");
        assert!(tabs[2].preloaded.is_none() && tabs[3].preloaded.is_none());
        assert_eq!(
            tabs[0].reopen(&path).unwrap().text.as_str(),
            "changed while loading"
        );
        assert!(tabs[2].reopen(&invalid).is_err());
    }
}
