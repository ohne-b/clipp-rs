//! Decode off the event loop. Each loader owns one worker and retains the
//! nearby cards only. Invalidating a batch also invalidates queued UI replies.
use crate::{AppPage, Dashboard, Store};
use slint::{ComponentHandle, Image, Model, Rgb8Pixel, Rgba8Pixel, SharedPixelBuffer};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Weak, mpsc},
};

#[derive(Clone)]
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
    fn bytes(&self) -> usize {
        match self {
            Self::Opaque(data) => data.as_bytes().len(),
            Self::Alpha(data) => data.as_bytes().len(),
        }
    }

    fn image(self) -> Image {
        match self {
            Self::Opaque(data) => Image::from_rgb8(data),
            Self::Alpha(data) => Image::from_rgba8(data),
        }
    }
}

fn decode(path: &Path) -> Option<Pixels> {
    use image::{ColorType, ImageDecoder};
    let decoder = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .into_decoder()
        .ok()?;
    // Keep the reader's allocation ceiling when allocating the destination
    // ourselves. Decode ordinary screenshots directly into the zoomable image.
    let mut limits = image::Limits::default();
    limits.reserve(decoder.total_bytes()).ok()?;
    let (width, height) = decoder.dimensions();
    match decoder.color_type() {
        ColorType::Rgb8 => {
            let mut data = SharedPixelBuffer::new(width, height);
            decoder.read_image(data.make_mut_bytes()).ok()?;
            return Some(Pixels::Opaque(data));
        }
        ColorType::Rgba8 => {
            let mut data = SharedPixelBuffer::new(width, height);
            decoder.read_image(data.make_mut_bytes()).ok()?;
            return Some(Pixels::Alpha(data));
        }
        _ => {}
    }
    let image = image::DynamicImage::from_decoder(decoder).ok()?;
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

#[derive(Default)]
pub(crate) struct Thumbnails {
    loader: Loader,
    jobs: Vec<(PathBuf, Target)>,
    viewport: Option<Viewport>,
    window: Option<Vec<std::ops::Range<usize>>>,
}

#[derive(Clone, Copy)]
struct Viewport {
    top: f32,
    height: f32,
    columns: usize,
    stride: f32,
}

impl Viewport {
    // Include a row beyond either edge, even across a day boundary.
    fn rows(&self, y: f32, count: usize) -> std::ops::Range<usize> {
        let first = ((self.top - y) / self.stride - 1.).floor() as usize;
        let last = ((self.top + self.height - y) / self.stride + 1.).ceil() as usize;
        (first * self.columns).min(count)..(last * self.columns).min(count)
    }
}

impl Thumbnails {
    pub(super) fn page(&mut self, ui: &Dashboard, jobs: Vec<(PathBuf, Target)>) {
        self.jobs = jobs;
        self.window = None;
        self.refresh(ui);
    }

    pub(crate) fn viewport(
        &mut self,
        ui: &Dashboard,
        top: f32,
        height: f32,
        columns: i32,
        stride: f32,
    ) {
        if columns > 0 && stride > 0. {
            self.viewport = Some(Viewport {
                top,
                height,
                columns: columns as usize,
                stride,
            });
        }
        self.refresh(ui);
    }

    pub(crate) fn refresh(&mut self, ui: &Dashboard) {
        let groups = ui.get_clip_groups();
        let mut y = 0.;
        let mut window = Vec::new();
        if !ui.get_player_open()
            && ui.get_page() != AppPage::Settings
            && let Some(viewport) = self.viewport
        {
            for group in groups.iter() {
                if !group.heading.is_empty() {
                    y += 26.;
                }
                let count = group.cards.row_count();
                window.push(viewport.rows(y, count));
                y += count.div_ceil(viewport.columns) as f32 * viewport.stride;
            }
        }
        if self.window.as_ref() == Some(&window) {
            return;
        }
        for (i, group) in groups.iter().enumerate() {
            for (index, mut card) in group.cards.iter().enumerate() {
                if !window.get(i).is_some_and(|range| range.contains(&index))
                    && (card.has_thumbnail || card.game_icon.size().width > 0)
                {
                    card.thumbnail = Image::default();
                    card.has_thumbnail = false;
                    card.game_icon = Image::default();
                    group.cards.set_row_data(index, card);
                }
            }
        }
        let jobs = self
            .jobs
            .iter()
            .filter(|(_, target)| {
                let Target::Card { group, index, icon } = target else {
                    return false;
                };
                window
                    .get(*group)
                    .is_some_and(|range| range.contains(index))
                    && groups
                        .row_data(*group)
                        .and_then(|g| g.cards.row_data(*index))
                        .is_some_and(|card| {
                            if *icon {
                                card.game_icon.size().width == 0
                            } else {
                                !card.has_thumbnail
                            }
                        })
            })
            .cloned()
            .collect();
        self.window = Some(window);
        self.loader.load(ui, jobs);
    }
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
            if let (Target::Card { .. }, Some(data)) = (&target, &pixels)
                && !cache.contains_key(&path)
                && cache.values().map(Pixels::bytes).sum::<usize>() + data.bytes()
                    <= 8 * 1024 * 1024
            {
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

#[test]
fn preload_spans_day_headers_and_clamps_partial_rows() {
    let view = Viewport {
        top: 626.,
        height: 300.,
        columns: 2,
        stride: 300.,
    };
    assert_eq!(view.rows(26., 3), 2..3);
    assert_eq!(view.rows(652., 12), 0..4);
    assert_eq!(view.rows(1252., 12), 0..0);
    assert_eq!(view.rows(26., 24), 2..8);
}

#[test]
fn direct_decode_preserves_color_and_alpha() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("test.png");
    for (format, bytes) in [
        (image::ColorType::Rgb8, &[10, 55, 240][..]),
        (image::ColorType::Rgba8, &[45, 99, 172, 87][..]),
    ] {
        image::save_buffer(&path, bytes, 1, 1, format)?;
        match decode(&path).unwrap() {
            Pixels::Opaque(data) => assert_eq!(data.as_bytes(), bytes),
            Pixels::Alpha(data) => assert_eq!(data.as_bytes(), bytes),
        }
    }
    Ok(())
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
