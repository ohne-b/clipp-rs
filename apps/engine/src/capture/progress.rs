use std::{
    collections::VecDeque,
    io::{BufRead, BufReader},
    process::ChildStderr,
    sync::{Arc, Mutex},
    thread,
    time::Instant,
};
#[derive(Default)]
pub(in crate::capture) struct Progress {
    pub source_ready: bool,
    pub encoder_ready: bool,
    pub frames: u64,
    pub dropped: u64,
    pub duplicated: u64,
    pub time: f64,
    pub updated: Option<Instant>,
    log: VecDeque<String>,
}

impl Progress {
    pub fn watch(stderr: ChildStderr) -> Arc<Mutex<Self>> {
        let progress = Arc::new(Mutex::new(Self::default()));
        let reader = BufReader::new(stderr);
        let stats = progress.clone();
        thread::spawn(move || {
            for line in reader.lines().map_while(Result::ok) {
                let mut p = stats.lock().unwrap();
                match line.split_once('=') {
                    Some(("source_ready", "1")) => p.source_ready = true,
                    Some(("encoder_ready", "1")) => p.encoder_ready = true,
                    Some(("frame", v)) => p.frames = v.parse().unwrap_or(p.frames),
                    Some(("drop_frames", v)) => p.dropped = v.parse().unwrap_or(p.dropped),
                    Some(("dup_frames", v)) => p.duplicated = v.parse().unwrap_or(p.duplicated),
                    Some(("out_time_us", v)) => {
                        if let Ok(us) = v.parse::<i64>() {
                            p.time = (us.max(0) as f64) / 1e6;
                            p.updated = Some(Instant::now());
                        }
                    }
                    _ if line.starts_with('[') || !line.contains('=') => {
                        if p.log.len() == 12 {
                            p.log.pop_front();
                        }
                        p.log.push_back(line);
                    }
                    _ => {}
                }
            }
        });

        progress
    }
    pub fn position(&self, interval: f64) -> f64 {
        self.time
            + self
                .updated
                .map_or(0.0, |t| t.elapsed().as_secs_f64().min(interval))
    }
    pub fn message(&self) -> String {
        self.log.iter().cloned().collect::<Vec<_>>().join(" ")
    }
}
