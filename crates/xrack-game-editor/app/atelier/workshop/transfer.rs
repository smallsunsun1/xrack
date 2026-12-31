use super::*;
use std::sync::atomic::{AtomicBool, AtomicUsize};
use std::thread::{Builder, JoinHandle};

pub(super) struct CopyJob {
    pub total: usize,
    progress: Arc<AtomicUsize>,
    cancel: Arc<AtomicBool>,
    job: Option<JoinHandle<Result<PathBuf>>>,
}
impl Drop for CopyJob {
    fn drop(&mut self) {
        if let Some(job) = self.job.take() {
            self.cancel.store(true, Ordering::Relaxed);
            let _ = job.join();
        }
    }
}
impl CopyJob {
    pub fn stop(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
    pub fn done(&self) -> usize {
        self.progress.load(Ordering::Relaxed)
    }
}
impl Session {
    pub(in super::super) fn selection_file(&mut self, op: &str, path: &Path) -> Result<()> {
        let w = &mut self.work;
        if w.tab != Some(Tab::Assets) || w.worker.is_some() || w.transfer.is_some() {
            return Err("Wait for the project index".into());
        }
        let index = w
            .catalog
            .as_ref()
            .ok_or("Choose the project directory")?
            .clone();
        if op == "work-list" {
            w.checked = index.read_selection(path)?;
            w.anchor = None;
            w.query.clear();
            w.page = 0;
            w.facet = 6;
            w.focus = None;
            w.message = "restored".into();
            return self.relist();
        }
        let total = index.selection(&w.checked)?.files.len();
        let parent = path.to_owned();
        let selected = w.checked.clone();
        w.copied = None;
        if w.interactive {
            let progress = Arc::new(AtomicUsize::new(0));
            let cancel = Arc::new(AtomicBool::new(false));
            let (notify, stop) = (progress.clone(), cancel.clone());
            let job = Builder::new()
                .name("atelier-copy".into())
                .spawn(move || {
                    index.copy_selection(&selected, &parent, |n| {
                        notify.store(n, Ordering::Relaxed);
                        if stop.load(Ordering::Relaxed) {
                            return Err("Cancelled asset copy".into());
                        }
                        Ok(())
                    })
                })
                .map_err(err)?;
            w.transfer = Some(CopyJob {
                total,
                progress,
                cancel,
                job: Some(job),
            });
        } else {
            w.copied = Some(index.copy_selection(&selected, &parent, |_| Ok(()))?);
            w.message = "copied".into();
        }
        Ok(())
    }
    pub(super) fn poll_copy(&mut self, ui: &mut AtelierDesk) -> Result<()> {
        let Some(task) = &mut self.work.transfer else {
            return Ok(());
        };
        ui.set_work_copied(task.done() as i64);
        if task.job.as_ref().is_some_and(JoinHandle::is_finished) {
            let stopped = task.cancel.load(Ordering::Relaxed);
            let result = task
                .job
                .take()
                .ok_or("Missing transfer")?
                .join()
                .map_err(|_| "File copy stopped".to_owned())
                .and_then(|v| v);
            self.work.transfer = None;
            match result {
                Ok(folder) => {
                    self.work.copied = Some(folder);
                    self.work.message = "copied".into();
                }
                Err(_) if stopped => self.work.message = "cancelled".into(),
                Err(issue) => {
                    self.publish_work(ui)?;
                    return Err(issue);
                }
            }
            self.publish_work(ui)?;
        }
        Ok(())
    }
}
