//! Both player windows have their own Slint store and native video surface.
use crate::{Store, features::library::timestamp};

pub(crate) trait PlaybackView: slint::ComponentHandle + 'static {
    fn playback(&self) -> Store<'_>;

    #[cfg(unix)]
    fn refresh(&self);

    #[cfg(windows)]
    fn video_rect(&self) -> [f32; 4];
    #[cfg(windows)]
    fn editor(&self) -> crate::Editor<'_>;
    #[cfg(windows)]
    fn overlays(&self) -> [crate::VideoOverlay; 2];
    #[cfg(windows)]
    fn theme(&self) -> crate::Theme<'_>;
}

// Slint generates inherent accessors for each exported window.
macro_rules! playback_view {
    ($window:ty) => {
        impl PlaybackView for $window {
            fn playback(&self) -> Store<'_> {
                slint::ComponentHandle::global(self)
            }

            #[cfg(unix)]
            fn refresh(&self) {
                self.invoke_refresh_player();
            }

            #[cfg(windows)]
            fn editor(&self) -> crate::Editor<'_> {
                slint::ComponentHandle::global(self)
            }
            #[cfg(windows)]
            fn video_rect(&self) -> [f32; 4] {
                [
                    self.get_video_x(),
                    self.get_video_y(),
                    self.get_video_width(),
                    self.get_video_height(),
                ]
            }
            #[cfg(windows)]
            fn overlays(&self) -> [crate::VideoOverlay; 2] {
                [self.get_video_overlay(), self.get_player_volume_overlay()]
            }
            #[cfg(windows)]
            fn theme(&self) -> crate::Theme<'_> {
                slint::ComponentHandle::global(self)
            }
        }
    };
}
playback_view!(crate::Dashboard);
playback_view!(crate::QuickPreview);

pub(super) fn set_position(store: &Store<'_>, position: f64, duration: f64) {
    if duration.is_finite() && duration > 0. && position.is_finite() {
        store.set_clip_duration(duration as f32);
        store.set_play_position((position / duration).clamp(0., 1.) as f32);
        store.set_time_label(
            format!(
                "{} / {}",
                timestamp(position as u64),
                timestamp(duration as u64)
            )
            .into(),
        );
    }
}

#[test]
fn each_window_owns_its_playback_position() -> anyhow::Result<()> {
    let dashboard = crate::test_dashboard()?;
    let preview = crate::QuickPreview::new()?;
    set_position(&dashboard.playback(), 3., 12.);
    set_position(&preview.playback(), 60., 120.);
    assert_eq!(dashboard.get_play_position(), 0.25);
    assert_eq!(dashboard.get_time_label(), "0:03 / 0:12");
    assert_eq!(preview.playback().get_play_position(), 0.5);
    assert_eq!(preview.playback().get_time_label(), "1:00 / 2:00");
    Ok(())
}
