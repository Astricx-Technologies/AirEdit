//! FLTK buffers belong to the event thread. Build one consistent pair in
//! short turns, then let one worker per window prepare its indices and diff.
//! Pending requests hold only metadata and references to completed snapshots.
use super::*;
use crate::workbench::{CompareReuse, Comparison, PreparedComparison};
use std::{collections::VecDeque, time::Instant};

type Disk = (PathBuf, Option<crate::files::Encoding>);
const BLOCKS_PER_TURN: usize = 24;

#[derive(Default)]
pub(super) struct Queue {
    jobs: VecDeque<Job>,
    scheduled: bool,
    pub(super) preparing_transfer: bool,
    running: Option<Running>,
}

impl Queue {
    // Bind Find to the specific comparison, including jobs that were already
    // dispatched in the same event turn. An error drops the query with the job.
    pub(super) fn restore_find(&mut self, ids: [u64; 2], query: String) {
        if let Some(job) = self
            .running
            .as_mut()
            .filter(|job| job.page.is_none() && job.ids == ids)
        {
            job.workspace_find = Some(query);
        } else if let Some(job) = self
            .jobs
            .iter_mut()
            .find(|job| job.source.page.is_none() && job.source.ids == ids)
        {
            job.workspace_find = Some(query);
        }
    }
    pub(super) fn copying(&self) -> bool {
        self.scheduled
    }
}

struct Running {
    workspace_find: Option<String>,
    focus: Option<documents::OpenFocus>,
    ids: [u64; 2],
    page: Option<u64>,
    revisions: [u64; 2],
}

struct Job {
    workspace_find: Option<String>,
    focus: Option<documents::OpenFocus>,
    source: Comparison,
    disk: Option<Disk>,
    reuse: [CompareReuse; 2],
    #[cfg(feature = "desktop-qa")]
    stats: CopyStats,
}

#[cfg(feature = "desktop-qa")]
#[derive(Default)]
struct CopyStats {
    turns: usize,
    longest: f64,
    bytes: usize,
    started: Option<Instant>,
}

impl Job {
    // Validate both sides, even a side already copied in an earlier turn.
    fn read(
        &mut self,
        docs: &[Document],
        started: Instant,
        previous: Option<&Comparison>,
    ) -> Result<bool, &'static str> {
        let data = &mut self.source;
        let mut blocks = 0;
        for side in 0..2 {
            let (snapshot, peer) = if side == 0 {
                (&mut data.before, &data.after)
            } else {
                (&mut data.after, &data.before)
            };
            let prior = previous.and_then(|comparison| {
                let i = comparison.ids.iter().position(|&id| id == data.ids[side])?;
                Some((
                    [&comparison.before, &comparison.after][i],
                    comparison.revisions[i],
                ))
            });
            if side == 0 && self.disk.is_some() {
                continue;
            }
            let doc = docs
                .iter()
                .find(|d| d.id == data.ids[side])
                .filter(|d| !d.private && d.large.is_none())
                .ok_or("A comparison source is no longer available.")?;
            let len = doc.buffer.len() as usize;
            if len > crate::tools::DIFF_BYTES {
                return Err("Comparison exceeds 128 MiB per side.");
            }
            let revision = doc.buffer.revision();
            if data.revisions[side] != revision {
                data.revisions[side] = revision;
                *snapshot = Default::default();
                self.reuse[side] = CompareReuse::default();
            }
            if snapshot.len() == len {
                continue;
            }
            while snapshot.len() < len {
                if blocks > 0
                    && (blocks == BLOCKS_PER_TURN || started.elapsed().as_micros() >= 1300)
                {
                    return Ok(false);
                }
                let reuse = &mut self.reuse[side];
                if snapshot.len() == 0
                    && let Some((previous, base)) = prior
                {
                    *reuse = CompareReuse::plan(previous, base, &doc.buffer);
                }
                let count = reuse.advance(snapshot, len);
                if count == 0 {
                    break;
                }
                #[cfg(feature = "desktop-qa")]
                let old = snapshot.len();
                doc.buffer.append_comparison(
                    count,
                    snapshot,
                    prior.map(|(source, _)| source),
                    peer,
                )?;
                #[cfg(feature = "desktop-qa")]
                {
                    self.stats.bytes += snapshot.len() - old;
                }
                blocks += 1;
            }
        }
        Ok(true)
    }

    fn prepare(mut self) -> Result<PreparedComparison, String> {
        let Some((path, encoding)) = self.disk else {
            return self.source.prepare_checked();
        };
        let original =
            crate::files::load_for_editing(&path, encoding, crate::tools::DIFF_BYTES as u64)
                .map_err(|error| format!("Could not compare {}. {error}", path.display()))?;
        self.source.before = self.source.after.disk_peer(&original.text)?;
        let mut data = self.source.prepare_checked()?;
        if encoding.is_some() {
            data.source.original = format!("Saved · {}", data.source.original);
        }
        data.loaded = Some(Box::new(original));
        Ok(data)
    }
}

impl Editor {
    pub(super) fn queue_compare(&mut self, source: Comparison, disk: Option<Disk>) {
        let focus = source.page.is_none().then(|| self.open_focus());
        self.queue_from(source, disk, focus);
    }

    pub(super) fn queue_from(
        &mut self,
        source: Comparison,
        disk: Option<Disk>,
        focus: Option<documents::OpenFocus>,
    ) {
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if source.page.is_none() {
            visual_qa::native::log_peak_rss("buffers ready");
        }
        if source.page.is_none() {
            // A second click must not open another tab or pin another pair of
            // snapshots. The first request follows edits until it is ready.
            if self
                .comparisons
                .running
                .as_ref()
                .is_some_and(|r| r.page.is_none() && r.ids == source.ids)
                || self
                    .comparisons
                    .jobs
                    .iter()
                    .any(|j| j.source.page.is_none() && j.source.ids == source.ids)
            {
                return;
            }
            if self.comparisons.jobs.len() >= documents::MAX_TABS {
                self.ui.notice("Wait for a comparison to finish.");
                return;
            }
            self.ui.notice("Comparing files…");
        }
        self.comparisons.jobs.push_back(Job {
            workspace_find: None,
            focus,
            source,
            disk,
            reuse: Default::default(),
            #[cfg(feature = "desktop-qa")]
            stats: CopyStats::default(),
        });
        if !self.comparisons.scheduled && self.comparisons.running.is_none() {
            self.copy_comparison();
        }
    }

    fn schedule_comparison(&mut self) {
        if self.comparisons.jobs.is_empty()
            || self.comparisons.scheduled
            || self.comparisons.running.is_some()
        {
            return;
        }
        // Sending immediately would drain every block in the same event turn.
        self.comparisons.scheduled = true;
        let sender = self.sender;
        app::add_timeout3(0.0003, move |_| sender.send(Message::CompareCopy));
    }

    pub(super) fn copy_comparison(&mut self) {
        let started = Instant::now();
        self.comparisons.scheduled = false;
        let Some(mut job) = self.comparisons.jobs.pop_front() else {
            return;
        };
        if let Some(id) = job.source.page {
            let Some(view) = self.pages.get_mut(&id).and_then(|p| p.comparison.as_mut()) else {
                self.schedule_comparison();
                return;
            };
            // A new edit or option change will schedule a fresh pass once typing
            // pauses. A side swap is a separate request using the same strings.
            if job.source.ids == view.source().ids
                && (job.source.ignore != view.whitespace.value()
                    || job.source.keyed != view.options()
                    || (view.is_current() && !view.rescanning)
                    || job.source.revisions != view.current())
            {
                view.pending = false;
                self.schedule_comparison();
                return;
            }
        }
        // Borrow the displayed pair only during this turn. Never pin an
        // obsolete snapshot just because more jobs are queued.
        let result = {
            let previous = job
                .source
                .page
                .and_then(|id| self.pages.get(&id))
                .and_then(|p| p.comparison.as_ref())
                .map(|view| view.source());
            job.read(&self.documents, started, previous.as_deref())
        };
        #[cfg(feature = "desktop-qa")]
        {
            let stats = &mut job.stats;
            stats.turns += 1;
            stats.longest = stats.longest.max(started.elapsed().as_secs_f64() * 1e3);
            let elapsed = stats.started.get_or_insert(started).elapsed().as_secs_f64() * 1e3;
            if matches!(result, Ok(true)) {
                let mode = if job.source.page.is_some() {
                    "refresh"
                } else {
                    "open"
                };
                eprintln!(
                    "Compare snapshot {mode}, {} bytes, {} turns, longest UI {:.3} ms, elapsed {:.3} ms",
                    stats.bytes, stats.turns, stats.longest, elapsed
                );
            }
        }
        if matches!(result, Ok(false)) {
            self.comparisons.jobs.push_front(job);
            self.schedule_comparison();
            return;
        }
        #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
        if job.source.page.is_none() {
            job.source.before.report_storage(&job.source.after);
            visual_qa::native::log_peak_rss("immutable snapshots");
        }
        self.comparisons.running = Some(Running {
            workspace_find: job.workspace_find.take(),
            focus: job.focus.take(),
            ids: job.source.ids,
            page: job.source.page,
            revisions: job.source.revisions,
        });
        if let Err(reason) = result {
            self.comparison_ready(Err(reason.into()));
            return;
        }
        let sender = self.sender;
        if std::thread::Builder::new()
            .name("compare".into())
            .spawn(move || {
                #[cfg(feature = "desktop-qa")]
                let started = Instant::now();
                let result = job.prepare();
                #[cfg(all(target_os = "macos", feature = "desktop-qa"))]
                visual_qa::native::log_peak_rss("line indexes");
                #[cfg(feature = "desktop-qa")]
                eprintln!(
                    "Compare worker {:.3} ms",
                    started.elapsed().as_secs_f64() * 1e3
                );
                sender.send(Message::ComparisonReady(Box::new(result)));
            })
            .is_err()
        {
            self.comparison_ready(Err("Could not start the comparison worker.".into()));
        }
    }

    pub(super) fn comparison_ready(&mut self, result: Result<PreparedComparison, String>) {
        #[cfg(feature = "desktop-qa")]
        let started = Instant::now();
        let Some(running) = self.comparisons.running.take() else {
            return;
        };
        if let (Some(id), Err(reason)) = (running.page, &result) {
            if let Some(view) = self.pages.get_mut(&id).and_then(|p| p.comparison.as_mut()) {
                view.failed(running.revisions);
                if self.document().id == id {
                    self.ui.notice(reason);
                }
            }
        } else {
            let previous = self.document().id;
            self.finish_compare(result, running.focus);
            if let Some(search) = running.workspace_find
                && previous != self.document().id
                && self
                    .pages
                    .get(&self.document().id)
                    .and_then(|p| p.comparison.as_ref())
                    .is_some_and(|view| view.source().ids == running.ids)
            {
                self.restore_query(&search);
            }
        }
        #[cfg(feature = "desktop-qa")]
        eprintln!(
            "Compare install UI {:.3} ms",
            started.elapsed().as_secs_f64() * 1e3
        );
        self.schedule_comparison();
    }
}
