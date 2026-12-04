use super::{executable, icon_path, recognize};
use std::{
    collections::{BTreeMap, VecDeque},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

#[derive(Clone)]
pub(in crate::capture) struct Game {
    pub name: String,
    pub icon: Option<PathBuf>,
}

type Lookup = (PathBuf, thread::JoinHandle<Option<Game>>);
pub(in crate::capture) struct Detector {
    root: PathBuf,
    lookup: Option<Lookup>,
    discard_lookup: bool,
    revision: u64,
    cache: VecDeque<(PathBuf, Instant, Option<Game>)>,
    sample: Option<(String, Instant, Option<PathBuf>)>,
}

impl Detector {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            lookup: None,
            discard_lookup: false,
            revision: 0,
            cache: VecDeque::new(),
            sample: None,
        }
    }

    fn invalidate(&mut self) {
        self.cache.clear();
        self.sample = None;
        // A result started before the registration must never repopulate the cache.
        self.discard_lookup = self.lookup.is_some();
    }

    pub fn sample(&mut self, selector: &str) -> Option<PathBuf> {
        let revision = super::registration::REVISION.load(std::sync::atomic::Ordering::Acquire);
        if self.revision != revision {
            self.invalidate();
            self.revision = revision;
        }
        if self
            .lookup
            .as_ref()
            .is_some_and(|(_, job)| job.is_finished())
        {
            let (path, job) = self.lookup.take().unwrap();
            if self.cache.len() == 64 {
                self.cache.pop_front();
            }
            let result = job.join().unwrap_or(None);
            if !std::mem::take(&mut self.discard_lookup) {
                self.cache.push_back((path, Instant::now(), result));
            }
        }
        if self.sample.as_ref().is_none_or(|(target, time, _)| {
            target != selector || time.elapsed() >= Duration::from_millis(350)
        }) {
            self.sample = Some((selector.into(), Instant::now(), executable(selector)));
        }
        let exe = self.sample.as_ref()?.2.as_ref()?;
        self.cache
            .retain(|(_, at, _)| at.elapsed() < Duration::from_secs(300));
        if self.lookup.is_none() && !self.cache.iter().any(|(path, _, _)| path == exe) {
            let root = self.root.clone();
            let path = exe.clone();
            if let Ok(job) = thread::Builder::new()
                .name("game metadata".into())
                .spawn(move || {
                    let name = recognize(&root, &path)?;
                    let icon = icon_path(&root, &name);
                    Some(Game {
                        name,
                        icon: icon.is_file().then_some(icon),
                    })
                })
            {
                self.lookup = Some((exe.clone(), job));
            }
        }
        Some(exe.clone())
    }

    pub fn game(&self, exe: Option<&Path>) -> Option<&Game> {
        let exe = exe?;
        self.cache
            .iter()
            .find(|(path, _, _)| path == exe)?
            .2
            .as_ref()
    }
}

#[derive(Default)]
pub(in crate::capture) struct Timeline(VecDeque<(f64, Option<PathBuf>)>);

impl Timeline {
    pub fn observe(&mut self, time: f64, exe: Option<PathBuf>, earliest: f64) {
        if self.0.back().is_none_or(|(_, last)| *last != exe) {
            self.0.push_back((time, exe));
        }
        while self.0.get(1).is_some_and(|(t, _)| *t <= earliest) {
            self.0.pop_front();
        }
    }

    pub fn game_between(&self, start: f64, end: f64, detector: &Detector) -> Option<String> {
        let mut totals = BTreeMap::<Option<&str>, f64>::new();
        let mut until = end;
        for (time, exe) in self.0.iter().rev() {
            if *time >= until {
                continue;
            }
            let game = detector.game(exe.as_deref()).map(|g| g.name.as_str());
            *totals.entry(game).or_default() += until - time.max(start);
            until = *time;
            if until <= start {
                break;
            }
        }
        totals
            .into_iter()
            .max_by(|a, b| a.1.total_cmp(&b.1))?
            .0
            .map(str::to_owned)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn replay_uses_time_inside_the_saved_range_including_untagged_time() {
        let mut d = Detector::new(PathBuf::new());
        let mut timeline = Timeline::default();
        let exe = PathBuf::from("pilot.exe");
        d.cache.push_back((
            exe.clone(),
            Instant::now(),
            Some(Game {
                name: "Pilot".into(),
                icon: None,
            }),
        ));
        timeline.observe(0., Some(exe.clone()), 0.);
        timeline.observe(9., None, 4.);
        assert_eq!(timeline.game_between(4., 10., &d).as_deref(), Some("Pilot"));
        assert_eq!(timeline.game_between(8., 13., &d), None);
        timeline.observe(16., Some(exe), 10.);
        assert_eq!(timeline.game_between(11., 18., &d), None);
        assert_eq!(
            timeline.game_between(16., 18., &d).as_deref(),
            Some("Pilot")
        );
    }
}
