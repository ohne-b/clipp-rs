//! Decode off the event loop. Each loader owns one worker and retains the
//! current page only. Invalidating a batch also invalidates queued UI replies.
use crate::{Dashboard, Store};
use slint::{ComponentHandle, Image, Model, Rgb8Pixel, Rgba8Pixel, SharedPixelBuffer};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Weak, mpsc},
};

pub(super) enum Target {
    Card {
        group: usize,
        index: usize,
        icon: bool,
    },
    Screenshot,
    Poster,
    GameIcon,
}

impl Target {
    pub(super) fn card(
        group: usize,
        index: usize,
        thumb: &Option<PathBuf>,
        icon: &Option<PathBuf>,
    ) -> impl Iterator<Item = (PathBuf, Self)> {
        [thumb.clone(), icon.clone()]
            .into_iter()
            .enumerate()
            .filter_map(move |(i, path)| {
                Some((
                    path?,
                    Self::Card {
                        group,
                        index,
                        icon: i == 1,
                    },
                ))
            })
    }

    fn show(self, ui: &Dashboard, image: Option<Image>) {
        let store = ui.global::<Store>();
        match self {
            Self::Screenshot => {
                store.set_selected_image(image.unwrap_or_default());
                store.set_loading_image(false);
            }
            Self::GameIcon => {
                if let Some(image) = image {
                    let mut clip = store.get_selected_clip();
                    clip.game_icon = image;
                    store.set_selected_clip(clip);
                }
            }
            Self::Poster => {
                if let Some(image) = image {
                    let mut clip = store.get_selected_clip();
                    clip.thumbnail = image;
                    clip.has_thumbnail = true;
                    store.set_selected_clip(clip);
                }
            }
            Self::Card { group, index, icon } => {
                let Some(image) = image else { return };
                let Some(group) = ui.get_clip_groups().row_data(group) else {
                    return;
                };
                let Some(mut card) = group.cards.row_data(index) else {
                    return;
                };
                if icon {
                    card.game_icon = image;
                } else {
                    card.thumbnail = image;
                    card.has_thumbnail = true;
                }
                group.cards.set_row_data(index, card);
            }
        }
    }
}

// JPEG posters cover most of a resize repaint. Keep them opaque so the
// software renderer can copy sampled pixels without per-pixel alpha work.
#[derive(Clone)]
enum Pixels {
    Opaque(SharedPixelBuffer<Rgb8Pixel>),
    Alpha(SharedPixelBuffer<Rgba8Pixel>),
}

impl Pixels {
    fn image(self) -> Image {
        match self {
            Self::Opaque(data) => Image::from_rgb8(data),
            Self::Alpha(data) => Image::from_rgba8(data),
        }
    }
}

fn decode(path: &Path) -> Option<Pixels> {
    let image = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()?;
    let (width, height) = (image.width(), image.height());
    Some(if image.color().has_alpha() {
        Pixels::Alpha(SharedPixelBuffer::clone_from_slice(
            image.into_rgba8().as_raw(),
            width,
            height,
        ))
    } else {
        Pixels::Opaque(SharedPixelBuffer::clone_from_slice(
            image.into_rgb8().as_raw(),
            width,
            height,
        ))
    })
}

struct Batch {
    current: Weak<()>,
    jobs: Vec<(PathBuf, Target)>,
    ui: slint::Weak<Dashboard>,
}

fn worker(rx: mpsc::Receiver<Batch>) {
    let mut cache: HashMap<PathBuf, Pixels> = HashMap::new();
    for batch in rx {
        if batch.current.strong_count() == 0 {
            continue;
        }
        cache.retain(|path, _| batch.jobs.iter().any(|(p, _)| p == path));
        for (path, target) in batch.jobs {
            let current = batch.current.clone();
            if current.strong_count() == 0 {
                break;
            }
            let pixels = cache.get(&path).cloned().or_else(|| decode(&path));
            if let (Target::Card { .. }, Some(data)) = (&target, &pixels) {
                cache.insert(path, data.clone());
            }
            if batch
                .ui
                .upgrade_in_event_loop(move |ui| {
                    if current.upgrade().is_some() {
                        target.show(&ui, pixels.map(Pixels::image));
                    }
                })
                .is_err()
            {
                return;
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct Loader {
    active: Arc<()>,
    sender: Option<mpsc::Sender<Batch>>,
}

impl Loader {
    pub(crate) fn cancel(&mut self) {
        self.active = Arc::new(());
    }

    pub(super) fn load(&mut self, ui: &Dashboard, jobs: Vec<(PathBuf, Target)>) {
        self.cancel();
        if self.sender.is_none() {
            if jobs.is_empty() {
                return;
            }
            let (tx, rx) = mpsc::channel();
            if std::thread::Builder::new()
                .name("library-images".into())
                .spawn(move || worker(rx))
                .is_err()
            {
                for (_, target) in jobs {
                    target.show(ui, None);
                }
                return;
            }
            self.sender = Some(tx);
        }
        let batch = Batch {
            jobs,
            current: Arc::downgrade(&self.active),
            ui: ui.as_weak(),
        };
        if let Err(e) = self.sender.as_ref().unwrap().send(batch) {
            self.sender = None;
            for (_, target) in e.0.jobs {
                target.show(ui, None);
            }
        }
    }
}
