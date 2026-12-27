//! The saved Horizon settings as launch options.

use crate::data::HorizonSettings;
use crate::rust::launch::HorizonOptions;

/// The window sizes the settings accept, in pixels.
pub const WINDOW_WIDTHS: std::ops::RangeInclusive<u32> = 320..=16384;
pub const WINDOW_HEIGHTS: std::ops::RangeInclusive<u32> = 240..=16384;

/// How the player wants every Horizon game to start. `quick_play` is up to the
/// one launch.
pub fn horizon_options(settings: &HorizonSettings) -> HorizonOptions {
    HorizonOptions {
        window_size: settings.custom_window_size.then(|| {
            (
                settings
                    .window_width
                    .clamp(*WINDOW_WIDTHS.start(), *WINDOW_WIDTHS.end()),
                settings
                    .window_height
                    .clamp(*WINDOW_HEIGHTS.start(), *WINDOW_HEIGHTS.end()),
            )
        }),
        fullscreen: settings.fullscreen,
        quick_play: None,
        count_me: settings.count_me,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn untouched_settings_leave_the_window_to_the_game() {
        assert_eq!(
            horizon_options(&HorizonSettings::default()),
            HorizonOptions::default()
        );
    }

    #[test]
    fn a_window_size_counts_only_when_it_is_turned_on() {
        let mut settings = HorizonSettings {
            window_width: 1600,
            window_height: 900,
            ..Default::default()
        };
        assert_eq!(horizon_options(&settings).window_size, None);

        settings.custom_window_size = true;
        assert_eq!(horizon_options(&settings).window_size, Some((1600, 900)));
    }

    #[test]
    fn a_window_size_from_an_edited_file_stays_usable() {
        let options = horizon_options(&HorizonSettings {
            custom_window_size: true,
            window_width: 0,
            window_height: u32::MAX,
            ..Default::default()
        });

        assert_eq!(options.window_size, Some((320, 16384)));
    }

    #[test]
    fn the_switches_are_passed_on() {
        let settings = HorizonSettings {
            fullscreen: true,
            count_me: true,
            ..Default::default()
        };

        let options = horizon_options(&settings);
        assert!(options.fullscreen && options.count_me);
    }
}
