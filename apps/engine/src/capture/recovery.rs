use super::{
    Capture, CaptureEvent, MAX_JOBS,
    spool::{self, Job},
};
use anyhow::{Result, ensure};
use std::fs;

impl Capture {
    pub(super) fn recover(&mut self) -> Result<()> {
        let mut protect = std::collections::HashSet::new();
        let mut keep_runs = false;
        let mut examined = 0;
        for entry in fs::read_dir(self.spool.join("jobs"))? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if !spool::managed_job(&name) {
                continue;
            }
            if examined == MAX_JOBS {
                self.events.push(CaptureEvent::Error("Additional saved export intents remain on disk for recovery on the next launch".into()));
                keep_runs = true;
                break;
            }
            examined += 1;
            let mut job = match Job::load(entry.path()) {
                Ok(job) => job,
                Err(e) => {
                    keep_runs = true;
                    self.events.push(CaptureEvent::Error(format!(
                        "Reading saved export {name}: {e:#}"
                    )));
                    continue;
                }
            };
            let run = self.spool.join("runs").join(&job.intent.run);
            let recovery = (|| -> Result<()> {
                let linked = spool::range_on_disk(&job.dir)?.map_or(0, |(_, n)| n);
                let in_run = if run.is_dir() {
                    spool::range_on_disk(&run)?.map_or(0, |(_, n)| n)
                } else {
                    0
                };
                let closed = linked.max(in_run);
                let end = job.intent.end.unwrap_or(closed as f64).min(closed as f64);
                ensure!(end > job.intent.start as f64, "No completed GOP survived");
                job.finish_at(end)?;
                job.pin(&run, closed)?;
                Ok(())
            })();
            if let Err(e) = recovery {
                protect.insert(job.intent.run.clone());
                job.failed = true;
                self.events
                    .push(CaptureEvent::Error(format!("Recovering {name}: {e:#}")));
            }
            self.jobs.push(job);
        }
        if keep_runs {
            return Ok(());
        }
        for entry in fs::read_dir(self.spool.join("runs"))? {
            let entry = entry?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if entry.file_type()?.is_dir()
                && spool::valid_id(&name)
                && !protect.contains(name.as_ref())
            {
                fs::remove_dir_all(entry.path())?;
            }
        }
        Ok(())
    }
}
