#[cfg(windows)]
mod windows;
use super::{GameKey, icon_path, identify};
use crate::capture::Selector;
use std::{
    collections::{BTreeMap, VecDeque},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};
#[derive(Clone)]
pub(in crate::capture) struct Game {
    pub name: String,
    pub key: GameKey,
    pub icon: Option<PathBuf>,
}

type Lookup = (PathBuf, thread::JoinHandle<Option<Game>>);
pub(in crate::capture) struct Detector {
    root: PathBuf,
    lookup: Option<Lookup>,
    presets: BTreeMap<String, String>,
    discard_lookup: bool,
    revision: u64,
    #[cfg(windows)]
    desktop: windows::Desktop,
    cache: VecDeque<(PathBuf, Instant, Option<Game>)>,
    sample: Option<(Selector, Instant, Option<PathBuf>)>,
}

impl Detector {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            lookup: None,
            presets: BTreeMap::new(),
            discard_lookup: false,
            revision: 0,
            #[cfg(windows)]
            desktop: Default::default(),
            cache: VecDeque::new(),
            sample: None,
        }
    }

    pub fn set_presets(&mut self, presets: &[clipp_protocol::GamePreset]) {
        let names = presets
            .iter()
            .map(|p| {
                (
                    clipp_protocol::executable_key(&p.executable),
                    p.name.clone(),
                )
            })
            .collect();
        if self.presets != names {
            self.presets = names;
            self.invalidate();
        }
    }

    fn invalidate(&mut self) {
        self.cache.clear();
        #[cfg(windows)]
        {
            self.desktop = Default::default();
        }
        self.sample = None;
        // A result started before the registration must never repopulate the cache.
        self.discard_lookup = self.lookup.is_some();
    }

    pub fn sample(&mut self, selector: Selector) -> Option<PathBuf> {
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
            *target != selector || time.elapsed() >= Duration::from_millis(350)
        }) {
            let path = self.sample_source(selector);
            self.sample = Some((selector, Instant::now(), path));
        }
        let exe = self.sample.as_ref()?.2.as_ref()?;
        self.cache
            .retain(|(_, at, _)| at.elapsed() < Duration::from_secs(300));
        if self.lookup.is_none() && !self.cache.iter().any(|(path, _, _)| path == exe) {
            let root = self.root.clone();
            let path = exe.clone();
            let custom = self
                .presets
                .get(&clipp_protocol::executable_key(&path))
                .cloned();
            if let Ok(job) = thread::Builder::new()
                .name("game metadata".into())
                .spawn(move || {
                    let (name, store) = identify(&root, &path).or_else(|| {
                        let name = custom?;
                        #[cfg(windows)]
                        let _ = super::icon::cache(&root, &name, &path);
                        Some((name, None))
                    })?;
                    let icon = icon_path(&root, &name);
                    Some(Game {
                        key: GameKey {
                            store,
                            executable: path.file_name()?.to_string_lossy().to_ascii_lowercase(),
                        },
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
        self.cached(exe?)?.as_ref()
    }

    fn cached(&self, exe: &Path) -> Option<&Option<Game>> {
        self.cache
            .iter()
            .find(|(path, _, _)| path == exe)
            .map(|(_, _, game)| game)
    }
}

#[cfg(target_os = "linux")]
impl Detector {
    fn sample_source(&self, selector: Selector) -> Option<PathBuf> {
        selector.executable()
    }

    pub fn presence_key(&self, selector: Option<Selector>) -> Option<&GameKey> {
        let (source, _, exe) = self.sample.as_ref()?;
        (*source == selector?)
            .then(|| self.game(exe.as_deref()))
            .flatten()
            .map(|g| &g.key)
    }

    pub fn status_game(&mut self, selector: Option<Selector>) -> Option<(PathBuf, Game)> {
        let exe = self.sample(selector?)?;
        let game = self.game(Some(&exe))?.clone();
        Some((exe, game))
    }
}

#[derive(PartialEq)]
enum Source {
    Pending(PathBuf),
    Known(Option<String>),
}

impl Source {
    fn resolve(&mut self, detector: &Detector) {
        if let Self::Pending(path) = self
            && let Some(game) = detector.cached(path)
        {
            *self = Self::Known(game.as_ref().map(|g| g.name.clone()));
        }
    }
}

#[derive(Default)]
pub(in crate::capture) struct Timeline(VecDeque<(f64, Source)>);

impl Timeline {
    pub fn observe(&mut self, time: f64, exe: Option<PathBuf>, earliest: f64, detector: &Detector) {
        for (_, span) in &mut self.0 {
            span.resolve(detector);
        }
        let mut source = exe.map_or(Source::Known(None), Source::Pending);
        source.resolve(detector);
        if self.0.back().is_none_or(|(_, last)| *last != source) {
            self.0.push_back((time, source));
        }
        while self.0.get(1).is_some_and(|(t, _)| *t <= earliest) {
            self.0.pop_front();
        }
    }

    pub fn game_between(&self, start: f64, end: f64) -> Option<String> {
        let mut totals = BTreeMap::<Option<&str>, f64>::new();
        let mut until = end;
        for (time, source) in self.0.iter().rev() {
            if *time >= until {
                continue;
            }
            let game = match source {
                Source::Known(name) => name.as_deref(),
                Source::Pending(_) => None,
            };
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
    #[cfg(windows)]
    fn presence_survives_alt_tab_until_the_game_exits() {
        use std::{
            io::Read,
            process::{Command, Stdio},
        };
        const CHILD: &str = "CLIPP_TEST_PRESENCE_CHILD";
        if std::env::var_os(CHILD).is_some() {
            let _ = std::io::stdin().read(&mut [0]);
            return;
        }
        let exe = std::env::current_exe().unwrap();
        let mut child = Command::new(&exe)
            .args([
                "--exact",
                "capture::games::tracking::tests::presence_survives_alt_tab_until_the_game_exits",
            ])
            .env(CHILD, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let key = GameKey {
            executable: "pilot.exe".into(),
            store: None,
        };
        let mut detector = Detector::new(PathBuf::new());
        detector.cache.push_back((
            exe.clone(),
            Instant::now(),
            Some(Game {
                name: "Pilot".into(),
                key: key.clone(),
                icon: None,
            }),
        ));
        let display = Selector::Display(1);
        let foreground = |d: &mut Detector| {
            d.sample = Some((display, Instant::now(), Some(exe.clone())));
            d.desktop.display_pid = Some(child.id());
            assert_eq!(d.presence_key(Some(display)), Some(&key));
            d.sample = Some((display, Instant::now(), Some("browser.exe".into())));
            d.desktop.display_pid = Some(std::process::id());
            assert_eq!(d.presence_key(Some(display)), Some(&key));
            assert!(d.game(Some(Path::new("browser.exe"))).is_none());
        };
        foreground(&mut detector);
        assert!(detector.presence_key(None).is_none());
        assert!(detector.presence_key(Some(display)).is_none());
        foreground(&mut detector);
        assert!(detector.presence_key(Some(Selector::Display(2))).is_none());
        foreground(&mut detector);
        // wait closes the child's stdin, letting the simulated game exit.
        assert!(child.wait().unwrap().success());
        assert!(detector.presence_key(Some(display)).is_none());
    }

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
                key: GameKey {
                    store: None,
                    executable: "pilot.exe".into(),
                },
                icon: None,
            }),
        ));
        timeline.observe(0., Some(exe.clone()), 0., &d);
        timeline.observe(9., None, 4., &d);
        assert_eq!(timeline.game_between(4., 10.).as_deref(), Some("Pilot"));
        assert_eq!(timeline.game_between(8., 13.), None);
        timeline.observe(16., Some(exe), 10., &d);
        assert_eq!(timeline.game_between(11., 18.), None);
        assert_eq!(timeline.game_between(16., 18.).as_deref(), Some("Pilot"));
        timeline.observe(299., None, 269., &d);
        d.cache.clear();
        timeline.observe(303., None, 273., &d);
        assert_eq!(timeline.game_between(273., 303.).as_deref(), Some("Pilot"));
    }
}
