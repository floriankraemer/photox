//! The option registry: every option row of the form pages, and the controls they draw.

use super::{COMBO_WIDTH, Category};
use crate::theme;
use egui::{self, Slider, Ui};
use px_app::{
    Background, Language, MAX_CACHE_MB, MAX_JPEG_QUALITY, MAX_PREFETCH, MAX_STRIP_SIZE,
    MIN_CACHE_MB, MIN_JPEG_QUALITY, MIN_STRIP_SIZE, ResizeTargetChoice, Settings, ZoomMode, t,
};

/// Mutable state the option rows edit.
pub struct Form<'a> {
    pub(super) draft: &'a mut Settings,
}

/// How a row is laid out in the two-column form.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// Label in the left column, control in the right.
    Field,
    /// A checkbox carrying its own label, in the right column.
    Check,
}

pub(super) struct Row {
    pub(super) category: Category,
    /// Catalog key of the group heading the row sits under.
    pub(super) group: &'static str,
    /// Catalog key of the label.
    pub(super) label: &'static str,
    pub(super) kind: Kind,
    /// Draws the control. Field rows get the label for accessibility only.
    pub(super) show: fn(&mut Ui, &mut Form, &'static str),
}

const fn field(
    category: Category,
    group: &'static str,
    label: &'static str,
    show: fn(&mut Ui, &mut Form, &'static str),
) -> Row {
    Row {
        category,
        group,
        label,
        kind: Kind::Field,
        show,
    }
}

const fn check(
    category: Category,
    group: &'static str,
    label: &'static str,
    show: fn(&mut Ui, &mut Form, &'static str),
) -> Row {
    Row {
        category,
        group,
        label,
        kind: Kind::Check,
        show,
    }
}

pub(super) const ROWS: &[Row] = &[
    field(
        Category::General,
        "group.language",
        "settings.language",
        |ui, f, _| language_row(ui, &mut f.draft.language),
    ),
    field(
        Category::Appearance,
        "group.look",
        "settings.theme",
        |ui, f, _| theme_row(ui, f.draft),
    ),
    field(
        Category::Appearance,
        "group.look",
        "settings.background",
        |ui, f, _| {
            combo(ui, "background", &mut f.draft.background, &BACKGROUNDS);
        },
    ),
    field(
        Category::Viewer,
        "group.display",
        "settings.zoom_mode",
        |ui, f, _| {
            combo(ui, "zoom-mode", &mut f.draft.zoom_mode, &ZOOM_MODES);
        },
    ),
    check(
        Category::Viewer,
        "group.display",
        "settings.upscale_small",
        |ui, f, l| {
            ui.checkbox(&mut f.draft.upscale_small, l);
        },
    ),
    check(
        Category::Viewer,
        "group.display",
        "settings.smooth_scaling",
        |ui, f, l| {
            ui.checkbox(&mut f.draft.smooth_scaling, l);
        },
    ),
    check(
        Category::Viewer,
        "group.display",
        "settings.play_animations",
        |ui, f, l| {
            ui.checkbox(&mut f.draft.play_animations, l);
        },
    ),
    check(
        Category::Viewer,
        "group.navigation",
        "settings.wrap_navigation",
        |ui, f, l| {
            ui.checkbox(&mut f.draft.wrap_navigation, l);
        },
    ),
    check(
        Category::Viewer,
        "group.formats",
        "settings.system_codecs",
        |ui, f, l| {
            ui.checkbox(&mut f.draft.system_codecs, l);
        },
    ),
    check(
        Category::Filmstrip,
        "group.filmstrip",
        "settings.show_filmstrip",
        |ui, f, l| {
            ui.checkbox(&mut f.draft.show_filmstrip, l);
        },
    ),
    field(
        Category::Filmstrip,
        "group.filmstrip",
        "settings.filmstrip_size",
        |ui, f, _| {
            ui.add(Slider::new(
                &mut f.draft.filmstrip_size,
                MIN_STRIP_SIZE..=MAX_STRIP_SIZE,
            ));
        },
    ),
    check(
        Category::Filmstrip,
        "group.filmstrip",
        "settings.use_system_thumbnails",
        |ui, f, l| {
            ui.checkbox(&mut f.draft.use_system_thumbnails, l);
        },
    ),
    check(
        Category::Editing,
        "group.resize",
        "settings.ask_resize_target",
        |ui, f, l| {
            ui.checkbox(&mut f.draft.ask_resize_target, l);
        },
    ),
    field(
        Category::Editing,
        "group.resize",
        "settings.resize_default_target",
        |ui, f, _| {
            combo(
                ui,
                "resize-target",
                &mut f.draft.resize_default_target,
                &RESIZE_TARGETS,
            );
        },
    ),
    field(
        Category::Editing,
        "group.saving",
        "settings.jpeg_quality",
        |ui, f, _| {
            ui.add(Slider::new(
                &mut f.draft.jpeg_quality,
                MIN_JPEG_QUALITY..=MAX_JPEG_QUALITY,
            ));
        },
    ),
    check(
        Category::Editing,
        "group.saving",
        "settings.confirm_unsaved_rotation",
        |ui, f, l| {
            ui.checkbox(&mut f.draft.confirm_unsaved_rotation, l);
        },
    ),
    field(
        Category::Performance,
        "group.decoding",
        "settings.prefetch",
        |ui, f, _| {
            ui.add(Slider::new(&mut f.draft.prefetch, 0..=MAX_PREFETCH));
        },
    ),
    field(
        Category::Performance,
        "group.decoding",
        "settings.cache_mb",
        |ui, f, _| {
            ui.add(
                Slider::new(&mut f.draft.cache_mb, MIN_CACHE_MB..=MAX_CACHE_MB).logarithmic(true),
            );
        },
    ),
];

const BACKGROUNDS: [(Background, &str); 5] = [
    (Background::Theme, "settings.background.theme"),
    (Background::Black, "settings.background.black"),
    (Background::Gray, "settings.background.gray"),
    (Background::White, "settings.background.white"),
    (Background::Checkerboard, "settings.background.checkerboard"),
];

const ZOOM_MODES: [(ZoomMode, &str); 2] = [
    (ZoomMode::Fit, "settings.zoom_mode.fit"),
    (ZoomMode::Actual, "settings.zoom_mode.actual"),
];

const RESIZE_TARGETS: [(ResizeTargetChoice, &str); 2] = [
    (ResizeTargetChoice::Copy, "settings.resize_target.copy"),
    (
        ResizeTargetChoice::Original,
        "settings.resize_target.original",
    ),
];

/// A combo box over `choices` (value, catalog key of its text).
fn combo<T: PartialEq + Copy>(ui: &mut Ui, id: &str, value: &mut T, choices: &[(T, &'static str)]) {
    let selected = choices
        .iter()
        .find(|(v, _)| v == value)
        .map_or("", |(_, key)| t(key));
    egui::ComboBox::from_id_salt(id)
        .selected_text(selected)
        .width(COMBO_WIDTH)
        .show_ui(ui, |ui| {
            for (choice, key) in choices {
                ui.selectable_value(value, *choice, t(key));
            }
        });
}

/// The text of a language: the OS option has its own text, the others show their native name.
fn language_text(language: Language) -> &'static str {
    match language {
        Language::System => t("language.system"),
        other => other.native_name(),
    }
}

fn language_row(ui: &mut Ui, language: &mut Language) {
    egui::ComboBox::from_id_salt("language")
        .selected_text(language_text(*language))
        .width(COMBO_WIDTH)
        .show_ui(ui, |ui| {
            for choice in Language::ALL {
                ui.selectable_value(language, choice, language_text(choice));
            }
        });
}

fn theme_row(ui: &mut Ui, draft: &mut Settings) {
    let themes = theme::themes();
    let selected = themes
        .iter()
        .find(|th| th.id == draft.theme)
        .map_or_else(String::new, |th| theme::display_name(th));
    egui::ComboBox::from_id_salt("theme")
        .selected_text(selected)
        .width(COMBO_WIDTH)
        .show_ui(ui, |ui| {
            for th in &themes {
                ui.selectable_value(&mut draft.theme, th.id.clone(), theme::display_name(th));
            }
        });
}
