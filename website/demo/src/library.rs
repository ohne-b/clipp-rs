use super::*;
use slint::Image;
use std::{cell::RefCell, rc::Rc};

pub const RACING_GAME: &str = "Forza Horizon 2";

pub fn racing_icon() -> Image {
    Image::load_from_data(include_bytes!("../icons/racing.svg"), Some("svg")).unwrap()
}

struct Item {
    card: ClipCard,
    session: bool,
    trashed: bool,
    bytes: usize,
}

fn sample(id: &str, title: &str, game: &str, data: &[u8], duration: &str, bytes: usize) -> Item {
    let thumbnail = Image::load_from_data(data, Some("webp")).unwrap();
    Item {
        card: ClipCard {
            id: id.into(),
            title: title.into(),
            game: game.into(),
            game_icon: if game == "Veloren" {
                Image::load_from_data(include_bytes!("../icons/mountains.svg"), Some("svg"))
                    .unwrap()
            } else {
                racing_icon()
            },
            duration: duration.into(),
            thumbnail,
            has_thumbnail: true,
            favorite: id == "riviera",
            file_size: if bytes >= 1_000_000 {
                format!("{:.1} MB", bytes as f32 / 1e6)
            } else {
                format!("{} KB", bytes / 1000)
            }
            .into(),
            ..Default::default()
        },
        session: id == "cockpit",
        trashed: false,
        bytes,
    }
}

struct Library {
    ui: slint::Weak<Dashboard>,
    items: RefCell<Vec<Item>>,
}

impl Library {
    fn render(&self) {
        let ui = self.ui.unwrap();
        let store = ui.global::<Store>();
        let page = ui.get_page();
        let kind = ui.get_kind_index();
        let query = ui.get_search().to_lowercase();
        let games = store.get_selected_games();
        let items = self.items.borrow();
        let mut rows: Vec<_> = items
            .iter()
            .filter(|item| {
                let video = !item.card.duration.is_empty();
                let matches_page = match page {
                    AppPage::Sessions => item.session,
                    AppPage::Screenshots => !video,
                    AppPage::Favorites => item.card.favorite,
                    _ => true,
                };
                let matches_kind = match (page, kind) {
                    (AppPage::Clips | AppPage::Trash, 1) => video && !item.session,
                    (AppPage::Clips | AppPage::Trash, 2) => item.session,
                    (AppPage::Trash, 3) => !video,
                    _ => true,
                };
                item.trashed == (page == AppPage::Trash)
                    && matches_page
                    && matches_kind
                    && (page == AppPage::Games
                        || games.row_count() == 0
                        || games.iter().any(|g| g == item.card.game))
                    && (item.card.game.to_lowercase().contains(&query)
                        || (page != AppPage::Games
                            && item.card.title.to_lowercase().contains(&query)))
            })
            .collect();
        match ui.get_sort_index() {
            1 => rows.reverse(),
            2 => rows.sort_by_key(|item| std::cmp::Reverse(item.bytes)),
            _ => {}
        }
        let mut cards: Vec<ClipCard> = Vec::new();
        for row in &rows {
            let mut card = row.card.clone();
            if page == AppPage::Games {
                if cards.iter().any(|c| c.game == card.game) {
                    continue;
                }
                let count = rows.iter().filter(|r| r.card.game == card.game).count();
                card.title = card.game.clone();
                card.duration = Default::default();
                card.file_size = Default::default();
                card.subtitle = format!("{count} clip{}", if count == 1 { "" } else { "s" }).into();
            }
            cards.push(card);
        }
        ui.set_library_filtered(!query.is_empty() || games.row_count() > 0 || kind != 0);
        ui.set_clip_groups(if cards.is_empty() {
            ModelRc::default()
        } else {
            [ClipGroup {
                heading: "Sample library".into(),
                cards: cards.as_slice().into(),
            }]
            .as_slice()
            .into()
        });
    }

    fn close_player(&self) {
        let ui = self.ui.unwrap();
        stop();
        ui.global::<Store>().set_preview_id(Default::default());
        ui.global::<Store>().set_preview_frame(Image::default());
        ui.global::<Store>().set_player_fullscreen(false);
        ui.set_player_open(false);
        ui.set_playback_ready(false);
        ui.set_can_go_back(false);
    }

    fn navigate(&self, page: AppPage) {
        let ui = self.ui.unwrap();
        self.close_player();
        ui.set_page(page);
        ui.set_kind_index(0);
        ui.set_search(Default::default());
        ui.set_message(Default::default());
        ui.global::<Store>().set_selected_games(ModelRc::default());
        self.render();
    }

    fn trash(&self, trashed: bool, delete: bool) {
        let ui = self.ui.unwrap();
        let id = ui.global::<Store>().get_selected_clip().id;
        self.items.borrow_mut().retain_mut(|item| {
            if item.card.id != id {
                return true;
            }
            item.trashed = trashed;
            !delete
        });
        self.close_player();
        self.render();
    }
}

pub fn connect(ui: &Dashboard) {
    let store = ui.global::<Store>();
    let library = Rc::new(Library {
        ui: ui.as_weak(),
        items: RefCell::new(vec![
            sample(
                "riviera",
                "Riviera drive",
                RACING_GAME,
                include_bytes!("../../public/media/riviera.webp"),
                "0:35",
                include_bytes!("../../public/media/riviera.mp4").len(),
            ),
            sample(
                "summit",
                "At the summit",
                "Veloren",
                include_bytes!("../../public/media/summit.webp"),
                "",
                include_bytes!("../../public/media/summit.webp").len(),
            ),
            sample(
                "glider",
                "Night flight",
                "Veloren",
                include_bytes!("../../public/media/glider.webp"),
                "",
                include_bytes!("../../public/media/glider.webp").len(),
            ),
            sample(
                "cockpit",
                "Behind the wheel",
                RACING_GAME,
                include_bytes!("../../public/media/cockpit.webp"),
                "0:08",
                include_bytes!("../../public/media/cockpit.mp4").len(),
            ),
            sample(
                "courtyard",
                "LaFerrari",
                RACING_GAME,
                include_bytes!("../../public/media/courtyard.webp"),
                "",
                include_bytes!("../../public/media/courtyard.webp").len(),
            ),
        ]),
    });
    let lib = library.clone();
    ui.on_navigate(move |page| lib.navigate(page));
    let lib = library.clone();
    ui.on_history_step(move |_| lib.close_player());
    let lib = library.clone();
    ui.on_search_changed(move |_| lib.render());
    let lib = library.clone();
    ui.on_browse_current(move || lib.render());
    let lib = library.clone();
    ui.on_trash_clip(move || lib.trash(true, false));
    let lib = library.clone();
    ui.on_restore_clip(move || lib.trash(false, false));
    let lib = library.clone();
    ui.on_delete_clip(move || lib.trash(false, true));
    let lib = library.clone();
    store.on_favorite_clip(move |id, favorite| {
        if let Some(item) = lib.items.borrow_mut().iter_mut().find(|r| r.card.id == id) {
            item.card.favorite = favorite;
        }
        lib.render();
    });
    store.set_game_options(strings(&[RACING_GAME, "Veloren"]));
    store.on_matching_games(|games, query| {
        let query = query.to_lowercase();
        games
            .iter()
            .enumerate()
            .filter(|(_, name)| name.to_lowercase().contains(&query))
            .map(|(i, _)| i as i32)
            .collect::<Vec<_>>()
            .as_slice()
            .into()
    });
    store.on_game_is_selected(|games, name| games.iter().any(|g| g == name));
    let lib = library.clone();
    store.on_toggle_game_filter(move |game| {
        let ui = lib.ui.unwrap();
        let store = ui.global::<Store>();
        let selected = store.get_selected_games().iter().any(|g| g == game);
        store.set_selected_games(if selected {
            ModelRc::default()
        } else {
            strings(&[&game])
        });
        lib.render();
    });
    let lib = library.clone();
    store.on_open_game(move |game| {
        lib.navigate(AppPage::Clips);
        lib.ui
            .unwrap()
            .global::<Store>()
            .set_selected_games(strings(&[&game]));
        lib.render();
    });
    let lib = library.clone();
    store.on_hover_clip(move |id, active| {
        let ui = lib.ui.unwrap();
        let store = ui.global::<Store>();
        if ui.get_player_open() || (!active && store.get_preview_id() != id) {
            return;
        }
        let current = if active { id } else { SharedString::default() };
        store.set_preview_id(current.clone());
        // Keep the poster behind the browser video while it buffers.
        let poster = lib
            .items
            .borrow()
            .iter()
            .find(|item| item.card.id == current)
            .map(|item| item.card.thumbnail.clone())
            .unwrap_or_default();
        store.set_preview_frame(poster);
        store.set_preview_progress(0.);
        store.set_preview_muted(true);
        store.set_preview_has_audio(true);
        hover(&current);
    });
    let lib = library.clone();
    ui.on_open_clip(move |id, fullscreen| {
        let items = lib.items.borrow();
        let Some(item) = items.iter().find(|r| r.card.id == id) else {
            return;
        };
        let ui = lib.ui.unwrap();
        let store = ui.global::<Store>();
        let image = item.card.duration.is_empty();
        stop();
        store.set_preview_id(Default::default());
        store.set_preview_frame(Image::default());
        store.set_selected_clip(item.card.clone());
        store.set_selected_screenshot(image);
        store.set_selected_image(item.card.thumbnail.clone());
        ui.set_selected_trashed(item.trashed);
        ui.set_can_go_back(true);
        ui.set_player_open(true);
        store.set_player_fullscreen(fullscreen);
        ui.set_playback_ready(!image);
        ui.set_message(Default::default());
        if !image {
            play(&id);
        }
    });
    ui.set_library_ready(true);
    library.render();
}
